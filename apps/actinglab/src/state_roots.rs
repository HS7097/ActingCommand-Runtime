use super::{CliError, CliOutcome, ErrorKind, FlagArgs, RUNTIME_STATE_ROOT_ENV, SESSION_STATE_ENV};
use crate::cli_module::place;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_lab_ops::cli_line;
use actingcommand_ledger::{GlobalLedger, GlobalLedgerError};
use serde_json::json;
use std::{
    env,
    path::{Path, PathBuf},
};

pub(super) fn app_state_root() -> CliOutcome<PathBuf> {
    let root = env::var("LOCALAPPDATA")
        .or_else(|_| env::var("APPDATA"))
        .map_err(|_| CliError::usage("LOCALAPPDATA or APPDATA is required for ActingLab state"))?;
    Ok(PathBuf::from(root).join("ActingCommand").join("actinglab"))
}

/// The Runtime state root actinglab's own commands reach: `ACTINGCOMMAND_RUNTIME_STATE_ROOT` when
/// it is set (empty or white space is refused); else (#463 S1-8) the state root of the installation
/// the program runs from, as the CLI module's rows locate it (`cli_module::place`), refused as they
/// refuse it when it cannot be located ([`unlocated`]), so that an installed program never reaches
/// another state root than its installation's; else, from no installation, the default state root.
pub(super) fn runtime_state_root() -> CliOutcome<PathBuf> {
    if let Ok(path) = env::var(RUNTIME_STATE_ROOT_ENV) {
        if path.trim().is_empty() {
            return Err(CliError::usage(format!(
                "{RUNTIME_STATE_ROOT_ENV} must not be empty"
            )));
        }
        return Ok(PathBuf::from(path));
    }
    if let Some(located) = place::installation_state_root() {
        return located.map_err(|outcome| unlocated(&outcome));
    }
    let root = env::var("LOCALAPPDATA")
        .or_else(|_| env::var("APPDATA"))
        .map_err(|_| CliError::usage("LOCALAPPDATA or APPDATA is required for Runtime state"))?;
    Ok(PathBuf::from(root).join("ActingCommand").join("runtime"))
}

/// #463 S1-8: the refusal of an installation whose state root could not be located, as the CLI
/// module's rows refuse it: the located outcome's code, the text `cli_module::place::UNLOCATED`
/// and the outcome in the details.
fn unlocated(outcome: &Outcome) -> CliError {
    CliError::new(
        ErrorKind::UsageValidation,
        outcome.code().as_str(),
        place::UNLOCATED,
        &[],
    )
    .with_details(json!({"outcome": cli_line::outcome_value(outcome, Detail::Full)}))
}

/// #285 S2 (`contracts/runtime-database.md`, "A read of the whole file"): whether a command may open
/// the ledger of `root`, its `--state-root`, whole, asked right before it does. That opening has
/// SQLite check the whole database file and keeps every record in memory, and the root these
/// commands are given is the one a Runtime recorded on. A ledger whose files are longer than
/// `limit_bytes` together is refused with nothing opened: `state_database_whole_read_too_large`, its
/// outcome (the bytes and the limit) in the details and `instead`, what the command's caller can do,
/// at the end of its message. A measure that fails is `unreadable`'s, as an opening that fails is.
pub(super) fn admit_whole_ledger(
    root: &Path,
    limit_bytes: u64,
    instead: &str,
    unreadable: impl FnOnce(GlobalLedgerError) -> CliError,
) -> CliOutcome<()> {
    GlobalLedger::admit_whole_read(root, limit_bytes).map_err(|error| {
        let Some(outcome) = error.outcome_values() else {
            return unreadable(error);
        };
        CliError::new(
            ErrorKind::UsageValidation,
            error.code(),
            format!(
                "--state-root {}: {}; the ledger is too long for this command: it checks the whole \
                 database file and keeps every record in memory, which would take the disk and the \
                 memory from a Runtime running on the same machine; nothing was opened, and \
                 {instead}",
                root.display(),
                error.detail().unwrap_or_default()
            ),
            &[],
        )
        .with_details(json!({"outcome": cli_line::outcome_value(outcome, Detail::Full)}))
    })
}

pub(super) fn session_state_dir_from_flags(flags: &FlagArgs) -> CliOutcome<PathBuf> {
    if let Some(path) = flags.optional_path("--state-dir") {
        return Ok(path);
    }
    if let Ok(path) = env::var(SESSION_STATE_ENV) {
        return Ok(PathBuf::from(path));
    }
    Ok(app_state_root()?.join("session"))
}
