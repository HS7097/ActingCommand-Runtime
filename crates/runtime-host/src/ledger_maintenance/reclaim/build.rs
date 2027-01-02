// SPDX-License-Identifier: AGPL-3.0-only

//! `actingd ledger-maintenance reclaim-build` (Workflow #285 R4, since 0.12.206;
//! `contracts/ledger-maintenance.md`, "A database without the reclaimed records"): by an approved plan
//! it writes a new database into a folder of its own, compares it with the one it was made from, and
//! only when it passes every check writes `build.json` beside it, which says so. With `compare` it
//! compares the two once more and writes nothing.
//!
//! - **The state root is only read**: not one byte of its database or its log is written, by either.
//! - **A folder without a whole `build.json` holds nothing to use**, whatever else is in it: that file
//!   is the last thing written, and [`LedgerReclaimBuildRecord::read`] is the way to ask for it.
//! - **A database that was written to its end can be compared again**, also where it did not pass or the
//!   comparison was stopped: `written.json`, which is written before the comparison, says by which plan
//!   it was written and nothing of what it is good for. No comparison makes one that may be used.
//! - **Nobody runs this but the person who asked for it.** Putting the new database in the place of the
//!   old one is another command's.

use super::super::{LedgerMaintenanceFailure, Result};
use super::{CopyRecord, DEFAULT_PROGRESS_INTERVAL_MS, FrameFolder};
use super::{
    Given, Known, MAX_LIST_BYTES, MAX_RECORD_BYTES, admit_frames, admit_head, admit_interval,
    dump_waits, empty_out_dir, exported_holds, held, interrupted, known, read_bounded, read_json,
    refused, refused_io, with_root,
};
use crate::RuntimeClock;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::outcome::IoOp;
use actingcommand_ledger::{
    LedgerLocation, LedgerReclaimAmount, LedgerReclaimApproval, LedgerReclaimBuildInputs,
    LedgerReclaimBuilt, LedgerReclaimCheck, LedgerReclaimCompareInputs, LedgerReclaimComparison,
    LedgerReclaimInputs, LedgerReclaimJudged, LedgerReclaimPass, LedgerReclaimPlan,
    LedgerReclaimProgress, LedgerReclaimSide, LedgerReclaimStep, LedgerReclaimWatch,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, MaintenanceFile, RebuildSettings, RuntimeDatabase, RuntimeDatabaseError,
    StructureCheck, StructureProgress, digest, require_disjoint, resolve_maintenance_destination,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The schema of the request file.
const REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-build-request.v1";
/// What a new database that passed every check has beside it, and its schema.
pub const LEDGER_RECLAIM_BUILD_FILE: &str = "build.json";
pub const LEDGER_RECLAIM_BUILD_SCHEMA: &str = "actingcommand.ledger-reclaim-build.v1";
/// What one that was written to its end has, and its schema: enough to compare it again.
pub const LEDGER_RECLAIM_WRITTEN_FILE: &str = "written.json";
pub const LEDGER_RECLAIM_WRITTEN_SCHEMA: &str = "actingcommand.ledger-reclaim-written.v1";
/// `cache_bytes` of a request that names none, and the least and the most it may name.
const DEFAULT_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
const MIN_CACHE_BYTES: u64 = 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// `sort_threads` of a request that names none, and the most it may name, which is SQLite's own.
const DEFAULT_SORT_THREADS: u32 = 4;
const MAX_SORT_THREADS: u32 = 8;
/// `max_spared_percent` of a request that names none, and the most it may name.
const DEFAULT_MAX_SPARED_PERCENT: u64 = 10;
const MOST_SPARED_PERCENT: u64 = 100;
/// The most characters of who approved a plan.
const MAX_APPROVED_BY_CHARS: usize = 64;
/// The part of a file whose digest is taken between two looks.
const DIGEST_BYTES_PER_LOOK: usize = 4 * 1024 * 1024;

/// What `reclaim-build` is asked for: the request file, which takes no other member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimBuildRequest {
    schema: String,
    /// The folder of the plan, and the digest of it that was approved.
    plan_dir: PathBuf,
    plan_sha256: String,
    /// Where the new database goes: an empty folder, or one that is not there yet, outside the state
    /// root; with `compare`, the folder of one that was written.
    out_dir: PathBuf,
    /// Only compares the database in `out_dir` with the root's again.
    #[serde(default)]
    compare: bool,
    /// As in a `reclaim-plan` request, for the root as it is now.
    #[serde(default)]
    files_list: Option<PathBuf>,
    #[serde(default)]
    no_frames_in: Vec<FrameFolder>,
    #[serde(default)]
    holds_file: Option<PathBuf>,
    /// Where SQLite sorts what does not fit in memory; `out_dir` by default.
    #[serde(default)]
    temp_dir: Option<PathBuf>,
    /// How much of the new database it holds in memory at most.
    #[serde(default)]
    cache_bytes: Option<u64>,
    /// How many threads help SQLite sort the indexes.
    #[serde(default)]
    sort_threads: Option<u32>,
    /// How many of a hundred of the plan's records may stay. Where more do, or all of them, nothing is
    /// written.
    #[serde(default)]
    max_spared_percent: Option<u64>,
    /// How long the command is silent at most.
    #[serde(default)]
    progress_interval_ms: Option<u64>,
    /// Who approved the plan and when, for the new ledger to say.
    #[serde(default)]
    approved_by: Option<String>,
    #[serde(default)]
    approved_at_unix_ms: Option<u64>,
    /// What a rehearsed start read (`ledger_observer.start_read_log_path`): none of it may be gone.
    #[serde(default)]
    start_read_log: Option<PathBuf>,
}

impl LedgerReclaimBuildRequest {
    /// The request file at `path`. Everything that can be told wrong without the ledger and the plan is
    /// refused here (`maintenance_arguments_invalid` with the member as `field`).
    pub fn read(path: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        let request: Self = read_json(path, MAX_RECORD_BYTES, "")?;
        if request.schema != REQUEST_SCHEMA {
            return Err(refused("/schema"));
        }
        admit_interval(request.progress_interval_ms())?;
        if !(MIN_CACHE_BYTES..=MAX_CACHE_BYTES).contains(&request.cache_bytes()) {
            return Err(refused("/cache_bytes"));
        }
        if request.sort_threads() > MAX_SORT_THREADS {
            return Err(refused("/sort_threads"));
        }
        if request.max_spared_percent() > MOST_SPARED_PERCENT {
            return Err(refused("/max_spared_percent"));
        }
        if let Some(name) = &request.approved_by
            && (name.trim().is_empty()
                || name.chars().count() > MAX_APPROVED_BY_CHARS
                || name.chars().any(char::is_control))
        {
            return Err(refused("/approved_by"));
        }
        Ok(request)
    }

    /// How long the command is silent at most, in milliseconds.
    pub fn progress_interval_ms(&self) -> u64 {
        self.progress_interval_ms
            .unwrap_or(DEFAULT_PROGRESS_INTERVAL_MS)
    }

    fn cache_bytes(&self) -> u64 {
        self.cache_bytes.unwrap_or(DEFAULT_CACHE_BYTES)
    }

    fn sort_threads(&self) -> u32 {
        self.sort_threads.unwrap_or(DEFAULT_SORT_THREADS)
    }

    fn max_spared_percent(&self) -> u64 {
        self.max_spared_percent
            .unwrap_or(DEFAULT_MAX_SPARED_PERCENT)
    }

    /// The plan that was approved: whole, of this build's rules, and under the digest the request names.
    fn plan(&self) -> Result<LedgerReclaimPlan> {
        let (plan_sha256, plan) = LedgerReclaimPlan::read(&self.plan_dir).map_err(|error| {
            let inner = LedgerMaintenanceFailure::from(error);
            let mut refused = refused("/plan_dir");
            refused.cause.push_str(&format!(": {}", inner.cause));
            refused.outcome = refused.outcome.caused_by(inner.outcome);
            refused
        })?;
        if plan_sha256 != self.plan_sha256 {
            return Err(refused("/plan_sha256"));
        }
        Ok(plan)
    }

    /// The bits of the start's log. One that names no record at all is no log of a start.
    fn start_reads(&self) -> Result<Option<Vec<u8>>> {
        const FIELD: &str = "/start_read_log";
        let Some(path) = &self.start_read_log else {
            return Ok(None);
        };
        let read = read_bounded(path, MAX_LIST_BYTES)
            .map_err(|error| refused_io(FIELD, IoOp::Read, &error))?;
        if read.iter().all(|byte| *byte == 0) {
            return Err(refused(FIELD));
        }
        Ok(Some(read))
    }

    /// The folder SQLite sorts in: outside the state root, as the new database's own.
    fn settings(&self, root: &Path, out_dir: &Path) -> Result<RebuildSettings> {
        const FIELD: &str = "/temp_dir";
        let temp_dir = self.temp_dir.as_deref().unwrap_or(out_dir);
        // Relative to where the command runs, and not to wherever SQLite would look.
        let temp_dir = std::path::absolute(temp_dir)
            .map_err(|error| refused_io(FIELD, IoOp::Metadata, &error))?;
        if !temp_dir.is_dir() {
            return Err(refused(FIELD));
        }
        require_disjoint(root, &temp_dir)?;
        Ok(RebuildSettings {
            temp_dir,
            cache_bytes: self.cache_bytes(),
            sort_threads: self.sort_threads(),
        })
    }

    /// The folder of the new database: an empty one, or with `compare` one that is there.
    fn folder(&self, root: &Path) -> Result<PathBuf> {
        if !self.compare {
            return empty_out_dir(root, &self.out_dir);
        }
        let out_dir = resolve_maintenance_destination(&self.out_dir)?;
        require_disjoint(root, &out_dir)?;
        Ok(out_dir)
    }
}

/// What a new database was made from, as it was before the first read: whoever puts it in the place of
/// that one asks whether this is it, and a database made from a copy is none to put anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimBuildSource {
    pub root: LedgerReclaimRoot,
    /// When the copy was taken, as its mark says; none of a stopped root.
    pub copied_at_unix_ms: Option<u64>,
    /// The database file without its log: its length, and when it was last written.
    pub database_bytes: u64,
    pub database_modified_unix_ms: Option<u64>,
    /// Its write-ahead log; one that was not there is an empty one.
    pub log: MaintenanceFile,
}

/// The two kinds of a root a new database is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimRoot {
    Stopped,
    /// One with `ledger-copy.json`.
    Copy,
}

/// The answer of a new database that passed every check.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerReclaimBuildReceipt {
    /// `reclaim-build-sqlite`, or `reclaim-compare-sqlite` with `compare`.
    pub status: &'static str,
    pub activated: bool,
    /// Whether its folder has a `build.json`. False only with `compare`, of one that did not pass when it
    /// was written: that it passes now does not make it one to use.
    pub qualified: bool,
    pub plan_sha256: String,
    pub head_sequence: u64,
    /// The records it has, and those it has not.
    pub left: LedgerReclaimAmount,
    pub removed: LedgerReclaimAmount,
    /// The plan's records that stayed, because something names them since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spared_records: Option<u64>,
    pub database: MaintenanceFile,
    /// What it passed, in order.
    pub checks: Vec<LedgerReclaimCheck>,
    /// How long the command was in each of its passes and in all; `structure` ran beside `compare` and
    /// `frames`.
    pub steps: Vec<LedgerReclaimStep>,
    pub elapsed_ms: u64,
    /// When the copy was taken; absent for a stopped root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied_at_unix_ms: Option<u64>,
}

/// What `build.json` says: the member `build` of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimBuildRecord {
    pub plan_sha256: String,
    pub rule_version: u32,
    /// Where the ledger ended that it was made from, and where it ends itself.
    pub head_sequence: u64,
    pub head_sha256: Option<String>,
    pub left: LedgerReclaimAmount,
    pub removed: LedgerReclaimAmount,
    pub spared_records: u64,
    /// When the records were reclaimed, as the ledger itself says it.
    pub built_at_unix_ms: u64,
    pub approved_by: Option<String>,
    pub approved_at_unix_ms: Option<u64>,
    /// What it was made from.
    pub source: LedgerReclaimBuildSource,
    /// The new database file as it passed.
    pub database: MaintenanceFile,
    /// What it passed, in order.
    pub checks: Vec<LedgerReclaimCheck>,
    /// How long the command was in each of its passes and in all, until this was written.
    pub steps: Vec<LedgerReclaimStep>,
    pub elapsed_ms: u64,
}

/// `build.json`: the record with the digest of its own compact JSON.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildFile {
    schema: String,
    /// The word the folder is asked for; there is no file with `false`.
    qualified: bool,
    build_sha256: String,
    build: LedgerReclaimBuildRecord,
}

impl LedgerReclaimBuildRecord {
    /// The record of the new database in `folder`: of one that passed every check, whole, and beside a
    /// database file of the length it names. Whoever uses the database takes the file's digest itself.
    /// Anything else, a folder without the file among it, is `maintenance_arguments_invalid` of
    /// `/out_dir`.
    pub fn read(folder: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        const FIELD: &str = "/out_dir";
        let build = Self::told(folder, FIELD)?;
        let length = fs::metadata(folder.join(DATABASE_FILE))
            .map_err(|error| refused_io(FIELD, IoOp::Metadata, &error))?
            .len();
        if build.database.byte_count != length {
            return Err(unqualified(FIELD, "the file is of another length"));
        }
        Ok(build)
    }

    /// What the `build.json` in `folder` says, whole, whether the database is still beside it or was put
    /// in its place (Workflow #285 R5); `field` is the member of the request that names the folder.
    pub(super) fn told(folder: &Path, field: &'static str) -> Result<Self> {
        let file: BuildFile = read_json(
            &folder.join(LEDGER_RECLAIM_BUILD_FILE),
            MAX_RECORD_BYTES,
            field,
        )?;
        if file.schema != LEDGER_RECLAIM_BUILD_SCHEMA || !file.qualified {
            return Err(unqualified(field, "build.json says no such thing"));
        }
        if file.build_sha256 != file.build.sha256()?
            || file.build.database.relative_path != DATABASE_FILE
        {
            return Err(unqualified(field, "build.json is not as it was written"));
        }
        Ok(file.build)
    }

    fn sha256(&self) -> Result<String> {
        serde_json::to_vec(self)
            .map(|compact| digest(&compact))
            .map_err(|_| refused("/out_dir"))
    }

    /// Writes the file, the last thing that is written of a new database.
    fn write(self, folder: &Path) -> Result<()> {
        let build_sha256 = self.sha256()?;
        let mut bytes = serde_json::to_vec_pretty(&BuildFile {
            schema: LEDGER_RECLAIM_BUILD_SCHEMA.to_owned(),
            qualified: true,
            build_sha256,
            build: self,
        })
        .map_err(|_| refused("/out_dir"))?;
        bytes.push(b'\n');
        write_new(&folder.join(LEDGER_RECLAIM_BUILD_FILE), &bytes)
    }
}

/// The folder the member `field` names holds no database to use.
fn unqualified(field: &'static str, why: &str) -> LedgerMaintenanceFailure {
    let mut refused = refused(field);
    refused
        .cause
        .push_str(&format!(": no qualified database: {why}"));
    refused
}

/// A file of the folder that is not there yet, whole on the disk.
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .map_err(|error| {
            super::super::io(HostLocation::WriteLedgerReclaimBuild, IoOp::Write, &error)
        })
}

/// `written.json`: a new database that was written to its end, by which plan and from what. It is there
/// before the comparison begins, so that one that did not pass, was stopped or broke off can be compared
/// again without writing the database once more. It says nothing of whether the database may be used.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenFile {
    schema: String,
    plan_sha256: String,
    /// Where the ledger ends.
    head_sequence: u64,
    head_sha256: Option<String>,
    left: LedgerReclaimAmount,
    removed: LedgerReclaimAmount,
    spared_records: u64,
    built_at_unix_ms: u64,
    source: LedgerReclaimBuildSource,
}

/// What a folder says of the new database in it, to who wants to compare it again.
enum Standing {
    /// It passed when it was written.
    Qualified(LedgerReclaimBuildRecord),
    /// It was written to its end, and that is all.
    Written(WrittenFile),
}

impl Standing {
    /// A folder with a `build.json` is asked for that alone: one that is not whole is no lesser word.
    fn read(folder: &Path) -> Result<Self> {
        const FIELD: &str = "/out_dir";
        let passed = folder
            .join(LEDGER_RECLAIM_BUILD_FILE)
            .try_exists()
            .map_err(|error| refused_io(FIELD, IoOp::Metadata, &error))?;
        if passed {
            return LedgerReclaimBuildRecord::read(folder).map(Self::Qualified);
        }
        let file: WrittenFile = read_json(
            &folder.join(LEDGER_RECLAIM_WRITTEN_FILE),
            MAX_RECORD_BYTES,
            FIELD,
        )?;
        if file.schema != LEDGER_RECLAIM_WRITTEN_SCHEMA {
            return Err(refused(FIELD));
        }
        Ok(Self::Written(file))
    }

    fn plan_sha256(&self) -> &str {
        match self {
            Self::Qualified(record) => &record.plan_sha256,
            Self::Written(file) => &file.plan_sha256,
        }
    }

    /// Where the ledger ended that it was made from.
    fn head(&self) -> (u64, &Option<String>) {
        match self {
            Self::Qualified(record) => (record.head_sequence, &record.head_sha256),
            Self::Written(file) => (file.head_sequence, &file.head_sha256),
        }
    }

    /// How much was written, and how much was left out.
    fn amounts(&self) -> (LedgerReclaimAmount, LedgerReclaimAmount) {
        match self {
            Self::Qualified(record) => (record.left, record.removed),
            Self::Written(file) => (file.left, file.removed),
        }
    }
}

/// `look` is asked while the command runs; the first `true` stops it, and then there is no
/// `build.json`. `judged` is told, before anything is written, what of the plan goes now, and `compared`
/// how the comparison came out, while the check of the structure may still run.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimBuildRequest,
    (look, judged, compared): (
        impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
        impl FnOnce(&LedgerReclaimJudged),
        impl FnOnce(&LedgerReclaimComparison),
    ),
) -> Result<LedgerReclaimBuildReceipt> {
    let watch = LedgerReclaimWatch::new(look);
    watch.begin(LedgerReclaimPass::Open, 0);
    // It says how far it is from the start: the files of a large root take long to list.
    Arc::clone(&watch).attend(|| {
        let plan = request.plan()?;
        let start_reads = request.start_reads()?;
        with_root(
            (root, installation_root, salt, Arc::clone(&clock)),
            request.files_list.as_deref(),
            || request.folder(root),
            |given| {
                Work {
                    root,
                    request,
                    plan,
                    start_reads,
                    watch,
                }
                .run(given, &*clock, (judged, compared))
            },
        )
    })
}

/// One run of the command.
struct Work<'a> {
    root: &'a Path,
    request: &'a LedgerReclaimBuildRequest,
    plan: LedgerReclaimPlan,
    start_reads: Option<Vec<u8>>,
    watch: Arc<LedgerReclaimWatch>,
}

impl Work<'_> {
    fn run(
        self,
        given: Given<'_>,
        clock: &dyn RuntimeClock,
        told: (
            impl FnOnce(&LedgerReclaimJudged),
            impl FnOnce(&LedgerReclaimComparison),
        ),
    ) -> Result<LedgerReclaimBuildReceipt> {
        let request = self.request;
        admit_frames(&request.no_frames_in, &given.files)?;
        let standing = request
            .compare
            .then(|| Standing::read(&given.out_dir))
            .transpose()?;
        if standing
            .as_ref()
            .is_some_and(|standing| standing.plan_sha256() != request.plan_sha256)
        {
            return Err(refused("/plan_sha256"));
        }
        let before = SourceFiles::of(self.root, &self.watch)?;
        let source = before.told(given.copy);
        self.watch.begin(LedgerReclaimPass::Open, 0);
        let waits = dump_waits(given.maintenance)?;
        let at_unix_ms = clock.sample()?.unix_ms;

        let (written, mut comparison) = self.compared(
            &given,
            (waits, at_unix_ms),
            (&source, standing.as_ref()),
            told,
        )?;
        if self.watch.stopped() {
            // What the comparison found is the answer, although nobody waited for the rest.
            return Err(self.refused(&comparison).unwrap_or_else(|| self.stopped()));
        }
        // Nothing has either database open any more.
        let database = file_of(&given.out_dir.join(DATABASE_FILE), &self.watch)?;
        if let Some(Standing::Qualified(recorded)) = &standing {
            let other = (database != recorded.database)
                .then(|| "the file is not the one build.json names".to_owned());
            comparison.add(LedgerReclaimCheck::FileSame, other);
        }
        let after = SourceFiles::of(self.root, &self.watch)?;
        comparison.add(
            LedgerReclaimCheck::SourceUnchanged,
            before.difference(&after),
        );
        if let Some(refused) = self.refused(&comparison) {
            return Err(refused);
        }
        let (steps, elapsed_ms) = (self.watch.steps(), self.watch.elapsed_ms());
        if self.watch.asks_to_stop() {
            return Err(self.stopped());
        }
        let checks = comparison
            .checks
            .iter()
            .map(|check| check.check)
            .collect::<Vec<_>>();
        if let Some(written) = &written {
            LedgerReclaimBuildRecord {
                plan_sha256: request.plan_sha256.clone(),
                rule_version: self.plan.rule_version,
                head_sequence: comparison.head_sequence,
                head_sha256: comparison.head_sha256.clone(),
                left: comparison.left,
                removed: comparison.removed,
                spared_records: written.spared_records,
                built_at_unix_ms: at_unix_ms,
                approved_by: request.approved_by.clone(),
                approved_at_unix_ms: request.approved_at_unix_ms,
                source,
                database: database.clone(),
                checks: checks.clone(),
                steps: steps.clone(),
                elapsed_ms,
            }
            .write(&given.out_dir)?;
        }
        Ok(LedgerReclaimBuildReceipt {
            status: if request.compare {
                "reclaim-compare-sqlite"
            } else {
                "reclaim-build-sqlite"
            },
            activated: false,
            qualified: !matches!(standing, Some(Standing::Written(_))),
            plan_sha256: request.plan_sha256.clone(),
            head_sequence: comparison.head_sequence,
            left: comparison.left,
            removed: comparison.removed,
            spared_records: written.map(|written| written.spared_records),
            database,
            checks,
            steps,
            elapsed_ms,
            copied_at_unix_ms: given.copy.map(|copy| copy.copied_at_unix_ms),
        })
    }

    /// Writes the new database unless it is only to be compared, and compares it, while SQLite checks
    /// its structure. Both databases are closed when this returns.
    fn compared(
        &self,
        given: &Given<'_>,
        (waits, at_unix_ms): (bool, u64),
        (from, standing): (&LedgerReclaimBuildSource, Option<&Standing>),
        (judged, told): (
            impl FnOnce(&LedgerReclaimJudged),
            impl FnOnce(&LedgerReclaimComparison),
        ),
    ) -> Result<(Option<LedgerReclaimBuilt>, LedgerReclaimComparison)> {
        let request = self.request;
        let source = given.maintenance.open_for_reclaim()?;
        let of_source = known(&source, waits)?;
        admit_head(given.copy, &of_source)?;
        if let Some(standing) = standing {
            self.same_ledger(given, &source, standing)?;
        }
        let written = if request.compare {
            None
        } else {
            let inputs = LedgerReclaimBuildInputs {
                plan: self.plan.clone(),
                plan_sha256: request.plan_sha256.clone(),
                now: LedgerReclaimInputs {
                    cutoffs: self.plan.cutoffs,
                    starts: of_source.starts,
                    projection_sequences: of_source.projection_sequences.clone(),
                    files: given.files.clone(),
                    holds: held(
                        of_source.holds.clone(),
                        exported_holds(request.holds_file.as_deref())?,
                    ),
                    cut_run: HostCode::ContainedTaskRecoveredAfterRestart.code(),
                },
                max_spared_percent: request.max_spared_percent(),
                folder: given.out_dir.clone(),
                settings: request.settings(self.root, &given.out_dir)?,
                approval: LedgerReclaimApproval {
                    approved_by: request.approved_by.clone(),
                    approved_at_unix_ms: request.approved_at_unix_ms,
                },
                at_unix_ms,
            };
            let written = given
                .maintenance
                .reclaim_build(&source, &inputs, &self.watch, judged)?
                .ok_or_else(|| self.stopped())?;
            self.keep(&written, (given, from, at_unix_ms))?;
            Some(written)
        };

        self.watch.begin(LedgerReclaimPass::Open, 0);
        let open_built = || {
            source.open_rebuilt(
                &given.out_dir,
                LedgerLocation::LedgerReclaimCompare.location(),
            )
        };
        let built = Arc::new(open_built()?);
        let of_built = known(&built, waits)?;
        let (of_source, of_built) = (side(of_source), side(of_built));
        let inputs = LedgerReclaimCompareInputs {
            plan: &self.plan,
            plan_sha256: &request.plan_sha256,
            files: &given.files,
            source: &of_source,
            built: &of_built,
            written: written.as_ref(),
            start_reads: self.start_reads.as_deref(),
        };
        // The two only read a file nobody writes to, each by a connection of its own, and the database
        // passes only when both are through: together they find what they would one after the other.
        let alone = open_built()?;
        let beside = self.watch.beside();
        let given_up = Arc::new(AtomicBool::new(false));
        let (compared, checked) = std::thread::scope(|scope| {
            let checked = scope.spawn(|| check_structure(&alone, &beside, &given_up));
            let compared = given
                .maintenance
                .reclaim_compare(&source, &built, inputs, &self.watch);
            if let Ok(Some(comparison)) = &compared {
                // Whoever sees that it did not pass need not wait for the structure.
                told(comparison);
                self.watch.begin(LedgerReclaimPass::Wait, 0);
                self.watch.asks_to_stop();
            } else {
                // Nobody asks any more what SQLite finds.
                given_up.store(true, Ordering::SeqCst);
            }
            (compared, checked.join())
        });
        self.watch.leave();
        let checked = checked.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        // What it found, and whether it found it out: a check that was stopped says nothing.
        let (found, looked_at) = match checked {
            Ok(StructureCheck::Sound) => (None, true),
            Ok(StructureCheck::Damaged(damage)) => (Some(damage.findings.join("; ")), true),
            Ok(StructureCheck::Stopped) => {
                let stopped = "it was not looked at to its end".to_owned();
                (Some(stopped), false)
            }
            // A check that could not be made is not passed, and what the others found is told too.
            Err(error) => (Some(error.to_string()), true),
        };
        // Where the comparison did not come to its end, what SQLite had found until then is said all the
        // same: pages that do not fit together are what it may have broken off at.
        let broke_off = |mut failure: LedgerMaintenanceFailure| {
            if looked_at && let Some(found) = &found {
                failure
                    .cause
                    .push_str(&format!("; the structure of the new file: {found}"));
            }
            failure.cause.push_str(&self.what_is_left());
            failure
        };
        let mut comparison = match compared {
            Ok(Some(comparison)) => comparison,
            Ok(None) => return Err(broke_off(self.stopped())),
            Err(error) => return Err(broke_off(error.into())),
        };
        let amounts = (comparison.left, comparison.removed);
        if let Some(written) = standing.map(Standing::amounts)
            && written != amounts
        {
            comparison.add(
                LedgerReclaimCheck::RecordsAccounted,
                Some(format!("written={written:?} found={amounts:?}")),
            );
        }
        // A check nobody waited for refuses no database by itself: then the command was only stopped.
        if looked_at || !comparison.passed() {
            comparison.add(LedgerReclaimCheck::StructureSound, found);
        }
        Ok((written, comparison))
    }

    /// The root's ledger still ends where the one did that the new database was made from. Where a Runtime
    /// ran since, the comparison would read both to their ends to say no more than that.
    fn same_ledger(
        &self,
        given: &Given<'_>,
        source: &RuntimeDatabase,
        standing: &Standing,
    ) -> Result<()> {
        let now = given
            .maintenance
            .reclaim_standing(source, LedgerLocation::LedgerReclaimCompare)?;
        let (head_sequence, head_sha256) = standing.head();
        if (now.head_sequence, &now.head_sha256) == (head_sequence, head_sha256) {
            return Ok(());
        }
        let mut comparison = LedgerReclaimComparison {
            checks: Vec::new(),
            head_sequence: now.head_sequence,
            head_sha256: now.head_sha256,
            left: LedgerReclaimAmount::default(),
            removed: LedgerReclaimAmount::default(),
        };
        comparison.add(
            LedgerReclaimCheck::HeadSame,
            Some(format!(
                "the old ledger ends at {} now, and ended at {head_sequence} when the new one was made; nothing was compared",
                now.head_sequence
            )),
        );
        Err(comparison
            .refusal()
            .map_or_else(|| self.stopped(), LedgerMaintenanceFailure::from))
    }

    /// The refusal of a comparison that did not pass, with what its folder is still good for.
    fn refused(&self, comparison: &LedgerReclaimComparison) -> Option<LedgerMaintenanceFailure> {
        let mut failure = LedgerMaintenanceFailure::from(comparison.refusal()?);
        failure.cause.push_str(&self.what_is_left());
        Some(failure)
    }

    /// What can be done with a database that was written to its end, and how long each pass took.
    fn what_is_left(&self) -> String {
        let took = self
            .watch
            .steps()
            .iter()
            .map(|step| format!("{}={}", step.pass.as_str(), step.elapsed_ms))
            .collect::<Vec<_>>();
        format!(
            "; the new database stays in its folder, and the same request with compare holds it against the root again without writing it once more; milliseconds: {} in all={}",
            took.join(" "),
            self.watch.elapsed_ms()
        )
    }

    /// Writes `written.json` beside a new database that was written to its end.
    fn keep(
        &self,
        written: &LedgerReclaimBuilt,
        (given, from, at_unix_ms): (&Given<'_>, &LedgerReclaimBuildSource, u64),
    ) -> Result<()> {
        let file = WrittenFile {
            schema: LEDGER_RECLAIM_WRITTEN_SCHEMA.to_owned(),
            plan_sha256: self.request.plan_sha256.clone(),
            head_sequence: written.head_sequence,
            head_sha256: written.head_sha256.clone(),
            left: written.left,
            removed: written.removed,
            spared_records: written.spared_records,
            built_at_unix_ms: at_unix_ms,
            source: from.clone(),
        };
        let mut bytes = serde_json::to_vec_pretty(&file).map_err(|_| refused("/out_dir"))?;
        bytes.push(b'\n');
        write_new(&given.out_dir.join(LEDGER_RECLAIM_WRITTEN_FILE), &bytes)
    }

    fn stopped(&self) -> LedgerMaintenanceFailure {
        if self.request.compare {
            interrupted(
                LedgerLocation::LedgerReclaimCompare,
                "the comparison did not reach its end and says nothing about the new database",
            )
        } else {
            interrupted(
                LedgerLocation::LedgerReclaimBuild,
                "what is in the folder is no database to use: it has no build.json; where it has a written.json the same request with compare holds it against the root, and the next one to be written needs an empty folder",
            )
        }
    }
}

/// What SQLite finds wrong with the structure of the new file, looked at on a connection of its own.
/// `given_up` ends it where the comparison beside it did not come to its end.
fn check_structure(
    built: &RuntimeDatabase,
    watch: &Arc<LedgerReclaimWatch>,
    given_up: &Arc<AtomicBool>,
) -> std::result::Result<StructureCheck, RuntimeDatabaseError> {
    watch.begin(LedgerReclaimPass::Structure, 0);
    let (asked, given_up) = (Arc::clone(watch), Arc::clone(given_up));
    let look = move |progress: StructureProgress| {
        asked.at(progress.steps);
        asked.asks_to_stop() || given_up.load(Ordering::SeqCst)
    };
    let checked = watch.attend(|| built.check_structure(look));
    watch.leave();
    checked
}

fn side(known: Known) -> LedgerReclaimSide {
    LedgerReclaimSide {
        starts: known.starts,
        projection_sequences: known.projection_sequences,
    }
}

/// The root's database as the file system and its log tell it: the file by its length and the time it
/// was last written, which every write to it moves, and the log, which is short, by its bytes.
#[derive(PartialEq)]
pub(super) struct SourceFiles {
    database: (u64, Option<SystemTime>),
    log: MaintenanceFile,
}

impl SourceFiles {
    pub(super) fn of(root: &Path, watch: &LedgerReclaimWatch) -> Result<Self> {
        let database = fs::metadata(root.join(DATABASE_FILE)).map_err(|error| {
            super::super::io(
                HostLocation::ValidateLedgerMaintenance,
                IoOp::Metadata,
                &error,
            )
        })?;
        Ok(Self {
            database: (database.len(), database.modified().ok()),
            log: file_of(&root.join(format!("{DATABASE_FILE}-wal")), watch)?,
        })
    }

    /// The same for whoever asks later, of a root that is the copy `copy` or a stopped one.
    pub(super) fn told(&self, copy: Option<&CopyRecord>) -> LedgerReclaimBuildSource {
        let (database_bytes, modified) = self.database;
        LedgerReclaimBuildSource {
            root: match copy {
                Some(_) => LedgerReclaimRoot::Copy,
                None => LedgerReclaimRoot::Stopped,
            },
            copied_at_unix_ms: copy.map(|copy| copy.copied_at_unix_ms),
            database_bytes,
            database_modified_unix_ms: modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|since| u64::try_from(since.as_millis()).ok()),
            log: self.log.clone(),
        }
    }

    /// Which of the two is another one now.
    fn difference(&self, now: &Self) -> Option<String> {
        if self.database != now.database {
            Some(format!("{DATABASE_FILE} was written"))
        } else if self.log != now.log {
            Some(format!("{} was written", now.log.relative_path))
        } else {
            None
        }
    }
}

/// A file's length and digest. One that is not there is an empty one: reading a database whose log was
/// merged leaves an empty log.
pub(super) fn file_of(path: &Path, watch: &LedgerReclaimWatch) -> Result<MaintenanceFile> {
    let failed = |io_op: IoOp| {
        move |error: std::io::Error| {
            super::super::io(HostLocation::ValidateLedgerMaintenance, io_op, &error)
        }
    };
    let relative_path = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut byte_count, mut hash) = (0_u64, Sha256::new());
    match File::open(path) {
        Ok(mut file) => {
            let length = file.metadata().map_err(failed(IoOp::Metadata))?.len();
            watch.begin(LedgerReclaimPass::Digest, length);
            let mut part = vec![0_u8; DIGEST_BYTES_PER_LOOK];
            loop {
                let read = file.read(&mut part).map_err(failed(IoOp::Read))?;
                if read == 0 {
                    break;
                }
                hash.update(&part[..read]);
                byte_count += read as u64;
                watch.at(byte_count);
                if watch.asks_to_stop() {
                    return Err(interrupted(
                        LedgerLocation::LedgerReclaimCompare,
                        "the digest of a file was not taken to its end, and no build.json was written",
                    ));
                }
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(failed(IoOp::Open)(error)),
    }
    Ok(MaintenanceFile {
        relative_path,
        byte_count,
        sha256: format!("sha256:{:x}", hash.finalize()),
    })
}
