// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #373 NAV-6 (model M-373 v1.1 §3, §4.3, §6, §7, §8): the standard-pack root reader,
//! its registry, and the shared interrupt pages of a run.
//!
//! - **The registry** (§4.3; Workflow #373 NAV-3a). A game root's `bundle.json` registers its
//!   packages (package id → directory) and, per server, its return-home package. A run that
//!   resolves a prerequisite package or falls back to the return-home package reads the root of
//!   its package's game when it uses it ([`GameRegistry`]); a package installed or replaced in
//!   place is found by the next run, without a restart and without any configuration entry.
//!
//! - **The root.** `standard_packs.root` (actingd configuration, set once by the installer)
//!   holds one directory per game, `<root>/<game>/`, with the root files `bundle.json`,
//!   `pages.json` and `interrupts.json` beside the package directories. Nothing here names a
//!   game or a page: ids are opaque strings, compared as equal or not.
//! - **When it is read** (§7). At startup every game root is read (root files only, no package
//!   admitted) and recorded: `standard_pack_registered`, or `standard_pack_root_invalid` /
//!   `standard_pack_root_unreadable`; a broken root never stops the Runtime. Each run's
//!   preparation reads its own game's root when that root holds `interrupts.json` (the one
//!   consumer NAV-6 brings), refuses the run with the root's code when it is broken, records a
//!   registry that changed since it was last read, and keeps what it read for the whole run.
//!   Without `interrupts.json` nothing is read and the run is what it was before NAV-6.
//! - **Shared interrupt pages** (§6). The kernel offers each frame that did not give the running
//!   package what it awaited ([`SharedInterruptFrame`]). The run's feature package (admitted on
//!   first use) evaluates the interrupt pages the running package does not declare itself, in
//!   one scene evaluation. One match is handled: its handler (admitted on first use) runs as a
//!   layer of the run (`role: interrupt_handler`), then its `then.run` package, and the run
//!   resumes, or ends with `contained_task_interrupt_escalated` (`then: end_run`). Two or more
//!   matches are recorded and none is handled. A page handled `max_per_run` times, or a run that
//!   handled 16, ends the run with `contained_task_interrupt_limit_reached`; Workflow #411 B43:
//!   a page whose `limit_cause` is `environment` ends it at its own limit with
//!   `contained_task_interrupt_environment_limit_reached` instead, which is rerun only. A
//!   handler never looks at the interrupt pages itself. Workflow #463 INT-1: an `end_run` entry
//!   may name no handler; it applies to the runs of every server, and its page ends the run at
//!   once, nothing pressed and no layer run, as its `result` says (`environment_reset`:
//!   `contained_task_environment_reset`, rerun only); fix round 1: a linear step's closing
//!   decision, which only recognises the pages, gets that end as its answer and carries it out.
//!   Since 0.12.186 (the owner's direction of 12-25): an offered frame on which none of them
//!   matches goes on to the file's `unknown_screen`, where it is written
//!   (`host/unknown_screen.rs`).
//! - **Navigation data** (Workflow #373 NAV-5, §3.5, §5, §7). A game root that holds
//!   `navigation.json` (with `pages.json`) is read in a run's preparation too, and the run keeps
//!   its server's edges and recovery chain beside its interrupt pages ([`RunNavigation`]); the
//!   entry gate's full-match routing is `host/navigation.rs`. The feature package is admitted
//!   once per run for both.
//! - **Shared tables** (Workflow #357 DB-1, M-357a v1.1 §2.3, §2.4; register §1.65 TB2, TB3).
//!   A game root's `tables/` directory makes the directory a game root as the root files do. At
//!   startup every table of a sound game root is read only to report the refused ones (one more
//!   `standard_pack_read` record each); nothing is kept. check-config lists each sound root's
//!   tables with their row counts, problems and expired columns. The tables of a broken root are
//!   neither read nor listed. A run reads no table before DB-2.
//! - **Display declaration** (Workflow #392 DA-4, model 392 v1.2 §4.1). A game root's
//!   `display-layout.json` is a root file like the others: read and recorded at startup (a
//!   broken one only recorded), listed by check-config, and read in the preparation of a run of
//!   its game, which a broken one refuses before any lease. Workflow #392 DA-2a: the run keeps
//!   what its preparation read ([`RunStandardPack`]), and the display adapter maps every frame
//!   of the run, its layers' included, under it.

use super::contained_task::{EntryRecoveryRuntime, PackageIdentity, RuntimeContainedTask};
use super::navigation::{RunNavigation, run_navigation};
use super::unknown_screen::RunUnknownScreen;
use super::*;
use crate::codes::{ApplicationUpdateCode, MaintenanceCode, PersonRequiredCode};
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome, StateProblem};
use actingcommand_contract::{
    InterruptLimitCause, InterruptResult, MAX_INTERRUPT_HANDLINGS_PER_RUN,
    MAX_STANDARD_PACK_REALTIME_BYTES, NavigationProblem, NavigationRole, RegistryProblem,
    STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_DISPLAY_LAYOUT_FILE, STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE, STANDARD_PACK_REALTIME_FILE,
    STANDARD_PACK_TABLES_DIRECTORY, StandardPackDisplayLayout, StandardPackInterrupts,
    StandardPackNavigation, StandardPackPages, StandardPackRegistry, StandardPackRootBytes,
    StandardPackRootIssue, StandardPackTableReadFailure, StandardPackTableReport,
    TaskEntryRecoveryRole, TaskInterruptThen, read_standard_pack_root, read_standard_pack_tables,
};
use actingcommand_execution_kernel::{
    MAX_GATED_STEPS, RunTableFailure, RunTables, SharedInterruptFrame, SharedInterruptShown,
    SharedInterruptVerdict, canonical_page_anchor,
};
use serde::Serialize;
use std::io;

/// What a game's registry held when it was last read: its (package id, server) set and
/// (Workflow #373 NAV-3a) its return-home package by server.
type Registered = (BTreeSet<(String, String)>, BTreeMap<String, String>);

/// The standard-pack root of the host and, per game, what its registry held when it was last
/// read (§4.3; memory only).
pub(super) struct StandardPackRoots {
    root: Option<PathBuf>,
    registered: Mutex<BTreeMap<String, Registered>>,
    /// ROUT-L RL-1b: the scheduler workbench, present when the configuration names no catalog
    /// (composer mode); `None` keeps the configured catalog path as it was.
    pub(super) schedule: Option<super::standard_pack_schedule::StandardPackWorkbench>,
}

impl StandardPackRoots {
    pub(super) fn new(
        root: Option<PathBuf>,
        schedule: Option<super::standard_pack_schedule::StandardPackWorkbench>,
    ) -> Self {
        Self {
            root,
            registered: Mutex::new(BTreeMap::new()),
            schedule,
        }
    }

    /// `standard_packs.root`, when set.
    pub(super) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Workflow #421 INST-2 (`StartReport`): each game whose registry was read, with the number
    /// of packages it lists.
    pub(super) fn registered_counts(&self) -> RuntimeHostResult<Vec<(String, usize)>> {
        Ok(lock(&self.registered, HostLocation::StandardPackRegister)?
            .iter()
            .map(|(game, (listed, _))| {
                let packages = listed
                    .iter()
                    .map(|(package_id, _)| package_id.as_str())
                    .collect::<BTreeSet<_>>();
                (game.clone(), packages.len())
            })
            .collect())
    }
}

/// Workflow #373 NAV-3a (M-373 §4.3): the registry of one game, as a run reads it when it
/// resolves a prerequisite package or a return-home package.
pub(super) enum GameRegistry {
    /// No `standard_packs.root` is set: nothing is registered.
    RootUnset,
    /// The root holds no root of the game (no directory, or none of the root files).
    GameRootMissing,
    Read {
        directory: PathBuf,
        registry: StandardPackRegistry,
    },
}

impl GameRegistry {
    /// Where the registry package `package_id` is, or why it is not bound (§4.3, the values of
    /// `contained_task_prerequisite_unbound`).
    pub(super) fn package_path(&self, package_id: &str) -> Result<PathBuf, RegistryProblem> {
        match self {
            Self::RootUnset => Err(RegistryProblem::RootUnset),
            Self::GameRootMissing => Err(RegistryProblem::GameRootMissing),
            Self::Read {
                directory,
                registry,
            } => registry
                .get(package_id)
                .map(|entry| directory.join(&entry.directory))
                .ok_or(RegistryProblem::NotListed),
        }
    }

    /// The return-home package of `server` (its `maintenance[]` use `return_home`), when the
    /// game has a registry that names one.
    pub(super) fn return_home_package(&self, server: &str) -> Option<&str> {
        match self {
            Self::Read { registry, .. } => registry.return_home_package(server),
            Self::RootUnset | Self::GameRootMissing => None,
        }
    }

    /// The registry's package ids; none without a registry.
    pub(super) fn package_ids(&self) -> BTreeSet<String> {
        match self {
            Self::Read { registry, .. } => registry.package_ids().map(str::to_owned).collect(),
            Self::RootUnset | Self::GameRootMissing => BTreeSet::new(),
        }
    }
}

/// Workflow #373 NAV-3a (M-373 §4.3, §8.5): every game root's registry below `root`, read as
/// the suspension lift checks read the packages of a failure identity: root files only, nothing
/// recorded. A root that cannot be listed, and a game root that is broken, register nothing, so
/// a layer they held is measured as missing.
pub(crate) fn read_registries(root: Option<&Path>) -> Vec<(String, PathBuf, StandardPackRegistry)> {
    let Some(root) = root else {
        return Vec::new();
    };
    let Ok(games) = game_directories(root) else {
        return Vec::new();
    };
    games
        .into_iter()
        .filter_map(
            |(game, directory)| match read_game_root(&directory, &game) {
                Ok(Some(read)) => Some((game, read.directory, read.registry)),
                Ok(None) | Err(_) => None,
            },
        )
        .collect()
}

/// One game root as read: where it is, its registry and, when present, its page list, its
/// shared interrupt pages (since 0.12.186 with the file's `unknown_screen`), (Workflow #373 NAV-5)
/// its navigation data and (Workflow #392 DA-2a) its display declaration.
pub(super) struct GameRoot {
    pub(super) directory: PathBuf,
    pub(super) registry: StandardPackRegistry,
    pub(super) pages: Option<StandardPackPages>,
    interrupts: Option<StandardPackInterrupts>,
    pub(super) navigation: Option<StandardPackNavigation>,
    display_layout: Option<StandardPackDisplayLayout>,
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): what a Lab request the
/// Runtime serves maps its frames by ([`HostShared::lab_display_layout`]): the display layout rule
/// a run of its instance takes, and (fix round 1, review item 2) the safe area's insets its frames,
/// read back from their pictures, take under it.
pub(super) struct LabDisplay {
    pub(super) layout: Option<StandardPackDisplayLayout>,
    pub(super) safe_insets: Option<actingcommand_contract::CaptureInsets>,
    pub(super) by_frame: LabByFrame,
}

/// What each frame a Lab request captures settles by its own capture geometry, as a run's frame
/// does, in place of what the request's admission gave ([`HostShared::lab_frame_rule`]).
pub(super) enum LabByFrame {
    /// Nothing: the admission settled the rule and the insets.
    Settled,
    /// Workflow #522 S5: the insets. The instance declares a device model under a rule on the safe
    /// area, whose declaration gives insets by the display's size and rotation
    /// ([`HostShared::lab_frame_safe_insets`]); the admission gave none.
    SafeInsets,
    /// Workflow #522 (`contracts/display-adapter.md` section 15): the rule and the insets. The
    /// instance's rule is `calibrated`, and the frame's shape finds the stored factor
    /// ([`HostShared::stored_frame_rule`]); the admission gave no rule, so nothing maps before.
    Calibrated(super::display_calibration::StoredCalibration),
}

/// The rule and the insets one captured frame maps under.
pub(super) struct LabFrameRule {
    pub(super) layout: Option<StandardPackDisplayLayout>,
    pub(super) safe_insets: Option<actingcommand_contract::CaptureInsets>,
}

/// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05, item 19): what the
/// frame of a `DisplayRuleView` takes of the safe area, as a run's frame of its size and its
/// display's rotation takes it (`RuntimeContainedTask::declare_safe_area`).
enum FrameSafeInsets {
    /// The insets the frame takes; none where the rule measures nothing on the safe area, or for
    /// a handset that declares no device model (which the frame gate refuses
    /// `safe_area_unavailable`, as a run's check does).
    Taken(Option<actingcommand_contract::CaptureInsets>),
    /// The instance declares a device model, whose declaration gives insets by the display's
    /// rotation, and no known rotation was given (Workflow #522 S5b: and it is a handset, or its
    /// declaration has not exactly one form of the frame's size).
    RotationUnknown,
    /// The declaration refuses the frame, as it refuses a run's frame: `display_map_unresolved`
    /// with its `safe_area_*` word at stage `display_map_build` and the frame's size.
    Refused(Outcome),
}

/// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05, items 16, 18 and 19):
/// the answer of a `DisplayRuleView` the Runtime cannot judge before the frame gate: the rule's
/// source and the outcome `display_map_unresolved` with `problem` (`base_undeclared` when it names
/// no base and the registry holds no package of the game, `base_not_unique` when its packages have
/// several coordinate spaces, `rotation_unknown` when the instance needs the display's rotation and
/// the request states none; Workflow #522: `calibration_missing` when the instance's rule is
/// `calibrated` and no row is stored for the frame's shape) at stage `display_map_build`, where the
/// map of the frame is built, and the frame's size `frame`; no base's size.
fn base_unresolved(
    rule_source: actingcommand_contract::DisplayRuleSource,
    problem: actingcommand_display_adapter::DisplayProblem,
    (frame_width, frame_height): (u32, u32),
) -> actingcommand_contract::DisplayRuleView {
    actingcommand_contract::DisplayRuleView {
        rule_source,
        map_kind: None,
        unresolved: Some(
            Outcome::new(actingcommand_display_adapter::DisplayCode::MapUnresolved)
                .display_problem(problem)
                .stage(actingcommand_display_adapter::DisplayLocation::MapBuild)
                .frame_width(frame_width)
                .frame_height(frame_height),
        ),
        frame_rotation: None,
    }
}

/// Workflow #522 C2b (`contracts/runtime-config.md`, "An instance's display layout"): the display
/// a run of an instance maps under, as its preparation settles it ([`HostShared::settle_display`]).
enum SettledDisplay {
    /// The game root's own declaration, else the instance's rule as written, else none.
    Layout(Option<StandardPackDisplayLayout>),
    /// The instance's rule by `calibrated`, the game declaring none: no declaration until a
    /// factor is known for the frame.
    Calibrated(actingcommand_runtime_config::InstanceCalibratedRule),
}

/// Workflow #522 C2b (the coordinator's rulings of 12-20 on the first-run calibration, items 4, 5,
/// 14 and 21): the refusal of an entry that never measures a calibrated instance's factor (a Lab
/// request, a ladder's comparison) and finds none stored for its frame: `display_map_unresolved`
/// with `calibration_missing` at `display_map_build`, with the frame's size when there is a frame
/// (`frame`, width and height), and `cause` where more than the row is missing (the calibration is
/// undeclared, the record cannot be read). Nothing is judged, pressed or stored.
pub(super) fn display_calibration_missing(
    frame: Option<(u32, u32)>,
    cause: Option<Outcome>,
) -> RuntimeHostError {
    let missing = RuntimeHostError::request(
        actingcommand_display_adapter::DisplayCode::MapUnresolved,
        HostLocation::ObserveTaskGeometry,
        RuntimeErrorCode::CaptureFailed,
    )
    .with_outcome_values(|outcome| {
        let outcome = outcome
            .display_problem(actingcommand_display_adapter::DisplayProblem::CalibrationMissing)
            .stage(actingcommand_display_adapter::DisplayLocation::MapBuild);
        match frame {
            Some((width, height)) => outcome.frame_width(width).frame_height(height),
            None => outcome,
        }
    });
    match cause {
        Some(cause) => missing.with_caused_by(cause),
        None => missing,
    }
}

/// Why a game root (or the root itself) cannot be used.
pub(super) enum RootFailure {
    Invalid {
        path: PathBuf,
        issue: StandardPackRootIssue,
    },
    Unreadable {
        path: PathBuf,
        error: io::Error,
        op: IoOp,
    },
}

impl RootFailure {
    fn code(&self) -> Code {
        match self {
            Self::Invalid { .. } => SharedCode::StandardPackRootInvalid.code(),
            Self::Unreadable { .. } => HostCode::StandardPackRootUnreadable.code(),
        }
    }

    /// The failure's values on the outcome `base` of its code (§9.1).
    fn values(&self, game: Option<&str>, base: Outcome) -> Outcome {
        let base = match game {
            Some(game) => base.game(game),
            None => base,
        };
        match self {
            Self::Invalid { path, issue } => base
                .path(path)
                .standard_pack_problem(issue.problem)
                .json_pointer(issue.pointer.clone()),
            Self::Unreadable { path, error, op } => base
                .path(path)
                .caused_by(Outcome::from_io_error(error, *op)),
        }
    }

    pub(super) fn outcome(&self, game: Option<&str>) -> Outcome {
        self.values(
            game,
            Outcome::new(self.code()).operation(HostLocation::StandardPackRead),
        )
    }

    /// The refusal of a run whose game root is broken: in preparation, before any lease and any
    /// task record (§7).
    fn refusal(&self, game: &str) -> RequestFailure {
        RequestFailure::request(self.request_error(game), RuntimeReceiptState::Denied, None)
    }

    /// The error of a request whose game root is broken (Workflow #392 DA-2b-C1: a Lab request
    /// refuses with it at its admission, as a run's preparation does).
    fn request_error(&self, game: &str) -> RuntimeHostError {
        RuntimeHostError::request(
            self.code(),
            HostLocation::StandardPackRead,
            RuntimeErrorCode::PackageInvalid,
        )
        .with_outcome_values(|outcome| self.values(Some(game), outcome))
    }
}

/// A root file's bytes; `None` when the file does not exist.
pub(super) fn read_root_file(path: &Path) -> Result<Option<Vec<u8>>, RootFailure> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RootFailure::Unreadable {
            path: path.to_owned(),
            error,
            op: IoOp::Read,
        }),
    }
}

/// Realtime S2: a root file's bytes read through `most` bytes and one more, so that a larger file
/// is its reader's refusal and is never read whole; `None` when the file does not exist.
fn read_bounded_root_file(path: &Path, most: usize) -> Result<Option<Vec<u8>>, RootFailure> {
    let unreadable = |error, op| RootFailure::Unreadable {
        path: path.to_owned(),
        error,
        op,
    };
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(error, IoOp::Open)),
    };
    let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, limit), &mut bytes)
        .map_err(|error| unreadable(error, IoOp::Read))?;
    Ok(Some(bytes))
}

/// Realtime S2 (`realtime.rs`): what a realtime declaration reads of the root of its game.
pub(super) enum GameRealtime {
    /// No `standard_packs.root` is set or it holds no root of the game (`path` none), or the game
    /// root holds no `realtime.json` (`path` where it would be).
    Absent { path: Option<PathBuf> },
    /// The game root's `realtime.json` at `path`, read through its bound, beside the root's
    /// directory and its registry.
    Read {
        path: PathBuf,
        directory: PathBuf,
        registry: StandardPackRegistry,
        bytes: Vec<u8>,
    },
}

/// Reads one game root (§3, §7): `None` when the directory holds none of the root files.
/// `pages.json`, `interrupts.json` or `navigation.json` without `bundle.json`, and
/// `interrupts.json` or (Workflow #373 NAV-5) `navigation.json` without `pages.json`, are
/// refused; every file is checked as the contract crate checks it, and the packages the page
/// list, the interrupts and the navigation data name must be packages of the registry. Workflow
/// #373 NAV-T (§3.9): the check is the contract crate's [`read_standard_pack_root`], which the
/// resource tools run too; the refused file is the issue's own. Workflow #392 DA-4: it checks
/// `display-layout.json` too.
pub(super) fn read_game_root(
    directory: &Path,
    game: &str,
) -> Result<Option<GameRoot>, RootFailure> {
    let path_of = |file: &str| directory.join(file);
    let bundle = read_root_file(&path_of(STANDARD_PACK_BUNDLE_FILE))?;
    let pages = read_root_file(&path_of(STANDARD_PACK_PAGES_FILE))?;
    let interrupts = read_root_file(&path_of(STANDARD_PACK_INTERRUPTS_FILE))?;
    let navigation = read_root_file(&path_of(STANDARD_PACK_NAVIGATION_FILE))?;
    let display_layout = read_root_file(&path_of(STANDARD_PACK_DISPLAY_LAYOUT_FILE))?;
    // Workflow #357 DB-1 (M-357a v1.1 §2.1): `tables/` makes the directory a game root.
    let tables_path = path_of(STANDARD_PACK_TABLES_DIRECTORY);
    let tables = match fs::symlink_metadata(&tables_path) {
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => {
            return Err(RootFailure::Unreadable {
                path: tables_path,
                error,
                op: IoOp::Metadata,
            });
        }
    };
    let root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: bundle.as_deref(),
            pages: pages.as_deref(),
            interrupts: interrupts.as_deref(),
            navigation: navigation.as_deref(),
            tables,
            display_layout: display_layout.as_deref(),
        },
        game,
    )
    .map_err(|issue| RootFailure::Invalid {
        path: path_of(issue.file),
        issue,
    })?;
    Ok(root.map(|root| GameRoot {
        directory: directory.to_owned(),
        registry: root.registry,
        pages: root.pages,
        interrupts: root.interrupts,
        navigation: root.navigation,
        display_layout: root.display_layout,
    }))
}

/// The game directories below the root, by name.
fn game_directories(root: &Path) -> Result<Vec<(String, PathBuf)>, RootFailure> {
    let unreadable = |error, op| RootFailure::Unreadable {
        path: root.to_owned(),
        error,
        op,
    };
    let mut games = Vec::new();
    for entry in fs::read_dir(root).map_err(|error| unreadable(error, IoOp::ReadDir))? {
        let entry = entry.map_err(|error| unreadable(error, IoOp::ReadDir))?;
        let kind = entry
            .file_type()
            .map_err(|error| unreadable(error, IoOp::Metadata))?;
        let name = entry.file_name();
        if kind.is_dir()
            && let Some(name) = name.to_str()
        {
            games.push((name.to_owned(), entry.path()));
        }
    }
    games.sort();
    Ok(games)
}

/// Workflow #373 NAV-6 (§7): what check-config reports of the standard-pack root, read as
/// startup reads it (root files only; no package is admitted). A broken game root is listed with
/// its problem; it is no failure of the configuration.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPacksReport {
    /// The configured root; `None` when `standard_packs.root` is not set.
    pub root: Option<PathBuf>,
    /// When the root itself cannot be listed, why.
    pub root_problem: Option<Outcome>,
    pub games: Vec<StandardPackGameReport>,
}

/// One game root in [`StandardPacksReport`].
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackGameReport {
    pub game: String,
    /// The bundle index version, 2 or 3; `None` when the root is broken.
    pub bundle_version: Option<u8>,
    /// The registry's package count; `None` when the root is broken.
    pub pack_count: Option<usize>,
    /// The root files present (`bundle.json`, `pages.json`, `interrupts.json`, Workflow #373
    /// NAV-5 `navigation.json`, Workflow #392 DA-4 `display-layout.json`).
    pub root_files: Vec<&'static str>,
    /// `standard_pack_root_invalid` or `standard_pack_root_unreadable` when the root is broken.
    pub problem: Option<Outcome>,
    /// Workflow #357 DB-1 (register §1.65 TB3): the tables of `tables/` in file name order,
    /// empty without one; `None` when the root is broken (its tables are not read).
    pub tables: Option<Vec<StandardPackTableReport>>,
    /// Workflow #357 DB-1: `standard_pack_table_unreadable` when `tables/` itself cannot be
    /// listed (then `tables` is empty); a note of check-config, not a report member.
    #[serde(skip)]
    pub tables_problem: Option<Outcome>,
}

impl StandardPacksReport {
    /// The games whose root is broken, as check-config lists its warnings.
    pub fn problems(&self) -> impl Iterator<Item = (&str, &Outcome)> {
        self.games.iter().filter_map(|game| {
            game.problem
                .as_ref()
                .map(|problem| (game.game.as_str(), problem))
        })
    }

    /// Workflow #357 DB-1 (register §1.65 TB3): check-config's notes of the tables of the sound
    /// roots: each refused table's problem, a `tables/` that cannot be listed, and one
    /// `standard_pack_table_column_expired` warning per expired column.
    pub fn table_notes(&self) -> Vec<Outcome> {
        let mut notes = Vec::new();
        for game in &self.games {
            notes.extend(game.tables_problem.iter().cloned());
            for table in game.tables.iter().flatten() {
                notes.extend(table.problem.iter().cloned());
                for column in table.expired_columns.iter().flatten() {
                    notes.push(
                        Outcome::new(HostCode::StandardPackTableColumnExpired)
                            .operation(HostLocation::StandardPackRead)
                            .game(game.game.as_str())
                            .path(&table.path)
                            .table_column(column.as_str()),
                    );
                }
            }
        }
        notes
    }
}

/// Workflow #357 DB-1 (register §1.65 TB3): the tables of the sound game root `directory` at
/// `now_unix_ms`, each refused one's problem located at `standard_pack_read`; a `tables/` that
/// cannot be listed lists none and is the second member.
fn inspect_tables(
    directory: &Path,
    game: &str,
    now_unix_ms: u64,
) -> (Vec<StandardPackTableReport>, Option<Outcome>) {
    match read_standard_pack_tables(directory, game) {
        Ok(files) => (
            files
                .iter()
                .map(|file| {
                    let mut report = StandardPackTableReport::of(file, now_unix_ms);
                    report.problem = report
                        .problem
                        .map(|problem| problem.operation(HostLocation::StandardPackRead));
                    report
                })
                .collect(),
            None,
        ),
        Err(problem) => (
            Vec::new(),
            Some(problem.operation(HostLocation::StandardPackRead)),
        ),
    }
}

/// Workflow #373 NAV-6: reads every game root below `root` as startup does, for check-config.
/// Workflow #357 DB-1: and the tables of each sound root, their column expiries judged at
/// `now_unix_ms`.
pub fn inspect_standard_packs(root: Option<&Path>, now_unix_ms: u64) -> StandardPacksReport {
    let Some(root) = root else {
        return StandardPacksReport {
            root: None,
            root_problem: None,
            games: Vec::new(),
        };
    };
    let games = match game_directories(root) {
        Ok(games) => games,
        Err(failure) => {
            return StandardPacksReport {
                root: Some(root.to_owned()),
                root_problem: Some(failure.outcome(None)),
                games: Vec::new(),
            };
        }
    };
    let games = games
        .into_iter()
        .filter_map(|(game, directory)| {
            let root_files = [
                STANDARD_PACK_BUNDLE_FILE,
                STANDARD_PACK_PAGES_FILE,
                STANDARD_PACK_INTERRUPTS_FILE,
                STANDARD_PACK_NAVIGATION_FILE,
                STANDARD_PACK_DISPLAY_LAYOUT_FILE,
            ]
            .into_iter()
            .filter(|file| directory.join(file).is_file())
            .collect::<Vec<_>>();
            match read_game_root(&directory, &game) {
                Ok(None) => None,
                Ok(Some(read)) => {
                    let (tables, tables_problem) =
                        inspect_tables(&read.directory, &game, now_unix_ms);
                    Some(StandardPackGameReport {
                        game,
                        bundle_version: Some(read.registry.bundle_version()),
                        pack_count: Some(read.registry.len()),
                        root_files,
                        problem: None,
                        tables: Some(tables),
                        tables_problem,
                    })
                }
                Err(failure) => Some(StandardPackGameReport {
                    problem: Some(failure.outcome(Some(&game))),
                    game,
                    bundle_version: None,
                    pack_count: None,
                    root_files,
                    tables: None,
                    tables_problem: None,
                }),
            }
        })
        .collect();
    StandardPacksReport {
        root: Some(root.to_owned()),
        root_problem: None,
        games,
    }
}

/// A package of the registry, where the run finds it.
#[derive(Debug, Clone)]
pub(super) struct RegisteredPack {
    pub(super) package_id: String,
    pub(super) path: PathBuf,
}

impl RegisteredPack {
    pub(super) fn of(root: &GameRoot, package_id: &str) -> Option<Self> {
        root.registry.get(package_id).map(|entry| Self {
            package_id: package_id.to_owned(),
            path: root.directory.join(&entry.directory),
        })
    }
}

/// Where the run goes after one interrupt's handler, for the run's server.
#[derive(Debug, Clone)]
enum RunThen {
    Resume,
    EndRun,
    /// The list's package of the run's server (`None` when it names none) and the first
    /// package it names.
    Run {
        pack: Option<RegisteredPack>,
        listed: String,
    },
}

/// One interrupt that applies to the run: its handler is a package of the run's server, or
/// (Workflow #463 INT-1) it names no handler and applies to the runs of every server.
#[derive(Debug, Clone)]
struct RunInterrupt {
    page: String,
    /// `None` for an entry without handlers (`then: end_run`, the shared parser's rule): its page
    /// ends the run at once, with nothing pressed and no layer.
    handler: Option<RegisteredPack>,
    then: RunThen,
    max_per_run: u8,
    /// Workflow #411 B43: the code that ends a run meeting the page once more than
    /// `max_per_run`, as its `limit_cause` says.
    limit_code: HostCode,
    /// UPD-1: the named result of a run this page ends (`then: end_run`), as its `result` says.
    result: Option<InterruptResult>,
}

/// What a run's preparation read of its game's standard-pack root, fixed for the whole run (§7):
/// its shared interrupt pages and navigation data (Workflow #373 NAV-6, NAV-5) and (Workflow #392
/// DA-2a, model 392 v1.2 §4.1) its game's display declaration. Nothing read is the default.
#[derive(Default)]
pub(super) struct RunStandardPack {
    pub(super) interrupts: Option<Box<RunInterrupts>>,
    pub(super) display_layout: Option<StandardPackDisplayLayout>,
    /// Workflow #522 C3: only when the game has no rule of its own. The first
    /// capture of the run resolves the factor, never a request by the Lab.
    pub(super) display_calibration: Option<Box<super::display_calibration::RunCalibration>>,
    /// Workflow #357 DB-2 (M-357a v1.1 §2.4, K4): the shared tables of the run's packages, read
    /// once in its preparation and kept to its end.
    pub(super) tables: RunTables,
}

/// Workflow #373 NAV-6: a run's shared interrupt pages, fixed at its preparation (§7), and what
/// the run has done with them; Workflow #373 NAV-5: and its navigation data, read with them.
pub(super) struct RunInterrupts {
    /// The run's package: a feature, handler or `then.run` package must have its game, server
    /// and resolution.
    identity: PackageIdentity,
    features: RegisteredPack,
    /// The ids of `pages.json`, which the feature package's pages must be exactly.
    pages: BTreeSet<String>,
    entries: Vec<RunInterrupt>,
    /// Workflow #373 NAV-5: shared with the run's navigation, which uses the same feature
    /// package (admitted once per run, §7).
    admitted_features: Option<Arc<PreparedContainedTask>>,
    admitted: BTreeMap<String, PreparedContainedTask>,
    counts: BTreeMap<String, u8>,
    total: u32,
    /// Layer packages whose effective configuration this run recorded (once each, §8.3), the
    /// navigation's layers (Workflow #373 NAV-5) included.
    pub(super) configured: BTreeSet<String>,
    /// Workflow #373 NAV-5: the run's navigation data, taken out when its entry gate navigates.
    pub(super) navigation: Option<RunNavigation>,
    /// Since 0.12.186: the game root's `unknown_screen` and what the run did by it; none without
    /// the member.
    pub(super) unknown_screen: Option<RunUnknownScreen>,
}

impl HostShared {
    /// Workflow #373 NAV-6 (§7): reads every game root once at startup and records each:
    /// `standard_pack_registered`, or the root's failure. A broken root never stops the Runtime;
    /// only a ledger failure does.
    pub(super) fn register_standard_packs_on_start(&self) -> RuntimeHostResult<()> {
        let Some(root) = self.standard_packs.root.clone() else {
            return Ok(());
        };
        let games = match game_directories(&root) {
            Ok(games) => games,
            Err(failure) => return self.record_standard_pack_read(failure.outcome(None)),
        };
        for (game, directory) in games {
            match read_game_root(&directory, &game) {
                Ok(None) => {}
                Ok(Some(read)) => {
                    self.note_standard_pack_registry(&game, &read.registry)?;
                    self.record_refused_standard_pack_tables(&game, &read.directory)?;
                }
                Err(failure) => self.record_standard_pack_read(failure.outcome(Some(&game)))?,
            }
        }
        Ok(())
    }

    /// Workflow #357 DB-1 (M-357a v1.1 §2.4; register §1.65 TB2): reads every table of the sound
    /// game root `directory` at startup only to report the refused ones, one
    /// `standard_pack_read` record each (`standard_pack_table_invalid` or
    /// `standard_pack_table_unreadable`, also for a `tables/` that cannot be listed). Nothing is
    /// kept; a refused table never fails its root or the start.
    fn record_refused_standard_pack_tables(
        &self,
        game: &str,
        directory: &Path,
    ) -> RuntimeHostResult<()> {
        let files = match read_standard_pack_tables(directory, game) {
            Ok(files) => files,
            Err(problem) => {
                return self
                    .record_standard_pack_read(problem.operation(HostLocation::StandardPackRead));
            }
        };
        for file in files {
            if let Err(problem) = file.read {
                self.record_standard_pack_read(problem.operation(HostLocation::StandardPackRead))?;
            }
        }
        Ok(())
    }

    /// Records `standard_pack_registered` when `registry` differs from the one last read for
    /// `game` (the first read included), its return-home packages included (Workflow #373
    /// NAV-3a), and remembers it (§4.3).
    fn note_standard_pack_registry(
        &self,
        game: &str,
        registry: &StandardPackRegistry,
    ) -> RuntimeHostResult<()> {
        let listed = registry.listed();
        let current = (listed.clone(), registry.return_home_packages().clone());
        let (previous, _) = {
            let mut registered = lock(
                &self.standard_packs.registered,
                HostLocation::StandardPackRegister,
            )?;
            if registered.get(game) == Some(&current) {
                return Ok(());
            }
            registered.insert(game.to_owned(), current)
        }
        .unwrap_or_default();
        let ids = |set: &BTreeSet<(String, String)>| {
            set.iter()
                .map(|(package_id, _)| package_id.clone())
                .collect::<BTreeSet<_>>()
        };
        let (now, before) = (ids(&listed), ids(&previous));
        let outcome = Outcome::new(HostCode::StandardPackRegistered)
            .operation(HostLocation::StandardPackRegister)
            .game(game)
            .count(registry.len());
        let added = now.difference(&before).cloned().collect::<Vec<_>>();
        let removed = before.difference(&now).cloned().collect::<Vec<_>>();
        let outcome = if added.is_empty() {
            outcome
        } else {
            outcome.added_package_ids(added)
        };
        let outcome = if removed.is_empty() {
            outcome
        } else {
            outcome.removed_package_ids(removed)
        };
        self.record_standard_pack_read(outcome)
    }

    /// A `runtime.lifecycle_observed` `standard_pack_read` record carrying `outcome` (§8.4).
    /// Workflow #515 CATALOG-LOUD: the record's severity is the category of `outcome`
    /// (`actingcommand_contract::record_severity`: a producer chooses only whether a record is a
    /// debug record).
    pub(super) fn record_standard_pack_read(&self, outcome: Outcome) -> RuntimeHostResult<()> {
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::StandardPackRead { outcome },
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }

    /// Workflow #373 NAV-3a (M-373 §4.3, §7): the registry of `game`, read now, when a run
    /// resolves a prerequisite package or a return-home package with it; a registry that changed
    /// since it was last read is recorded (`standard_pack_registered`). A broken game root
    /// refuses the run with the root's code, as a preparation refusal (no task record).
    pub(super) fn read_game_registry(&self, game: &str) -> Result<GameRegistry, RequestFailure> {
        let registry = self.peek_game_registry(game)?;
        if let GameRegistry::Read { registry, .. } = &registry {
            self.note_standard_pack_registry(game, registry)
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        Ok(registry)
    }

    /// [`Self::read_game_registry`] without the record of a changed registry, for a replay that
    /// checks the layers its run recorded.
    pub(super) fn peek_game_registry(&self, game: &str) -> Result<GameRegistry, RequestFailure> {
        let Some(root) = &self.standard_packs.root else {
            return Ok(GameRegistry::RootUnset);
        };
        match read_game_root(&root.join(game), game) {
            Ok(None) => Ok(GameRegistry::GameRootMissing),
            Ok(Some(read)) => Ok(GameRegistry::Read {
                directory: read.directory,
                registry: read.registry,
            }),
            Err(failure) => Err(failure.refusal(game)),
        }
    }

    /// Realtime S2 (`realtime.rs`; contracts/package-reference.md, "Standard package root"): the
    /// game root of `game` as a realtime declaration reads it, now, recording nothing: its registry
    /// as [`Self::peek_game_registry`] reads it (a broken root refuses with the root's code) and
    /// the bytes of its `realtime.json`, read through the file's bound
    /// ([`MAX_STANDARD_PACK_REALTIME_BYTES`]) and one byte more; a file that cannot be read refuses
    /// with `standard_pack_root_unreadable`.
    pub(super) fn read_game_realtime(&self, game: &str) -> Result<GameRealtime, RequestFailure> {
        let GameRegistry::Read {
            directory,
            registry,
        } = self.peek_game_registry(game)?
        else {
            return Ok(GameRealtime::Absent { path: None });
        };
        let path = directory.join(STANDARD_PACK_REALTIME_FILE);
        match read_bounded_root_file(&path, MAX_STANDARD_PACK_REALTIME_BYTES) {
            Ok(Some(bytes)) => Ok(GameRealtime::Read {
                path,
                directory,
                registry,
                bytes,
            }),
            Ok(None) => Ok(GameRealtime::Absent { path: Some(path) }),
            Err(failure) => Err(failure.refusal(game)),
        }
    }

    /// Workflow #373 NAV-6 (§7): the shared interrupt pages of a run of `prepared`, read in its
    /// preparation. None (nothing read, nothing recorded) without a root, without the game's
    /// directory, or when the game root holds no `interrupts.json` (Workflow #373 NAV-5: and no
    /// `navigation.json`; Workflow #392 DA-4: and no `display-layout.json`); also when the root
    /// names no feature package for the run's server, or neither a handler for it (Workflow #463
    /// INT-1: nor an entry without handlers, which applies to every server) nor navigation data
    /// the run's package can use (since 0.12.186: nor an `unknown_screen`). A broken root refuses
    /// the run. Workflow #392 DA-4 (model
    /// 392 v1.2 §4.1): a root that holds `display-layout.json` is read so, once, and a broken
    /// declaration refuses the run before any lease; a declaration replaced in place is read by
    /// the next run. Workflow #392 DA-2a: the declaration read is the run's
    /// ([`RunStandardPack::display_layout`]), whether or not interrupts apply.
    ///
    /// Workflow #392 DA-2b-B fix round 1 (review item 1): the one place a run's display declaration
    /// is settled, for every way a run of the instance `instance_alias` is prepared (a direct run,
    /// a scheduled run, a host-started package, a ladder's comparison of a frame with its entry):
    /// the game root's own, else the instance's rule in effect ([`Self::settle_display`]).
    /// Workflow #392 DA-2b-C1: the rule is settled by [`Self::settle_display`], which a Lab
    /// request settles its rule by too ([`Self::lab_display_layout`]).
    ///
    /// Workflow #522 C3: keep the instance's calibrated rule for the first capture.
    pub(super) fn prepare_run_interrupts(
        &self,
        instance_alias: &str,
        prepared: &PreparedContainedTask,
    ) -> Result<RunStandardPack, RequestFailure> {
        let mut standard_pack = self.read_run_interrupts(prepared)?;
        match self.settle_display(
            instance_alias,
            prepared.game(),
            standard_pack.display_layout.take(),
        )? {
            SettledDisplay::Layout(layout) => standard_pack.display_layout = layout,
            SettledDisplay::Calibrated(rule) => {
                standard_pack.display_calibration = Some(Box::new(
                    super::display_calibration::RunCalibration::new(rule),
                ));
            }
        }
        Ok(standard_pack)
    }

    /// The game root and calibration file are needed only on a calibrated run, including a
    /// root that declares neither interrupts nor navigation. Use the standard bounded readers.
    pub(super) fn calibration_declaration(
        &self,
        game: &str,
        server: &str,
    ) -> Result<Option<super::display_calibration::Declaration>, RequestFailure> {
        use actingcommand_contract::{
            MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES, STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
        };
        let Some(root) = self.standard_packs.root() else {
            return Ok(None);
        };
        let directory = root.join(game);
        let path = directory.join(STANDARD_PACK_DISPLAY_CALIBRATION_FILE);
        let Some(bytes) =
            read_bounded_root_file(&path, MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES)
                .map_err(|failure| failure.refusal(game))?
        else {
            return Ok(None);
        };
        let Some(root) =
            read_game_root(&directory, game).map_err(|failure| failure.refusal(game))?
        else {
            return Ok(None);
        };
        let Some(pages) = &root.pages else {
            return Ok(None);
        };
        let Some(features) = root
            .registry
            .for_server(&pages.features, server)
            .and_then(|package_id| RegisteredPack::of(&root, package_id))
        else {
            return Ok(None);
        };
        Ok(Some(super::display_calibration::Declaration {
            path,
            bytes,
            pages: pages.clone(),
            features,
        }))
    }

    /// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): what one of the Lab's
    /// requests the Runtime serves (an `observe --capture`, a Lab operation) of a package of `game`
    /// on the instance `instance_alias` maps its frames by, settled now: the rule a run's is
    /// ([`Self::settle_display`]: the game's own declaration, else the instance's rule in
    /// effect, else none) and, fix round 1 (review item 2), the safe insets its frames take under it
    /// ([`Self::lab_safe_insets`]). Fix round 1 (review item 3): of the game root it reads only the
    /// declaration ([`Self::game_display_layout`]), so the root's other files, broken or not, change
    /// nothing, and it records nothing (no `standard_pack_registered`, whatever the root's
    /// registry). A declaration that cannot be read or is not one refuses the request with the
    /// root's code for it, as it refuses a run. Workflow #522 S5: an instance that declares a
    /// device model under a rule on the safe area takes its insets frame by frame
    /// ([`LabDisplay::by_frame`]).
    ///
    /// Workflow #522 (section 15): an instance whose rule is `calibrated` takes the factor stored
    /// for each frame's shape, frame by frame too. What its rows are found by is read here, by
    /// `deadline`: the calibration of the game root and the feature package of `server`, the
    /// package's, for its base `base`. Where they give nothing a row can be found by, the request
    /// is refused `calibration_missing` with that cause before anything is captured; a game root
    /// that cannot be read refuses it with the root's code, as it refuses a run.
    pub(super) fn lab_display_layout(
        &self,
        instance_alias: &str,
        (game, server): (&str, Option<&str>),
        base: (u32, u32),
        deadline: Instant,
    ) -> RuntimeHostResult<LabDisplay> {
        let game_layout = self
            .game_display_layout(game)
            .map_err(|failure| failure.request_error(game))?;
        let layout = match self.settle_display(instance_alias, game, game_layout)? {
            SettledDisplay::Layout(layout) => layout,
            SettledDisplay::Calibrated(rule) => {
                let stored = self
                    .stored_calibration(instance_alias, (game, server), base, None, rule, deadline)?
                    .map_err(|cause| display_calibration_missing(None, Some(cause)))?;
                return Ok(LabDisplay {
                    layout: None,
                    safe_insets: None,
                    by_frame: LabByFrame::Calibrated(stored),
                });
            }
        };
        let (safe_insets, by_frame) = self.lab_safe_insets(instance_alias, layout.as_ref())?;
        Ok(LabDisplay {
            layout,
            safe_insets,
            by_frame,
        })
    }

    /// Workflow #522 S5 and section 15: the rule and the insets a frame of `size` (width, height)
    /// that a Lab request of the instance `instance_id` captured, with its producer's `geometry`,
    /// maps under, by what the request's admission left to the frame (`by_frame`); `layout` is the
    /// rule the admission gave. `None` where it left nothing. The outer error is the host's own; the
    /// inner one refuses the frame.
    pub(super) fn lab_frame_rule(
        &self,
        instance_id: InstanceId,
        by_frame: &LabByFrame,
        layout: Option<&StandardPackDisplayLayout>,
        size: (u32, u32),
        geometry: &actingcommand_contract::CaptureGeometryObservation,
    ) -> RuntimeHostResult<Result<Option<LabFrameRule>, RuntimeHostError>> {
        Ok(match by_frame {
            LabByFrame::Settled => Ok(None),
            LabByFrame::SafeInsets => self
                .lab_frame_safe_insets(instance_id, layout, size, geometry)?
                .map(|safe_insets| {
                    Some(LabFrameRule {
                        layout: layout.cloned(),
                        safe_insets,
                    })
                }),
            LabByFrame::Calibrated(stored) => self
                .stored_frame_rule(instance_id, stored, size, geometry)?
                .map(Some),
        })
    }

    /// Workflow #392 (`runtime-client` 22; `contracts/display-adapter.md` section 11, "The rule in
    /// effect"): `DisplayRuleView`, how the Runtime's own frame gate judges a frame of `frame` size
    /// (width, height) on the instance `instance_alias` for a package of `game` whose base is
    /// `base`. The rule is settled as a Lab request's is ([`Self::settle_display`] over the
    /// game root's own declaration, [`Self::game_display_layout`]), and where it came from is
    /// answered. The coordinator's rulings of 12-05: the frame's insets are those a Lab request's
    /// frame of the instance takes ([`Self::lab_safe_insets`], read from the configuration alone:
    /// an emulator that declares no device model 0, a handset that declares none or an instance
    /// that declares a model none, whose forms only a device's frame names by its rotation). A
    /// request that names no base takes the coordinate space of the packages of `game` the task
    /// package registry holds as admitted (`PackAdmission::coordinate_spaces`, under that
    /// registry's lock alone; it admits nothing and waits for nothing): one is the base; none is
    /// answered `display_map_unresolved` with `base_undeclared`, several with `base_not_unique`
    /// (at stage `display_map_build`, with the frame's size). Item 19: an instance that declares a
    /// device model under a rule on the safe area takes the insets its declaration gives a frame of
    /// that size at `rotation` ([`Self::frame_safe_insets`], the function and the arguments a run's
    /// frame takes them by), or that declaration's refusal; without a known rotation (none, or
    /// `not_provided_by_source`) it is answered `rotation_unknown` (Workflow #522 S5b: unless the
    /// instance is not a handset and its declaration has exactly one form of that size, whose
    /// insets it takes). The frame's map is
    /// the frame gate's own (`lab_display_map_under`), of a frame that shows itself; the answer is
    /// the map's kind, or (item 18) the gate's refusal itself, the outcome it gives. Workflow #522
    /// (section 15): under an instance's rule by `calibrated` the factor is the one stored for the
    /// frame's size, the stated rotation and those insets ([`Self::viewed_calibration`], which
    /// reads the feature package of the instance's server); without one, `calibration_missing`. It
    /// touches no device, reads no other package and records nothing. An alias no instance has is Denied
    /// `instance_unknown`; a game root's `display-layout.json` that cannot be read or is not one,
    /// the root's code, as a Lab request is refused. Since 0.12.198 (`runtime-client` 45): with
    /// `frame_id` in place of a rotation, the rotation is the one the frame of that identity and size
    /// recorded as it was observed ([`Self::observed_frame_rotation`]), which the answer says
    /// (`frame_rotation`); of a frame not held it says none, and the rotation stays unknown. How a
    /// rotation decides is as before: the frame's own, never the display's now.
    pub(super) fn display_rule_view(
        &self,
        instance_alias: &str,
        game: &str,
        frame: (u32, u32),
        base: Option<(u32, u32)>,
        rotation: Option<actingcommand_contract::CaptureRotationObservation>,
        frame_id: Option<FrameId>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let frame_rotation = match frame_id {
            Some(frame_id) => self
                .observed_frame_rotation(instance_alias, frame_id, frame)
                .map_err(super::planning::planning_request_failure)?,
            None => None,
        };
        let rotation = rotation
            .or(frame_rotation)
            .and_then(|observed| match observed {
                actingcommand_contract::CaptureRotationObservation::Observed {
                    rotation, ..
                } => Some(rotation),
                actingcommand_contract::CaptureRotationObservation::NotProvidedBySource => None,
            });
        self.display_rule_view_read(instance_alias, game, frame, base, rotation)
            .map(|view| OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::DisplayRuleViewed {
                    view: actingcommand_contract::DisplayRuleView {
                        frame_rotation,
                        ..view
                    },
                },
                failure_outcome: None,
            })
            .map_err(super::planning::planning_request_failure)
    }

    /// [`Self::display_rule_view`]'s answer, `rotation` the display's rotation when known.
    fn display_rule_view_read(
        &self,
        instance_alias: &str,
        game: &str,
        frame: (u32, u32),
        base: Option<(u32, u32)>,
        rotation: Option<actingcommand_contract::CaptureRotation>,
    ) -> RuntimeHostResult<actingcommand_contract::DisplayRuleView> {
        let known = lock(
            &self.registered_instances,
            HostLocation::ResolveRuntimeInstance,
        )?
        .values()
        .any(|registered| registered.instance_alias == instance_alias);
        if !known {
            return Err(RuntimeHostError::request(
                RuntimeErrorCode::InstanceUnknown,
                HostLocation::ResolveRuntimeInstance,
                RuntimeErrorCode::InstanceUnknown,
            ));
        }
        let game_layout = self
            .game_display_layout(game)
            .map_err(|failure| failure.request_error(game))?;
        let declared_by_game = game_layout.is_some();
        // A calibrated rule names what it measures on; its factor is looked up below, once the
        // base and the insets a rule that gives its factor would take are known.
        let (layout, calibrated) = match self.settle_display(instance_alias, game, game_layout)? {
            SettledDisplay::Layout(layout) => (layout, None),
            SettledDisplay::Calibrated(rule) => (
                Some(super::display_calibration::unmeasured(game, rule)),
                Some(rule),
            ),
        };
        let rule_source = match (&layout, declared_by_game) {
            (None, _) => actingcommand_contract::DisplayRuleSource::None,
            (Some(_), true) => actingcommand_contract::DisplayRuleSource::GameRoot,
            (Some(_), false) => actingcommand_contract::DisplayRuleSource::Instance,
        };
        let base = match base {
            Some(base) => base,
            None => {
                let spaces = self.pack_admission.coordinate_spaces(game)?;
                let mut known = spaces.iter();
                match (known.next(), known.next()) {
                    (Some(base), None) => *base,
                    (None, _) => {
                        return Ok(base_unresolved(
                            rule_source,
                            actingcommand_display_adapter::DisplayProblem::BaseUndeclared,
                            frame,
                        ));
                    }
                    (Some(_), Some(_)) => {
                        return Ok(base_unresolved(
                            rule_source,
                            actingcommand_display_adapter::DisplayProblem::BaseNotUnique,
                            frame,
                        ));
                    }
                }
            }
        };
        // Item 19: the insets a run's frame of this size at `rotation` takes, or why it takes none.
        let safe_insets = match self.frame_safe_insets(
            instance_alias,
            layout.as_ref(),
            Some((frame, rotation)),
        )? {
            FrameSafeInsets::Taken(insets) => insets,
            FrameSafeInsets::RotationUnknown => {
                return Ok(base_unresolved(
                    rule_source,
                    actingcommand_display_adapter::DisplayProblem::RotationUnknown,
                    frame,
                ));
            }
            FrameSafeInsets::Refused(outcome) => {
                return Ok(actingcommand_contract::DisplayRuleView {
                    rule_source,
                    map_kind: None,
                    unresolved: Some(outcome),
                    frame_rotation: None,
                });
            }
        };
        let layout = match calibrated {
            // With no insets for its anchors the gate below refuses the rule whatever its factor.
            Some(rule)
                if rule.anchor_area == actingcommand_contract::DisplayArea::SafeArea
                    && safe_insets.is_none() =>
            {
                layout
            }
            Some(rule) => match self.viewed_calibration(
                instance_alias,
                (game, base),
                rule,
                frame,
                (rotation, safe_insets),
            )? {
                Ok(found) => Some(found),
                Err(cause) => {
                    let mut view = base_unresolved(
                        rule_source,
                        actingcommand_display_adapter::DisplayProblem::CalibrationMissing,
                        frame,
                    );
                    if let Some(cause) = cause {
                        view.unresolved = view.unresolved.map(|missing| missing.caused_by(cause));
                    }
                    return Ok(view);
                }
            },
            None => layout,
        };
        Ok(
            match actingcommand_execution_kernel::lab_display_map_under(
                base,
                frame,
                layout.as_ref(),
                safe_insets,
            ) {
                Ok(map) => actingcommand_contract::DisplayRuleView {
                    rule_source,
                    map_kind: Some(map.kind()),
                    unresolved: None,
                    frame_rotation: None,
                },
                // The coordinator's rulings of 12-05 (item 18): the gate's refusal itself, the
                // outcome it gives (`display_map_unresolved` with its `display_problem`, `stage`
                // and the frame's and the base's sizes).
                Err(refusal) => actingcommand_contract::DisplayRuleView {
                    rule_source,
                    map_kind: None,
                    unresolved: Some(refusal.outcome()),
                    frame_rotation: None,
                },
            },
        )
    }

    /// Workflow #392 DA-2b-C1 fix round 1 (review item 3): the game root's own display declaration
    /// alone, `<root>/<game>/display-layout.json`, checked as the root reader checks it
    /// (`parse_standard_pack_display_layout`): none without a root or without the file (the game
    /// declares none); the file's failure when it cannot be read (`standard_pack_root_unreadable`)
    /// or is not a declaration of the game (`standard_pack_root_invalid`). No other file of the
    /// root is read.
    fn game_display_layout(
        &self,
        game: &str,
    ) -> Result<Option<StandardPackDisplayLayout>, RootFailure> {
        let Some(root) = &self.standard_packs.root else {
            return Ok(None);
        };
        let path = root.join(game).join(STANDARD_PACK_DISPLAY_LAYOUT_FILE);
        let Some(bytes) = read_root_file(&path)? else {
            return Ok(None);
        };
        actingcommand_contract::parse_standard_pack_display_layout(&bytes, Some(game))
            .map(Some)
            .map_err(|issue| RootFailure::Invalid { path, issue })
    }

    /// Workflow #392 DA-2b-C1 fix round 1 (review item 2; `contracts/display-adapter.md` sections 9
    /// and 11): the safe area's insets a Lab request's frames, read back from their pictures, take
    /// under `layout`, from the source a run's frames of the instance `instance_alias` take theirs
    /// from (`RuntimeContainedTask::declare_safe_area`): none unless `layout` measures its scale or
    /// its anchors on the safe area. Under such a rule an instance that declares no device model
    /// (`instance.<id>.display_safe_area.model`) takes an emulator's 0, and a handset none (the
    /// frame gate then refuses the rule, `display_map_unresolved` (`safe_area_unavailable`)).
    /// Workflow #522 S5 (it replaces the refusal of an instance that declares a model): one that
    /// declares a model takes none before a frame, and the second member says so
    /// ([`LabByFrame::SafeInsets`]): its declaration gives insets by the display's size and
    /// rotation, which each frame the request captures records, so each takes its own
    /// ([`Self::lab_frame_safe_insets`]).
    fn lab_safe_insets(
        &self,
        instance_alias: &str,
        layout: Option<&StandardPackDisplayLayout>,
    ) -> RuntimeHostResult<(Option<actingcommand_contract::CaptureInsets>, LabByFrame)> {
        Ok(
            match self.frame_safe_insets(instance_alias, layout, None)? {
                FrameSafeInsets::Taken(insets) => (insets, LabByFrame::Settled),
                FrameSafeInsets::RotationUnknown => (None, LabByFrame::SafeInsets),
                FrameSafeInsets::Refused(_) => (None, LabByFrame::Settled),
            },
        )
    }

    /// Workflow #522 S5 (`contracts/display-adapter.md` sections 9.3 and 11): the safe area's
    /// insets a frame of `frame` size (width, height) that a Lab request of the instance
    /// `instance_id` captured takes under `layout`, when the instance declares a device model
    /// ([`LabDisplay::by_frame`]), as a run's frame takes them
    /// (`RuntimeContainedTask::declare_safe_area`): the model in effect now, and the insets its
    /// declaration file gives the logical display and the rotation the frame's producer recorded
    /// (`geometry`), read through the host's declared safe areas as a run's frame reads them. The
    /// outer error is the host's own (a lock, the configuration, the clock); the inner one is the
    /// declaration's refusal of the frame, the run's (`display_map_unresolved` with its
    /// `safe_area_*` word at `display_map_build` and the frame's size; Workflow #522 S5b: a source
    /// that records no rotation takes the model's one form of its display size, never one of two or
    /// more). A frame whose producer recorded no geometry, or whose size is not
    /// its logical display's (a cropped or a turned frame, which a frame read back from its picture
    /// cannot show as its display), takes none, and the frame gate refuses it
    /// `safe_area_unavailable` as before. A rule that measures nothing on the safe area takes none;
    /// an instance that no longer declares a model takes what one that declares none takes (an
    /// emulator 0, a handset none). Nothing is recorded and no device is asked.
    pub(super) fn lab_frame_safe_insets(
        &self,
        instance_id: InstanceId,
        layout: Option<&StandardPackDisplayLayout>,
        (width, height): (u32, u32),
        geometry: &actingcommand_contract::CaptureGeometryObservation,
    ) -> RuntimeHostResult<Result<Option<actingcommand_contract::CaptureInsets>, RuntimeHostError>>
    {
        let safe_area = actingcommand_contract::DisplayArea::SafeArea;
        if !layout
            .is_some_and(|layout| layout.scale.area == safe_area || layout.anchor_area == safe_area)
        {
            return Ok(Ok(None));
        }
        let settings = self.display_safe_area_settings(instance_id)?;
        let Some(model) = settings.model.as_deref() else {
            let handset = lock(
                &self.registered_instances,
                HostLocation::ReadPreparationInstance,
            )?
            .get(&instance_id)
            .is_some_and(|instance| {
                instance
                    .bound_adb_endpoint()
                    .and_then(actingcommand_execution_kernel::ResolvedAdbEndpoint::handset)
                    .is_some()
            });
            return Ok(Ok(
                (!handset).then_some(crate::display_safe_area::EMULATOR_INSETS)
            ));
        };
        let actingcommand_contract::CaptureGeometryObservation::Observed(geometry) = geometry
        else {
            return Ok(Ok(None));
        };
        if actingcommand_contract::CaptureExtent::new(width, height)
            != Some(geometry.logical_display_extent)
        {
            return Ok(Ok(None));
        }
        let rotation = match geometry.rotation {
            actingcommand_contract::CaptureRotationObservation::Observed { rotation, .. } => {
                Some(rotation)
            }
            actingcommand_contract::CaptureRotationObservation::NotProvidedBySource => None,
        };
        let now_ms = self.monotonic_ms()?;
        let insets = lock(&self.display_safe_area, HostLocation::ObserveTaskGeometry)?.insets(
            &settings.directory,
            now_ms,
            settings.check_interval_ms,
            model,
            geometry.logical_display_extent,
            rotation,
        );
        Ok(insets.map(Some).map_err(|refusal| {
            super::contained_task::safe_area_refusal(refusal, &settings.model_key, width, height)
        }))
    }

    /// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05, item 19): what a
    /// frame of the instance `instance_alias` takes of the safe area under `layout`, by the source
    /// and the function a run's frame takes it by (`RuntimeContainedTask::declare_safe_area`):
    /// nothing unless `layout` measures its scale or its anchors on the safe area; an emulator that
    /// declares no device model 0, a handset that declares none nothing; an instance that declares
    /// a model the insets its declaration file gives the frame's display at its rotation, `at`'s
    /// frame size (a frame that shows itself: its display is its own size) and rotation, read
    /// through the host's declared safe areas as a run's frame reads them, or that declaration's
    /// refusal as a run's frame is refused (`display_map_unresolved` with its `safe_area_*` word at
    /// `display_map_build` and the frame's size). Without `at` such an instance's frame cannot be
    /// given insets: [`FrameSafeInsets::RotationUnknown`]. Workflow #522 S5b: with no rotation in
    /// `at` an instance that is not a handset takes what a run's frame from a source that records
    /// no rotation takes, the model's one form of that display size; where the declaration gives
    /// none so (two or more forms of the size, none, or its refusal of the model), and for a
    /// handset (the coordinator's ruling), [`FrameSafeInsets::RotationUnknown`] as before. Nothing
    /// is recorded and no device is asked.
    fn frame_safe_insets(
        &self,
        instance_alias: &str,
        layout: Option<&StandardPackDisplayLayout>,
        at: Option<((u32, u32), Option<actingcommand_contract::CaptureRotation>)>,
    ) -> RuntimeHostResult<FrameSafeInsets> {
        let safe_area = actingcommand_contract::DisplayArea::SafeArea;
        if !layout
            .is_some_and(|layout| layout.scale.area == safe_area || layout.anchor_area == safe_area)
        {
            return Ok(FrameSafeInsets::Taken(None));
        }
        let registered = lock(
            &self.registered_instances,
            HostLocation::ReadPreparationInstance,
        )?
        .values()
        .find(|instance| instance.instance_alias == instance_alias)
        .map(|instance| {
            let handset = instance
                .bound_adb_endpoint()
                .and_then(actingcommand_execution_kernel::ResolvedAdbEndpoint::handset)
                .is_some();
            (instance.instance_id, handset)
        });
        let Some((instance_id, handset)) = registered else {
            return Ok(FrameSafeInsets::Taken(None));
        };
        let settings = self.display_safe_area_settings(instance_id)?;
        let Some(model) = settings.model.as_deref() else {
            return Ok(FrameSafeInsets::Taken(
                (!handset).then_some(crate::display_safe_area::EMULATOR_INSETS),
            ));
        };
        let Some(((width, height), rotation)) = at else {
            return Ok(FrameSafeInsets::RotationUnknown);
        };
        // Workflow #522 S5b (the coordinator's ruling): only an emulator's display keeps one
        // orientation; a handset turned either way shows the same size with its insets on other
        // sides, so without a rotation it is answered as before.
        if rotation.is_none() && handset {
            return Ok(FrameSafeInsets::RotationUnknown);
        }
        let Some(display) = actingcommand_contract::CaptureExtent::new(width, height) else {
            return Ok(match rotation {
                Some(_) => FrameSafeInsets::Taken(None),
                None => FrameSafeInsets::RotationUnknown,
            });
        };
        let now_ms = self.monotonic_ms()?;
        let insets = lock(&self.display_safe_area, HostLocation::ObserveTaskGeometry)?.insets(
            &settings.directory,
            now_ms,
            settings.check_interval_ms,
            model,
            display,
            rotation,
        );
        Ok(match insets {
            Ok(insets) => FrameSafeInsets::Taken(Some(insets)),
            // Workflow #522 S5b: without a rotation the declaration gives only its one form of
            // the frame's size; any other answer of it is `rotation_unknown`, as before.
            Err(_) if rotation.is_none() => FrameSafeInsets::RotationUnknown,
            Err(refusal) => FrameSafeInsets::Refused(
                super::contained_task::safe_area_refusal(
                    refusal,
                    &settings.model_key,
                    width,
                    height,
                )
                .outcome(),
            ),
        })
    }

    /// What [`Self::prepare_run_interrupts`] reads of the game's standard-pack root, before the
    /// instance's display rule is settled.
    fn read_run_interrupts(
        &self,
        prepared: &PreparedContainedTask,
    ) -> Result<RunStandardPack, RequestFailure> {
        let Some(root) = &self.standard_packs.root else {
            return Ok(RunStandardPack::default());
        };
        let game = prepared.game();
        let directory = root.join(game);
        let mut marked = false;
        for file in [
            STANDARD_PACK_INTERRUPTS_FILE,
            STANDARD_PACK_NAVIGATION_FILE,
            STANDARD_PACK_DISPLAY_LAYOUT_FILE,
        ] {
            let marker = directory.join(file);
            match fs::symlink_metadata(&marker) {
                Ok(_) => marked = true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(RootFailure::Unreadable {
                        path: marker,
                        error,
                        op: IoOp::Metadata,
                    }
                    .refusal(game));
                }
            }
        }
        if !marked {
            return Ok(RunStandardPack::default());
        }
        let read = match read_game_root(&directory, game) {
            Ok(Some(read)) => read,
            Ok(None) => return Ok(RunStandardPack::default()),
            Err(failure) => return Err(failure.refusal(game)),
        };
        self.note_standard_pack_registry(game, &read.registry)
            .map_err(RequestFailure::poison_without_terminal)?;
        let declared = |interrupts: Option<Box<RunInterrupts>>| RunStandardPack {
            interrupts,
            display_layout: read.display_layout.clone(),
            display_calibration: None,
            tables: RunTables::default(),
        };
        let Some(pages) = &read.pages else {
            return Ok(declared(None));
        };
        let server = prepared.server();
        let for_server = |packages: &[String]| {
            read.registry
                .for_server(packages, server)
                .and_then(|package_id| RegisteredPack::of(&read, package_id))
        };
        let Some(features) = for_server(&pages.features) else {
            return Ok(declared(None));
        };
        let entries = read
            .interrupts
            .as_ref()
            .map_or(&[][..], |interrupts| interrupts.interrupts.as_slice())
            .iter()
            .filter_map(|interrupt| {
                // Workflow #463 INT-1: an entry that names no handler has no server to pick it
                // by, so it applies to the run whatever its server; one with handlers applies
                // only through its handler of the run's server, as before.
                let handler = if interrupt.handlers.is_empty() {
                    None
                } else {
                    Some(for_server(&interrupt.handlers)?)
                };
                let then = match &interrupt.then {
                    actingcommand_contract::InterruptThen::Resume => RunThen::Resume,
                    actingcommand_contract::InterruptThen::EndRun => RunThen::EndRun,
                    actingcommand_contract::InterruptThen::Run(packages) => RunThen::Run {
                        pack: for_server(packages),
                        listed: packages.first().cloned().unwrap_or_default(),
                    },
                };
                // Workflow #411 B43: the data, not the Runtime, says a page at its limit is an
                // environment problem.
                let limit_code = match interrupt.limit_cause {
                    Some(InterruptLimitCause::Environment) => {
                        HostCode::ContainedTaskInterruptEnvironmentLimitReached
                    }
                    Some(InterruptLimitCause::PackLogic) | None => {
                        HostCode::ContainedTaskInterruptLimitReached
                    }
                };
                Some(RunInterrupt {
                    page: interrupt.page.clone(),
                    handler,
                    then,
                    max_per_run: interrupt.max_per_run,
                    limit_code,
                    result: interrupt.result,
                })
            })
            .collect::<Vec<_>>();
        // Workflow #373 NAV-5 (§3.5, §4.4): the run's server's edges and recovery chain, when the
        // run's package has a page entry.
        let navigation = read
            .navigation
            .as_ref()
            .and_then(|navigation| run_navigation(&read, pages, navigation, prepared));
        // The coordinator's rulings of 12-25 on the unknown screen, items 1 and 4: what a run on
        // its way to the home page may do on a screen no page is recognised on, with the packages
        // that lead there by the bundle's own declaration.
        let unknown_screen = read
            .interrupts
            .as_ref()
            .and_then(|interrupts| interrupts.unknown_screen.clone())
            .map(|unknown| RunUnknownScreen::new(unknown, read.registry.way_home_packages(server)));
        if entries.is_empty() && navigation.is_none() && unknown_screen.is_none() {
            return Ok(declared(None));
        }
        Ok(declared(Some(Box::new(RunInterrupts {
            identity: PackageIdentity::of(prepared),
            features,
            pages: pages.pages.iter().map(|page| page.id.clone()).collect(),
            entries,
            admitted_features: None,
            admitted: BTreeMap::new(),
            counts: BTreeMap::new(),
            total: 0,
            configured: BTreeSet::new(),
            navigation,
            unknown_screen,
        }))))
    }

    /// Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 2; `contracts/runtime-config.md`,
    /// "An instance's display layout"): the display declaration a run of `game` on the instance
    /// `instance_alias` maps its frames under, read once in its preparation. A game root's own
    /// `display-layout.json` (`game_layout`, read with the root) decides; without one the
    /// instance's rule in effect (`instance.<id>.display_layout.*`), when it declares one, is the
    /// run's declaration: its `scale` and `anchor_area` as written, the game the run's, and no
    /// nearest correction (`radius_px` 0), which no map reads. Neither: none, as before. Fix round
    /// 1 (review item 1): every run entry of an instance takes the same declaration
    /// ([`Self::prepare_run_interrupts`]); Workflow #392 DA-2b-C1: and so do the Lab's requests
    /// ([`Self::lab_display_layout`]) and `DisplayRuleView`.
    /// Workflow #522 S1: an instance's rule by `factor` carries its factor in the declaration
    /// (`InstanceDisplayRule::layout`), which the frame gate and the run's records take as it is.
    /// Workflow #522 C2b: or the instance's rule by `calibrated`, whose factor each caller resolves
    /// for its frame: a run measures or reads it, every other entry only reads it.
    fn settle_display(
        &self,
        instance_alias: &str,
        game: &str,
        game_layout: Option<StandardPackDisplayLayout>,
    ) -> RuntimeHostResult<SettledDisplay> {
        if game_layout.is_some() {
            return Ok(SettledDisplay::Layout(game_layout));
        }
        Ok(match self.display_layout_setting(instance_alias)? {
            None => SettledDisplay::Layout(None),
            Some(actingcommand_runtime_config::InstanceDisplaySetting::Rule(rule)) => {
                SettledDisplay::Layout(Some(rule.layout(game)))
            }
            Some(actingcommand_runtime_config::InstanceDisplaySetting::Calibrated(rule)) => {
                SettledDisplay::Calibrated(rule)
            }
        })
    }

    /// [`Self::prepare_run_interrupts`] with the tables of the run's own package (Workflow #357
    /// DB-2): what a run's preparation reads of its standard-pack root, its tables included, and
    /// (Workflow #392 DA-2b-B fix round 1) the display declaration a run of the instance
    /// `instance_alias` maps under.
    pub(super) fn prepare_run_standard_pack(
        &self,
        instance_alias: &str,
        prepared: &PreparedContainedTask,
    ) -> Result<RunStandardPack, RequestFailure> {
        let mut standard_pack = self.prepare_run_interrupts(instance_alias, prepared)?;
        self.bind_run_tables(prepared, &mut standard_pack.tables)?;
        Ok(standard_pack)
    }

    /// Workflow #357 DB-2 (M-357a v1.1 §2.4, §3.5 K1, K2; #419): the tables `package` declares,
    /// read once for the run and checked against its documents. Any failure refuses this one run,
    /// before any lease and any task record: the receipt is `denied` with `package_invalid` and
    /// the failure's own code, and nothing else stops: not the root, not the Runtime, not another
    /// instance. A package that declares no table reads nothing here. Register §1.244: each table
    /// read for the run is recorded once, `standard_pack_table_read`, with its file's digest.
    pub(super) fn bind_run_tables(
        &self,
        package: &PreparedContainedTask,
        tables: &mut RunTables,
    ) -> Result<(), RequestFailure> {
        if !package.declares_tables() {
            return Ok(());
        }
        let game = package.game();
        let missing = |path: &str| {
            table_refusal(HostCode::StandardPackTableMissing.code(), |outcome| {
                outcome.game(game).path(Path::new(path))
            })
        };
        let first_path = package
            .selection_policies()
            .flat_map(|policy| policy.tables.first())
            .map(|declaration| declaration.path.clone())
            .next()
            .unwrap_or_default();
        let Some(root) = &self.standard_packs.root else {
            return Err(missing(&first_path));
        };
        let directory = root.join(game);
        match read_game_root(&directory, game) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(missing(&first_path)),
            Err(failure) => return Err(failure.refusal(game)),
        }
        let now_unix_ms = self
            .clock
            .sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        let reads = tables
            .bind_package(&directory, package, now_unix_ms)
            .map_err(|failure| match failure {
                RunTableFailure::Missing { path } => {
                    missing(&directory.join(path).display().to_string())
                }
                RunTableFailure::Read(StandardPackTableReadFailure::Invalid { path, issue }) => {
                    table_refusal(SharedCode::StandardPackTableInvalid.code(), |outcome| {
                        outcome
                            .game(game)
                            .path(&path)
                            .standard_pack_problem(issue.problem)
                            .json_pointer(issue.pointer.clone())
                    })
                }
                RunTableFailure::Read(StandardPackTableReadFailure::Unreadable {
                    path,
                    error,
                    op,
                }) => table_refusal(SharedCode::StandardPackTableUnreadable.code(), |outcome| {
                    outcome
                        .game(game)
                        .path(&path)
                        .caused_by(Outcome::from_io_error(&error, op))
                }),
                RunTableFailure::Mismatch(refusal) => {
                    let path = directory.join(&refusal.path);
                    table_refusal(HostCode::StandardPackTableMismatch.code(), |outcome| {
                        let outcome = outcome
                            .game(game)
                            .path(&path)
                            .table_id(refusal.table_id.as_str())
                            .table_mismatch(refusal.mismatch);
                        match &refusal.column {
                            Some(column) => outcome.table_column(column.as_str()),
                            None => outcome,
                        }
                    })
                }
            })?;
        for read in reads {
            self.record_standard_pack_read(
                Outcome::new(HostCode::StandardPackTableRead)
                    .operation(HostLocation::StandardPackRead)
                    .game(game)
                    .path(directory.join(read.path))
                    .actual_sha256(read.sha256),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        }
        Ok(())
    }
}

/// A run refused in its preparation for a shared table of its package (§2.4): `denied`,
/// `package_invalid`, with `code` and its values.
fn table_refusal(code: Code, values: impl FnOnce(Outcome) -> Outcome) -> RequestFailure {
    let error = RuntimeHostError::request(
        code,
        HostLocation::StandardPackRead,
        RuntimeErrorCode::PackageInvalid,
    )
    .with_outcome_values(values);
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// A run-ending failure the interrupt handling (Workflow #373 NAV-5: or the navigation) decides
/// itself, with its full outcome: the run's terminal carries it, for a direct and a scheduled
/// run alike. It is the run's verdict and no failure of its device
/// ([`RuntimeHostError::into_run_verdict`]).
pub(super) fn interrupt_failure(error: RuntimeHostError) -> ContainedTaskRunError<RequestFailure> {
    let error = error.into_run_verdict();
    let outcome = error.outcome();
    let mut failure = RequestFailure::request(error, RuntimeReceiptState::Failed, None);
    failure.task_failure = Some(TaskFailureEvidence {
        outcome,
        severe: false,
    });
    ContainedTaskRunError::Boundary(failure)
}

/// Workflow #428 DIAG-SI (register §1.320): `contained_task_state_invalid` where a state the run's
/// layers hold (its interrupts, its navigation, a layer package it admitted) is not one the host
/// can use: `state_problem` `held_state_unusable`, and the package (`package_id`) when one is
/// named. The run ends as before; only the values are new.
pub(super) fn held_state_unusable(
    package_id: Option<&str>,
) -> ContainedTaskRunError<RequestFailure> {
    let outcome = Outcome::new(SharedCode::ContainedTaskStateInvalid)
        .state_problem(StateProblem::HeldStateUnusable);
    ContainedTaskRunError::task_with_outcome(
        SharedCode::ContainedTaskStateInvalid,
        match package_id {
            Some(package_id) => outcome.package_id(package_id),
            None => outcome,
        },
    )
}

/// UPD-1 fix round 1 (review M2): the outcome a failed interrupt handler links to the run's
/// update-required end, or none when its failure keeps its own path: a fatal one (a poisoned or
/// fatal boundary failure, which `run_interrupt_layer` carries out unrecorded) and a stop of the
/// run (its cancellation, its operator pause or its deadline), which the terminal settles as such.
fn handler_failure_link(error: &ContainedTaskRunError<RequestFailure>) -> Option<Outcome> {
    match error {
        ContainedTaskRunError::Task(error) => Some(error.outcome()),
        ContainedTaskRunError::Boundary(failure)
        | ContainedTaskRunError::NonfatalOperation(failure) => {
            let own_path = failure.poison_runtime
                || failure.error.is_fatal()
                || matches!(
                    failure.error.projection().code,
                    RuntimeErrorCode::ContainedTaskDeadlineExceeded
                        | RuntimeErrorCode::ContainedTaskCancelled
                        | RuntimeErrorCode::ContainedTaskPaused
                );
            if own_path {
                None
            } else {
                Some(failure.error.outcome())
            }
        }
    }
}

/// `contained_task_navigation_package_invalid` for `package_id` in `role` (§9.1), with the
/// loader's refusal as its cause when admission failed.
pub(super) fn package_invalid(
    package_id: &str,
    role: NavigationRole,
    problem: NavigationProblem,
    cause: Option<Outcome>,
) -> ContainedTaskRunError<RequestFailure> {
    // Workflow #373 NAV-5: an edge's or a recovery chain step's package where the navigation
    // uses it; the feature package and the interrupt layers where an interrupt is handled.
    let operation = match role {
        NavigationRole::Edge => HostLocation::NavigationHop,
        NavigationRole::Chain => HostLocation::NavigationChain,
        NavigationRole::Features | NavigationRole::Handler | NavigationRole::ThenRun => {
            HostLocation::InterruptHandle
        }
    };
    let error = RuntimeHostError::request(
        HostCode::ContainedTaskNavigationPackageInvalid,
        operation,
        RuntimeErrorCode::PackageInvalid,
    )
    .with_outcome_values(|outcome| {
        outcome
            .package_id(package_id)
            .navigation_role(role)
            .navigation_problem(problem)
    });
    interrupt_failure(match cause {
        Some(cause) => error.with_caused_by(cause),
        None => error,
    })
}

impl RunInterrupts {
    /// The interrupts the running package does not declare itself (§6.1: a page the package
    /// declares, its id without the game prefix, is its own to handle).
    fn candidates(&self, frame: &SharedInterruptFrame<'_>) -> Vec<usize> {
        let own = frame
            .own_pages
            .iter()
            .map(|page| canonical_page_anchor(frame.game, page))
            .collect::<BTreeSet<_>>();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !own.contains(&entry.page))
            .map(|(index, _)| index)
            .collect()
    }

    /// Since 0.12.186: whether `page` (an id of `pages.json`) is one of the interrupt pages the
    /// running package, whose own pages are `own`, does not declare itself: the next offer of a
    /// frame that shows it hands it to its handling.
    pub(super) fn takes_page(&self, page: &str, own: &BTreeSet<String>) -> bool {
        !own.contains(page) && self.entries.iter().any(|entry| entry.page == page)
    }

    /// Why `package` cannot play `role` for this run (§6.2: as a prerequisite layer, same game,
    /// server and resolution, no prerequisite package of its own).
    fn ineligibility(&self, package: &PreparedContainedTask) -> Option<NavigationProblem> {
        let identity = &self.identity;
        match package
            .package_descriptor()
            .prerequisite_incompatibility_with(
                &identity.game,
                &identity.server,
                identity.resolution,
                true,
            ) {
            None => None,
            Some("game" | "server" | "resolution") => Some(NavigationProblem::IdentityMismatch),
            Some("return_home_declares_prerequisite") => {
                Some(NavigationProblem::PrerequisiteDeclared)
            }
            Some(_) => Some(NavigationProblem::RoleIneligible),
        }
    }
}

impl RuntimeContainedTask<'_> {
    /// The kernel's offer of a frame (§6.1). The run's interrupts are taken out while one is
    /// handled, so a handler or `then.run` package never looks at them itself (no nesting).
    pub(super) fn offered_shared_interrupt(
        &mut self,
        frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<RequestFailure>> {
        // Workflow #373 NAV-5 (§5.2 item 1): the last frame of the entry gate's own check is the
        // first locate's.
        if self.retain_entry_scene {
            self.entry_scene = Some(frame.scene.clone());
        }
        let Some(mut interrupts) = self.interrupts.take() else {
            return Ok(SharedInterruptVerdict::NotHandled);
        };
        let verdict = self.check_shared_interrupt(&mut interrupts, &frame);
        self.interrupts = Some(interrupts);
        verdict
    }

    /// Workflow #463 U1, fix round 2 (rule 3): whether one or more of the run's interrupt pages
    /// that its package does not declare itself match `frame`, by the check the kernel's offer
    /// makes ([`Self::offered_shared_interrupt`]), with nothing handled or counted and no record
    /// but the feature package's admission at its first use, as for an offer: a linear step's
    /// closing decision asks it and never presses. Workflow #463 INT-1 (fix round 1): where the one
    /// matched page is of an entry that names no handler, which an offer ends the run on with
    /// nothing pressed, the answer is that same end of the run ([`Self::end_run_at`], by the
    /// entry's `result`: for `application_update_required` the instance's fact recorded first),
    /// as [`SharedInterruptShown::Ended`], which the kernel's closing decision carries out as it is;
    /// a page whose entry names a handler, and two or more pages at once, are
    /// [`SharedInterruptShown::Shown`] as before, and a failed check stays an error.
    pub(super) fn shown_shared_interrupt(
        &mut self,
        frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptShown<RequestFailure>, ContainedTaskRunError<RequestFailure>> {
        let Some(mut interrupts) = self.interrupts.take() else {
            return Ok(SharedInterruptShown::NotShown);
        };
        let shown = self
            .matched_shared_interrupts(&mut interrupts, &frame)
            .map(|matched| match matched.as_slice() {
                [] => SharedInterruptShown::NotShown,
                [index] if interrupts.entries[*index].handler.is_none() => {
                    SharedInterruptShown::Ended(self.end_run_at(&interrupts.entries[*index]))
                }
                _ => SharedInterruptShown::Shown,
            });
        self.interrupts = Some(interrupts);
        shown
    }

    fn check_shared_interrupt(
        &mut self,
        interrupts: &mut RunInterrupts,
        frame: &SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<RequestFailure>> {
        let matched = self.matched_shared_interrupts(interrupts, frame)?;
        match matched.as_slice() {
            // The owner's direction of 12-25 (since 0.12.186): a screen that may be no page at all.
            [] => self.offered_unknown_screen(interrupts, frame),
            [index] => self.handle_shared_interrupt(interrupts, *index),
            _ => {
                let page_ids = matched
                    .iter()
                    .map(|index| interrupts.entries[*index].page.clone())
                    .collect::<Vec<_>>();
                self.record_entry_fact(TaskSemanticFact::InterruptAmbiguous {
                    outcome: Outcome::new(HostCode::ContainedTaskInterruptAmbiguous)
                        .operation(HostLocation::InterruptCheck)
                        .page_ids(page_ids.clone()),
                    page_ids,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
                Ok(SharedInterruptVerdict::NotHandled)
            }
        }
    }

    /// The indexes of the run's interrupts the running package does not declare itself whose
    /// page matches `frame` on the run's feature package, admitted on its first use, in
    /// `interrupts.json` order; none, and the feature package not admitted, when the package
    /// declares every interrupt page itself.
    fn matched_shared_interrupts(
        &mut self,
        interrupts: &mut RunInterrupts,
        frame: &SharedInterruptFrame<'_>,
    ) -> Result<Vec<usize>, ContainedTaskRunError<RequestFailure>> {
        let candidates = interrupts.candidates(frame);
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        self.admit_features(interrupts)?;
        let features = interrupts
            .admitted_features
            .as_ref()
            .ok_or_else(|| held_state_unusable(Some(interrupts.features.package_id.as_str())))?;
        // The feature package's page of each candidate interrupt page.
        let feature_pages = features
            .page_ids()
            .into_iter()
            .map(|page| {
                (
                    canonical_page_anchor(features.game(), page),
                    page.to_owned(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let evaluated = candidates
            .iter()
            .filter_map(|index| feature_pages.get(&interrupts.entries[*index].page))
            .map(String::as_str)
            .collect::<Vec<_>>();
        let matched = features
            .matching_pages_on_scene(frame.scene, &evaluated)
            .map_err(ContainedTaskRunError::Task)?
            .into_iter()
            .map(|page| canonical_page_anchor(features.game(), &page))
            .collect::<BTreeSet<_>>();
        Ok(candidates
            .into_iter()
            .filter(|index| matched.contains(&interrupts.entries[*index].page))
            .collect())
    }

    /// The run's feature package, admitted on its first use (§7) and checked for its part: a
    /// `recognize_only` package of the run's game, server and resolution whose pages are exactly
    /// the pages of `pages.json`.
    fn admit_features(
        &mut self,
        interrupts: &mut RunInterrupts,
    ) -> Result<(), ContainedTaskRunError<RequestFailure>> {
        if interrupts.admitted_features.is_some() {
            return Ok(());
        }
        let pack = interrupts.features.clone();
        let role = NavigationRole::Features;
        let admitted = self.admit_layer_package(&pack, role)?;
        let problem = if admitted.execution_mode() != "recognize_only" {
            Some(NavigationProblem::RoleIneligible)
        } else if (admitted.game(), admitted.server(), admitted.resolution())
            != (
                interrupts.identity.game.as_str(),
                interrupts.identity.server.as_str(),
                interrupts.identity.resolution,
            )
        {
            Some(NavigationProblem::IdentityMismatch)
        } else if admitted
            .page_ids()
            .into_iter()
            .map(|page| canonical_page_anchor(admitted.game(), page))
            .collect::<BTreeSet<_>>()
            != interrupts.pages
        {
            Some(NavigationProblem::PageSetMismatch)
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(package_invalid(&pack.package_id, role, problem, None));
        }
        interrupts.admitted_features = Some(Arc::new(admitted));
        Ok(())
    }

    /// Workflow #373 NAV-5 (§5.2): the run's feature package for a locate, admitted on its first
    /// use by the run's interrupt pages or its navigation, whichever comes first.
    pub(super) fn navigation_features(
        &mut self,
    ) -> Result<Arc<PreparedContainedTask>, ContainedTaskRunError<RequestFailure>> {
        let mut interrupts = self
            .interrupts
            .take()
            .ok_or_else(|| held_state_unusable(None))?;
        let admitted = self.features_of(&mut interrupts);
        self.interrupts = Some(interrupts);
        admitted
    }

    /// The feature package of `interrupts`, admitted on its first use ([`Self::admit_features`]).
    pub(super) fn features_of(
        &mut self,
        interrupts: &mut RunInterrupts,
    ) -> Result<Arc<PreparedContainedTask>, ContainedTaskRunError<RequestFailure>> {
        self.admit_features(interrupts)?;
        interrupts
            .admitted_features
            .clone()
            .ok_or_else(|| held_state_unusable(Some(interrupts.features.package_id.as_str())))
    }

    /// Workflow #373 NAV-5 (§5.2 item 3): of the pages a locate matched (ids of `pages.json`),
    /// the shared interrupt pages the run's package does not declare itself (`own`), each with
    /// its interrupt's index, in `interrupts.json` order.
    pub(super) fn navigation_interrupt_hits(
        &self,
        matched: &BTreeSet<String>,
        own: &BTreeSet<String>,
    ) -> Vec<(usize, String)> {
        self.interrupts
            .as_ref()
            .map_or(&[][..], |interrupts| interrupts.entries.as_slice())
            .iter()
            .enumerate()
            .filter(|(_, entry)| matched.contains(&entry.page) && !own.contains(&entry.page))
            .map(|(index, entry)| (index, entry.page.clone()))
            .collect()
    }

    /// Workflow #373 NAV-5 (§5.2 item 3): a locate hands the one shared interrupt page it
    /// matched to its handling (§6.2), which records it, counts it and may end the run.
    pub(super) fn handle_navigation_interrupt(
        &mut self,
        index: usize,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<RequestFailure>> {
        let mut interrupts = self
            .interrupts
            .take()
            .ok_or_else(|| held_state_unusable(None))?;
        let verdict = self.handle_shared_interrupt(&mut interrupts, index);
        self.interrupts = Some(interrupts);
        verdict
    }

    /// Workflow #373 NAV-5: how often the run handled the shared interrupt page `page`.
    pub(super) fn interrupt_count(&self, page: &str) -> u8 {
        self.interrupts
            .as_ref()
            .and_then(|interrupts| interrupts.counts.get(page).copied())
            .unwrap_or(0)
    }

    /// Admits a registry package by its path (Workflow #336 PKG-S1: structurally); a refusal is
    /// `contained_task_navigation_package_invalid` with the loader's code as its cause.
    pub(super) fn admit_layer_package(
        &mut self,
        pack: &RegisteredPack,
        role: NavigationRole,
    ) -> Result<PreparedContainedTask, ContainedTaskRunError<RequestFailure>> {
        let vision_provider = self
            .host
            .execution()
            .map_err(|error| ContainedTaskRunError::Boundary(RequestFailure::from(error)))?
            .vision_provider();
        let deadline = self
            .host
            .package_material_deadline(self.control.deadline())
            .map_err(ContainedTaskRunError::Boundary)?;
        // #479 TPL-ALLOW: a layer, handler or feature package judges the run's instance's frames
        // under its template allowance, as the run's own package does; Workflow #392 DA-V: and
        // reads its templates for the instance's template variants.
        let templates = self
            .host
            .instance_templates(self.instance_alias)
            .map_err(|error| ContainedTaskRunError::Boundary(RequestFailure::from(error)))?;
        let admitted = templates.task(
            PreparedContainedTask::load_path(
                self.instance_alias,
                &pack.path,
                vision_provider,
                deadline,
            )
            .map_err(|error| {
                package_invalid(
                    &pack.package_id,
                    role,
                    NavigationProblem::AdmissionFailed,
                    Some(error.outcome()),
                )
            })?,
        );
        self.bind_layer_tables(&admitted)?;
        Ok(admitted)
    }

    /// Workflow #357 DB-2 (M-357a v1.1 §2.4): a layer admitted during the run binds its tables at
    /// its admission, and a table failure ends this run with the table's own code.
    pub(super) fn bind_layer_tables(
        &mut self,
        admitted: &PreparedContainedTask,
    ) -> Result<(), ContainedTaskRunError<RequestFailure>> {
        self.host
            .bind_run_tables(admitted, &mut self.tables)
            .map_err(|failure| {
                // The clock or the ledger failed, not the table: that failure keeps its own path.
                if failure.poison_runtime || failure.error.is_fatal() {
                    ContainedTaskRunError::Boundary(failure)
                } else {
                    interrupt_failure(*failure.error)
                }
            })
    }

    /// A handler or `then.run` package of the run, admitted once (§7) and checked for its part
    /// (§6.2); a handler's entry must hold the page it handles.
    fn admitted_layer<'r>(
        &mut self,
        interrupts: &'r mut RunInterrupts,
        pack: &RegisteredPack,
        role: NavigationRole,
        page: Option<&str>,
    ) -> Result<&'r PreparedContainedTask, ContainedTaskRunError<RequestFailure>> {
        if !interrupts.admitted.contains_key(&pack.package_id) {
            let admitted = self.admit_layer_package(pack, role)?;
            if let Some(problem) = interrupts.ineligibility(&admitted) {
                return Err(package_invalid(&pack.package_id, role, problem, None));
            }
            interrupts
                .admitted
                .insert(pack.package_id.clone(), admitted);
        }
        let admitted = interrupts
            .admitted
            .get(&pack.package_id)
            .ok_or_else(|| held_state_unusable(Some(pack.package_id.as_str())))?;
        if let Some(page) = page
            && !admitted.entry_holds_page(page)
        {
            return Err(package_invalid(
                &pack.package_id,
                role,
                NavigationProblem::EntryMismatch,
                None,
            ));
        }
        Ok(admitted)
    }

    /// Handles the interrupt `index` (§6.2): its limits, its handler as a layer, its `then`.
    /// Workflow #463 INT-1: an entry that names no handler (its `then` is `end_run`) presses
    /// nothing, runs no layer, counts nothing and records no `interrupt_handled`: the first
    /// meeting of its page ends the run as its entry says ([`Self::end_run_at`]), before any limit
    /// is looked at (a page that ends the run is never met once more).
    fn handle_shared_interrupt(
        &mut self,
        interrupts: &mut RunInterrupts,
        index: usize,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<RequestFailure>> {
        let entry = interrupts.entries[index].clone();
        let Some(handler_pack) = &entry.handler else {
            return Err(self.end_run_at(&entry));
        };
        let handled = interrupts.counts.get(&entry.page).copied().unwrap_or(0);
        // Workflow #411 B43: the page's own limit ends the run with the code its `limit_cause`
        // chose; the run's 16 handlings of all pages together stay the pack's logic.
        let limit = if handled >= entry.max_per_run {
            Some((
                entry.limit_code,
                u32::from(handled) + 1,
                u32::from(entry.max_per_run),
            ))
        } else if interrupts.total >= MAX_INTERRUPT_HANDLINGS_PER_RUN {
            Some((
                HostCode::ContainedTaskInterruptLimitReached,
                interrupts.total + 1,
                MAX_INTERRUPT_HANDLINGS_PER_RUN,
            ))
        } else {
            None
        };
        if let Some((code, count, limit_count)) = limit {
            return Err(interrupt_failure(
                RuntimeHostError::request(
                    code,
                    HostLocation::InterruptHandle,
                    RuntimeErrorCode::BackendOperationFailed,
                )
                .with_outcome_values(|outcome| {
                    outcome
                        .page_id(entry.page.as_str())
                        .count(count)
                        .limit_count(limit_count)
                }),
            ));
        }
        let handler = self
            .admitted_layer(
                interrupts,
                handler_pack,
                NavigationRole::Handler,
                Some(&entry.page),
            )?
            .package_label()
            .to_owned();
        // UPD-1 fix round 1 (review M2, the coordinator's decision of 2026-10-29): on a page whose
        // data names the run's result, the page seen is what matters (the store update package
        // starts from the dialog page itself), so a handler that fails short of fatal still ends
        // the run by that result, its failure linked. A fatal failure, and a stop of the run (a
        // cancellation, a pause, the deadline), keep their own path.
        // #479 PERSON: so does a page only a person can deal with (`person_required`): the handler
        // (a cancel, say) failing leaves the page to the person all the same.
        if let Err(error) = self.run_interrupt_layer(interrupts, &handler_pack.package_id) {
            if matches!(entry.then, RunThen::EndRun)
                && let Some(handler_failure) = handler_failure_link(&error)
            {
                match entry.result {
                    Some(InterruptResult::ApplicationUpdateRequired) => {
                        return Err(
                            self.end_by_application_update(&entry.page, Some(handler_failure))
                        );
                    }
                    Some(InterruptResult::PersonRequired) => {
                        return Err(self.end_by_person_required(&entry.page, Some(handler_failure)));
                    }
                    // MAINT-HOLD: so does a page of a game closed for maintenance.
                    Some(InterruptResult::Maintenance) => {
                        return Err(self.end_by_maintenance(&entry.page, Some(handler_failure)));
                    }
                    Some(InterruptResult::EnvironmentReset) | None => {}
                }
            }
            return Err(error);
        }
        let then = match &entry.then {
            RunThen::Resume => TaskInterruptThen::Resume,
            RunThen::EndRun => TaskInterruptThen::EndRun,
            RunThen::Run { pack: None, listed } => {
                return Err(package_invalid(
                    listed,
                    NavigationRole::ThenRun,
                    NavigationProblem::ServerMissing,
                    None,
                ));
            }
            RunThen::Run {
                pack: Some(pack), ..
            } => {
                let label = self
                    .admitted_layer(interrupts, pack, NavigationRole::ThenRun, None)?
                    .package_label()
                    .to_owned();
                self.run_interrupt_layer(interrupts, &pack.package_id)?;
                TaskInterruptThen::Run(label)
            }
        };
        let count = handled + 1;
        interrupts.counts.insert(entry.page.clone(), count);
        interrupts.total += 1;
        self.record_entry_fact(TaskSemanticFact::InterruptHandled {
            page: entry.page.clone(),
            handler_package_label: handler,
            then: then.clone(),
            count,
            outcome: Outcome::new(HostCode::ContainedTaskInterruptHandled)
                .operation(HostLocation::InterruptHandle)
                .page_id(entry.page.as_str())
                .count(count),
        })
        .map_err(ContainedTaskRunError::Boundary)?;
        if then == TaskInterruptThen::EndRun {
            return Err(self.end_run_at(&entry));
        }
        Ok(SharedInterruptVerdict::Handled)
    }

    /// The failure that ends the run the `end_run` page of `entry` ended, after its handler or
    /// (Workflow #463 INT-1) at once where the entry names none, by the word of its `result`, a
    /// closed vocabulary the data carries: UPD-1 (design §2.2, §3.3) `application_update_required`
    /// ends it with its own code (warning, ladder class `planned_stop`), the instance's fact
    /// recorded first; INT-1 `environment_reset` with `contained_task_environment_reset` (error,
    /// ladder class `budget_or_permission`, rerun only); #479 PERSON `person_required` with
    /// `contained_task_person_required` (warning, `planned_stop`), the instance's fact recorded
    /// first ([`Self::end_by_person_required`]); no word with
    /// `contained_task_interrupt_escalated` (error, `pack_logic_mismatch`), as before. Each carries
    /// `page_id`.
    fn end_run_at(&self, entry: &RunInterrupt) -> ContainedTaskRunError<RequestFailure> {
        let code = match entry.result {
            Some(InterruptResult::ApplicationUpdateRequired) => {
                return self.end_by_application_update(&entry.page, None);
            }
            Some(InterruptResult::PersonRequired) => {
                return self.end_by_person_required(&entry.page, None);
            }
            Some(InterruptResult::Maintenance) => {
                return self.end_by_maintenance(&entry.page, None);
            }
            Some(InterruptResult::EnvironmentReset) => HostCode::ContainedTaskEnvironmentReset,
            None => HostCode::ContainedTaskInterruptEscalated,
        };
        interrupt_failure(
            RuntimeHostError::request(
                code,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_outcome_values(|outcome| outcome.page_id(entry.page.as_str())),
        )
    }

    /// UPD-1 (design §2.2, §3.3): the failure that ends the run the update dialog `page` ended,
    /// the instance's `health.application.update_required` recorded true first, before the
    /// terminal: `contained_task_application_update_required` with `page_id` (warning, ladder
    /// class `planned_stop`). Fix round 1 (review M2): `handler_failure`, the page's handler's own
    /// failure short of fatal, rides along as a `related` link. A refusal of the store fails the
    /// run with the refusal (Fail Loud); a fatal failure poisons it.
    fn end_by_application_update(
        &self,
        page: &str,
        handler_failure: Option<Outcome>,
    ) -> ContainedTaskRunError<RequestFailure> {
        if let Err(error) = self.host.record_application_update(
            self.instance_alias,
            true,
            super::application_update::application_update_run_snapshot(self.run_id.transport()),
        ) {
            return if error.is_fatal() {
                ContainedTaskRunError::Boundary(RequestFailure::poison_without_terminal(error))
            } else {
                interrupt_failure(error)
            };
        }
        interrupt_failure(
            RuntimeHostError::request(
                ApplicationUpdateCode::RunEnded,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_outcome_values(|outcome| {
                let outcome = outcome.page_id(page);
                match handler_failure {
                    Some(failure) => outcome.joined(CauseRelation::Related, failure),
                    None => outcome,
                }
            }),
        )
    }

    /// #479 PERSON (beside UPD-1's [`Self::end_by_application_update`]): the failure that ends the
    /// run a page only a person can deal with (`page`) ended, the instance's
    /// `health.application.person_required` recorded as the page first, before the terminal:
    /// `contained_task_person_required` with `page_id` (warning, ladder class `planned_stop`).
    /// `handler_failure`, the page's handler's own failure short of fatal, rides along as a
    /// `related` link. A refusal of the store fails the run with the refusal (Fail Loud); a fatal
    /// failure poisons it.
    fn end_by_person_required(
        &self,
        page: &str,
        handler_failure: Option<Outcome>,
    ) -> ContainedTaskRunError<RequestFailure> {
        if let Err(error) = self.host.record_person_required(
            self.instance_alias,
            page,
            super::person_required::person_required_run_snapshot(self.run_id.transport()),
        ) {
            return if error.is_fatal() {
                ContainedTaskRunError::Boundary(RequestFailure::poison_without_terminal(error))
            } else {
                interrupt_failure(error)
            };
        }
        interrupt_failure(
            RuntimeHostError::request(
                PersonRequiredCode::RunEnded,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_outcome_values(|outcome| {
                let outcome = outcome.page_id(page);
                match handler_failure {
                    Some(failure) => outcome.joined(CauseRelation::Related, failure),
                    None => outcome,
                }
            }),
        )
    }

    /// MAINT-HOLD (beside #479 PERSON's [`Self::end_by_person_required`]): the failure that ends
    /// the run a page of a game closed for maintenance (`page`) ended. First the instance's
    /// `health.application.maintenance` one higher (H3), then the application of an instance that
    /// declares a startup package stopped on the run's own key (H4; fix round 1: one that declares
    /// none keeps it), then `contained_task_maintenance` with `page_id` (warning, ladder class
    /// `planned_stop`; H2). `handler_failure`, the page's handler's own failure short of fatal, and
    /// the stop's own failure short of fatal, at any of its steps, ride along as `related` links: a
    /// stop that failed changes nothing of the run's end, the next run that meets the page stops it
    /// again. A refusal of the store fails the run with the refusal (Fail Loud); a fatal failure of
    /// the write or of the stop poisons it, and only a fatal one.
    fn end_by_maintenance(
        &self,
        page: &str,
        handler_failure: Option<Outcome>,
    ) -> ContainedTaskRunError<RequestFailure> {
        if let Err(error) = self.host.record_maintenance(
            self.instance_alias,
            super::maintenance_hold::maintenance_run_snapshot(self.run_id.transport()),
        ) {
            return if error.is_fatal() {
                ContainedTaskRunError::Boundary(RequestFailure::poison_without_terminal(error))
            } else {
                interrupt_failure(error)
            };
        }
        let stop_failure = match self.host.stop_application_at_maintenance(
            self.token,
            self.connection_id,
            self.instance_alias,
            self.links(),
        ) {
            Ok(stop_failure) => stop_failure,
            Err(error) if error.is_fatal() => {
                return ContainedTaskRunError::Boundary(RequestFailure::poison_without_terminal(
                    error,
                ));
            }
            // Fix round 1: a failure short of fatal is the stop's failure all the same (one its
            // own record could not take, say): linked, and the run ends with its code. A single
            // instance's trouble never stops the Runtime.
            Err(error) => Some(error),
        };
        interrupt_failure(
            RuntimeHostError::request(
                MaintenanceCode::RunEnded,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_outcome_values(|outcome| {
                let outcome = outcome.page_id(page);
                let outcome = match handler_failure {
                    Some(failure) => outcome.joined(CauseRelation::Related, failure),
                    None => outcome,
                };
                match stop_failure {
                    Some(failure) => outcome.joined(CauseRelation::Related, failure.outcome()),
                    None => outcome,
                }
            }),
        )
    }

    /// Runs the admitted package `package_id` as a layer of the run (`role: interrupt_handler`,
    /// §6.2, §8.3), as a prerequisite layer runs: its own steps after every step the run used so
    /// far, its failure carried out with its own code. The run's own step indices then go on
    /// after the layer's (the step it was inside keeps its index).
    fn run_interrupt_layer(
        &mut self,
        interrupts: &mut RunInterrupts,
        package_id: &str,
    ) -> Result<(), ContainedTaskRunError<RequestFailure>> {
        let package = interrupts
            .admitted
            .get(package_id)
            .ok_or_else(|| held_state_unusable(Some(package_id)))?;
        let role = Some(TaskEntryRecoveryRole::InterruptHandler);
        let package_label = package.package_label().to_owned();
        // The run's steps stay within 1000 (§3.10, `MAX_GATED_STEPS`).
        if u64::from(self.planned_steps)
            + u64::from(self.interrupt_steps)
            + u64::from(package.maximum_executed_steps())
            > MAX_GATED_STEPS
        {
            return Err(ContainedTaskRunError::task(
                SharedCode::ContainedTaskPrerequisiteStepLimit.as_str(),
            ));
        }
        self.record_entry_fact(TaskSemanticFact::EntryRecoveryPackageAdmitted {
            package_label: package_label.clone(),
            role,
            package_version: None,
        })
        .map_err(ContainedTaskRunError::Boundary)?;
        if self.configuration_records > 0 && interrupts.configured.insert(package_id.to_owned()) {
            self.interrupt_configurations = self.interrupt_configurations.saturating_add(1);
            self.record_configuration(
                EffectiveConfigurationFacts::EntryRecovery {
                    package_label: package_label.clone(),
                    timing: package.effective_timing(),
                },
                None,
                None,
                None,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
        }
        let layer = self.begin_interrupt_layer();
        let previous_timing = self.task_timing.context();
        let execution = {
            let mut layer_runtime = EntryRecoveryRuntime { inner: self };
            package.run_as_prerequisite(&mut layer_runtime)
        };
        if let Err(ContainedTaskRunError::Task(error)) = &execution {
            self.task_timing
                .task_failure(error.timing(), error.timing_check_position());
        }
        self.task_timing.replace_context(previous_timing);
        let executed = execution
            .as_ref()
            .map_or(0, |outcome| outcome.executed_steps);
        self.end_interrupt_layer(layer, executed);
        let outcome = match execution {
            Ok(outcome) => outcome,
            Err(error) => {
                // The layer's own failure code is carried out unchanged (§6.3).
                let code = match &error {
                    ContainedTaskRunError::Task(error) => error.outcome(),
                    ContainedTaskRunError::Boundary(failure)
                    | ContainedTaskRunError::NonfatalOperation(failure) => failure.error.outcome(),
                };
                if let ContainedTaskRunError::Boundary(failure) = &error
                    && (failure.poison_runtime || failure.error.is_fatal())
                {
                    return Err(error);
                }
                self.record_entry_fact(TaskSemanticFact::EntryRecoveryFailed {
                    package_label: Some(package_label),
                    outcome: code,
                    role,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
                return Err(error);
            }
        };
        let Some(final_page) = outcome.final_page else {
            return Err(ContainedTaskRunError::task(
                HostCode::ContainedTaskPrerequisiteFinalPageMissing.as_str(),
            ));
        };
        self.record_entry_fact(TaskSemanticFact::EntryRecoveryCompleted {
            package_label,
            final_page,
            executed_steps: outcome.executed_steps,
            role,
            package_version: None,
        })
        .map_err(ContainedTaskRunError::Boundary)
    }
}

/// The step state of the layer an interrupt layer interrupted, restored when it ends.
pub(super) struct InterruptedLayer {
    offset: u32,
    shift: u32,
}

impl RuntimeContainedTask<'_> {
    /// Workflow #373 NAV-6: an interrupt layer's steps take the indices after every step the run
    /// used so far.
    fn begin_interrupt_layer(&mut self) -> InterruptedLayer {
        let interrupted = InterruptedLayer {
            offset: self.step_index_offset,
            shift: self.step_shift,
        };
        self.step_index_offset = self.next_free_step_index;
        self.step_shift = 0;
        self.interrupt_layer = true;
        interrupted
    }

    /// Back in the interrupted layer after `executed` steps of an interrupt layer: the steps it
    /// starts from now on follow the layer's, and a step it was inside keeps its index.
    fn end_interrupt_layer(&mut self, interrupted: InterruptedLayer, executed: u32) {
        self.interrupt_layer = false;
        self.step_index_offset = interrupted.offset;
        if let Some(&open) = self.step_actions.keys().next()
            && self.pinned_step.is_none_or(|(_, pinned)| pinned != open)
            && let Some(local) = open
                .checked_sub(interrupted.offset)
                .and_then(|local| local.checked_sub(interrupted.shift))
        {
            self.pinned_step = Some((local, open));
        }
        self.step_shift = interrupted.shift.saturating_add(executed);
        self.interrupt_steps = self.interrupt_steps.saturating_add(executed);
    }

    /// The step index a trace of the running layer carries for its own index `step_index`: an
    /// interrupt layer's from its offset; otherwise the layer's offset plus the steps of the
    /// interrupt layers it was interrupted by, except the step it was inside, which keeps its
    /// index. Without shared interrupt pages this is the layer's offset plus `step_index`.
    pub(super) fn layer_step_index(&self, step_index: u32) -> Option<u32> {
        if !self.interrupt_layer {
            if let Some((local, absolute)) = self.pinned_step
                && local == step_index
            {
                return Some(absolute);
            }
            return self
                .step_index_offset
                .checked_add(step_index)?
                .checked_add(self.step_shift);
        }
        self.step_index_offset.checked_add(step_index)
    }

    /// Starts a layer of the run (a prerequisite or entry recovery package, or the run's package
    /// after them) whose steps follow `executed_before` steps of the layers before it, and every
    /// step of the interrupt layers that ran so far.
    pub(super) fn begin_layer(&mut self, executed_before: u32) -> Option<()> {
        self.step_index_offset = executed_before.checked_add(self.interrupt_steps)?;
        self.step_shift = 0;
        self.pinned_step = None;
        Some(())
    }

    /// The run's executed steps once its package ran `executed` steps: one more than the index
    /// of its last step (its offset when it ran none). Without shared interrupt pages this is the
    /// layer's offset plus `executed`. Only the run's own package's layer ends here, never a
    /// prerequisite, return-home, navigation, entry recovery or interrupt layer, so `executed` is
    /// recorded as the run's own steps, which choose the terminal's final-page rule (Workflow
    /// #411 A23).
    pub(super) fn layer_end(&mut self, executed: u32) -> Option<u32> {
        self.own_executed_steps = Some(executed);
        match executed.checked_sub(1) {
            None => self.step_index_offset.checked_add(self.step_shift),
            Some(last) => self.layer_step_index(last)?.checked_add(1),
        }
    }

    /// `outcome` of the run's package with the run's executed steps ([`Self::layer_end`], which
    /// records the package's own steps); only the run's own package's outcome comes here.
    pub(super) fn with_layer_end(
        &mut self,
        mut outcome: ContainedTaskOutcome,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>> {
        outcome.executed_steps = self.layer_end(outcome.executed_steps).ok_or_else(|| {
            ContainedTaskRunError::task(SharedCode::ContainedTaskPrerequisiteStepLimit.as_str())
        })?;
        Ok(outcome)
    }
}
