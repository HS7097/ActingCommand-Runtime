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
//!
//! What a person marked to be kept (the Runtime's fact `host.ledger_holds`) is read from the database
//! itself; the request may name an exported list beside it, for a copy older than a mark.

pub(crate) mod build;
pub(crate) mod place;
pub(crate) mod restore;

use super::{LedgerMaintenanceFailure, Result, failure, finish, hold};
use crate::RuntimeClock;
use crate::codes::{HostCode, HostLocation};
use crate::host::{CONTAINED_SETTLEMENT_FACT_KEY, ledger_dump_fallback_dir};
use crate::storage_preview::{PRESET_PROFILES, RetentionProfile};
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_contract::{
    EventPayload, EventType, FactValue, LEDGER_HOLDS_FACT_KEY, LedgerHolds, LedgerHoldsFile,
    RuntimeFactSnapshot, RuntimePayload, newest_complete_runtime_fact_snapshot_set,
};
use actingcommand_ledger::{
    DEFAULT_REPORT_CHECK_VM_STEPS, LedgerIndexRole, LedgerLocation, LedgerMaintenance,
    LedgerReclaimAmount, LedgerReclaimAnswer, LedgerReclaimCutoffs, LedgerReclaimFiles,
    LedgerReclaimHold, LedgerReclaimInputs, LedgerReclaimProgress, LedgerReclaimStarts,
    LedgerReportEnd, LedgerReportOrder, LedgerReportReader, LedgerReportWalk, PersistedEvent,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, MaintenanceFile, MaintenanceLimits, RuntimeDatabase, digest, require_disjoint,
    resolve_maintenance_destination,
};
use actingcommand_runtime_state::RuntimeStateStore;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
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
/// The longest request or mark that is read, the longest list of holds and the longest list of files.
const MAX_RECORD_BYTES: u64 = 64 * 1024;
const MAX_HOLDS_BYTES: u64 = 16 * 1024 * 1024;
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
    /// An exported list of holds, kept beside those the database has.
    #[serde(default)]
    holds_file: Option<PathBuf>,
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
        let request: Self = read_json(path, MAX_RECORD_BYTES, "")?;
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
        admit_interval(request.progress_interval_ms())?;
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
    /// The list of the frame folders' files made with the copy: no other one is taken. What a frame
    /// that is in no list keeps would go, so a copy does not say what it is without it.
    files_list: ListRecord,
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
    with_root(
        (root, installation_root, salt, clock),
        request.files_list.as_deref(),
        || empty_out_dir(root, &request.out_dir),
        |given| plan(given, request, look),
    )
}

/// What a command is given of the root it works on, which is held meanwhile.
struct Given<'a> {
    maintenance: &'a LedgerMaintenance,
    files: LedgerReclaimFiles,
    /// The mark of a copy; none for a stopped root.
    copy: Option<&'a CopyRecord>,
    /// The folder of the answer.
    out_dir: PathBuf,
}

/// Holds the root as what it is, a stopped one or a marked copy, for the whole of `work`. `out_dir` is
/// asked before anything is taken.
fn with_root<T>(
    (root, installation_root, salt, clock): (&Path, Option<&Path>, &[u8], Arc<dyn RuntimeClock>),
    files_list: Option<&Path>,
    out_dir: impl FnOnce() -> Result<PathBuf>,
    work: impl FnOnce(Given<'_>) -> Result<T>,
) -> Result<T> {
    let limits = MaintenanceLimits::default();
    let Some(copy) = read_copy_record(root)? else {
        if files_list.is_some() {
            return Err(refused("/files_list"));
        }
        let out_dir = out_dir()?;
        return hold(
            root,
            installation_root,
            salt,
            clock,
            limits,
            |_, maintenance, _| {
                work(Given {
                    maintenance,
                    files: LedgerReclaimFiles::of_root(root)?,
                    copy: None,
                    out_dir,
                })
            },
        );
    };
    let files = listed_files(files_list, &copy.files_list)?;
    let out_dir = out_dir()?;
    let maintenance = LedgerMaintenance::acquire_copy(root, limits, limits.deadline()?)?;
    let result = work(Given {
        maintenance: &maintenance,
        files,
        copy: Some(&copy),
        out_dir,
    });
    finish(result, maintenance.close().map_err(Into::into))
}

fn plan(
    given: Given<'_>,
    request: &LedgerReclaimPlanRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlanReceipt> {
    admit_frames(&request.no_frames_in, &given.files)?;
    let marked = exported_holds(request.holds_file.as_deref())?;
    let dump_waits = dump_waits(given.maintenance)?;
    let database = given.maintenance.open_for_reclaim()?;
    let known = known(&database, dump_waits)?;
    admit_head(given.copy, &known)?;
    let inputs = LedgerReclaimInputs {
        cutoffs: request.cutoffs(known.head_unix_ms)?,
        starts: known.starts,
        projection_sequences: known.projection_sequences,
        files: given.files,
        holds: held(known.holds, marked),
        cut_run: HostCode::ContainedTaskRecoveredAfterRestart.code(),
    };
    let LedgerReclaimAnswer::Planned(plan) =
        given.maintenance.reclaim_plan(&database, &inputs, look)?
    else {
        return Err(interrupted(
            LedgerLocation::LedgerReclaimPlan,
            "the plan did not reach its end and none of its files was written",
        ));
    };
    Ok(LedgerReclaimPlanReceipt {
        status: "reclaim-plan-sqlite",
        activated: false,
        plan_sha256: plan.write(&given.out_dir)?,
        head_sequence: plan.head_sequence,
        start_line_sequence: plan.start_line.sequence,
        total: plan.total,
        remove: plan.remove,
        undecided: plan.undecided,
        copied_at_unix_ms: given.copy.map(|copy| copy.copied_at_unix_ms),
    })
}

/// Whether a dump an earlier Runtime left waits for the next start of this root.
fn dump_waits(maintenance: &LedgerMaintenance) -> Result<bool> {
    Ok(maintenance.dump_waits(ledger_dump_fallback_dir().as_deref())?)
}

/// What the Runtime's own state in a database says of its ledger.
struct Known {
    head_sequence: u64,
    /// The time of the newest record.
    head_unix_ms: Option<u64>,
    starts: LedgerReclaimStarts,
    projection_sequences: BTreeSet<u64>,
    /// What people marked to be kept.
    holds: Vec<LedgerReclaimHold>,
}

/// The row of the index table that names the latest record of the Runtime's own fact `key`.
fn row_of(key: &str) -> String {
    format!("runtime_facts/runtime/{key}")
}

/// A reader of `database` at its head, which has `rows` of the index table.
fn reader_of(database: &Arc<RuntimeDatabase>, rows: &[String]) -> Result<LedgerReportReader> {
    let index = rows
        .iter()
        .map(|row| (LedgerIndexRole::State, row.as_str()))
        .collect::<Vec<_>>();
    let now = Instant::now();
    LedgerReportReader::open(
        Arc::clone(database),
        &index,
        now.checked_add(NO_DEADLINE).unwrap_or(now),
        DEFAULT_REPORT_CHECK_VM_STEPS,
    )?
    .ok_or_else(unread)
}

fn known(database: &Arc<RuntimeDatabase>, dump_waits: bool) -> Result<Known> {
    let rows = [CONTAINED_SETTLEMENT_FACT_KEY, LEDGER_HOLDS_FACT_KEY].map(row_of);
    let reader = reader_of(database, &rows)?;
    let [settlement, holds] = rows;
    let state = RuntimeStateStore::reading_rows(Arc::clone(database));
    // The start that last settled the direct runs of earlier starts: the next one reads the runs from
    // there on.
    let contained_settlement = match runtime_fact(&reader, &settlement)? {
        Some(FactValue::Integer(start)) => u64::try_from(start).ok(),
        _ => None,
    };
    Ok(Known {
        head_sequence: reader.head_sequence(),
        head_unix_ms: reader.head_time_unix_ms(),
        starts: LedgerReclaimStarts {
            contained_settlement,
            planning_checkpoint: state.load_planning_checkpoint()?,
            fact_snapshot: newest_fact_snapshot(&reader)?,
            dump_waits,
        },
        projection_sequences: state.projection_ledger_sequences()?,
        holds: marks(runtime_fact(&reader, &holds)?)?,
    })
}

/// The value of the Runtime's fact at `row` of the index table; none where it has none.
fn runtime_fact(reader: &LedgerReportReader, row: &str) -> Result<Option<FactValue>> {
    let read = reader.index_records(LedgerIndexRole::State, row)?;
    Ok(read
        .rows
        .iter()
        .find(|record| record.key == row)
        .and_then(|record| match record.event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded)) => {
                Some(recorded.record().value.clone())
            }
            _ => None,
        }))
}

/// The holds as the Runtime's fact has them. A row that does not read whole holds as far as it reads,
/// as it does for the frame cleaner; one that says neither a run nor a range cannot be kept to, and
/// then nothing is let go before a person looked at it.
fn marks(stored: Option<FactValue>) -> Result<Vec<LedgerReclaimHold>> {
    let unread = || {
        let mut refused = refused("/holds_file");
        refused.cause.push_str(
            ": a mark in the ledger says neither a run nor a range; release it, or make it again",
        );
        refused
    };
    let read = match stored {
        None => return Ok(Vec::new()),
        Some(FactValue::RecordList(rows)) => LedgerHolds::of_rows(&rows),
        Some(_) => return Err(unread()),
    };
    let mut holds = read
        .holds
        .into_iter()
        .map(|hold| LedgerReclaimHold {
            name: Some(hold.name),
            held: hold.held,
        })
        .collect::<Vec<_>>();
    for held in read.unread {
        holds.push(LedgerReclaimHold {
            name: None,
            held: held.ok_or_else(unread)?,
        });
    }
    Ok(holds)
}

/// The holds of an exported list, each as the Runtime held it when it was written.
fn exported_holds(file: Option<&Path>) -> Result<Vec<LedgerReclaimHold>> {
    const FIELD: &str = "/holds_file";
    let Some(file) = file else {
        return Ok(Vec::new());
    };
    let exported: LedgerHoldsFile = read_json(file, MAX_HOLDS_BYTES, FIELD)?;
    exported.validate().map_err(|error| {
        let mut refused = refused(FIELD);
        refused.cause.push_str(&format!(": {error}"));
        refused
    })?;
    Ok(exported
        .holds
        .into_iter()
        .map(|hold| LedgerReclaimHold {
            name: Some(hold.name),
            held: hold.held,
        })
        .collect())
}

/// The holds of the database, and those of the list it has not.
fn held(stored: Vec<LedgerReclaimHold>, listed: Vec<LedgerReclaimHold>) -> Vec<LedgerReclaimHold> {
    let mut holds = stored;
    for hold in listed {
        if !holds.contains(&hold) {
            holds.push(hold);
        }
    }
    holds
}

/// The copy ends where its mark says that its source did.
fn admit_head(copy: Option<&CopyRecord>, known: &Known) -> Result<()> {
    if copy
        .and_then(|copy| copy.source_head_sequence)
        .is_some_and(|head| head != known.head_sequence)
    {
        return Err(copy_refused("/source_head_sequence"));
    }
    Ok(())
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
                return Err(unread());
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

/// The files the list of a copy names, which has to be the one its mark says was made with it.
fn listed_files(list: Option<&Path>, said: &ListRecord) -> Result<LedgerReclaimFiles> {
    const FIELD: &str = "/files_list";
    let bytes = read_bounded(list.ok_or_else(|| refused(FIELD))?, MAX_LIST_BYTES)
        .map_err(|error| refused_io(FIELD, IoOp::Read, &error))?;
    if said.byte_count != bytes.len() as u64 || said.sha256 != digest(&bytes) {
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

/// A file of the request as JSON, the member `field` of it; the empty one is the request itself.
fn read_json<T: serde::de::DeserializeOwned>(
    path: &Path,
    limit: u64,
    field: &'static str,
) -> Result<T> {
    let bytes = read_bounded(path, limit).map_err(|error| refused_io(field, IoOp::Read, &error))?;
    serde_json::from_slice(&bytes).map_err(|error| {
        let mut refused = refused(field);
        refused.cause.push_str(&format!(": {error}"));
        refused
    })
}

/// How long a command is silent at most is within what may be asked for.
fn admit_interval(progress_interval_ms: u64) -> Result<()> {
    if (MIN_PROGRESS_INTERVAL_MS..=MAX_PROGRESS_INTERVAL_MS).contains(&progress_interval_ms) {
        Ok(())
    } else {
        Err(refused("/progress_interval_ms"))
    }
}

/// A request that cannot be carried out, for its member `field`; the empty one is the file itself.
fn refused(field: &'static str) -> LedgerMaintenanceFailure {
    let mut refused = failure(
        HostCode::MaintenanceArgumentsInvalid,
        HostLocation::ValidateLedgerMaintenance,
    );
    refused.outcome = refused.outcome.field(field);
    refused.cause.push_str(&format!("; the request's {field}"));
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

/// The work of `operation` was stopped, and `left` is how it left things.
fn interrupted(operation: LedgerLocation, left: &str) -> LedgerMaintenanceFailure {
    let mut refused = failure(HostCode::MaintenanceCheckInterrupted, operation);
    refused.cause.push_str(&format!("; {left}"));
    refused
}

/// What the Runtime's own state says could not be read to its end.
fn unread() -> LedgerMaintenanceFailure {
    interrupted(
        LedgerLocation::LedgerReclaimPlan,
        "what the Runtime's own state says was not read to its end",
    )
}
