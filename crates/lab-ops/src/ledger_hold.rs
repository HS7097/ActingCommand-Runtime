// SPDX-License-Identifier: AGPL-3.0-only

//! Ledger holds (Workflow #285, since 0.12.206; `runtime-client` 56; `contracts/ledger-store.md`,
//! "Ledger holds"; `contracts/lab-two-entries.md` §9.3, "Ledger holds"): the core rows that mark one
//! run, or everything of one application from one time to another, to be left where it is, and let it
//! go again, which `core_ops` serves:
//!
//! - `ledger hold list` (`ac_ledger_hold_list`), every hold;
//! - `ledger hold add <name> --reason <words>` with `--run <id>`, or with `--from-unix-ms <ms>
//!   --to-unix-ms <ms>` and, for one application alone, `--instance <inst>`;
//! - `ledger hold release <name>`;
//! - `ledger hold export --out <file>` and `ledger hold import <file>`, the whole list as a file and
//!   back.
//!
//! What the words say wrong, a file that does not read included, is refused before the Runtime is
//! reached; so is every row where the program root's Runtime does not serve the requests
//! ([`served`]). The Runtime's refusal is the refused receipt beside its outcome.

use crate::budget::{self, Budget, Fitted};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::{InputProblem, foreign_data_error, material_export, read_bounded, runtime_facts};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{LedgerHold, LedgerHoldView, LedgerHoldsFile};
use actingcommand_runtime_client::ClientCode;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

/// The rows.
pub const LIST: &str = "ledger hold list";
pub const ADD: &str = "ledger hold add";
pub const RELEASE: &str = "ledger hold release";
pub const EXPORT: &str = "ledger hold export";
pub const IMPORT: &str = "ledger hold import";
/// The `runtime-client` revision from which a Runtime serves `LedgerHold` and `LedgerHoldView`.
pub const HOLD_REVISION: u64 = 56;
/// The developer text of a Runtime that does not serve the rows.
pub const UNSERVED_TEXT: &str = "the install root's Runtime does not declare runtime-client 56 or \
                                 later, which keeps ledger holds: update the Runtime";
/// The developer text of an import's file that is not one.
pub const FILE_TEXT: &str = "the file is unreadable, larger than its bound or not an export of \
                             ledger holds";
/// The largest file an import reads: every hold there may be, written out with the longest reason, is
/// well under it.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// The argument an import's file is refused as.
const FILE: &str = "<file>";

/// Whether `row` is one of these rows.
pub fn serves(row: &str) -> bool {
    [LIST, ADD, RELEASE, EXPORT, IMPORT].contains(&row)
}

/// Whether the Runtime of the install root `root` serves the two requests, as `task_lift::lift_served`
/// judges its own: its manifest declares `runtime-client` [`HOLD_REVISION`] or later. Any other root,
/// or none, is refused before anything is sent: `runtime_operation_unsupported` with the operation
/// `ledger_hold`, its cause what kept the manifest from being read.
pub fn served(root: Option<&Path>) -> Result<(), Outcome> {
    let unsupported = || {
        Outcome::new(ClientCode::RuntimeOperationUnsupported)
            .operation(ContractLocation::LedgerHold.location())
    };
    let Some(root) = root else {
        return Err(unsupported().caused_by(Outcome::new(ActingctlCode::InstallRootUnresolved)));
    };
    match runtime_facts::runtime_client_max(root) {
        Ok(Some(max)) if max >= HOLD_REVISION => Ok(()),
        Ok(_) => Err(unsupported()),
        Err(cause) => Err(unsupported().caused_by(
            Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                .path(runtime_facts::manifest_of(root))
                .caused_by(cause),
        )),
    }
}

/// The holds the exported file at `path` carries: at most [`MAX_FILE_BYTES`] of JSON of the export's
/// schema, every hold of it valid and no name twice. Otherwise `actingctl_usage_invalid` of `<file>`:
/// `out_of_range` with the bound for a larger one, `unusable` with its cause for any other.
pub fn read_file(path: &Path) -> Result<Vec<LedgerHold>, Outcome> {
    let refused = |problem| cli_line::usage_invalid(Some(FILE), problem);
    let bytes = read_bounded(path, MAX_FILE_BYTES).map_err(|problem| match problem {
        InputProblem::Io(error, op) => refused(ArgumentProblem::Unusable)
            .caused_by(Outcome::from_io_error(&error, op).path(path)),
        InputProblem::TooLarge(limit) => {
            refused(ArgumentProblem::OutOfRange).range_max(i64::try_from(limit).unwrap_or(i64::MAX))
        }
        _ => refused(ArgumentProblem::Unusable),
    })?;
    let file = serde_json::from_slice::<LedgerHoldsFile>(&bytes).map_err(|error| {
        refused(ArgumentProblem::Unusable).caused_by(foreign_data_error(&error))
    })?;
    file.validate().map_err(|error| {
        refused(ArgumentProblem::Unusable).caused_by(Outcome::new(error.code()))
    })?;
    Ok(file.holds)
}

/// Every hold of `view` written to the file `out`, whose folder is made and which is replaced where
/// there is one: what [`read_file`] reads back. Answers the file (`path`, `sha256`, `size`), how many
/// holds it has and how many rows the Runtime has that do not read, which no file carries.
pub fn write_out(out: &Path, view: LedgerHoldView) -> Result<Map<String, Value>, Outcome> {
    let file = LedgerHoldsFile::new(view.holds.into_iter().map(|row| row.hold).collect());
    let holds = file.holds.len();
    let bytes = serde_json::to_vec_pretty(&file).map_err(|error| {
        Outcome::new(ActingctlCode::MaterialExportFailed).caused_by(foreign_data_error(&error))
    })?;
    let sha256 = format!("sha256:{:x}", Sha256::digest(&bytes));
    let written =
        material_export::write_file(out, &sha256, &bytes).map_err(|failure| failure.outcome())?;
    let mut answer = cli_line::members(written, "file");
    answer.insert("holds".to_owned(), Value::from(holds));
    answer.insert("unread_rows".to_owned(), Value::from(view.unread_rows));
    if !view.unread_names.is_empty() {
        answer.insert("unread_names".to_owned(), Value::from(view.unread_names));
    }
    Ok(answer)
}

/// The members of an answer that stay beside the file when the answer is written whole instead.
const HEADER: [&str; 6] = [
    "unchanged",
    "total",
    "held_files",
    "unread_rows",
    "unread_names",
    "limit",
];

/// The members of the line of `answer`, every hold or the holds a change answered (`changed`), within
/// `budget`: written whole through the caller's export when it does not fit ([`budget::exported`]). A
/// write that fails refuses a list; a change is done by then, so its line keeps the answer's numbers
/// and carries the failure as its warning.
pub fn line_members(
    answer: Value,
    changed: bool,
    budget: Option<&Budget<'_>>,
) -> Result<Map<String, Value>, Outcome> {
    let numbers = HEADER
        .iter()
        .filter_map(|member| Some(((*member).to_owned(), answer.get(*member)?.clone())))
        .collect::<Map<_, _>>();
    let (fitted, warnings) = match budget::exported(answer, &HEADER, budget) {
        Ok(fitted) => (fitted, Vec::new()),
        Err(failure) if changed => (
            Fitted::whole(Value::Object(numbers)),
            vec![cli_line::warning(&failure)],
        ),
        Err(failure) => return Err(failure),
    };
    Ok(budget::line_members(fitted, "result", warnings))
}
