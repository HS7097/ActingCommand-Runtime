// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R9a (since 0.12.206; `runtime-client` 58; `contracts/ledger-observer.md` §11.12): what
//! was reclaimed of a run's records, which `runs`, `run show`, `run evidence` and `report export` put
//! beside what they read of it ([`MEMBER`]). A record whose look-back is over may be taken out of the
//! ledger, so a run's answer that lacks a step, or what one of its steps recognized, says whether it was
//! taken out, which class of the records, how many and when, or, without the member, that none was: what
//! is missing then was never recorded.
//!
//! - **Asked last.** Each row asks (`ReclaimedRuns`) after it read the run: a record taken out meanwhile
//!   is then said too.
//! - **An older Runtime** is not asked where its manifest in the program root declares less than
//!   [`RECLAIMED_REVISION`]. Where that cannot be learnt it is asked, and one that does not know the
//!   request, and ends the connection, has nothing to say: records are reclaimed only by builds that
//!   have it. It records one failed connection for that.
//! - **Not known.** Any other failure of the read leaves the row its answer, with the failure's code in
//!   the member of each run asked about (`unread_code`), as the Runtime gives the code of a run's own row
//!   that does not read. It is never left out as if nothing had been reclaimed. A connection that ends at
//!   the request is one of them where the manifest declares [`RECLAIMED_REVISION`] or more: that Runtime
//!   knows the request, so its connection was lost.
//! - **What a reader did not find** it does not call "never recorded" before it asked: [`Absent`] is which
//!   of the three it is by what is said of the run.
//!
//! The sentence for a person stands in the operation table (`contracts/lab-operations.json`), once for
//! every front.

use crate::{locate, runtime_facts};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{ReclaimedClass, RunId, RunReclaimed};
use actingcommand_runtime_client::{ClientCode, RuntimeClient};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The member of an answer that says what was reclaimed of its run's records ([`RunReclaimed`]).
pub const MEMBER: &str = "reclaimed";
/// The `runtime-client` revision from which a Runtime serves `ReclaimedRuns`.
pub const RECLAIMED_REVISION: u64 = 58;

/// What was reclaimed of some runs' records: of a run that is not in it, nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reclaimed(BTreeMap<RunId, RunReclaimed>);

impl Reclaimed {
    /// What is said of the run `run_id`; `None` when nothing was reclaimed of it.
    pub fn of(&self, run_id: Option<RunId>) -> Option<&RunReclaimed> {
        self.0.get(&run_id?)
    }

    /// Puts what is said of the run `run_id` into `answer`, the run's row or answer, as [`MEMBER`]; an
    /// answer of a run nothing was reclaimed of stays as it is, byte for byte.
    pub fn insert(&self, answer: &mut Value, run_id: Option<RunId>) {
        if let (Some(said), Value::Object(members)) = (self.of(run_id), answer) {
            members.insert(MEMBER.to_owned(), json!(said));
        }
    }
}

/// What a reader says of a class of a run's records that it did not find (`contracts/ledger-observer.md`
/// §11.12, "What is not there").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absent {
    /// Nothing of the class was reclaimed: there never was one.
    NeverRecorded,
    /// The class was reclaimed, or is being: what is missing of it is taken for reclaimed.
    Reclaimed,
    /// What the ledger says of the class was not read: it may be either.
    NotKnown,
}

impl Absent {
    /// Which it is of `class` by what is `said` of the run, `None` when nothing is.
    pub fn of(said: Option<&RunReclaimed>, class: ReclaimedClass) -> Self {
        match said {
            None => Self::NeverRecorded,
            Some(said) if said.classes.iter().any(|read| read.class == class) => Self::Reclaimed,
            Some(said) if said.unread_code.is_some() => Self::NotKnown,
            Some(_) => Self::NeverRecorded,
        }
    }
}

/// Whether records of `class` are known to be gone of the run of which this is `said`: not when it was
/// only chosen so far, and not when that was not read.
pub fn taken_out(said: Option<&RunReclaimed>, class: ReclaimedClass) -> bool {
    said.is_some_and(|said| {
        said.classes
            .iter()
            .any(|read| read.class == class && read.records > 0)
    })
}

/// What the Runtime's ledger says of the reclaiming of the records of `runs`, each of them once, read
/// through `client` of the Runtime of the program root this program runs from.
pub fn read(client: &RuntimeClient, runs: impl IntoIterator<Item = RunId>) -> Reclaimed {
    read_from(client, runs, locate::program_root())
}

/// [`read`] of the Runtime of the program root `root`, as it was located.
pub fn read_from(
    client: &RuntimeClient,
    runs: impl IntoIterator<Item = RunId>,
    root: Result<PathBuf, Outcome>,
) -> Reclaimed {
    let runs = runs.into_iter().collect::<Vec<_>>();
    if runs.is_empty() {
        return Reclaimed::default();
    }
    let known = serves(root);
    if known == Some(false) {
        return Reclaimed::default();
    }
    match client.reclaimed_runs(&runs) {
        Ok(view) => Reclaimed(
            view.runs
                .into_iter()
                .map(|run| (run.run_id, run.reclaimed))
                .collect(),
        ),
        Err(error)
            if known.is_none()
                && error.code() == ClientCode::RuntimeOperationUnsupported.code() =>
        {
            Reclaimed::default()
        }
        Err(error) => {
            let unread = RunReclaimed::unread(error.outcome().code().clone());
            Reclaimed(runs.into_iter().map(|run| (run, unread.clone())).collect())
        }
    }
}

/// Whether the manifest of the program root `root` declares a `runtime-client` of
/// [`RECLAIMED_REVISION`] or more; `None` when there is no root or no manifest, or one that cannot be
/// read or declares none, which says nothing of the Runtime that answers.
fn serves(root: Result<PathBuf, Outcome>) -> Option<bool> {
    let declared = root.and_then(|root| runtime_facts::runtime_client_max(&root));
    match declared {
        Ok(Some(max)) => Some(max >= RECLAIMED_REVISION),
        Ok(None) | Err(_) => None,
    }
}
