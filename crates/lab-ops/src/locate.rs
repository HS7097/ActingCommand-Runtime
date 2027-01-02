// SPDX-License-Identifier: AGPL-3.0-only

//! The default location (Workflow #434; `contracts/lab-two-entries.md` §9.3 and §7): an
//! installed Lab program finds its root from its own place and its state root from the root's
//! configuration, so no operation takes `--root` or `--state-root` (`new` names its new root).
//!
//! The program's place, as [`locate_from`] reads it:
//! - a kept build `<root>\install\builds\<commit>\runtime\<program>`, where the rescue module
//!   runs from (§7): `<root>`;
//! - `<root>\runtime\<program>` beside `<root>\runtime\BUILD-MANIFEST.json`, the programs of a
//!   single-location root: `<root>`.
//!
//! Workflow #434 LAB-3: the Tools member's folder `tools\` in place of `runtime\` reads the same
//! way (a kept build's `install\builds\<commit>\tools\<program>`, a single-location root's
//! `<root>\tools\<program>`), since `actinglab.exe` ships in the Tools member until LAB-7 moves it
//! into the Runtime member (`tools-layout` 5).
//!
//! Since 0.12.200 (`contracts/install-cli.md`, "A root of the A/B layout"): a program of an A/B
//! installation, one in a slot (`<root>\<A|B>\runtime\<program>`, or `tools\` or `ui\`) or one whose
//! root holds `install\active.json`, whatever that file holds, is refused at every one of these places
//! as the installer refuses such a root ([`refuse_ab_program`]). It is never read as a program outside
//! any root, which every module would take as installed.
//!
//! The configuration is `<root>\actingd.config.json`; the state root is its absolute `state_root`.
//! Every failure is a registered outcome: a place that is no installed root's
//! `install_root_unresolved` with the program as `path`, an A/B installation
//! `install_command_refused`, a state root that cannot be told `install_state_root_unresolved` with
//! the configuration as `config_path` and what kept it unknown.
//!
//! Since 0.12.205 the rescue module's `undo`, `op resume` and `op status` go on from there when an
//! operation stopped while it changed the configuration or the manifest and the file is not at its
//! path ([`folder_of_place`]; `contracts/install-cli.md`, "Stopped while a file is replaced"); every
//! other row answers as above.
//!
//! Workflow #434 LAB-5F (§8.3; the coordinator's ruling of 2026-11-10 on #434, point 15): the
//! same places say whether the authoring module is installed ([`authoring_module_from`]), which
//! since LAB-5F fix 2 (the coordinator's ruling of 2026-11-11) decides only whether its operations
//! are listed by default: a build with the authoring code serves them wherever it runs. Outside
//! any installed root there is no configuration to read and the module counts as installed;
//! inside one the root's configuration's `lab_module_authoring` decides, and a configuration
//! that cannot be read, or whose key is not a boolean, is a failure, never read as installed.

use crate::codes::{ActingctlCode, InstallLocation, InstallRefusal};
use crate::packs::ROOT_CONFIG_FILE;
use actingcommand_contract::RuntimeContractError;
use actingcommand_contract::codes::{InstallationCode, RuntimeContractCode, SharedCode};
use actingcommand_contract::outcome::{IoOp, Outcome};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// Workflow #434 LAB-5F: the configuration key that says the authoring module is installed, that
/// is (fix 2) that its operations are listed by default (§8.3).
pub const AUTHORING_KEY: &str = actingcommand_runtime_config::lab_module::AUTHORING;

/// The members' folder of a root or a kept build that holds the Runtime's programs.
const RUNTIME_DIRECTORY: &str = "runtime";
/// Workflow #434 LAB-3: the Tools member's folder, where `actinglab.exe` ships until LAB-7.
const TOOLS_DIRECTORY: &str = "tools";
/// The Runtime member's manifest in its folder; it marks a single-location root.
const BUILD_MANIFEST: &str = "BUILD-MANIFEST.json";
/// The installer's folder of a root, and its kept builds' folder inside it.
const INSTALL_DIRECTORY: &str = "install";
const BUILDS_DIRECTORY: &str = "builds";
/// The configuration file is read whole up to this size, the size actingd reads it up to.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Where an installed Lab program acts: its install root and its state root (§9.3).
#[derive(Debug, Clone)]
pub struct Location {
    /// The install root.
    pub root: PathBuf,
    /// The root's configuration file.
    pub config: PathBuf,
    /// The absolute `state_root` of that configuration.
    pub state_root: PathBuf,
}

/// `install_command_refused` (`layout_ab_unsupported`) of `operation` when `found` holds the mark of an
/// A/B installation (its selection file, or the slot a program lies in), the mark as `path`; a mark
/// whose presence cannot be told is the contract's code.
fn refuse_marked<P: AsRef<Path>>(
    operation: InstallLocation,
    found: Result<Option<P>, RuntimeContractError>,
) -> Result<(), Outcome> {
    match found {
        Ok(None) => Ok(()),
        Ok(Some(mark)) => Err(Outcome::new(ActingctlCode::InstallCommandRefused)
            .operation(operation)
            .install_refusal(InstallRefusal::LayoutAbUnsupported)
            .path(mark)),
        Err(error) => Err(Outcome::new(error.code())),
    }
}

/// Since 0.12.200: refuses the root `root` as `operation` when it is an A/B installation, that is when
/// it holds `install\active.json`, whatever the file holds: `install_command_refused`
/// (`layout_ab_unsupported`, the file as `path`), as the installer refuses it. A file whose presence
/// cannot be told is `install_selection_unavailable`.
pub fn refuse_ab_root(operation: InstallLocation, root: &Path) -> Result<(), Outcome> {
    refuse_marked(
        operation,
        actingcommand_contract::install_selection_file(root),
    )
}

/// [`refuse_ab_root`] of the root `root` a caller names (`--root`) for a read of its configuration;
/// one that does not resolve is `install_root_unavailable`.
pub(crate) fn refuse_given_root(root: &Path) -> Result<(), Outcome> {
    fs::canonicalize(root)
        .map_err(|_| Outcome::new(RuntimeContractCode::InstallRootUnavailable))?;
    refuse_ab_root(InstallLocation::Status, root)
}

/// Since 0.12.200: refuses the program at `program` as `operation` when its place is an A/B
/// installation's: in a slot (the slot's folder as `path`), or in a root that holds the selection file
/// (that file), a kept build's root too.
pub fn refuse_ab_program(operation: InstallLocation, program: &Path) -> Result<(), Outcome> {
    refuse_marked(
        operation,
        actingcommand_contract::ab_installation_of(program),
    )
}

/// Since 0.12.200: [`refuse_ab_program`] of this process's program, looked at once: what every Lab
/// program and the watchdog ask before anything else they do.
pub fn refuse_ab_process(operation: InstallLocation) -> Result<(), Outcome> {
    refuse_marked(operation, actingcommand_contract::process_ab_installation())
}

/// The location of this process's program by its own place ([`locate_from`]).
pub fn locate() -> Result<Location, Outcome> {
    locate_from(&this_program()?)
}

/// This process's program, its path canonical; one of an A/B installation is refused.
pub fn this_program() -> Result<PathBuf, Outcome> {
    refuse_ab_process(InstallLocation::Status)?;
    std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|error| {
            Outcome::new(InstallationCode::InstallExecutableUnavailable)
                .caused_by(Outcome::from_io_error(&error, IoOp::Canonicalize))
        })
}

/// The location of a program at `program` (its path as the operating system gives it); see the
/// module's description for the places it reads.
pub fn locate_from(program: &Path) -> Result<Location, Outcome> {
    installed_location_from(program)?
        .ok_or_else(|| Outcome::new(ActingctlCode::InstallRootUnresolved).path(program))
}

/// Workflow #463 S1-8: the location of this process's program as [`locate`] finds it, `None` when
/// it runs from no installed root (where [`locate`] answers `install_root_unresolved`), so that a
/// program inside one whose state root cannot be located is told from a program outside any.
pub fn installed_location() -> Result<Option<Location>, Outcome> {
    installed_location_from(&this_program()?)
}

/// Workflow #463 S1-8: the location of a program at `program`, as [`locate_from`] finds it; `None`
/// outside any installed root.
pub fn installed_location_from(program: &Path) -> Result<Option<Location>, Outcome> {
    let Some(root) = root_of_place(program)? else {
        return Ok(None);
    };
    let config = root.join(ROOT_CONFIG_FILE);
    let state_root = configured_state_root(&config)?;
    Ok(Some(Location {
        root,
        config,
        state_root,
    }))
}

/// FACT-PREFIX fix round 1 (the independent review's B6): the install root of this process's
/// program by its place alone ([`program_root_of`]).
pub fn program_root() -> Result<PathBuf, Outcome> {
    program_root_of(&this_program()?)
}

/// FACT-PREFIX fix round 1 (B6): the install root of a program at `program` by its place alone:
/// the root [`locate_from`] finds, without reading its configuration, so that a configuration that
/// cannot be read hides no root. Outside any installed root `install_root_unresolved` with the
/// program as `path`, as [`locate_from`] answers it.
pub fn program_root_of(program: &Path) -> Result<PathBuf, Outcome> {
    root_of_place(program)?
        .ok_or_else(|| Outcome::new(ActingctlCode::InstallRootUnresolved).path(program))
}

/// Workflow #434 LAB-5F: what the place a Lab program runs from says of the authoring module
/// (`contracts/lab-two-entries.md` §8.3; the coordinator's ruling of 2026-11-10 on #434, point
/// 15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthoringModule {
    /// The program runs outside any installed root: there is no configuration to read, and the
    /// module counts as installed (an unpacked Tools package, as the resource repositories' CI
    /// and scripts and the deployment tools run it).
    Unrooted,
    /// The program runs inside an installed root whose configuration `config` says
    /// `installed` as [`AUTHORING_KEY`] (absent or `null`: `false`, as actingd reads it).
    Configured { config: PathBuf, installed: bool },
}

impl AuthoringModule {
    /// Whether the authoring module is installed.
    pub fn installed(&self) -> bool {
        match self {
            Self::Unrooted => true,
            Self::Configured { installed, .. } => *installed,
        }
    }
}

/// Workflow #434 LAB-5F: what the place of this process's program says of the authoring module
/// ([`authoring_module_from`]).
pub fn authoring_module() -> Result<AuthoringModule, Outcome> {
    authoring_module_from(&this_program()?)
}

/// Workflow #434 LAB-5F: what the place of a program at `program` says of the authoring module:
/// outside any installed root (the places [`locate_from`] reads) [`AuthoringModule::Unrooted`], else
/// the [`AUTHORING_KEY`] of the root's configuration, read as it is now. A program of an A/B
/// installation is refused ([`refuse_ab_program`]); a configuration that cannot be read is
/// `config_read_failed`, one that is no JSON object or whose key is not a boolean
/// `config_decode_failed`, each with the configuration as `path` and the failure as its cause. A
/// failure is never read as installed, nor as an absent key.
pub fn authoring_module_from(program: &Path) -> Result<AuthoringModule, Outcome> {
    let Some(root) = root_of_place(program)? else {
        return Ok(AuthoringModule::Unrooted);
    };
    let config = root.join(ROOT_CONFIG_FILE);
    let bytes = crate::overview::read_bounded(&config, MAX_CONFIG_BYTES).map_err(|cause| {
        Outcome::new(SharedCode::ConfigReadFailed)
            .path(&config)
            .caused_by(cause)
    })?;
    let malformed = |text: &str| {
        Outcome::new(SharedCode::ConfigDecodeFailed)
            .path(&config)
            .caused_by(crate::foreign_data_error(&text).path(&config))
    };
    let document = serde_json::from_slice::<Value>(&bytes)
        .map_err(|error| malformed(error.to_string().as_str()))?;
    let Value::Object(members) = document else {
        return Err(malformed("the configuration is not a JSON object"));
    };
    let installed = match members.get(AUTHORING_KEY) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(installed)) => *installed,
        Some(_) => {
            return Err(malformed(
                format!("{AUTHORING_KEY} is not a boolean").as_str(),
            ));
        }
    };
    Ok(AuthoringModule::Configured { config, installed })
}

/// #398 DB-1 (`contracts/device-binding.md`, "Against a candidate configuration"): the install
/// root a program at `program` belongs to by its place alone, reading no configuration: a kept
/// build's root or a single-location root ([`installed_root`]), `None` for every other place. A
/// program of an A/B installation is refused ([`refuse_ab_program`]). `devices bind` against a
/// candidate configuration finds the install root's adb by it when no `--root` is given.
pub fn root_of_place(program: &Path) -> Result<Option<PathBuf>, Outcome> {
    refuse_ab_program(InstallLocation::Status, program)?;
    Ok(installed_root(program))
}

/// Since 0.12.205: the folder a program at `program` would have as its install root by the folders it
/// lies in alone, whether or not `runtime\BUILD-MANIFEST.json` is there; `None` for a place no
/// installed program has, and a program of an A/B installation is refused ([`refuse_ab_program`]). It
/// is no answer to where a program acts: the rescue module asks it for a root whose unfinished
/// operation says why the manifest is not there.
pub fn folder_of_place(program: &Path) -> Result<Option<PathBuf>, Outcome> {
    refuse_ab_program(InstallLocation::Status, program)?;
    Ok(root_folder(program))
}

/// The install root a program at `program` belongs to by its place alone: a kept build's root,
/// or a single-location root; `None` for any other place.
fn installed_root(program: &Path) -> Option<PathBuf> {
    root_folder(program).filter(|root| root.join(RUNTIME_DIRECTORY).join(BUILD_MANIFEST).is_file())
}

/// The folder [`installed_root`] holds to the Runtime member's manifest.
fn root_folder(program: &Path) -> Option<PathBuf> {
    let directory = program.parent()?;
    if directory.file_name() != Some(OsStr::new(RUNTIME_DIRECTORY))
        && directory.file_name() != Some(OsStr::new(TOOLS_DIRECTORY))
    {
        return None;
    }
    let above = directory.parent()?;
    if let Some(builds) = above.parent()
        && builds.file_name() == Some(OsStr::new(BUILDS_DIRECTORY))
        && let Some(install) = builds.parent()
        && install.file_name() == Some(OsStr::new(INSTALL_DIRECTORY))
    {
        return install.parent().map(Path::to_path_buf);
    }
    Some(above.to_path_buf())
}

/// The absolute `state_root` of the configuration file `config`, else
/// `install_state_root_unresolved` with `config_path`: caused by the read or decode failure,
/// alone without the member, or with the value as `path` when it is not absolute.
pub fn configured_state_root(config: &Path) -> Result<PathBuf, Outcome> {
    let unresolved = || Outcome::new(ActingctlCode::InstallStateRootUnresolved).config_path(config);
    let bytes = crate::overview::read_bounded(config, MAX_CONFIG_BYTES)
        .map_err(|cause| unresolved().caused_by(cause))?;
    let document = serde_json::from_slice::<Value>(&bytes)
        .map_err(|error| unresolved().caused_by(crate::foreign_data_error(&error).path(config)))?;
    state_root_of(&document, config)
}

/// The absolute `state_root` of the configuration `document`, read from the file `config`, else
/// `install_state_root_unresolved` with `config_path`: alone without the member, or with the value
/// as `path` when it is not absolute. [`configured_state_root`]'s rule; #398 DB-1: `devices bind`
/// against a candidate configuration takes the candidate's state root by it too.
pub fn state_root_of(document: &Value, config: &Path) -> Result<PathBuf, Outcome> {
    let unresolved = || Outcome::new(ActingctlCode::InstallStateRootUnresolved).config_path(config);
    let state_root = document
        .get("state_root")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(unresolved)?;
    if !state_root.is_absolute() {
        return Err(unresolved().path(&state_root));
    }
    Ok(state_root)
}
