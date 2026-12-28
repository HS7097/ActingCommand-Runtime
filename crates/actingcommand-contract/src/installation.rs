// SPDX-License-Identifier: AGPL-3.0-only

//! What is left of the A/B installation (Workflow #352): two program slots, `<root>\A` and
//! `<root>\B`, and the selection file `<root>\install\active.json` that named the one in use with its
//! configuration generation. Since 0.12.200 an installation is a single-location root, its programs in
//! `<root>\runtime` and `<root>\tools`: no program reads a selection, takes a slot's lock or reads the
//! two variables a launcher handed a selection in.
//!
//! What stays tells an A/B installation apart, so that every program refuses one, by its root or by the
//! place it runs from itself, and none takes it for a single-location root or for no installation at
//! all. The programs that hold the installer's codes refuse it as the installer does
//! (`install_command_refused`, `layout_ab_unsupported`; `lab_ops::locate`); the others, which cannot
//! name that code, by [`refuse_ab_process`]. The two vocabularies stay for the outcome keys `slot` and
//! `phase` of the records that carry them.

use crate::codes::{InstallationCode, SharedCode};
use crate::{RuntimeContractError, RuntimeContractResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The selection file of an A/B installation, below its root.
pub const INSTALL_SELECTION_PATH: &str = "install/active.json";
/// The variables an A/B installation's launcher handed its root and its selection in. No program of
/// this build reads them. A start of a program of the root still takes them out of its environment:
/// a build kept for a rollback may be one that reads them.
pub const INSTALL_ROOT_ENV: &str = "ACTINGCOMMAND_INSTALL_ROOT";
pub const INSTALL_SELECTION_ENV: &str = "ACTINGCOMMAND_INSTALL_SELECTION";

/// The selection file of the root `root` when it is there, whatever it holds: `root` is an A/B
/// installation. A file whose presence cannot be told is `install_selection_unavailable`, never taken
/// for absent.
pub fn install_selection_file(root: &Path) -> RuntimeContractResult<Option<PathBuf>> {
    // By its components, so that the path a refusal names has one kind of separator.
    let file = INSTALL_SELECTION_PATH
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    match file.try_exists() {
        Ok(true) => Ok(Some(file)),
        Ok(false) => Ok(None),
        Err(_) => Err(RuntimeContractError::new(
            SharedCode::InstallSelectionUnavailable,
        )),
    }
}

/// What makes the place of the program at `program` (its path as the operating system gives it) an
/// A/B installation's: the slot it lies in, `<root>\<A|B>\{runtime,tools,ui}\<program>`, whatever the
/// root holds; else the selection file of the root it lies in ([`root_above`]). `None` for a program at
/// any other place.
pub fn ab_installation_of(program: &Path) -> RuntimeContractResult<Option<PathBuf>> {
    if let Some(slot) = slot_above(program) {
        return Ok(Some(slot.to_path_buf()));
    }
    match root_above(program) {
        Some(root) => install_selection_file(root),
        None => Ok(None),
    }
}

/// The program slot `program` lies in: the folder `A` or `B` above its member's folder.
fn slot_above(program: &Path) -> Option<&Path> {
    let member = program.parent()?;
    let named = |path: &Path, names: &[&str]| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| names.contains(&name))
    };
    member
        .parent()
        .filter(|slot| named(member, &["runtime", "tools", "ui"]) && named(slot, &["A", "B"]))
}

/// The folder that is `program`'s install root if it runs from one: of a kept build,
/// `<root>\install\builds\<commit>\<member>\<program>`, the root that keeps it, else the folder two
/// above the program.
fn root_above(program: &Path) -> Option<&Path> {
    let above = program.parent()?.parent()?;
    let keeper = above
        .parent()
        .filter(|builds| builds.file_name().is_some_and(|name| name == "builds"))
        .and_then(Path::parent)
        .filter(|install| install.file_name().is_some_and(|name| name == "install"))
        .and_then(Path::parent);
    Some(keeper.unwrap_or(above))
}

/// [`ab_installation_of`] of this process's program, looked at once: a process that started keeps
/// what its start found. A program whose own path cannot be resolved is
/// `install_executable_unavailable`.
pub fn process_ab_installation() -> RuntimeContractResult<Option<&'static Path>> {
    static FOUND: OnceLock<Result<Option<PathBuf>, crate::outcome::Code>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let program = std::env::current_exe()
                .and_then(std::fs::canonicalize)
                .map_err(|_| InstallationCode::InstallExecutableUnavailable.code())?;
            ab_installation_of(&program).map_err(|error| error.code())
        })
        .as_ref()
        .map(Option::as_deref)
        .map_err(|code| RuntimeContractError::new(*code))
}

/// Refuses a process that runs from an A/B installation ([`process_ab_installation`]), for the
/// programs that cannot name the installer's `layout_ab_unsupported`: `install_process_slot_mismatch`,
/// the code that already refused a program in another folder than the one a selection names.
pub fn refuse_ab_process() -> RuntimeContractResult<()> {
    match process_ab_installation()? {
        None => Ok(()),
        Some(_) => Err(RuntimeContractError::new(
            InstallationCode::InstallProcessSlotMismatch,
        )),
    }
}

/// The two program slots, the vocabulary `slot` of the outcome keys `slot` and `target_slot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallSlot {
    A,
    B,
}

impl InstallSlot {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

/// The phases of the installer's transition, the vocabulary `install_phase` of the outcome key
/// `phase`. Workflow #434 LAB-6S4a (0.12.63): the transition itself is gone with the request kinds
/// `InstallTransition`, `UpgradeState` and `UpgradeStateStatus` and actingd's held start
/// (`install-control` [0, 0]); the vocabulary stays, since the released codes that carry the key
/// keep their signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallTransitionPhase {
    Draining,
    Drained,
    Held,
    Preparing,
    Released,
    Aborted,
    Failed,
}

impl InstallTransitionPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draining => "draining",
            Self::Drained => "drained",
            Self::Held => "held",
            Self::Preparing => "preparing",
            Self::Released => "released",
            Self::Aborted => "aborted",
            Self::Failed => "failed",
        }
    }
}
