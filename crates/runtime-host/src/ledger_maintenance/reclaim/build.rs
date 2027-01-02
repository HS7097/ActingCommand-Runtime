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
//! - **Nobody runs this but the person who asked for it.** Putting the new database in the place of the
//!   old one is another command's.

use super::super::{LedgerMaintenanceFailure, Result};
use super::{DEFAULT_PROGRESS_INTERVAL_MS, FrameFolder};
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
    LedgerReclaimInputs, LedgerReclaimPass, LedgerReclaimPlan, LedgerReclaimProgress,
    LedgerReclaimSide, LedgerReclaimWatch,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, MaintenanceFile, RebuildSettings, RuntimeDatabase, StructureCheck, digest,
    require_disjoint, resolve_maintenance_destination,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// The schema of the request file.
const REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-build-request.v1";
/// What a new database that passed every check has beside it, and its schema.
pub const LEDGER_RECLAIM_BUILD_FILE: &str = "build.json";
pub const LEDGER_RECLAIM_BUILD_SCHEMA: &str = "actingcommand.ledger-reclaim-build.v1";
/// `cache_bytes` of a request that names none, and the least and the most it may name.
const DEFAULT_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
const MIN_CACHE_BYTES: u64 = 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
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

    fn settings(&self, out_dir: &Path) -> Result<RebuildSettings> {
        const FIELD: &str = "/temp_dir";
        let temp_dir = self.temp_dir.as_deref().unwrap_or(out_dir);
        // Relative to where the command runs, and not to wherever SQLite would look.
        let temp_dir = std::path::absolute(temp_dir)
            .map_err(|error| refused_io(FIELD, IoOp::Metadata, &error))?;
        if !temp_dir.is_dir() {
            return Err(refused(FIELD));
        }
        Ok(RebuildSettings {
            temp_dir,
            cache_bytes: self.cache_bytes(),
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

/// The answer of a new database that passed every check.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerReclaimBuildReceipt {
    /// `reclaim-build-sqlite`, or `reclaim-compare-sqlite` with `compare`.
    pub status: &'static str,
    pub activated: bool,
    /// Always true: one that did not pass is a failure.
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
    /// The new database file as it passed.
    pub database: MaintenanceFile,
    /// What it passed, in order.
    pub checks: Vec<LedgerReclaimCheck>,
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
        let unqualified = |why: &str| {
            let mut refused = refused(FIELD);
            refused
                .cause
                .push_str(&format!(": no qualified database: {why}"));
            refused
        };
        let file: BuildFile = read_json(
            &folder.join(LEDGER_RECLAIM_BUILD_FILE),
            MAX_RECORD_BYTES,
            FIELD,
        )?;
        if file.schema != LEDGER_RECLAIM_BUILD_SCHEMA || !file.qualified {
            return Err(unqualified("build.json says no such thing"));
        }
        if file.build_sha256 != file.build.sha256()? {
            return Err(unqualified("build.json is not as it was written"));
        }
        let length = fs::metadata(folder.join(DATABASE_FILE))
            .map_err(|error| refused_io(FIELD, IoOp::Metadata, &error))?
            .len();
        if file.build.database.relative_path != DATABASE_FILE
            || file.build.database.byte_count != length
        {
            return Err(unqualified("the file is of another length"));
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
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join(LEDGER_RECLAIM_BUILD_FILE))
            .and_then(|mut file| file.write_all(&bytes).and_then(|()| file.sync_all()))
            .map_err(|error| {
                super::super::io(HostLocation::WriteLedgerReclaimBuild, IoOp::Write, &error)
            })
    }
}

/// `look` is asked while the command runs; the first `true` stops it, and then there is no
/// `build.json`.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimBuildRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimBuildReceipt> {
    let plan = request.plan()?;
    let start_reads = request.start_reads()?;
    let watch = LedgerReclaimWatch::new(look);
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
            .run(given, &*clock)
        },
    )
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
    fn run(self, given: Given<'_>, clock: &dyn RuntimeClock) -> Result<LedgerReclaimBuildReceipt> {
        let request = self.request;
        admit_frames(&request.no_frames_in, &given.files)?;
        let recorded = request
            .compare
            .then(|| LedgerReclaimBuildRecord::read(&given.out_dir))
            .transpose()?;
        if recorded
            .as_ref()
            .is_some_and(|recorded| recorded.plan_sha256 != request.plan_sha256)
        {
            return Err(refused("/plan_sha256"));
        }
        let before = SourceFiles::of(self.root, &self.watch)?;
        let waits = dump_waits(given.maintenance)?;
        let at_unix_ms = clock.sample()?.unix_ms;

        let (written, mut comparison) = self.compared(&given, waits, at_unix_ms)?;
        // Nothing has either database open any more.
        let database = file_of(&given.out_dir.join(DATABASE_FILE), &self.watch)?;
        if let Some(recorded) = &recorded {
            let other = (database != recorded.database)
                .then(|| "the file is not the one build.json names".to_owned());
            comparison.add(LedgerReclaimCheck::FileSame, other);
        }
        let after = SourceFiles::of(self.root, &self.watch)?;
        comparison.add(
            LedgerReclaimCheck::SourceUnchanged,
            before.difference(&after),
        );
        if let Some(refusal) = comparison.refusal() {
            return Err(refusal.into());
        }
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
                database: database.clone(),
                checks: checks.clone(),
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
            qualified: true,
            plan_sha256: request.plan_sha256.clone(),
            head_sequence: comparison.head_sequence,
            left: comparison.left,
            removed: comparison.removed,
            spared_records: written.map(|written| written.spared_records),
            database,
            checks,
            copied_at_unix_ms: given.copy.map(|copy| copy.copied_at_unix_ms),
        })
    }

    /// Writes the new database unless it is only to be compared, and compares it. Both databases are
    /// closed when this returns.
    fn compared(
        &self,
        given: &Given<'_>,
        waits: bool,
        at_unix_ms: u64,
    ) -> Result<(Option<LedgerReclaimBuilt>, LedgerReclaimComparison)> {
        let request = self.request;
        let source = given.maintenance.open_for_reclaim()?;
        let of_source = known(&source, waits)?;
        admit_head(given.copy, &of_source)?;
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
                folder: given.out_dir.clone(),
                settings: request.settings(&given.out_dir)?,
                approval: LedgerReclaimApproval {
                    approved_by: request.approved_by.clone(),
                    approved_at_unix_ms: request.approved_at_unix_ms,
                },
                at_unix_ms,
            };
            let written = given
                .maintenance
                .reclaim_build(&source, &inputs, &self.watch)?
                .ok_or_else(|| self.stopped())?;
            Some(written)
        };

        let built = Arc::new(source.open_rebuilt(
            &given.out_dir,
            LedgerLocation::LedgerReclaimCompare.location(),
        )?);
        let of_built = known(&built, waits)?;
        let mut comparison = given
            .maintenance
            .reclaim_compare(
                &source,
                &built,
                LedgerReclaimCompareInputs {
                    plan: &self.plan,
                    plan_sha256: &request.plan_sha256,
                    files: &given.files,
                    source: &side(of_source),
                    built: &side(of_built),
                    written: written.as_ref(),
                    start_reads: self.start_reads.as_deref(),
                },
                &self.watch,
            )?
            .ok_or_else(|| self.stopped())?;
        comparison.add(LedgerReclaimCheck::StructureSound, self.structure(&built)?);
        Ok((written, comparison))
    }

    /// What SQLite finds wrong with the structure of the new file.
    fn structure(&self, built: &RuntimeDatabase) -> Result<Option<String>> {
        self.watch.begin(LedgerReclaimPass::Structure, 0);
        let watch = Arc::clone(&self.watch);
        let look = move |progress: actingcommand_runtime_database::StructureProgress| {
            watch.at(progress.steps);
            watch.asks_to_stop()
        };
        match self.watch.attend(|| built.check_structure(look))? {
            StructureCheck::Sound => Ok(None),
            StructureCheck::Damaged(damage) => Ok(Some(damage.findings.join("; "))),
            StructureCheck::Stopped => Err(self.stopped()),
        }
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
                "what is in the folder is no database to use: it has no build.json; the next one needs an empty folder",
            )
        }
    }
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
struct SourceFiles {
    database: (u64, Option<SystemTime>),
    log: MaintenanceFile,
}

impl SourceFiles {
    fn of(root: &Path, watch: &LedgerReclaimWatch) -> Result<Self> {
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
fn file_of(path: &Path, watch: &LedgerReclaimWatch) -> Result<MaintenanceFile> {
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
