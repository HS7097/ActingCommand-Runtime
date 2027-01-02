// SPDX-License-Identifier: AGPL-3.0-only

//! `actingd ledger-maintenance reclaim-swap` and `reclaim-undo` (Workflow #285 R5, since 0.12.206;
//! `contracts/ledger-maintenance.md`, "Putting the new database in its place" and "Putting the old one
//! back"): the database `reclaim-build` wrote takes the place of a stopped root's own, and while nothing
//! that may not be lost was written since, the old one takes it back.
//!
//! - **Where it stands is told by where the files are**, and by nothing else: the state root, the folder
//!   of the new database and the folder of the old one each have a database file or not. Each of them is
//!   moved whole, by its name alone, so after a crash the three say how far it was, and the same request
//!   goes on from there. Any other combination is refused with what was found.
//! - **The old database is never written**, but that its write-ahead log is copied into it when the
//!   request says so and there is something in it. It stays whole in a folder of its own.
//! - **Everything is checked before the first file is moved**, and once one is, the command goes on to
//!   the end: a stop is then only noted. At no moment are both databases out of their places.
//! - **The owner's and the writer's locks are held** from before the first look to after the last move, so
//!   no Runtime starts on either of them meanwhile. The locks, the key and everything else of the root
//!   stay where they are.
//! - **Nobody runs these but the person who asked for it.**

use super::super::{LedgerMaintenanceFailure, Result, failure, hold};
use super::build::{LedgerReclaimBuildRecord, LedgerReclaimRoot, SourceFiles, file_of};
use super::{
    COPY_RECORD_FILE, DEFAULT_PROGRESS_INTERVAL_MS, MAX_RECORD_BYTES, admit_interval, dump_waits,
    interrupted, read_json, reader_of, refused, refused_io, row_of, runtime_fact,
};
use crate::RuntimeClock;
use crate::codes::HostCode;
use crate::fact_store::{
    POLICY_INSTANCE_AVAILABLE_KEY, POLICY_INSTANCE_CAPABILITIES_KEY,
    POLICY_INSTANCE_PREFERRED_TASKS_KEY,
};
use crate::host::{
    PAUSE_ROW_RESTORED_FROM, POLICY_INSTANCE_FACT_DETECTORS, RESTART_SNAPSHOT_BEGINS,
    SCHEDULING_PAUSE_FACT_KEY,
};
use crate::policy_host::clock_slot::DEFERRED_SIGNAL_PREFIX;
use crate::policy_host::held::{ENDED_SIGNAL_PREFIX, HELD_SIGNAL_PREFIX};
use actingcommand_contract::outcome::IoOp;
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, RESOURCE_BOOK_DETECTOR, RESOURCE_BOOK_FACT_KEY,
};
use actingcommand_ledger::{
    LedgerCode, LedgerLocation, LedgerMaintenance, LedgerReclaimCheck, LedgerReclaimOwn,
    LedgerReclaimPass, LedgerReclaimProgress, LedgerReclaimPublished, LedgerReclaimRestated,
    LedgerReclaimSignals, LedgerReclaimSince, LedgerReclaimStanding, LedgerReclaimStep,
    LedgerReclaimWatch,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseFilesIn, MaintenanceLimits, RuntimeDatabase, admit_moves, merge_log,
    move_database_file, move_empty_sidecars, require_disjoint, resolve_maintenance_destination,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The facts of what was set before that every start which finds them records again, each with the members
/// of its rows that name only that start: the pauses, and the settings an instruction changed. A start
/// that does not restore one of them as it was records the others alone, which is no longer the same.
const RESTATED: [(&str, &[&str]); 2] = [
    (SCHEDULING_PAUSE_FACT_KEY, &[PAUSE_ROW_RESTORED_FROM]),
    (CONFIG_OVERRIDES_FACT_KEY, &[]),
];
/// The facts a start publishes by itself: those about its own instances, whatever they say, and the book of
/// resources of each instance that holds one, every row of which it ends. A book is written for other things
/// too (a run that booked, a person who took the instance over), each of them in a snapshot of its own name.
const PUBLISHED: [LedgerReclaimPublished<'static>; 2] = [
    LedgerReclaimPublished {
        keys: &[
            POLICY_INSTANCE_AVAILABLE_KEY,
            POLICY_INSTANCE_CAPABILITIES_KEY,
            POLICY_INSTANCE_PREFERRED_TASKS_KEY,
        ],
        sources: &POLICY_INSTANCE_FACT_DETECTORS,
        snapshot_begins: "",
    },
    LedgerReclaimPublished {
        keys: &[RESOURCE_BOOK_FACT_KEY],
        sources: &[RESOURCE_BOOK_DETECTOR],
        snapshot_begins: RESTART_SNAPSHOT_BEGINS,
    },
];
/// The planning signals the next start or evaluation finds again, none of which a decision reads.
/// - A task held past its time, and the end of that (`policy_host::held`): a start ends each one the run
///   before it left open, by the id that one gives it, and an evaluation tells of one as long as it holds.
/// - A due slot a pause held back (`policy_host::clock_slot`): an evaluation under the same pause tells of it
///   at first sight, by the id the slot gives it. That the pause is the same is what its own fact says. One
///   another gate held back is not among them, and no other kind of record of a slot.
const FOUND_AGAIN: [LedgerReclaimSignals<'static>; 3] = [
    LedgerReclaimSignals {
        id_begins: HELD_SIGNAL_PREFIX,
        gates: &[],
    },
    LedgerReclaimSignals {
        id_begins: ENDED_SIGNAL_PREFIX,
        gates: &[],
    },
    LedgerReclaimSignals {
        id_begins: DEFERRED_SIGNAL_PREFIX,
        gates: &THE_TWO_PAUSES,
    },
];
/// As what held a slot back names them: the pause of everything and the one of an instance.
const THE_TWO_PAUSES: [&str; 2] = [
    HostCode::DispatchPausedGlobal.as_str(),
    HostCode::DispatchPausedInstance.as_str(),
];

/// The schemas of the two request files.
const SWAP_REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-swap-request.v1";
const UNDO_REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-undo-request.v1";
/// `listed_records` of a request that names none, and the most it may name.
const DEFAULT_LISTED_RECORDS: u32 = 10;
const MAX_LISTED_RECORDS: u32 = 1_000;

/// What `reclaim-swap` is asked for: the request file, which takes no other member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimSwapRequest {
    schema: String,
    /// The folder `reclaim-build` wrote the new database into.
    new_dir: PathBuf,
    /// Where the old database goes: into a folder of its own in this one, outside the state root and
    /// on its volume.
    retired_dir: PathBuf,
    /// Copies the old database's write-ahead log into it, once, where there is something in it.
    #[serde(default)]
    merge_wal: bool,
    /// How long the command is silent at most.
    #[serde(default)]
    progress_interval_ms: Option<u64>,
}

impl LedgerReclaimSwapRequest {
    /// The request file at `path`. What can be told wrong without the folders is refused here
    /// (`maintenance_arguments_invalid` with the member as `field`).
    pub fn read(path: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        let request: Self = read_json(path, MAX_RECORD_BYTES, "")?;
        if request.schema != SWAP_REQUEST_SCHEMA {
            return Err(refused("/schema"));
        }
        admit_interval(request.progress_interval_ms())?;
        Ok(request)
    }

    /// How long the command is silent at most, in milliseconds.
    pub fn progress_interval_ms(&self) -> u64 {
        self.progress_interval_ms
            .unwrap_or(DEFAULT_PROGRESS_INTERVAL_MS)
    }
}

/// What `reclaim-undo` is asked for: the request file, which takes no other member.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimUndoRequest {
    schema: String,
    /// The two folders of the swap's own request.
    new_dir: PathBuf,
    retired_dir: PathBuf,
    /// Copies the new database's write-ahead log into it, once, where there is something in it.
    #[serde(default)]
    merge_wal: bool,
    /// How many of the records that may not be lost are listed.
    #[serde(default)]
    listed_records: Option<u32>,
    #[serde(default)]
    progress_interval_ms: Option<u64>,
}

impl LedgerReclaimUndoRequest {
    /// The request file at `path`, as the swap's.
    pub fn read(path: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        let request: Self = read_json(path, MAX_RECORD_BYTES, "")?;
        if request.schema != UNDO_REQUEST_SCHEMA {
            return Err(refused("/schema"));
        }
        if !(1..=MAX_LISTED_RECORDS).contains(&request.listed_records()) {
            return Err(refused("/listed_records"));
        }
        admit_interval(request.progress_interval_ms())?;
        Ok(request)
    }

    /// How long the command is silent at most, in milliseconds.
    pub fn progress_interval_ms(&self) -> u64 {
        self.progress_interval_ms
            .unwrap_or(DEFAULT_PROGRESS_INTERVAL_MS)
    }

    fn listed_records(&self) -> u32 {
        self.listed_records.unwrap_or(DEFAULT_LISTED_RECORDS)
    }
}

/// The answer of either: the database that was asked for is in the state root.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerReclaimPlaceReceipt {
    /// `reclaim-swap-sqlite` or `reclaim-undo-sqlite`.
    pub status: &'static str,
    /// Whether this run put it there; false where it was there before, and nothing was moved.
    pub activated: bool,
    /// The plan the new database was made by.
    pub plan_sha256: String,
    /// Where the ledger of the state root ends now.
    pub head_sequence: u64,
    /// The old database's folder in `retired_dir`.
    pub retired: String,
    /// Whether a write-ahead log was copied into its file.
    pub merged_wal: bool,
    /// Of `reclaim-undo` how many records the new database was given since, which are no longer in the
    /// state root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub records_since: Option<u64>,
    /// The same by event type.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub types_since: BTreeMap<String, u64>,
    /// How long the command was in each of its passes and in all.
    pub steps: Vec<LedgerReclaimStep>,
    pub elapsed_ms: u64,
}

/// The three places a database file can be in, and what the new one's `build.json` says.
struct Places {
    root: PathBuf,
    new: PathBuf,
    /// The old database's own folder, named by the time the new one was made at: another run finds it
    /// again by nothing but the request.
    retired: PathBuf,
    record: LedgerReclaimBuildRecord,
}

/// Which files each of them has.
#[derive(Clone, Copy)]
struct Seen {
    root: DatabaseFilesIn,
    new: DatabaseFilesIn,
    retired: DatabaseFilesIn,
}

impl Seen {
    /// Whether the state root, the new database's folder and the old one's have a database file.
    fn databases(self) -> (bool, bool, bool) {
        let [root, new, retired] =
            [self.root, self.new, self.retired].map(|files| files.database_bytes.is_some());
        (root, new, retired)
    }
}

impl std::fmt::Display for Seen {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the state root has [{}], new_dir [{}], the folder in retired_dir [{}]",
            self.root, self.new, self.retired
        )
    }
}

impl Places {
    fn of(root: &Path, new_dir: &Path, retired_dir: &Path) -> Result<Self> {
        let new = resolve_maintenance_destination(new_dir)?;
        let record = LedgerReclaimBuildRecord::told(&new, "/new_dir")?;
        let retired = resolve_maintenance_destination(retired_dir)?;
        require_disjoint(root, &new)?;
        require_disjoint(root, &retired)?;
        require_disjoint(&new, &retired)?;
        Ok(Self {
            root: root.to_path_buf(),
            new,
            retired: retired.join(record.built_at_unix_ms.to_string()),
            record,
        })
    }

    fn seen(&self, operation: LedgerLocation) -> Result<Seen> {
        let of = |folder: &Path| DatabaseFilesIn::of(folder, operation.location());
        Ok(Seen {
            root: of(&self.root)?,
            new: of(&self.new)?,
            retired: of(&self.retired)?,
        })
    }

    /// The nearest folder to the old database's own that is there: that one is made last of all.
    fn beside_the_retired(&self) -> &Path {
        self.retired
            .ancestors()
            .find(|folder| folder.is_dir())
            .unwrap_or(&self.retired)
    }
}

/// A root that is marked as a copy of another one is none to put a database into.
fn refuse_a_copy(root: &Path) -> Result<()> {
    let marked = root
        .join(COPY_RECORD_FILE)
        .try_exists()
        .map_err(|error| refused_io("", IoOp::Metadata, &error))?;
    if marked {
        let mut refused = refused("");
        refused.cause.push_str(&format!(
            ": {COPY_RECORD_FILE} says that the state root is a copy"
        ));
        return Err(refused);
    }
    Ok(())
}

/// `look` is asked while the command runs; `true` stops it as long as no file was moved.
pub(crate) fn swap(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimSwapRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlaceReceipt> {
    let asked = Asked {
        folders: (request.new_dir.as_path(), request.retired_dir.as_path()),
        merge_wal: request.merge_wal,
        listed_records: 0,
        operation: LedgerLocation::LedgerReclaimSwap,
    };
    held(
        (root, installation_root, salt, clock),
        asked,
        look,
        |work| work.swap(),
    )
}

/// The same of `reclaim-undo`.
pub(crate) fn undo(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimUndoRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimPlaceReceipt> {
    let asked = Asked {
        folders: (request.new_dir.as_path(), request.retired_dir.as_path()),
        merge_wal: request.merge_wal,
        listed_records: usize::try_from(request.listed_records()).unwrap_or(usize::MAX),
        operation: LedgerLocation::LedgerReclaimUndo,
    };
    held(
        (root, installation_root, salt, clock),
        asked,
        look,
        |work| work.undo(),
    )
}

/// What either request asks for.
#[derive(Clone, Copy)]
struct Asked<'a> {
    /// `new_dir` and `retired_dir`.
    folders: (&'a Path, &'a Path),
    merge_wal: bool,
    listed_records: usize,
    operation: LedgerLocation,
}

/// Holds the stopped root for the whole of `work`.
fn held(
    (root, installation_root, salt, clock): (&Path, Option<&Path>, &[u8], Arc<dyn RuntimeClock>),
    asked: Asked<'_>,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
    work: impl FnOnce(&Work<'_>) -> Result<LedgerReclaimPlaceReceipt>,
) -> Result<LedgerReclaimPlaceReceipt> {
    let watch = LedgerReclaimWatch::new(look);
    watch.begin(LedgerReclaimPass::Open, 0);
    watch.attend(|| {
        refuse_a_copy(root)?;
        let places = Places::of(root, asked.folders.0, asked.folders.1)?;
        hold(
            root,
            installation_root,
            salt,
            clock,
            MaintenanceLimits::default(),
            |_, maintenance, _| {
                work(&Work {
                    places: &places,
                    maintenance,
                    asked,
                    watch: &watch,
                })
            },
        )
    })
}

/// One run of either command.
struct Work<'a> {
    places: &'a Places,
    maintenance: &'a LedgerMaintenance,
    asked: Asked<'a>,
    watch: &'a Arc<LedgerReclaimWatch>,
}

impl Work<'_> {
    fn swap(&self) -> Result<LedgerReclaimPlaceReceipt> {
        let places = self.places;
        let seen = places.seen(self.asked.operation)?;
        let merged_wal = match seen.databases() {
            (true, true, false) => {
                self.admit_record()?;
                self.admit_source(&places.root)?;
                self.admit_new()?;
                self.admit_no_dump()?;
                let merges = self.admit_log(seen)?;
                self.admit_old(&places.root)?;
                // Folders on two volumes are told before the new file is read whole, which takes long.
                self.admit_moves(&[&places.new, &places.root, places.beside_the_retired()])?;
                self.admit_file()?;
                fs::create_dir_all(&places.retired)
                    .map_err(|error| refused_io("/retired_dir", IoOp::CreateDir, &error))?;
                self.admit_moves(&[&places.new, &places.root, &places.retired])?;
                if merges {
                    self.merge()?;
                    self.admit_old(&places.root)?;
                }
                self.go_on()?;
                self.move_files(&places.retired, &places.new)?;
                merges
            }
            // Cut between the two moves: the old one is in its folder, and the root has none.
            (false, true, true) => {
                self.admit_record()?;
                self.admit_source(&places.retired)?;
                self.admit_new()?;
                self.admit_old(&places.retired)?;
                self.admit_moves(&[&places.new, &places.root])?;
                self.admit_file()?;
                self.go_on()?;
                self.move_into_the_root(&places.new, &places.retired)?;
                false
            }
            (true, false, true) => {
                let now = self.standing(&places.root)?;
                if !self.is_the_new_one(&now) {
                    return Err(self.unexpected(seen));
                }
                return Ok(self.receipt(("reclaim-swap-sqlite", false), &now, false, None));
            }
            _ => return Err(self.unexpected(seen)),
        };
        let now = self.in_place()?;
        if !self.is_the_new_one(&now) {
            return Err(self.unexpected(places.seen(self.asked.operation)?));
        }
        Ok(self.receipt(("reclaim-swap-sqlite", true), &now, merged_wal, None))
    }

    fn undo(&self) -> Result<LedgerReclaimPlaceReceipt> {
        let places = self.places;
        let seen = places.seen(self.asked.operation)?;
        let (merged_wal, since) = match seen.databases() {
            (true, false, true) => {
                let now = self.standing(&places.root)?;
                if !self.is_the_new_one(&now) {
                    return Err(self.unexpected(seen));
                }
                self.admit_no_dump()?;
                let merges = self.admit_log(seen)?;
                // The old one first: what the new one was given since is held against what it has.
                self.admit_source(&places.retired)?;
                self.admit_old(&places.retired)?;
                let since = self.since(&places.root)?;
                self.admit_moves(&[&places.retired, &places.root, &places.new])?;
                if merges {
                    self.merge()?;
                }
                self.go_on()?;
                self.move_files(&places.new, &places.retired)?;
                (merges, since)
            }
            // Cut between the two moves, of this command or of the swap: the new one is in its folder.
            (false, true, true) => {
                if !seen.new.log_is_empty() {
                    return Err(self.refused("new_log", &seen.to_string()));
                }
                let new = self.standing(&places.new)?;
                if !self.is_the_new_one(&new) {
                    return Err(self.unexpected(seen));
                }
                self.admit_source(&places.retired)?;
                self.admit_old(&places.retired)?;
                let since = self.since(&places.new)?;
                self.admit_moves(&[&places.retired, &places.root])?;
                self.go_on()?;
                self.move_into_the_root(&places.retired, &places.new)?;
                (false, since)
            }
            (true, true, false) => {
                let now = self.standing(&places.root)?;
                if self.is_the_new_one(&now) {
                    return Err(self.unexpected(seen));
                }
                return Ok(self.receipt(("reclaim-undo-sqlite", false), &now, false, None));
            }
            _ => return Err(self.unexpected(seen)),
        };
        let now = self.in_place()?;
        if self.is_the_new_one(&now) {
            return Err(self.unexpected(places.seen(self.asked.operation)?));
        }
        Ok(self.receipt(("reclaim-undo-sqlite", true), &now, merged_wal, Some(since)))
    }

    /// `build.json` names every check a database to use has to pass, and a stopped root as what it was
    /// made from.
    fn admit_record(&self) -> Result<()> {
        let record = &self.places.record;
        if let Some(missing) = LedgerReclaimCheck::OF_A_DATABASE_TO_USE
            .iter()
            .find(|check| !record.checks.contains(check))
        {
            let found = format!("build.json does not name {}", missing.as_str());
            return Err(self.refused("checks", &found));
        }
        if record.source.root != LedgerReclaimRoot::Stopped {
            return Err(self.refused("source", "the new database was made from a copy"));
        }
        Ok(())
    }

    /// The old database in `folder` is, as a file, what it was when the new one was made from it: of the
    /// same length, last written then, and with the same log. Two changes are let through, each of a log
    /// that held something, and the head says whether anything else was written ([`Self::admit_old`]).
    /// - The log holds nothing now: it was copied into the file, by this command before it was cut or by
    ///   whoever opened the file.
    /// - The file is another one and the log the same, byte for byte, and the request copies it: the
    ///   copying was cut. The log is cut to nothing last, so the two still are the whole ledger, and
    ///   nobody wrote to it, which would have changed the log. It is copied again.
    fn admit_source(&self, folder: &Path) -> Result<()> {
        let now = SourceFiles::of(folder, self.watch)
            .map_err(|error| self.or_stopped(error))?
            .told(None);
        let then = &self.places.record.source;
        let held = then.log.byte_count > 0;
        let merged = held && now.log.byte_count == 0;
        let half_merged = held && now.log == then.log && self.asked.merge_wal;
        if now == *then || merged || half_merged {
            return Ok(());
        }
        Err(self.refused(
            "source",
            &format!(
                "database_bytes={} modified={:?} log_bytes={} expected={} {:?} {}",
                now.database_bytes,
                now.database_modified_unix_ms,
                now.log.byte_count,
                then.database_bytes,
                then.database_modified_unix_ms,
                then.log.byte_count
            ),
        ))
    }

    /// The new database in its folder reads with the key of the root, is of format 3 and keeps a log, and
    /// says of itself what `build.json` says; and nothing of it is in its log alone.
    fn admit_new(&self) -> Result<()> {
        let places = self.places;
        let files = DatabaseFilesIn::of(&places.new, self.asked.operation.location())?;
        if !files.log_is_empty() {
            return Err(self.refused("new_log", &files.to_string()));
        }
        let new = self
            .standing(&places.new)
            .map_err(|error| self.refused_for("new_ledger", error))?;
        if !new.keeps_a_log {
            return Err(self.refused("new_ledger", "it is in no write-ahead log mode"));
        }
        let Some(origin) = &new.origin else {
            return Err(self.refused("new_ledger", "no record of it was reclaimed"));
        };
        let record = &places.record;
        if !self.is_the_new_one(&new)
            || origin.rule_version != u64::from(record.rule_version)
            || origin.reclaimed_records != Some(record.removed.records)
        {
            return Err(self.refused("told", &format!("{origin:?}")));
        }
        self.admit_head("new", &new)
    }

    /// The old database in `folder` reads with the key of the root and ends where the new one was made
    /// from it.
    fn admit_old(&self, folder: &Path) -> Result<()> {
        let old = self
            .standing(folder)
            .map_err(|error| self.refused_for("old_ledger", error))?;
        if old.origin.is_some() {
            return Err(self.refused("old_ledger", "records of it were reclaimed before"));
        }
        self.admit_head("old", &old)
    }

    fn admit_head(&self, which: &str, standing: &LedgerReclaimStanding) -> Result<()> {
        let record = &self.places.record;
        if (standing.head_sequence, &standing.head_sha256)
            == (record.head_sequence, &record.head_sha256)
        {
            return Ok(());
        }
        Err(self.refused(
            "head",
            &format!(
                "the {which} database ends at {} and not at {}",
                standing.head_sequence, record.head_sequence
            ),
        ))
    }

    /// The next start would take a dump that waits into the database that is in the root then, which is
    /// another one than it was written beside.
    fn admit_no_dump(&self) -> Result<()> {
        if dump_waits(self.maintenance)? {
            return Err(self.refused("dump", "it waits for the next start"));
        }
        Ok(())
    }

    /// Whether the log of the root's database is to be copied into its file before that is moved: it
    /// holds something, and the request says so. Without the word it is refused.
    fn admit_log(&self, seen: Seen) -> Result<bool> {
        if seen.root.log_is_empty() {
            return Ok(false);
        }
        if self.asked.merge_wal {
            return Ok(true);
        }
        Err(self.refused(
            "log",
            &format!(
                "{}; the same request with merge_wal copies it into the file first",
                seen.root
            ),
        ))
    }

    /// The new file is, byte for byte, the one that passed.
    fn admit_file(&self) -> Result<()> {
        let places = self.places;
        let file = file_of(&places.new.join(DATABASE_FILE), self.watch)
            .map_err(|error| self.or_stopped(error))?;
        if file == places.record.database {
            return Ok(());
        }
        Err(self.refused(
            "file",
            &format!("sha256={} bytes={}", file.sha256, file.byte_count),
        ))
    }

    fn admit_moves(&self, folders: &[&Path]) -> Result<()> {
        Ok(admit_moves(folders, self.asked.operation.location())?)
    }

    /// Copies the log of the root's database into its file, once.
    fn merge(&self) -> Result<()> {
        self.watch.begin(LedgerReclaimPass::Merge, 0);
        if merge_log(&self.places.root, self.asked.operation.location())? {
            return Ok(());
        }
        Err(self.refused("log", "it still holds something after it was copied"))
    }

    /// What the new database in `folder` was given since it was made, all of which may be lost: the next
    /// start on the old one writes it again by itself, or the old one says the same already.
    fn since(&self, folder: &Path) -> Result<LedgerReclaimSince> {
        let operation = self.asked.operation.location();
        let restated = self.restated()?;
        let own = LedgerReclaimOwn {
            restated: &restated,
            published: &PUBLISHED,
            signals: &FOUND_AGAIN,
        };
        let database = RuntimeDatabase::open_with_key_of(&self.places.root, folder, operation)?;
        let asked = (self.places.record.head_sequence, self.asked.listed_records);
        let since = self
            .maintenance
            .reclaim_since(&database, asked, &own, self.watch)?
            .ok_or_else(|| self.stopped())?;
        if let Some(refusal) = since.refusal() {
            let mut refused = LedgerMaintenanceFailure::from(refusal);
            refused.records = since.first;
            return Err(refused);
        }
        Ok(since)
    }

    /// What the old database in its folder has, by its latest record of each, of the facts a start records
    /// again as it finds them.
    fn restated(&self) -> Result<Vec<LedgerReclaimRestated>> {
        let places = self.places;
        let operation = self.asked.operation.location();
        let old = RuntimeDatabase::open_with_key_of(&places.root, &places.retired, operation)?;
        let reader = reader_of(&Arc::new(old), &RESTATED.map(|(key, _)| row_of(key)))?;
        let mut restated = Vec::with_capacity(RESTATED.len());
        for (key, of_the_start) in RESTATED {
            restated.push(LedgerReclaimRestated {
                key,
                value: runtime_fact(&reader, &row_of(key))?,
                of_the_start,
            });
        }
        Ok(restated)
    }

    /// What the database in `folder` says of itself, read with the key of the root. It is closed when
    /// this returns.
    fn standing(&self, folder: &Path) -> Result<LedgerReclaimStanding> {
        let operation = self.asked.operation;
        let database =
            RuntimeDatabase::open_with_key_of(&self.places.root, folder, operation.location())?;
        Ok(self.maintenance.reclaim_standing(&database, operation)?)
    }

    /// Whether a database is the one `build.json` tells of, whatever a Runtime wrote to it since.
    fn is_the_new_one(&self, standing: &LedgerReclaimStanding) -> bool {
        let record = &self.places.record;
        standing.origin.as_ref().is_some_and(|origin| {
            origin.plan_sha256.as_ref() == Some(&record.plan_sha256)
                && origin.source_head_sequence == Some(record.head_sequence)
                && origin.source_head_sha256 == record.head_sha256
        })
    }

    /// Moves the root's database into the folder `away` and the one in the folder `back` into the root.
    fn move_files(&self, away: &Path, back: &Path) -> Result<()> {
        let operation = self.asked.operation.location();
        let root = self.places.root.as_path();
        self.watch.begin(LedgerReclaimPass::Move, 3);
        self.tell(0);
        // They hold nothing. Were one of them left behind, it would lie beside another database.
        move_empty_sidecars(root, away, operation).map_err(|error| self.cut(error))?;
        self.tell(1);
        move_database_file(root, away, operation).map_err(|error| self.cut(error))?;
        self.tell(2);
        move_database_file(back, root, operation).map_err(|error| self.cut(error))?;
        self.tell(3);
        Ok(())
    }

    /// The last of those moves alone: the root has no database, and what lies there of the one that was
    /// moved to `away` goes after it first.
    fn move_into_the_root(&self, back: &Path, away: &Path) -> Result<()> {
        let operation = self.asked.operation.location();
        let root = self.places.root.as_path();
        self.watch.begin(LedgerReclaimPass::Move, 3);
        move_empty_sidecars(root, away, operation).map_err(|error| self.cut(error))?;
        self.tell(2);
        move_database_file(back, root, operation).map_err(|error| self.cut(error))?;
        self.tell(3);
        Ok(())
    }

    /// Says which move is next. What the look answers is only noted: between two moves the root has no
    /// database, which is no place to stop at.
    fn tell(&self, moved: u64) {
        self.watch.at(moved);
        self.watch.asks_to_stop();
    }

    /// Before the first move the command can still be stopped.
    fn go_on(&self) -> Result<()> {
        if self.watch.asks_to_stop() {
            return Err(self.stopped());
        }
        Ok(())
    }

    /// The database that is in the root now, after the last move, as it says itself.
    fn in_place(&self) -> Result<LedgerReclaimStanding> {
        self.standing(&self.places.root)
            .map_err(|error| self.told_where(error))
    }

    fn receipt(
        &self,
        (status, activated): (&'static str, bool),
        now: &LedgerReclaimStanding,
        merged_wal: bool,
        since: Option<LedgerReclaimSince>,
    ) -> LedgerReclaimPlaceReceipt {
        LedgerReclaimPlaceReceipt {
            status,
            activated,
            plan_sha256: self.places.record.plan_sha256.clone(),
            head_sequence: now.head_sequence,
            retired: self.places.record.built_at_unix_ms.to_string(),
            merged_wal,
            records_since: since.as_ref().map(|since| since.records),
            types_since: since.map(|since| since.types).unwrap_or_default(),
            steps: self.watch.steps(),
            elapsed_ms: self.watch.elapsed_ms(),
        }
    }

    /// `ledger_reclaim_place_refused` of the check `name`, which found `found`.
    fn refused(&self, name: &'static str, found: &str) -> LedgerMaintenanceFailure {
        let operation = self.asked.operation;
        let mut refused = failure(LedgerCode::LedgerReclaimPlaceRefused, operation);
        refused.outcome = refused.outcome.name(name);
        refused.cause.push_str(&format!("; {name}: {found}"));
        self.told_where(refused)
    }

    /// The same where the check could not be made, for `error`.
    fn refused_for(
        &self,
        name: &'static str,
        error: LedgerMaintenanceFailure,
    ) -> LedgerMaintenanceFailure {
        let mut refused = self.refused(name, &error.cause);
        // A fatal one sits under no refusal; its text is on the developer line either way.
        if !error.outcome.holds_fatal() {
            refused.outcome = refused.outcome.caused_by(error.outcome);
        }
        refused
    }

    /// The three places are as no step leaves them, or the root has another database than it would.
    fn unexpected(&self, seen: Seen) -> LedgerMaintenanceFailure {
        let mut refused = failure(
            LedgerCode::LedgerReclaimFilesUnexpected,
            self.asked.operation,
        );
        refused.cause.push_str(&format!("; {seen}"));
        refused
    }

    /// A move that failed: where the files are now.
    fn cut(
        &self,
        error: actingcommand_runtime_database::RuntimeDatabaseError,
    ) -> LedgerMaintenanceFailure {
        let mut cut = self.told_where(error.into());
        cut.cause.push_str("; the same request goes on from there");
        // Where the first move failed the root still has the database it had, and a Runtime starts on it.
        let without = self
            .places
            .seen(self.asked.operation)
            .is_ok_and(|seen| seen.root.database_bytes.is_none());
        if without {
            cut.cause
                .push_str(", and until then no Runtime starts on a root without a database");
        }
        cut
    }

    /// `failure` with where the files are on its developer line.
    fn told_where(&self, mut failure: LedgerMaintenanceFailure) -> LedgerMaintenanceFailure {
        if let Ok(seen) = self.places.seen(self.asked.operation) {
            failure.cause.push_str(&format!("; {seen}"));
        }
        failure
    }

    fn stopped(&self) -> LedgerMaintenanceFailure {
        self.told_where(interrupted(
            self.asked.operation,
            "this run moved no database file, and the same request begins again",
        ))
    }

    /// What ended the reading of a file: a stop says so in this command's own words.
    fn or_stopped(&self, error: LedgerMaintenanceFailure) -> LedgerMaintenanceFailure {
        if self.watch.stopped() {
            self.stopped()
        } else {
            error
        }
    }
}
