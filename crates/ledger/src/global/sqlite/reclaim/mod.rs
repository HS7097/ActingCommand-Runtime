// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, the reclaim (since 0.12.206; `contracts/ledger-maintenance.md`, "What a reclaim
//! would let go"): which records of a stopped ledger, or of a marked copy of one, have outlived their
//! look-back and may go, and which stay whatever their age. It only reads. Nothing deletes a record:
//! the plan is what the owner decides by.
//!
//! - **What may go** is told by the event type's class alone (`RetentionClass::of(type, false)`): the
//!   steps and the observations. A summary never goes, at any severity: a failed task whose terminal
//!   were gone would be taken for a cut one when its request comes again. The severity only chooses the
//!   cutoff.
//! - **What stays** of those two classes is the rest of this module ([`judge`]): each rule keeps
//!   records, none lets one go, and what cannot be judged stays and is counted.
//! - **Three passes** over one read transaction: the runs, from the indexes alone; the records that
//!   something names, by the indexes, with the payloads of the facts and the performance summaries and
//!   of no other type but the owner records of the latest starts; then every record once in the
//!   ledger's order, its columns alone. What is kept in memory is a line for each run and a few bits for
//!   each record.
//! - **No time limit.** Whoever asked is told how far it is every [`STEPS_PER_LOOK`] SQLite steps, and
//!   can stop it there.

mod judge;
mod plan;

pub use plan::{
    LEDGER_RECLAIM_PLAN_SCHEMA, LedgerReclaimAmount, LedgerReclaimBits, LedgerReclaimClass,
    LedgerReclaimFileCounts, LedgerReclaimKept, LedgerReclaimKind, LedgerReclaimLines,
    LedgerReclaimPlan, LedgerReclaimRule, LedgerReclaimStartLine, LedgerReclaimUndecided,
    LedgerReclaimUnfinished, LedgerReclaimUnfinishedRuns, LedgerReclaimUnjudged,
};

use super::sql_error;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_artifact_store::{KEPT_DIRECTORY, list_kept_folders, list_live_objects};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{ArtifactId, InstanceId};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

const PLAN: LedgerLocation = LedgerLocation::LedgerReclaimPlan;
const WRITE: LedgerLocation = LedgerLocation::WriteLedgerReclaimPlan;
/// The steps between two looks: a small part of a second's work.
const STEPS_PER_LOOK: i32 = 10_000;
/// The folder of the live objects, directly below the state root.
const LIVE_DIRECTORY: &str = "artifacts";

/// The times before which a record has outlived its look-back. A run's records count from when it was
/// settled, any other from its own time. Nothing promises that the ledger's times only rise, so a
/// record also has to stand before the first one of that time or a later one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LedgerReclaimCutoffs {
    /// Single frames, repeated observations and performance samples.
    pub observations_before_unix_ms: u64,
    /// The steps of the runs that succeeded, and those of no run.
    pub steps_before_unix_ms: u64,
    /// What either class holds at Warning or above, and the steps of a run that did not succeed.
    pub evidence_before_unix_ms: u64,
}

/// What the Runtime's own state says of how far back the next start reads; `None` where it does not
/// say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LedgerReclaimStarts {
    pub contained_settlement: Option<u64>,
    pub planning_checkpoint: Option<u64>,
    pub fact_snapshot: Option<u64>,
    /// A dump of records the ledger never took waits for the next start.
    pub dump_waits: bool,
}

/// A stretch of the ledger a person wants kept: of one instance, or of every one. A record that names
/// no instance is covered by both, and a run that has a record in the stretch is kept whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LedgerReclaimHold {
    pub name: String,
    pub instance_id: Option<InstanceId>,
    pub from_sequence: u64,
    pub through_sequence: u64,
}

/// The stored files, by the artifact ids their names hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReclaimFiles {
    live_frames: BTreeSet<ArtifactId>,
    live_documents: BTreeSet<ArtifactId>,
    kept_frames: BTreeSet<ArtifactId>,
    unrecognized: u64,
    listed: u64,
}

impl LedgerReclaimFiles {
    /// The names in the live store and in the kept folders of `root`; no file is opened. A folder that
    /// is not there gives none: whoever asks has to tell that from an empty one ([`Self::counts`]).
    pub fn of_root(root: &Path) -> GlobalLedgerResult<Self> {
        let live = list_live_objects(root, true).map_err(|error| {
            GlobalLedgerError::io(LedgerCode::LedgerIo.code(), PLAN.location(), &error)
        })?;
        let kept = list_kept_folders(root).map_err(|error| {
            GlobalLedgerError::request(LedgerCode::LedgerIo.code(), PLAN.location())
                .with_detail(error.to_string())
        })?;
        let mut files = Self::default();
        files
            .live_frames
            .extend(live.frames.iter().filter_map(|id| identifier(id)));
        files
            .live_documents
            .extend(live.json.iter().filter_map(|id| identifier(id)));
        files.kept_frames.extend(
            kept.iter()
                .flat_map(|leaf| &leaf.files)
                .filter_map(|file| object(&file.object_file, ".png")),
        );
        let recognized = files.live_frames.len() + files.live_documents.len();
        let met = live.size.files.saturating_add(live.size.unread_files);
        files.unrecognized = met.saturating_sub(recognized as u64);
        let kept = kept.iter().map(|leaf| leaf.files.len() as u64).sum::<u64>();
        files.listed = met.saturating_add(kept);
        Ok(files)
    }

    /// The files a list names, one path a line, relative to the state root, with either slash. Only
    /// the two folders' files may be in it; the number of the first line that is no such path
    /// otherwise.
    pub fn of_list(list: &str) -> Result<Self, usize> {
        let mut files = Self::default();
        for (at, line) in list.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}').trim_end();
            if line.is_empty() {
                continue;
            }
            files.listed += 1;
            let parts = line.split(['/', '\\']).collect::<Vec<_>>();
            let [folder, .., name] = parts.as_slice() else {
                return Err(at + 1);
            };
            let known = match *folder {
                LIVE_DIRECTORY => match (object(name, ".png"), object(name, ".json")) {
                    (Some(frame), _) => {
                        files.live_frames.insert(frame);
                        true
                    }
                    (None, Some(document)) => {
                        files.live_documents.insert(document);
                        true
                    }
                    (None, None) => false,
                },
                KEPT_DIRECTORY => {
                    // `<time>_artifact_<hex>.png`.
                    let frame = name
                        .split_once('_')
                        .and_then(|(_, file)| object(file, ".png"));
                    frame.is_some_and(|frame| {
                        files.kept_frames.insert(frame);
                        true
                    })
                }
                _ => return Err(at + 1),
            };
            if !known {
                files.unrecognized += 1;
            }
        }
        Ok(files)
    }

    /// How many there are, as the plan says it.
    pub fn counts(&self) -> LedgerReclaimFileCounts {
        LedgerReclaimFileCounts {
            listed: self.listed,
            live_frames: self.live_frames.len() as u64,
            live_documents: self.live_documents.len() as u64,
            kept_frames: self.kept_frames.len() as u64,
            unrecognized: self.unrecognized,
        }
    }
}

/// The artifact id of an object's file name `<id><extension>`.
fn object(name: &str, extension: &str) -> Option<ArtifactId> {
    identifier(name.strip_suffix(extension)?)
}

fn identifier(text: &str) -> Option<ArtifactId> {
    serde_json::from_value(serde_json::Value::String(text.to_owned())).ok()
}

/// What a plan is made with besides the ledger.
#[derive(Debug, Clone)]
pub struct LedgerReclaimInputs {
    pub cutoffs: LedgerReclaimCutoffs,
    pub starts: LedgerReclaimStarts,
    /// The sequences the State projection names.
    pub projection_sequences: BTreeSet<u64>,
    pub files: LedgerReclaimFiles,
    pub holds: Vec<LedgerReclaimHold>,
    /// The outcome code of the terminal a start writes for a run its predecessor was cut in.
    pub cut_run: Code,
}

/// What a running plan is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerReclaimPass {
    Runs,
    Named,
    Records,
}

impl LedgerReclaimPass {
    const ALL: [Self; 3] = [Self::Runs, Self::Named, Self::Records];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Runs => "runs",
            Self::Named => "named",
            Self::Records => "records",
        }
    }
}

/// How far a running plan is: the pass, and the record it was at last. The first two passes go over
/// the ledger more than once, a type at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerReclaimProgress {
    pub pass: LedgerReclaimPass,
    pub sequence: u64,
    pub head_sequence: u64,
}

/// A plan, or that it was stopped before it was one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerReclaimAnswer {
    Planned(Box<LedgerReclaimPlan>),
    Stopped,
}

type Look = Box<dyn FnMut(LedgerReclaimProgress) -> bool + Send>;

/// Whoever asked for the plan, told how far it is.
struct Watch {
    look: Mutex<Look>,
    pass: AtomicUsize,
    sequence: AtomicU64,
    head_sequence: AtomicU64,
    stopped: AtomicBool,
}

impl Watch {
    fn new(look: Look) -> Self {
        Self {
            look: Mutex::new(look),
            pass: AtomicUsize::new(0),
            sequence: AtomicU64::new(0),
            head_sequence: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        }
    }

    fn head(&self, head: u64) {
        self.head_sequence.store(head, Ordering::Relaxed);
    }

    fn enter(&self, pass: LedgerReclaimPass) {
        let at = LedgerReclaimPass::ALL.iter().position(|one| *one == pass);
        self.pass.store(at.unwrap_or(0), Ordering::Relaxed);
        self.at(0);
    }

    fn at(&self, sequence: u64) {
        self.sequence.store(sequence, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Tells how far it is; whether it is to stop. Once it was told to stop, nobody is asked again.
    fn asks_to_stop(&self) -> bool {
        if self.stopped() {
            return true;
        }
        let pass = LedgerReclaimPass::ALL
            .get(self.pass.load(Ordering::Relaxed))
            .copied()
            .unwrap_or(LedgerReclaimPass::Runs);
        let progress = LedgerReclaimProgress {
            pass,
            sequence: self.sequence.load(Ordering::Relaxed),
            head_sequence: self.head_sequence.load(Ordering::Relaxed),
        };
        let mut look = self.look.lock().unwrap_or_else(PoisonError::into_inner);
        if (*look)(progress) {
            self.stopped.store(true, Ordering::SeqCst);
        }
        self.stopped()
    }

    /// Between two short statements, which may each be over before a look.
    fn go_on(&self) -> GlobalLedgerResult<()> {
        if self.asks_to_stop() {
            return Err(GlobalLedgerError::request(
                LedgerCode::LedgerReadBudgetExceeded.code(),
                PLAN.location(),
            ));
        }
        Ok(())
    }
}

/// The plan of `database`, on its shared connection, which is held to the end. `look` is asked before
/// it begins and while it runs; the first `true` stops it.
pub(in crate::global) fn plan(
    database: &RuntimeDatabase,
    inputs: &LedgerReclaimInputs,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> GlobalLedgerResult<LedgerReclaimAnswer> {
    let watch = Arc::new(Watch::new(Box::new(look)));
    if watch.asks_to_stop() {
        return Ok(LedgerReclaimAnswer::Stopped);
    }
    let sql_failed = |error| sql_error(error, PLAN.location());
    let mut connection = database.connection(PLAN.location())?;
    let asked = Arc::clone(&watch);
    connection
        .progress_handler(STEPS_PER_LOOK, Some(move || asked.asks_to_stop()))
        .map_err(sql_failed)?;
    let judged = judge_at_head(database, &mut connection, inputs, &watch);
    connection
        .progress_handler(0, None::<fn() -> bool>)
        .map_err(sql_failed)?;
    if watch.stopped() {
        // Whatever the interrupted statement said of itself, it was stopped.
        return Ok(LedgerReclaimAnswer::Stopped);
    }
    judged.map(|plan| LedgerReclaimAnswer::Planned(Box::new(plan)))
}

fn judge_at_head(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    inputs: &LedgerReclaimInputs,
    watch: &Watch,
) -> GlobalLedgerResult<LedgerReclaimPlan> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let plan = judge::judge(database, &transaction, inputs, watch)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(plan)
}

#[cfg(test)]
mod gate_285_r1;
