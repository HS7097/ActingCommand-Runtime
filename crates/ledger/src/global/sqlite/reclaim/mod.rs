// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, the reclaim (since 0.12.206; `contracts/ledger-maintenance.md`, "What a reclaim
//! would let go"): which records of a stopped ledger, or of a marked copy of one, have outlived their
//! look-back and may go, and which stay whatever their age. It only reads: the plan is what the owner
//! decides by. Nothing deletes a record either way: a new database is written beside the old one
//! without the records of an approved plan ([`mod@build`]), and compared with it ([`mod@compare`]), and
//! the old one is only read. Since R5 a person puts the new one in the old one's place, and may put the
//! old one back while nothing that may not be lost was written since ([`mod@place`]), or write records
//! back from it ([`mod@restore`]).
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

mod build;
mod compare;
mod judge;
mod place;
mod plan;
mod restore;

pub(in crate::global) use build::build;
pub use build::{
    LedgerReclaimApproval, LedgerReclaimBuildInputs, LedgerReclaimBuilt, LedgerReclaimJudged,
};
pub(in crate::global) use compare::compare;
pub use compare::{
    LedgerReclaimCheck, LedgerReclaimCheckResult, LedgerReclaimCompareInputs,
    LedgerReclaimComparison, LedgerReclaimSide,
};
pub use place::{
    LedgerReclaimLoss, LedgerReclaimOrigin, LedgerReclaimOwn, LedgerReclaimPublished,
    LedgerReclaimRestated, LedgerReclaimSignals, LedgerReclaimSince, LedgerReclaimStanding,
};
pub(in crate::global) use place::{since, standing};
pub use plan::{
    LEDGER_RECLAIM_PLAN_SCHEMA, LedgerReclaimAmount, LedgerReclaimBits, LedgerReclaimClass,
    LedgerReclaimFileCounts, LedgerReclaimKept, LedgerReclaimKind, LedgerReclaimLines,
    LedgerReclaimPlan, LedgerReclaimRule, LedgerReclaimStartLine, LedgerReclaimUndecided,
    LedgerReclaimUnfinished, LedgerReclaimUnfinishedRuns, LedgerReclaimUnjudged,
};
pub(in crate::global) use restore::restore;
pub use restore::{LedgerReclaimRestoreInputs, LedgerReclaimRestored, LedgerReclaimStretch};

use super::sql_error;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_artifact_store::{KEPT_DIRECTORY, list_kept_folders, list_live_objects};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{ArtifactId, LedgerHeld};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const PLAN: LedgerLocation = LedgerLocation::LedgerReclaimPlan;
const WRITE: LedgerLocation = LedgerLocation::WriteLedgerReclaimPlan;
const BUILD: LedgerLocation = LedgerLocation::LedgerReclaimBuild;
const COMPARE: LedgerLocation = LedgerLocation::LedgerReclaimCompare;
const UNDO: LedgerLocation = LedgerLocation::LedgerReclaimUndo;
const RESTORE: LedgerLocation = LedgerLocation::LedgerReclaimRestore;
/// The steps between two looks: a small part of a second's work.
const STEPS_PER_LOOK: i32 = 10_000;
/// The time between two looks of work that SQLite and the disk do without a step
/// ([`LedgerReclaimWatch::attend`]).
const LOOK_INTERVAL: Duration = Duration::from_secs(1);
/// The folder of the live objects, directly below the state root.
const LIVE_DIRECTORY: &str = "artifacts";

/// The times before which a record has outlived its look-back. A run's records count from when it was
/// settled, any other from its own time. Nothing promises that the ledger's times only rise, so a
/// record also has to stand before the first one of that time or a later one, and not after the latest
/// time before that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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

/// What a person marked to be kept ([`LedgerHeld`]): a run, or a stretch of the ledger by its records
/// and by its time. A run that has a record in the stretch is kept whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimHold {
    /// None: the mark does not read whole, and this is what it keeps as far as it reads.
    pub name: Option<String>,
    pub held: LedgerHeld,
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
        files.live_frames.extend(
            live.frames
                .iter()
                .filter_map(|id| identifier::<ArtifactId>(id)),
        );
        files.live_documents.extend(
            live.json
                .iter()
                .filter_map(|id| identifier::<ArtifactId>(id)),
        );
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

fn identifier<T: DeserializeOwned>(text: &str) -> Option<T> {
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

/// What a running plan, build or comparison is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimPass {
    Runs,
    Named,
    Records,
    /// The records that stay are written into the new database, each checked.
    Copy,
    /// The other tables are, of each its rows.
    Tables,
    /// The indexes and views are made.
    Indexes,
    /// The new database is closed and waited for until it is on the disk.
    Finish,
    /// The records of the two databases are read side by side.
    Compare,
    /// The two are asked what the frame cleaner asks, of each stored file.
    Frames,
    /// SQLite checks the structure of the new file, beside the two before.
    Structure,
    /// The digests of files are taken.
    Digest,
    /// The plan is read, the root is taken and its files are listed, and a database is opened and its
    /// Runtime's own state read.
    Open,
    /// The comparison is over, and the check of the structure, which began beside it, is waited for.
    Wait,
    /// What the new database was given since it was put in place is read, each record checked.
    Since,
    /// The write-ahead log of a database is copied into its file.
    Merge,
    /// The files of the databases are moved.
    Move,
    /// Reclaimed records are written back, each checked.
    Restore,
}

impl LedgerReclaimPass {
    const ALL: [Self; 17] = [
        Self::Runs,
        Self::Named,
        Self::Records,
        Self::Copy,
        Self::Tables,
        Self::Indexes,
        Self::Finish,
        Self::Compare,
        Self::Frames,
        Self::Structure,
        Self::Digest,
        Self::Open,
        Self::Wait,
        Self::Since,
        Self::Merge,
        Self::Move,
        Self::Restore,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Runs => "runs",
            Self::Named => "named",
            Self::Records => "records",
            Self::Copy => "copy",
            Self::Tables => "tables",
            Self::Indexes => "indexes",
            Self::Finish => "finish",
            Self::Compare => "compare",
            Self::Frames => "frames",
            Self::Structure => "structure",
            Self::Digest => "digest",
            Self::Open => "open",
            Self::Wait => "wait",
            Self::Since => "since",
            Self::Merge => "merge",
            Self::Move => "move",
            Self::Restore => "restore",
        }
    }
}

/// How long a command was in a pass, in all the times it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimStep {
    pub pass: LedgerReclaimPass,
    pub elapsed_ms: u64,
}

/// How far it is: the pass, and the record it was at last, of how many. The first two passes go over
/// the ledger more than once, a type at a time. A pass that goes over something else (rows, indexes,
/// files, bytes) counts that, and one that does not tell has 0 of 0.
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
type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// Whoever asked for the plan, the build or the comparison: told how far it is, and asked each time
/// whether it goes on. One is enough for a build and everything that follows it; work that another
/// thread does beside it has one of the same look ([`Self::beside`]).
pub struct LedgerReclaimWatch {
    asked: Arc<Asked>,
    pass: AtomicUsize,
    sequence: AtomicU64,
    head_sequence: AtomicU64,
    /// The pass it is in, and when that began; none before the first.
    under_way: Mutex<Option<(LedgerReclaimPass, u64)>>,
}

/// What all the watches of one command have together.
struct Asked {
    look: Mutex<Look>,
    /// Milliseconds since the command began.
    clock: Clock,
    stopped: AtomicBool,
    /// The passes that began, in that order.
    steps: Mutex<Vec<LedgerReclaimStep>>,
}

type Watch = LedgerReclaimWatch;

/// What `mutex` holds, also after somebody who held it panicked: none of it is ever left half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LedgerReclaimWatch {
    /// `look` is asked while the work runs; the first `true` stops it.
    pub fn new(look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static) -> Arc<Self> {
        let began = Instant::now();
        Self::timed(look, move || {
            u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX)
        })
    }

    /// The same by `clock`, which tells the milliseconds since the command began.
    pub(in crate::global) fn timed(
        look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::of(Arc::new(Asked {
            look: Mutex::new(Box::new(look)),
            clock: Box::new(clock),
            stopped: AtomicBool::new(false),
            steps: Mutex::new(Vec::new()),
        }))
    }

    fn of(asked: Arc<Asked>) -> Arc<Self> {
        Arc::new(Self {
            asked,
            pass: AtomicUsize::new(0),
            sequence: AtomicU64::new(0),
            head_sequence: AtomicU64::new(0),
            under_way: Mutex::new(None),
        })
    }

    /// A watch for work done on another thread at the same time: asked by the same look and stopped
    /// with this one, in passes of its own.
    pub fn beside(&self) -> Arc<Self> {
        Self::of(Arc::clone(&self.asked))
    }

    fn head(&self, head: u64) {
        self.head_sequence.store(head, Ordering::Relaxed);
    }

    fn enter(&self, pass: LedgerReclaimPass) {
        self.leave();
        *lock(&self.under_way) = Some((pass, self.elapsed_ms()));
        {
            let mut steps = lock(&self.asked.steps);
            if steps.iter().all(|step| step.pass != pass) {
                steps.push(LedgerReclaimStep {
                    pass,
                    elapsed_ms: 0,
                });
            }
        }
        let at = LedgerReclaimPass::ALL.iter().position(|one| *one == pass);
        self.pass.store(at.unwrap_or(0), Ordering::Relaxed);
        self.at(0);
    }

    /// Ends the pass it is in: what follows is none's before the next one begins.
    pub fn leave(&self) {
        let Some((pass, began)) = lock(&self.under_way).take() else {
            return;
        };
        let took = self.elapsed_ms().saturating_sub(began);
        if let Some(step) = lock(&self.asked.steps)
            .iter_mut()
            .find(|step| step.pass == pass)
        {
            step.elapsed_ms = step.elapsed_ms.saturating_add(took);
        }
    }

    /// Begins `pass`, which goes over `of` things; 0 where nobody knows how many.
    pub fn begin(&self, pass: LedgerReclaimPass, of: u64) {
        self.head(of);
        self.enter(pass);
    }

    /// How long the command was in each of its passes, in the order they first began. It ends the one
    /// this watch is in. Passes of two watches ran at the same time.
    pub fn steps(&self) -> Vec<LedgerReclaimStep> {
        self.leave();
        lock(&self.asked.steps).clone()
    }

    /// How long the command has run.
    pub fn elapsed_ms(&self) -> u64 {
        (self.asked.clock)()
    }

    /// How far the pass is.
    pub fn at(&self, sequence: u64) {
        self.sequence.store(sequence, Ordering::Relaxed);
    }

    /// Whether it was told to stop.
    pub fn stopped(&self) -> bool {
        self.asked.stopped.load(Ordering::SeqCst)
    }

    /// Does `work`, with a look at least every second, also where SQLite sorts, a statement reads for
    /// long or the disk is waited for and nothing else looks up.
    pub fn attend<T>(&self, work: impl FnOnce() -> T) -> T {
        let (working, over) = channel::<()>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                while over.recv_timeout(LOOK_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                    self.asks_to_stop();
                }
            });
            let done = work();
            drop(working);
            done
        })
    }

    /// Tells how far it is; whether it is to stop. Once it was told to stop, nobody is asked again.
    pub fn asks_to_stop(&self) -> bool {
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
        let mut look = lock(&self.asked.look);
        // Another thread may have been told meanwhile.
        if !self.stopped() && (*look)(progress) {
            self.asked.stopped.store(true, Ordering::SeqCst);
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
    let watch = Watch::new(look);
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
