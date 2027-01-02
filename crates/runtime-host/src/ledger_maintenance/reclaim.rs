// SPDX-License-Identifier: AGPL-3.0-only

//! `actingd ledger-maintenance reclaim-plan` (Workflow #285, since 0.12.206;
//! `contracts/ledger-maintenance.md`, "What a reclaim would let go"): the request file, the two kinds
//! of root it reads, what the Runtime's own state says of how far back the next start reads, and the
//! answer. The ledger judges the records ([`LedgerMaintenance::reclaim_plan`]). Nothing is deleted and
//! no file under the state root is written but the owner journal of a stopped one.
//!
//! - **A stopped root** is held as every maintenance pass holds one; its frame folders are listed.
//! - **A copy** taken of a running Runtime's root says in its writer record that the writer is at work,
//!   and has no owner of its own. `ledger-copy.json` marks it: only then that record is not asked, no
//!   owner journal is written, and the frames' names come from a list made with the copy.
//!
//! A frame folder that is not there, or was not listed, looks like an empty one, and what is kept for
//! its frames would go. So a plan that is given no frame of a folder is refused unless the request
//! says itself that there is none ([`admit_frames`]).

use super::{LedgerMaintenanceFailure, Result, failure, finish, hold};
use crate::RuntimeClock;
use crate::codes::{HostCode, HostLocation};
use crate::host::{CONTAINED_SETTLEMENT_FACT_KEY, ledger_dump_fallback_dir};
use crate::storage_preview::{PRESET_PROFILES, RetentionProfile};
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_contract::{
    EventPayload, EventType, FactValue, RuntimeFactSnapshot, RuntimePayload,
    newest_complete_runtime_fact_snapshot_set,
};
use actingcommand_ledger::{
    DEFAULT_REPORT_CHECK_VM_STEPS, LedgerIndexRole, LedgerLocation, LedgerMaintenance,
    LedgerReclaimAmount, LedgerReclaimAnswer, LedgerReclaimCutoffs, LedgerReclaimFiles,
    LedgerReclaimInputs, LedgerReclaimProgress, LedgerReclaimStarts, LedgerReportEnd,
    LedgerReportOrder, LedgerReportReader, LedgerReportWalk, PersistedEvent,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, MaintenanceFile, MaintenanceLimits, digest, require_disjoint,
    resolve_maintenance_destination,
};
use actingcommand_runtime_state::RuntimeStateStore;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The schema of the request file.
const REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-plan-request.v1";
/// The mark of a copy, directly below its root, and its schema.
const COPY_RECORD_FILE: &str = "ledger-copy.json";
const COPY_RECORD_SCHEMA: &str = "actingcommand.ledger-copy.v1";
/// The longest request or mark that is read, and the longest list of files.
const MAX_RECORD_BYTES: u64 = 64 * 1024;
const MAX_LIST_BYTES: u64 = 1024 * 1024 * 1024;
/// `progress_interval_ms` of a request that names none, and the least and the most it may name.
const DEFAULT_PROGRESS_INTERVAL_MS: u64 = 30_000;
const MIN_PROGRESS_INTERVAL_MS: u64 = 1_000;
const MAX_PROGRESS_INTERVAL_MS: u64 = 3_600_000;
/// The image parts one look for the newest set reads at a time.
const SNAPSHOT_PAGE_ROWS: usize = 16;
/// The ledger's report reader wants a deadline, and this command has none.
const NO_DEADLINE: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

/// What `reclaim-plan` is asked for: the request file, which takes no other member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimPlanRequest {
    schema: String,
    /// An empty folder, or one that is not there yet, outside the state root.
    out_dir: PathBuf,
    /// Either a profile, whose look-backs count from the ledger's newest record, or the three cutoffs.
    #[serde(default)]
    profile: Option<RetentionProfile>,
    #[serde(default)]
    steps_before_unix_ms: Option<u64>,
    #[serde(default)]
    observations_before_unix_ms: Option<u64>,
    #[serde(default)]
    evidence_before_unix_ms: Option<u64>,
    /// The names of the files of a copy's frame folders; a stopped root's are listed.
    #[serde(default)]
    files_list: Option<PathBuf>,
    /// The frame folders that hold no frame, each named only where that is so.
    #[serde(default)]
    no_frames_in: Vec<FrameFolder>,
    /// How long the command is silent at most.
    #[serde(default)]
    progress_interval_ms: Option<u64>,
}

/// The two frame folders of a state root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FrameFolder {
    Artifacts,
    Kept,
}

impl LedgerReclaimPlanRequest {
    /// The request file at `path`. Everything that can be told wrong without the ledger is refused here
    /// (`maintenance_arguments_invalid` with the member as `field`).
    pub fn read(path: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        let bytes = read_bounded(path, MAX_RECORD_BYTES)
            .map_err(|error| refused_io("", IoOp::Read, &error))?;
        let request: Self = serde_json::from_slice(&bytes).map_err(|error| {
            let mut refused = refused("");
            refused.cause.push_str(&format!(": {error}"));
            refused
        })?;
        if request.schema != REQUEST_SCHEMA {
            return Err(refused("/schema"));
        }
        let cutoffs = [
            request.steps_before_unix_ms,
            request.observations_before_unix_ms,
            request.evidence_before_unix_ms,
        ];
        let named = cutoffs.iter().flatten().count();
        let wanted = if request.profile.is_some() {
            0
        } else {
            cutoffs.len()
        };
        if named != wanted {
            return Err(refused("/profile"));
        }
        // What is told in more detail is never kept longer than what it is a detail of.
        for (earlier, later, field) in [
            (
                request.evidence_before_unix_ms,
                request.steps_before_unix_ms,
                "/evidence_before_unix_ms",
            ),
            (
                request.steps_before_unix_ms,
                request.observations_before_unix_ms,
                "/steps_before_unix_ms",
            ),
        ] {
            if earlier > later {
                return Err(refused(field));
            }
        }
        if !(MIN_PROGRESS_INTERVAL_MS..=MAX_PROGRESS_INTERVAL_MS)
            .contains(&request.progress_interval_ms())
        {
            return Err(refused("/progress_interval_ms"));
        }
        Ok(request)
    }

    /// How long the command is silent at most, in milliseconds.
    pub fn progress_interval_ms(&self) -> u64 {
        self.progress_interval_ms
            .unwrap_or(DEFAULT_PROGRESS_INTERVAL_MS)
    }

    /// The cutoffs of a ledger whose newest record is of `head_unix_ms`: no clock of this machine is
    /// read, so the same ledger has the same.
    fn cutoffs(&self, head_unix_ms: Option<u64>) -> Result<LedgerReclaimCutoffs> {
        let now = head_unix_ms.unwrap_or(0);
        if let Some(profile) = self.profile {
            let windows = PRESET_PROFILES
                .iter()
                .find(|settings| settings.profile == profile)
                .map(|settings| settings.windows)
                .ok_or_else(|| refused("/profile"))?;
            return Ok(LedgerReclaimCutoffs {
                observations_before_unix_ms: now.saturating_sub(windows.observations_ms),
                steps_before_unix_ms: now.saturating_sub(windows.steps_ms),
                evidence_before_unix_ms: now.saturating_sub(windows.evidence_ms),
            });
        }
        let (Some(observations), Some(steps), Some(evidence)) = (
            self.observations_before_unix_ms,
            self.steps_before_unix_ms,
            self.evidence_before_unix_ms,
        ) else {
            return Err(refused("/profile"));
        };
        // The latest of the three ([`Self::read`]).
        if observations > now {
            return Err(refused("/observations_before_unix_ms"));
        }
        Ok(LedgerReclaimCutoffs {
            observations_before_unix_ms: observations,
            steps_before_unix_ms: steps,
            evidence_before_unix_ms: evidence,
        })
    }
}

/// The answer of a plan that was made; its three files are in the request's folder.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerReclaimPlanReceipt {
    /// `reclaim-plan-sqlite`.
    pub status: &'static str,
    pub activated: bool,
    /// The digest that names the plan.
    pub plan_sha256: String,
    pub head_sequence: u64,
    /// Every record from here on stays; 1: nothing would go.
    pub start_line_sequence: u64,
    pub total: LedgerReclaimAmount,
    pub remove: LedgerReclaimAmount,
    pub undecided: LedgerReclaimAmount,
    /// When the copy was taken; absent for a stopped root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied_at_unix_ms: Option<u64>,
}

/// The mark of a copy. Whoever copies writes it last, so that a copy that was not finished has none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyRecord {
    schema: String,
    /// What it was copied from, in the copier's words.
    #[serde(default)]
    source: Option<String>,
    copied_at_unix_ms: u64,
    /// The source's newest record, where whoever copied read it.
    #[serde(default)]
    source_head_sequence: Option<u64>,
    /// The database file and its write-ahead log with their digests. The digests are for whoever checks
    /// the copy whole; here only the lengths are compared.
    files: Vec<MaintenanceFile>,
    /// The list of the frame folders' files made with the copy, where whoever copied says which it
    /// is: no other one is taken then.
    #[serde(default)]
    files_list: Option<ListRecord>,
}

/// A list of files as the mark of a copy names it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListRecord {
    byte_count: u64,
    sha256: String,
}

/// `look` is asked before the plan begins and while it is made; the first `true` stops it, and then
/// none of its files is written.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimPlanRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlanReceipt> {
    let limits = MaintenanceLimits::default();
    let Some(copy) = read_copy_record(root)? else {
        if request.files_list.is_some() {
            return Err(refused("/files_list"));
        }
        let out_dir = empty_out_dir(root, &request.out_dir)?;
        return hold(
            root,
            installation_root,
            salt,
            clock,
            limits,
            |_, maintenance, _| {
                let files = LedgerReclaimFiles::of_root(root)?;
                plan(maintenance, request, files, None, &out_dir, look)
            },
        );
    };
    let files = listed_files(request.files_list.as_deref(), copy.files_list.as_ref())?;
    let out_dir = empty_out_dir(root, &request.out_dir)?;
    let maintenance = LedgerMaintenance::acquire_copy(root, limits, limits.deadline()?)?;
    let result = plan(&maintenance, request, files, Some(&copy), &out_dir, look);
    finish(result, maintenance.close().map_err(Into::into))
}

fn plan(
    maintenance: &LedgerMaintenance,
    request: &LedgerReclaimPlanRequest,
    files: LedgerReclaimFiles,
    copy: Option<&CopyRecord>,
    out_dir: &Path,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlanReceipt> {
    admit_frames(&request.no_frames_in, &files)?;
    let dump_waits = maintenance.dump_waits(ledger_dump_fallback_dir().as_deref())?;
    let database = maintenance.open_for_reclaim()?;
    let settlement_row = format!("runtime_facts/runtime/{CONTAINED_SETTLEMENT_FACT_KEY}");
    let now = Instant::now();
    let reader = LedgerReportReader::open(
        Arc::clone(&database),
        &[(LedgerIndexRole::State, settlement_row.as_str())],
        now.checked_add(NO_DEADLINE).unwrap_or(now),
        DEFAULT_REPORT_CHECK_VM_STEPS,
    )?
    .ok_or_else(interrupted)?;
    if copy
        .and_then(|copy| copy.source_head_sequence)
        .is_some_and(|head| head != reader.head_sequence())
    {
        return Err(copy_refused("/source_head_sequence"));
    }
    let state = RuntimeStateStore::reading_rows(Arc::clone(&database));
    let inputs = LedgerReclaimInputs {
        cutoffs: request.cutoffs(reader.head_time_unix_ms())?,
        starts: LedgerReclaimStarts {
            contained_settlement: contained_settlement(&reader, &settlement_row)?,
            planning_checkpoint: state.load_planning_checkpoint()?,
            fact_snapshot: newest_fact_snapshot(&reader)?,
            dump_waits,
        },
        projection_sequences: state.projection_ledger_sequences()?,
        files,
        // A later slice reads the marks of what is to be kept.
        holds: Vec::new(),
        cut_run: HostCode::ContainedTaskRecoveredAfterRestart.code(),
    };
    let LedgerReclaimAnswer::Planned(plan) = maintenance.reclaim_plan(&database, &inputs, look)?
    else {
        return Err(interrupted());
    };
    Ok(LedgerReclaimPlanReceipt {
        status: "reclaim-plan-sqlite",
        activated: false,
        plan_sha256: plan.write(out_dir)?,
        head_sequence: plan.head_sequence,
        start_line_sequence: plan.start_line.sequence,
        total: plan.total,
        remove: plan.remove,
        undecided: plan.undecided,
        copied_at_unix_ms: copy.map(|copy| copy.copied_at_unix_ms),
    })
}

/// The start that last settled the direct runs of earlier starts, as the fact at `row` of the index
/// table names it: the next start reads the runs from there on.
fn contained_settlement(reader: &LedgerReportReader, row: &str) -> Result<Option<u64>> {
    let read = reader.index_records(LedgerIndexRole::State, row)?;
    Ok(read
        .rows
        .iter()
        .find(|record| record.key == row)
        .and_then(|record| match record.event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded)) => {
                match &recorded.record().value {
                    FactValue::Integer(start) => u64::try_from(*start).ok(),
                    _ => None,
                }
            }
            _ => None,
        }))
}

/// The first part of the newest complete image of the Runtime's facts, found as a start finds it.
fn newest_fact_snapshot(reader: &LedgerReportReader) -> Result<Option<u64>> {
    let mut through = reader.head_sequence();
    let mut newest = VecDeque::<PersistedEvent>::new();
    let next = || -> Result<Option<(u64, RuntimeFactSnapshot)>> {
        if newest.is_empty() && through > 0 {
            let end = reader.walk(
                &LedgerReportWalk {
                    event_type: EventType::RuntimeFactSnapshot,
                    after: 0,
                    through,
                    order: LedgerReportOrder::NewestFirst,
                    page_rows: SNAPSHOT_PAGE_ROWS,
                },
                &mut |page| {
                    newest.extend(page);
                    false
                },
            )?;
            if end == LedgerReportEnd::DeadlinePassed {
                return Err(interrupted());
            }
            through = newest
                .back()
                .map_or(0, |oldest| oldest.sequence().saturating_sub(1));
        }
        let Some(event) = newest.pop_front() else {
            return Ok(None);
        };
        // The walk reads this type alone; anything else would end the search, and with it the plan
        // would let nothing go.
        let EventPayload::Runtime(RuntimePayload::FactSnapshot(payload)) = event.payload() else {
            return Ok(None);
        };
        let snapshot = payload.snapshot().clone();
        snapshot
            .validate()
            .map_err(|error| failure(error.code(), HostLocation::RecoverRuntimeFacts))?;
        Ok(Some((event.sequence(), snapshot)))
    };
    let search = newest_complete_runtime_fact_snapshot_set(next)?;
    Ok(search
        .set
        .and_then(|set| set.first().map(|(sequence, _)| *sequence)))
}

/// Whether the plan was given what the request says of the two frame folders: frames of each, or that
/// it holds none. Of a folder that is not there, or was not listed, it is given none, and only the
/// request tells that from one that is empty.
fn admit_frames(no_frames_in: &[FrameFolder], files: &LedgerReclaimFiles) -> Result<()> {
    let counts = files.counts();
    for (folder, name, frames) in [
        (FrameFolder::Artifacts, "artifacts", counts.live_frames),
        (FrameFolder::Kept, "kept", counts.kept_frames),
    ] {
        if no_frames_in.contains(&folder) != (frames == 0) {
            let mut refused = refused("/no_frames_in");
            refused
                .cause
                .push_str(&format!(": the plan is given {frames} frames of {name}"));
            return Err(refused);
        }
    }
    Ok(())
}

/// The files the list of a copy names; of a copy whose mark says which list it is, that one alone.
fn listed_files(list: Option<&Path>, said: Option<&ListRecord>) -> Result<LedgerReclaimFiles> {
    const FIELD: &str = "/files_list";
    let bytes = read_bounded(list.ok_or_else(|| refused(FIELD))?, MAX_LIST_BYTES)
        .map_err(|error| refused_io(FIELD, IoOp::Read, &error))?;
    if said
        .is_some_and(|said| said.byte_count != bytes.len() as u64 || said.sha256 != digest(&bytes))
    {
        return Err(copy_refused(FIELD));
    }
    let list = String::from_utf8(bytes).map_err(|_| refused(FIELD))?;
    LedgerReclaimFiles::of_list(&list).map_err(|line| {
        let mut refused = refused(FIELD);
        refused.cause.push_str(&format!(" line {line}"));
        refused
    })
}

/// The folder of the answer: outside the state root, and empty.
fn empty_out_dir(root: &Path, out_dir: &Path) -> Result<PathBuf> {
    const FIELD: &str = "/out_dir";
    let out_dir = resolve_maintenance_destination(out_dir)?;
    require_disjoint(root, &out_dir)?;
    match fs::read_dir(&out_dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(refused(FIELD));
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::create_dir(&out_dir).map_err(|error| refused_io(FIELD, IoOp::CreateDir, &error))?;
        }
        Err(error) => return Err(refused_io(FIELD, IoOp::ReadDir, &error)),
    }
    Ok(out_dir)
}

/// The mark of a copy, checked against the files beside it; none for a root without one.
fn read_copy_record(root: &Path) -> Result<Option<CopyRecord>> {
    let unreadable = |error: &std::io::Error| {
        let mut refused = copy_refused("");
        refused.outcome = refused
            .outcome
            .caused_by(Outcome::from_io_error(error, IoOp::Read));
        refused
    };
    let bytes = match read_bounded(&root.join(COPY_RECORD_FILE), MAX_RECORD_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(&error)),
    };
    let record: CopyRecord = serde_json::from_slice(&bytes).map_err(|error| {
        let mut refused = copy_refused("");
        refused.cause.push_str(&format!(": {error}"));
        refused
    })?;
    if record.schema != COPY_RECORD_SCHEMA {
        return Err(copy_refused("/schema"));
    }
    if record.source.as_deref() == Some("") {
        return Err(copy_refused("/source"));
    }
    let log = format!("{DATABASE_FILE}-wal");
    let mut said = BTreeMap::new();
    for file in &record.files {
        let name = file.relative_path.as_str();
        if (name != DATABASE_FILE && name != log) || said.insert(name, file.byte_count).is_some() {
            return Err(copy_refused("/files"));
        }
    }
    if !said.contains_key(DATABASE_FILE) {
        return Err(copy_refused("/files"));
    }
    for name in [DATABASE_FILE, log.as_str()] {
        let there = match fs::symlink_metadata(root.join(name)) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == ErrorKind::NotFound => 0,
            Err(error) => return Err(unreadable(&error)),
        };
        // An empty log is what reading the copy leaves behind, and holds nothing.
        if there != said.get(name).copied().unwrap_or(0) {
            return Err(copy_refused("/files"));
        }
    }
    Ok(Some(record))
}

fn read_bounded(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "the file is longer than this command reads",
        ));
    }
    Ok(bytes)
}

/// A request that cannot be carried out, for its member `field`; the empty one is the file itself.
fn refused(field: &'static str) -> LedgerMaintenanceFailure {
    let mut refused = failure(
        HostCode::MaintenanceArgumentsInvalid,
        HostLocation::ValidateLedgerMaintenance,
    );
    refused.outcome = refused.outcome.field(field);
    refused
        .cause
        .push_str(&format!("; reclaim-plan request {field}"));
    refused
}

fn refused_io(
    field: &'static str,
    io_op: IoOp,
    error: &std::io::Error,
) -> LedgerMaintenanceFailure {
    let mut refused = refused(field);
    refused.outcome = refused
        .outcome
        .caused_by(Outcome::from_io_error(error, io_op));
    refused
}

fn copy_refused(field: &'static str) -> LedgerMaintenanceFailure {
    let mut refused = failure(
        HostCode::LedgerCopyRecordInvalid,
        HostLocation::ReadLedgerCopyRecord,
    );
    refused.outcome = refused.outcome.field(field);
    refused
        .cause
        .push_str(&format!("; {COPY_RECORD_FILE} {field}"));
    refused
}

fn interrupted() -> LedgerMaintenanceFailure {
    let mut refused = failure(
        HostCode::MaintenanceCheckInterrupted,
        LedgerLocation::LedgerReclaimPlan,
    );
    refused
        .cause
        .push_str("; the plan did not reach its end and none of its files was written");
    refused
}
