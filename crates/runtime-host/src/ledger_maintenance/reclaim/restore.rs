// SPDX-License-Identifier: AGPL-3.0-only

//! `actingd ledger-maintenance reclaim-restore` (Workflow #285 R5, since 0.12.206;
//! `contracts/ledger-maintenance.md`, "Writing reclaimed records back"): records that were reclaimed and
//! are wanted after all, written into a stopped root's ledger from the database it was made from. That
//! one is only read, wherever it lies now. What is checked and how it is written is the ledger's
//! ([`LedgerMaintenance::reclaim_restore`](actingcommand_ledger::LedgerMaintenance::reclaim_restore)).

use super::super::{LedgerMaintenanceFailure, Result, hold};
use super::{
    DEFAULT_PROGRESS_INTERVAL_MS, MAX_HOLDS_BYTES, admit_interval, interrupted, read_json, refused,
};
use crate::RuntimeClock;
use actingcommand_contract::RunId;
use actingcommand_ledger::{
    LedgerLocation, LedgerReclaimAmount, LedgerReclaimPass, LedgerReclaimPlan,
    LedgerReclaimProgress, LedgerReclaimRestoreInputs, LedgerReclaimStep, LedgerReclaimStretch,
    LedgerReclaimWatch,
};
use actingcommand_runtime_database::{
    MaintenanceLimits, RuntimeDatabase, require_disjoint, resolve_maintenance_destination,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The schema of the request file.
const REQUEST_SCHEMA: &str = "actingcommand.ledger-reclaim-restore-request.v1";

/// What `reclaim-restore` is asked for: the request file, which takes no other member. Any of the three
/// lists names records, and what of them was reclaimed is written back.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimRestoreRequest {
    schema: String,
    /// The folder of the old database: the one `reclaim-swap` put it into, or of a whole copy of it.
    old_dir: PathBuf,
    #[serde(default)]
    sequences: Vec<u64>,
    #[serde(default)]
    runs: Vec<RunId>,
    #[serde(default)]
    kinds: Vec<LedgerReclaimStretch>,
    /// The folder of the plan the records were reclaimed by: rows that say which ones were and cannot
    /// be trusted are first written anew by it.
    #[serde(default)]
    plan_dir: Option<PathBuf>,
    /// How long the command is silent at most.
    #[serde(default)]
    progress_interval_ms: Option<u64>,
}

impl LedgerReclaimRestoreRequest {
    /// The request file at `path`. What can be told wrong without the databases is refused here
    /// (`maintenance_arguments_invalid` with the member as `field`).
    pub fn read(path: &Path) -> std::result::Result<Self, LedgerMaintenanceFailure> {
        // A list of sequences may be long.
        let request: Self = read_json(path, MAX_HOLDS_BYTES, "")?;
        if request.schema != REQUEST_SCHEMA {
            return Err(refused("/schema"));
        }
        if request
            .kinds
            .iter()
            .any(|kind| kind.from_sequence == 0 || kind.from_sequence > kind.to_sequence)
        {
            return Err(refused("/kinds"));
        }
        let names_records =
            !(request.sequences.is_empty() && request.runs.is_empty() && request.kinds.is_empty());
        if !names_records && request.plan_dir.is_none() {
            return Err(refused("/sequences"));
        }
        admit_interval(request.progress_interval_ms())?;
        Ok(request)
    }

    /// How long the command is silent at most, in milliseconds.
    pub fn progress_interval_ms(&self) -> u64 {
        self.progress_interval_ms
            .unwrap_or(DEFAULT_PROGRESS_INTERVAL_MS)
    }

    /// The plan the records went by, with the digest that names it, whatever rules it was made by.
    fn plan(&self) -> Result<Option<(String, LedgerReclaimPlan)>> {
        let Some(folder) = &self.plan_dir else {
            return Ok(None);
        };
        LedgerReclaimPlan::read_as_written(folder)
            .map(Some)
            .map_err(|error| {
                let inner = LedgerMaintenanceFailure::from(error);
                let mut refused = refused("/plan_dir");
                refused.cause.push_str(&format!(": {}", inner.cause));
                refused.outcome = refused.outcome.caused_by(inner.outcome);
                refused
            })
    }
}

/// The answer: what the request names is in the ledger.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerReclaimRestoreReceipt {
    /// `reclaim-restore-sqlite`.
    pub status: &'static str,
    /// Whether anything was written; false where all of it was there.
    pub activated: bool,
    /// The records written back.
    pub restored: LedgerReclaimAmount,
    /// How many of those that were asked for were there.
    pub there_already: u64,
    /// How many rows that say what was reclaimed were written anew by the plan.
    pub rewritten_segments: u64,
    /// The ledger's generation now.
    pub generation: u64,
    /// The last place whose facts may have been reclaimed; left out when no record through it is
    /// missing any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facts_before_sequence: Option<u64>,
    /// How long the command was in each of its passes and in all.
    pub steps: Vec<LedgerReclaimStep>,
    pub elapsed_ms: u64,
}

/// `look` is asked while the command runs; the first `true` stops it after what was written whole.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerReclaimRestoreRequest,
    look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
) -> Result<LedgerReclaimRestoreReceipt> {
    const OPERATION: LedgerLocation = LedgerLocation::LedgerReclaimRestore;
    let watch = LedgerReclaimWatch::new(look);
    watch.begin(LedgerReclaimPass::Open, 0);
    watch.attend(|| {
        let plan = request.plan()?;
        let old_dir = resolve_maintenance_destination(&request.old_dir)?;
        require_disjoint(root, &old_dir)?;
        let at_unix_ms = clock.sample()?.unix_ms;
        hold(
            root,
            installation_root,
            salt,
            Arc::clone(&clock),
            MaintenanceLimits::default(),
            |_, maintenance, _| {
                let database = RuntimeDatabase::open_existing_for_start(root)?;
                let old = RuntimeDatabase::open_with_key_of(root, &old_dir, OPERATION.location())?;
                let inputs = LedgerReclaimRestoreInputs {
                    sequences: &request.sequences,
                    runs: &request.runs,
                    kinds: &request.kinds,
                    plan: plan
                        .as_ref()
                        .map(|(plan_sha256, plan)| (plan_sha256.as_str(), plan)),
                    at_unix_ms,
                };
                let written = maintenance.reclaim_restore(&database, &old, &inputs, &watch)?;
                if written.stopped {
                    return Err(interrupted(
                        OPERATION,
                        &format!(
                            "{} records were written back and stay, each segment of them whole, and the same request goes on with the others",
                            written.restored.records
                        ),
                    ));
                }
                Ok(LedgerReclaimRestoreReceipt {
                    status: "reclaim-restore-sqlite",
                    activated: written.restored.records > 0 || written.rewritten_segments > 0,
                    restored: written.restored,
                    there_already: written.there_already,
                    rewritten_segments: written.rewritten_segments,
                    generation: written.generation,
                    facts_before_sequence: written.facts_before_sequence,
                    steps: watch.steps(),
                    elapsed_ms: watch.elapsed_ms(),
                })
            },
        )
    })
}
