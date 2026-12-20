// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime,
//! the agent declaring which; the coordinator's rulings of 12-20): `RealtimeControl`, by which
//! whoever holds an application under a takeover declares the takeover realtime or normal, and
//! asks what a realtime takeover does after a press, to resume and to step.
//!
//! - **The hold.** Every action first reads the application's own pause: it must be of the
//!   request's `hold_reason`, byte for byte, and have a deadline (a tool's hold its request gave
//!   one; `contracts/scheduling-pause.md`, "Persistence and expiry"). Anything else is Denied
//!   `realtime_hold_missing` with the reason and the deadline found, before anything is read or
//!   written. The Runtime knows no reason's form; it compares the two as strings.
//! - **The state** is the runtime fact `host.realtime_holds` (scope Runtime, a record list, source
//!   `runtime`), one row per application whose takeover is realtime, which only the Runtime writes:
//!   its alias, the hold's reason and deadline it was written under, its mode, its game, server and
//!   package and when it was declared. A row counts only while the application's pause is still
//!   that hold: the same reason and the same deadline. A hold that was resumed, displaced by a
//!   person's pause or lifted at its deadline leaves its row counting for nothing, and the next
//!   write drops it; nothing has to clean it up. A start restores the fact with every program fact
//!   and the hold with its deadline, so after a restart a row counts exactly when its hold came
//!   back with it. Nothing else is kept: no state file, and nothing in memory.
//! - **Declare realtime.** The application's game and server are its policy identity's (none:
//!   `invalid_application_identity`). The game root's `realtime.json` is read through its bound and
//!   checked by the contract crate's reader; the entry of the server names a package of the root's
//!   registry, which the kernel's metadata reader reads as the tools do, and the entry is held to
//!   it (`check_standard_pack_realtime_references`). No root, no file or no entry of the server is
//!   `realtime_declaration_absent`; a refused file, a package the registry does not list, one the
//!   reader refuses and every reference problem is `realtime_declaration_invalid`, its
//!   `realtime_problem` saying which. Then, under the pauses' persist gate, the hold is read again
//!   and the row written (with every row that no longer counts dropped).
//! - **Declare normal** drops the application's row, if it has one, the same way.
//! - **After a press** under a normal takeover is answered `normal` at once: no frame is captured,
//!   no lease taken, nothing recorded. After a press under a realtime takeover, and `resume` and
//!   `step` under one, are a later slice's: Denied `not_implemented`. `resume` and `step` under a
//!   normal takeover are Denied `realtime_not_declared`.
//!
//! Every time and count of a realtime battle is its declaration's; the Runtime keeps none of its
//! own. Every failure ends this request alone: the Runtime and every other application go on (a
//! record the ledger cannot take stops the Runtime, as every record does).

use super::policy_dispatch::SchedulingPauseTable;
use super::standard_pack::GameRealtime;
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use actingcommand_contract::codes::{ContractLocation, SanitizationCode, SharedCode};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    REALTIME_HOLDS_FACT_KEY, RealtimeAction, RealtimeControlAnswer, RealtimeDeclarationView,
    RealtimeMode, RealtimePackage, RealtimeProblem, RealtimeSetView, SchedulingPauseReason,
    StandardPackProblem, StandardPackRealtime, check_standard_pack_realtime_references,
    parse_standard_pack_realtime,
};

/// The location of every outcome of the request.
const OPERATION: ContractLocation = ContractLocation::RealtimeControl;

/// The execution mode the package of a declaration's entry must have.
const RECOGNIZE_ONLY: &str = "recognize_only";

// The members of a row of `host.realtime_holds`.
const ROW_ALIAS: &str = "instance_alias";
const ROW_HOLD_REASON: &str = "hold_reason";
const ROW_HOLD_DUE: &str = "hold_due_unix_ms";
const ROW_MODE: &str = "mode";
const ROW_GAME: &str = "game";
const ROW_SERVER: &str = "server";
const ROW_PACKAGE: &str = "package_id";
const ROW_SINCE: &str = "since_unix_ms";
/// How many members a row has.
const ROW_MEMBERS: usize = 8;

/// The hold an action runs under: the application's own pause, of the request's reason, and its
/// deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hold {
    reason: SchedulingPauseReason,
    due_unix_ms: u64,
}

/// The pause of an application as the pause table holds it now: its reason and, when it has one,
/// its deadline.
type SeenPause = Option<(SchedulingPauseReason, Option<u64>)>;

/// One row of `host.realtime_holds`, as this build writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HoldRow {
    instance_alias: String,
    hold: Hold,
    game: String,
    server: String,
    package_id: String,
    since_unix_ms: u64,
}

impl HoldRow {
    fn to_row(&self) -> BTreeMap<String, FactScalar> {
        let text = |value: &str| FactScalar::String(value.to_owned());
        BTreeMap::from([
            (ROW_ALIAS.to_owned(), text(self.instance_alias.as_str())),
            (ROW_HOLD_REASON.to_owned(), text(self.hold.reason.as_str())),
            (
                ROW_HOLD_DUE.to_owned(),
                FactScalar::TimestampMs(self.hold.due_unix_ms),
            ),
            (ROW_MODE.to_owned(), text(RealtimeMode::Realtime.as_str())),
            (ROW_GAME.to_owned(), text(self.game.as_str())),
            (ROW_SERVER.to_owned(), text(self.server.as_str())),
            (ROW_PACKAGE.to_owned(), text(self.package_id.as_str())),
            (
                ROW_SINCE.to_owned(),
                FactScalar::TimestampMs(self.since_unix_ms),
            ),
        ])
    }

    /// The row `row` is, when it is exactly a row this build writes.
    fn from_row(row: &BTreeMap<String, FactScalar>) -> Option<Self> {
        let text = |member: &str| match row.get(member) {
            Some(FactScalar::String(value)) => Some(value.clone()),
            _ => None,
        };
        let time = |member: &str| match row.get(member) {
            Some(FactScalar::TimestampMs(value)) => Some(*value),
            _ => None,
        };
        if row.len() != ROW_MEMBERS
            || text(ROW_MODE).as_deref() != Some(RealtimeMode::Realtime.as_str())
        {
            return None;
        }
        Some(Self {
            instance_alias: text(ROW_ALIAS)?,
            hold: Hold {
                reason: SchedulingPauseReason::new(text(ROW_HOLD_REASON)?).ok()?,
                due_unix_ms: time(ROW_HOLD_DUE)?,
            },
            game: text(ROW_GAME)?,
            server: text(ROW_SERVER)?,
            package_id: text(ROW_PACKAGE)?,
            since_unix_ms: time(ROW_SINCE)?,
        })
    }
}

/// The pause of `alias` in `table`: its reason and its deadline, when it has one.
fn seen_pause(table: &SchedulingPauseTable, alias: &str) -> SeenPause {
    table
        .instance_state(alias)
        .map(|state| (state.pause_reason, table.expiry_of(alias)))
}

/// The hold `seen` is for a request whose hold reason is `reason`: a pause of that reason with a
/// deadline; `None` for any other pause and for none.
fn hold_of(seen: &SeenPause, reason: &SchedulingPauseReason) -> Option<Hold> {
    match seen {
        Some((held, Some(due))) if held == reason => Some(Hold {
            reason: held.clone(),
            due_unix_ms: *due,
        }),
        _ => None,
    }
}

fn denied(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// `realtime_hold_missing`: `alias` is not held by the hold of `hold_reason`; `seen` is the pause
/// found, if any.
fn hold_missing(
    alias: &str,
    hold_reason: &SchedulingPauseReason,
    seen: &SeenPause,
) -> RequestFailure {
    denied(
        RuntimeHostError::request(
            RealtimeCode::HoldMissing,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome.alias(alias).hold_reason(hold_reason.as_str());
            match seen {
                None => outcome,
                Some((reason, None)) => outcome.pause_reason(reason.as_str()),
                Some((reason, Some(due))) => {
                    outcome.pause_reason(reason.as_str()).due_at_unix_ms(*due)
                }
            }
        }),
    )
}

/// `realtime_not_declared`: a `resume` or a `step` of `alias`, whose takeover under `hold` is
/// normal.
fn not_declared(alias: &str, hold: &Hold) -> RequestFailure {
    denied(
        RuntimeHostError::request(
            RealtimeCode::NotDeclared,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| outcome.alias(alias).hold_reason(hold.reason.as_str())),
    )
}

/// What a realtime takeover does after a press, on a resume and on a step is a later slice's:
/// `not_implemented`, as every behaviour a later slice adds.
fn not_built() -> RequestFailure {
    denied(RuntimeHostError::request(
        SharedCode::NotImplemented,
        OPERATION,
        RuntimeErrorCode::InvalidRequest,
    ))
}

/// The answer of a takeover that is normal under its hold.
fn normal(alias: &str) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: alias.to_owned(),
        mode: RealtimeMode::Normal,
        declaration: None,
    }
}

/// The word of `realtime_problem` for a problem the contract crate's check of the references
/// names; `file_invalid` for any other (the check names no other). Its tests read it too.
pub(crate) const fn reference_problem(problem: StandardPackProblem) -> RealtimeProblem {
    match problem {
        StandardPackProblem::PackageNotListed => RealtimeProblem::PackageNotListed,
        StandardPackProblem::RealtimeIdentityMismatch => RealtimeProblem::IdentityMismatch,
        StandardPackProblem::RealtimePackageIneligible => RealtimeProblem::PackageIneligible,
        StandardPackProblem::RealtimePageUnknown => RealtimeProblem::PageUnknown,
        StandardPackProblem::RealtimeTargetUnknown => RealtimeProblem::TargetUnknown,
        StandardPackProblem::RealtimeTargetBoxless => RealtimeProblem::TargetBoxless,
        StandardPackProblem::RealtimeClickOutside => RealtimeProblem::ClickOutside,
        _ => RealtimeProblem::FileInvalid,
    }
}

/// What a refusal of a declaration names: the application, its game and server and, when the game
/// root is there, the place of its `realtime.json`.
struct DeclarationPlace<'a> {
    alias: &'a str,
    game: &'a str,
    server: &'a str,
    path: Option<&'a Path>,
}

impl DeclarationPlace<'_> {
    fn values(&self, outcome: Outcome) -> Outcome {
        let outcome = outcome
            .alias(self.alias)
            .game(self.game)
            .server(self.server);
        match self.path {
            Some(path) => outcome.path(path),
            None => outcome,
        }
    }

    /// `realtime_declaration_absent`.
    fn absent(&self) -> RequestFailure {
        denied(
            RuntimeHostError::request(
                RealtimeCode::DeclarationAbsent,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_outcome_values(|outcome| self.values(outcome)),
        )
    }

    /// `realtime_declaration_invalid` for `problem` at `pointer`, with the contract crate's own
    /// word `word` where it named one and the entry's package `package_id` where the entry was
    /// read.
    fn invalid(
        &self,
        problem: RealtimeProblem,
        pointer: &str,
        word: Option<StandardPackProblem>,
        package_id: Option<&str>,
    ) -> RuntimeHostError {
        RuntimeHostError::request(
            RealtimeCode::DeclarationInvalid,
            OPERATION,
            RuntimeErrorCode::PackageInvalid,
        )
        .with_outcome_values(|outcome| {
            let outcome = self
                .values(outcome)
                .realtime_problem(problem)
                .json_pointer(pointer);
            let outcome = match word {
                Some(word) => outcome.standard_pack_problem(word),
                None => outcome,
            };
            match package_id {
                Some(package_id) => outcome.package_id(package_id),
                None => outcome,
            }
        })
    }
}

/// A pointer of the check of one entry, read as the entry's own (`/servers/0` is that entry's
/// place `index` in the file).
fn entry_pointer(pointer: &str, index: usize) -> String {
    match pointer.strip_prefix("/servers/0") {
        Some(rest) => format!("/servers/{index}{rest}"),
        None => pointer.to_owned(),
    }
}

impl HostShared {
    /// `RealtimeControl` (Realtime S2): see the module's description. An alias no instance has is
    /// Denied `instance_unknown`.
    pub(super) fn realtime_control(
        &self,
        instance_alias: &str,
        hold_reason: &SchedulingPauseReason,
        action: RealtimeAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.require_physical_instance_alias(instance_alias)?;
        let hold = self.require_realtime_hold(instance_alias, hold_reason)?;
        let answer = match action {
            RealtimeAction::Declare {
                mode: RealtimeMode::Realtime,
            } => self.declare_realtime(instance_alias, &hold)?,
            RealtimeAction::Declare {
                mode: RealtimeMode::Normal,
            } => {
                self.write_realtime_holds(instance_alias, &hold, None)?;
                normal(instance_alias)
            }
            RealtimeAction::AfterPress => {
                if self.realtime_row(instance_alias, &hold)?.is_some() {
                    return Err(not_built());
                }
                normal(instance_alias)
            }
            RealtimeAction::Resume | RealtimeAction::Step { .. } => {
                return Err(if self.realtime_row(instance_alias, &hold)?.is_some() {
                    not_built()
                } else {
                    not_declared(instance_alias, &hold)
                });
            }
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::RealtimeControlled {
                answer: Box::new(answer),
            },
            failure_outcome: None,
        })
    }

    /// The hold of `alias` whose pause reason is `hold_reason`, read now; `realtime_hold_missing`
    /// when its pause is of another reason, has no deadline, or there is none.
    fn require_realtime_hold(
        &self,
        alias: &str,
        hold_reason: &SchedulingPauseReason,
    ) -> Result<Hold, RequestFailure> {
        let seen = {
            let pauses = lock(&self.scheduling_pause, OPERATION)?;
            seen_pause(&pauses, alias)
        };
        hold_of(&seen, hold_reason).ok_or_else(|| hold_missing(alias, hold_reason, &seen))
    }

    /// The rows of `host.realtime_holds`, none without the fact. A record this build does not
    /// write (not the Runtime's, not a record list, or a row of another shape) is Failed
    /// `invalid_runtime_state_fact`: the Runtime alone writes the fact.
    fn realtime_hold_rows(&self) -> Result<Vec<HoldRow>, RequestFailure> {
        let recorded = lock(&self.runtime_facts, OPERATION)?
            .get(&RuntimeFactScope::Runtime, REALTIME_HOLDS_FACT_KEY)
            .cloned();
        let Some(recorded) = recorded else {
            return Ok(Vec::new());
        };
        let rows = match &recorded.value {
            ContractFactValue::RecordList(rows) if recorded.source == OriginModule::Runtime => rows
                .iter()
                .map(HoldRow::from_row)
                .collect::<Option<Vec<_>>>(),
            _ => None,
        };
        rows.ok_or_else(|| {
            RequestFailure::request(
                RuntimeHostError::request(
                    SanitizationCode::InvalidRuntimeStateFact,
                    OPERATION,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
                .with_native_detail(format!(
                    "fact_key={REALTIME_HOLDS_FACT_KEY}; a record this build does not write"
                )),
                RuntimeReceiptState::Failed,
                None,
            )
        })
    }

    /// The row of `alias` that counts under `hold`, when its takeover is realtime.
    fn realtime_row(&self, alias: &str, hold: &Hold) -> Result<Option<HoldRow>, RequestFailure> {
        Ok(self
            .realtime_hold_rows()?
            .into_iter()
            .find(|row| row.instance_alias == alias && row.hold == *hold))
    }

    /// Declares the takeover of `alias` under `hold` realtime: the declaration of its game and
    /// server read and held to its package, then its row written.
    fn declare_realtime(
        &self,
        alias: &str,
        hold: &Hold,
    ) -> Result<RealtimeControlAnswer, RequestFailure> {
        let (game, server) = self.realtime_identity(alias)?;
        let (path, directory, registry, bytes) = match self.read_game_realtime(&game)? {
            GameRealtime::Absent { path } => {
                return Err(DeclarationPlace {
                    alias,
                    game: &game,
                    server: &server,
                    path: path.as_deref(),
                }
                .absent());
            }
            GameRealtime::Read {
                path,
                directory,
                registry,
                bytes,
            } => (path, directory, registry, bytes),
        };
        let place = DeclarationPlace {
            alias,
            game: &game,
            server: &server,
            path: Some(path.as_path()),
        };
        let declared = parse_standard_pack_realtime(&bytes, &game).map_err(|issues| {
            let first = issues.first();
            denied(place.invalid(
                RealtimeProblem::FileInvalid,
                first.map_or("", |issue| issue.pointer.as_str()),
                first.map(|issue| issue.problem),
                None,
            ))
        })?;
        let Some((index, entry)) = declared
            .servers
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.server == server)
        else {
            return Err(place.absent());
        };
        let at_package = format!("/servers/{index}/package_id");
        let package_id = entry.package_id.as_str();
        let Some(listed) = registry.get(package_id) else {
            return Err(denied(place.invalid(
                RealtimeProblem::PackageNotListed,
                &at_package,
                Some(StandardPackProblem::PackageNotListed),
                Some(package_id),
            )));
        };
        // The package as the tools' check reads it: the kernel's metadata reader, nothing admitted.
        let package_path = directory.join(&listed.directory);
        let deadline = Instant::now()
            + Duration::from_millis(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS);
        let described =
            PreparedContainedTask::describe_navigation_path(alias, &package_path, deadline)
                .map_err(|error| {
                    denied(
                        place
                            .invalid(
                                RealtimeProblem::PackageUnreadable,
                                &at_package,
                                None,
                                Some(package_id),
                            )
                            .with_native_detail(format!("{}: {error}", package_path.display())),
                    )
                })?;
        let descriptor = described.descriptor();
        let package = RealtimePackage {
            listed_server: listed.server.clone(),
            game: descriptor.game().to_owned(),
            server: descriptor.server().to_owned(),
            recognize_only: descriptor.execution_mode() == RECOGNIZE_ONLY,
            base: descriptor.resolution(),
            pages: described.page_ids().clone(),
            targets: described.recognition_targets().clone(),
            sample_frames: described.target_sample_frames(),
            reads_models: !described.recognition_models().is_empty(),
        };
        // The entry alone is held to its package; the file's other servers are their own.
        let single = StandardPackRealtime {
            game: declared.game.clone(),
            servers: vec![entry.clone()],
        };
        let packages = BTreeMap::from([(package_id.to_owned(), package)]);
        if let Some(issue) = check_standard_pack_realtime_references(&single, &packages)
            .into_iter()
            .next()
        {
            return Err(denied(place.invalid(
                reference_problem(issue.problem),
                &entry_pointer(&issue.pointer, index),
                Some(issue.problem),
                Some(package_id),
            )));
        }
        let row = HoldRow {
            instance_alias: alias.to_owned(),
            hold: hold.clone(),
            game: game.clone(),
            server: server.clone(),
            package_id: package_id.to_owned(),
            since_unix_ms: self.clock.sample()?.unix_ms,
        };
        self.write_realtime_holds(alias, hold, Some(row))?;
        Ok(RealtimeControlAnswer {
            instance_alias: alias.to_owned(),
            mode: RealtimeMode::Realtime,
            declaration: Some(RealtimeDeclarationView {
                game,
                server,
                package_id: package_id.to_owned(),
                sets: entry
                    .sets
                    .iter()
                    .map(|set| RealtimeSetView {
                        id: set.id.clone(),
                        operable_while_paused: set.operable_while_paused,
                        resume_lead_ms: set.resume_lead_ms,
                    })
                    .collect(),
            }),
        })
    }

    /// The game and the server of `alias`'s policy identity; `invalid_application_identity` when
    /// the configuration gives it none.
    fn realtime_identity(&self, alias: &str) -> Result<(String, String), RequestFailure> {
        let identity = lock(&self.policy_inputs, OPERATION)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == alias)
                    .map(|identity| (identity.game_id.to_owned(), identity.server_id.to_owned()))
            });
        identity.ok_or_else(|| {
            denied(
                RuntimeHostError::request(
                    HostCode::InvalidApplicationIdentity,
                    OPERATION,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.alias(alias))
                .with_native_detail(format!(
                    "instance_alias={alias}; the configuration gives it no game and server"
                )),
            )
        })
    }

    /// Writes `host.realtime_holds` under the pauses' persist gate: the hold of `alias` read again
    /// (one that is no longer `hold` is `realtime_hold_missing`, and nothing is written), every
    /// row that no longer counts dropped, `alias`'s row replaced by `row` (or dropped without one).
    /// Nothing is recorded when no row changes. A record the fact store refuses fails this request
    /// with the store's code; one the ledger cannot take stops the Runtime, as every record does.
    fn write_realtime_holds(
        &self,
        alias: &str,
        hold: &Hold,
        row: Option<HoldRow>,
    ) -> Result<(), RequestFailure> {
        let _persist = lock(&self.scheduling_pause_persist_gate, OPERATION)?;
        let rows = self.realtime_hold_rows()?;
        // By alias: one row per application, in the order of their aliases.
        let (seen, mut by_alias) = {
            let table = lock(&self.scheduling_pause, OPERATION)?;
            let kept = rows
                .iter()
                .filter(|kept| {
                    kept.instance_alias != alias
                        && hold_of(&seen_pause(&table, &kept.instance_alias), &kept.hold.reason)
                            .as_ref()
                            == Some(&kept.hold)
                })
                .map(|kept| (kept.instance_alias.clone(), kept.clone()))
                .collect::<BTreeMap<_, _>>();
            (seen_pause(&table, alias), kept)
        };
        if hold_of(&seen, &hold.reason).as_ref() != Some(hold) {
            return Err(hold_missing(alias, &hold.reason, &seen));
        }
        if let Some(row) = row {
            by_alias.insert(row.instance_alias.clone(), row);
        }
        let next = by_alias.into_values().collect::<Vec<_>>();
        if next == rows {
            return Ok(());
        }
        let now = self.clock.sample()?.unix_ms;
        let previous = lock(&self.runtime_facts, OPERATION)?
            .get(&RuntimeFactScope::Runtime, REALTIME_HOLDS_FACT_KEY)
            .map(|record| record.observed_at_unix_ms);
        let observed_at_unix_ms =
            previous.map_or(now, |previous| now.max(previous.saturating_add(1)));
        self.record_runtime_fact_with_event(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: REALTIME_HOLDS_FACT_KEY.to_owned(),
            value: ContractFactValue::RecordList(next.iter().map(HoldRow::to_row).collect()),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
        .map_err(|error| {
            if error.is_fatal() {
                RequestFailure::poison_without_terminal(error)
            } else {
                RequestFailure::request(error, RuntimeReceiptState::Failed, None)
            }
        })
    }
}
