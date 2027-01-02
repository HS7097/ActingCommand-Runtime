// SPDX-License-Identifier: AGPL-3.0-only

//! ROUT-L RL-1b (frozen model v1.0 §3.3–§3.6, §3.8, §3.9; Alice's ruling 51
//! 「直接动态加载，用到的时候再加载，不用了直接从内存卸载，这个应该是要放到调度器工作台的」): the
//! scheduler workbench of the host. When the configuration names no catalog (composer mode),
//! the workbench composes the schedule rules from the standard packs of the games in use with the
//! one pure composer of the policy crate, `compose_standard_pack_rules`, and activates the
//! composition without any approval.
//!
//! - **When it checks.** At the start of a policy cycle, at most once per
//!   `standard_packs.check_interval_ms` (and at the first cycle). A check `stat`s `schedule.json`
//!   and `bundle.json` of each game in use and reads a game root only when one of them changed
//!   or the bound instances changed: 「用到的时候再加载」.
//! - **At start** (Workflow #442 REM-1, register §1.326). Before the start's remedy recovery the
//!   workbench adopts the active generation the policy host loaded: its composition's procedure
//!   bindings are the host's procedure manifest, so the remedy table built at start reads the
//!   composed packages. The first check finds that generation adopted.
//! - **Games in use.** The games of the configured instances ([`games_in_use`]). A game root
//!   installed without a bound instance is never read. Pending decision 58 takes its recommended
//!   answer A: a paused instance still uses its rules; [`games_in_use`] is the one function to
//!   change for B.
//! - **Unload.** A game whose instances are gone, or whose root holds no `schedule.json`, is left
//!   out of the next composition; activating it drops the old generation, and once the memo
//!   (`standard_packs.cached_generations` older generations) lets it go its memory is freed:
//!   「不用了直接从内存卸载」. A composed generation keeps no source bytes in memory.
//! - **Activation (§3.5).** A composition whose rules digest differs from the active one's is
//!   staged with `fragments/<game>.json` and its composition record, and activated with the
//!   existing `catalog.transition_intent` and `catalog.activated` records, without a promotion
//!   and without any approval decision. The host's procedure manifest is the composition's.
//! - **Fail Loud (§3.6).** A `schedule.json` the composer refuses is recorded once per (game,
//!   sha256) as `standard_pack_root_invalid` with its problem and pointer; that game keeps its last
//!   good `schedule.json` (the active generation's fragment), and a game that never had one has no
//!   rules. The other games are composed as they are. An unclassified package is recorded once
//!   per (game, package, sha256). A broken game root (`bundle.json` and its siblings) is recorded
//!   once per fingerprint and keeps the active generation as it is until it is fixed. No rules is
//!   a valid state. Workflow #515 CATALOG-LOUD: a composition refused as a whole (its size, a list
//!   of the catalog past its bound) keeps the active generation and is one `standard_pack_read`
//!   record naming no game, `policy_catalog_compile_failed` caused by the compiler's diagnostics
//!   with what the composition holds and the bound (an error record: its severity is its
//!   outcome's category), and the same in the daemon's log, once per set of files and
//!   bound instances; until a file or the bound instances change no check composes again, and the
//!   first composition that succeeds after it says so in the daemon's log, as (fix round 1) a check
//!   that finds the inputs the active generation was composed from again does (an instance added
//!   and removed), which forgets the refusal so that it is recorded again when met again.
//! - **Static pool readings** (RL-1a review, #386 6399836824, item 1). A reading the configuration
//!   gives for a pool no composed game declares is left out of the evaluation (policy dispatch),
//!   and the workbench records `policy_pool_reading_unused` once per pool.
//! - **Readers outside the Runtime** (RL-1c, #411; board 6432236193, 6435964241).
//!   [`compose_configured_standard_packs`] composes what a composer-mode configuration schedules
//!   with the same composer, for check-config and `actingd suspended`; the task package admission
//!   after start waits for the workbench's first check (`await_first_standard_pack_check`), so it
//!   admits the composed procedures.
//! - **Variables** (Workflow #463 V2 fix round 1, register §1.382; the coordinator's ruling: the
//!   judgement of "does not apply" is the root check's, over the whole root). Where the workbench
//!   reads every package of a game root's registry ([`read_declarations`]) it also reads the
//!   root's `goals.json` with the contract crate's reader and runs the contract crate's
//!   `check_root_variables` over every package, held ones included, against the names an accepted
//!   `goals.json` takes. A check that reads roots keeps each game's judgement and builds the
//!   variable table the policy cycle reads from memory (`standard_pack_variables`); `goals.json`
//!   is marked with the root's files, so a change of it, of a package's declaration files, of
//!   `schedule.json` or of `bundle.json` is read again at the next check. Workflow #477 CV-2
//!   (register §1.508): a root whose `schedule.json` names `catalog_business` is read with its
//!   `pack-catalog.json`, which the composer takes the rules' business part from; the file is
//!   marked with the root's (a placement that changes it alone is composed at the next check), a
//!   composed generation keeps it beside the game's fragment (`fragment-catalogs/<game>.json`),
//!   and a refused or missing catalog keeps the game's last good rules as a refused file does. A
//!   root that does not name it is read, marked and kept as before. Fix round 2: the
//!   judgement is the contract crate's `judge_root_variables`, which takes the goal document as
//!   its reader read it; each check builds the table again with the games no check judges now
//!   (`uncomposed`: their root failed its check, or their composition was refused or not
//!   activated), whose every variable reads its default with `root_unchecked`; each game's parsed
//!   `goals.json` (or why it is not applied) and judgement stay in the workbench's state from one
//!   check to the next (`RuntimeHost::standard_pack_goal_roots`); a `goals.json` the reader
//!   refuses or that cannot be read is `standard_pack_goals_not_applied`.
//! - **The tables of goals** (Workflow #455 RR1, register §1.535). Where it reads `goals.json`
//!   the workbench reads the root's `goal-tables.json` with the contract crate's reader, marked
//!   with the root's files, and keeps what it read with the root's goals for the generation in
//!   force, with its sha256 ([`RootGoalTables`]); a read whose bytes have the sha256 of what it
//!   keeps takes what it keeps, so the file is parsed once per content. A file the reader refuses
//!   or that cannot be read applies no `records` entry: `standard_pack_goal_tables_not_applied`
//!   (fix round 1: the file's own code; `standard_pack_goals_not_applied` is `goals.json`'s) names
//!   it, once per sha256 of a refused file and once until an unreadable one reads again; the root
//!   runs and every other entry of `goals.json` applies as before. Nothing reads the tables in an
//!   evaluation yet.
//! - **What the Runtime keeps beside the workbench** (#503 PLACE-R, register §1.569). The check
//!   that finds the files of a game in use's packages changed (the comparison that releases the
//!   pairs of that game's instances, SETASIDE-KEEP) also has the rest of what the Runtime keeps in
//!   memory of those files read again, for any game in use that changed,
//!   whether or not a catalogue is activated: the remedy table at the next evaluation, the
//!   recognition maintenance packages' marks at once (`reread_package_files`). Fix round 1
//!   (ruling 3): every other check reads again the marks of a binding that could not be read,
//!   until they read.

use super::request_timing::lock_for_read;
use super::standard_pack::{RootFailure, read_root_file};
use super::*;
use crate::codes::{GoalsFailure, HostCode, HostLocation, StandardPackGoalsCode};
use crate::failure_pacing::PairChange;
use crate::goal_needs::{RecordRoots, RecordsRoot};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{IoOp, Outcome, Record};
use actingcommand_contract::{
    BundleIndex, BundleMaintenance, CONFIG_CATALOG_PROVENANCE_FACT_KEY,
    CONFIG_CATALOG_WARNINGS_FACT_KEY, CatalogProvenanceEntry, CatalogValueKind, CatalogValueOrigin,
    ConfigCatalogProvenance, ConfigCatalogWarnings, DeclaredGoalKind, IrreversiblePackages,
    MAX_STANDARD_PACK_GOAL_TABLES_BYTES, MAX_STANDARD_PACK_GOALS_BYTES, RootGoalDocument,
    RootPackageVariables, STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_DISPLAY_LAYOUT_FILE, STANDARD_PACK_GOAL_TABLES_FILE, STANDARD_PACK_GOALS_FILE,
    STANDARD_PACK_INTERRUPTS_FILE, STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE,
    STANDARD_PACK_SCHEDULE_FILE, STANDARD_PACK_TABLES_DIRECTORY, StandardPackGoalTables,
    StandardPackGoals, StandardPackRoot, StandardPackRootBytes, StandardPackRootIssue,
    judge_root_variables, parse_standard_pack_goal_tables, parse_standard_pack_goals,
    parse_standard_pack_schedule, read_standard_pack_root,
};
use actingcommand_policy::{
    BenefitProvenance, CompiledCatalog, PolicyCode, RootVariableJudgement,
    STANDARD_PACK_OPERATION_ID, STANDARD_PACKS_CATALOG_ID, StandardPackBinding,
    StandardPackCompileWarning, StandardPackComposeInput, StandardPackComposition,
    StandardPackGameFiles, StandardPackRuleIssue, VariableTable, compose_standard_pack_rules,
    standard_pack_ends_not_stopped, standard_pack_fixed_clocks, standard_pack_maximum_not_opted_in,
    standard_pack_schedule_takes_catalog, standard_pack_servers_without_profile,
    standard_pack_undeclared_outcomes,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::io::{self, Read as _};
use std::time::SystemTime;

/// The composition record's schema, kept in each composed generation's directory (Workflow #453
/// S5b fix round 1: the contract crate's, which the rescue module's check after a placement reads
/// the record by too).
const COMPOSITION_RECORD_SCHEMA: &str =
    actingcommand_contract::STANDARD_PACK_COMPOSITION_RECORD_SCHEMA;
/// RL-1c: how long the task package admission after start waits at a time for the workbench's
/// first check before it looks at the shutdown request again. It bounds only how soon a stop ends
/// a wait; the first check itself wakes the admission at once.
const FIRST_CHECK_WAIT_TICK: Duration = Duration::from_millis(50);

/// The size and modification time of one root file, `None` when it does not exist.
type FileMark = Option<(u64, Option<SystemTime>)>;

/// Workflow #455 G-R2s (register §1.369; `contracts/standard-pack-schedule.md`, "The irreversible
/// mark"): the files of a package, below its directory, the workbench marks for its declaration.
/// The declaration reader (`PreparedContainedTask::read_remedy_declarations`) reads the whole
/// content directory of the package, so the set of files it opens follows the directory's listing
/// and is not fixed; the coordinator's ruling of 11-14 marks the two it opens by name before any
/// file says anything: the control file `control.json` and the source package's own manifest
/// `resources/operations/resources.json`.
const DECLARATION_FILES: [&[&str]; 2] = [
    &["control.json"],
    &["resources", "operations", "resources.json"],
];

/// G-R2s: the instance label the workbench reads a package's declaration under; the declaration
/// does not depend on one.
const DECLARATIONS_LABEL: &str = "standard-pack-workbench";

/// G-R2s: how long the workbench and its offline readers may read one package's declaration, as
/// the remedy table may.
const DECLARATIONS_BUDGET: Duration = Duration::from_secs(60);

/// The key under which a game's failure to read its root files' metadata is recorded once
/// (`report_once`); G-R2s fix round 3: cleared when the game's root composes.
const ROOT_METADATA_KEY: &str = "root:metadata";

/// G-R2s: the mark of one declaration file of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
enum DeclarationMark {
    /// Its size and modification time, `None` when it does not exist ([`file_mark`]).
    Read(FileMark),
    /// Its metadata could not be read for another reason than its absence: a mark of its own,
    /// unequal to every readable one, so the root is read again once when it appears or goes and
    /// the package counts as unreadable meanwhile; it never stops the check.
    Failed,
}

/// The marks of a game root the workbench compares at each check: `schedule.json`,
/// `bundle.json`, Workflow #463 V2 fix round 1 `goals.json` (a failed mark never stops the check:
/// the root's variables are then judged without it), and, G-R2s, the declaration files of each
/// package the root registered when the workbench last read it, by package id. Workflow #477
/// CV-2: and `pack-catalog.json` of a root whose `schedule.json` named `catalog_business` when it
/// was last read (`None`: not marked, the root is not switched; a failure of its metadata is the
/// root's own, as `schedule.json`'s is).
#[derive(Debug, Clone, PartialEq, Eq)]
struct GameMarks {
    schedule: FileMark,
    bundle: FileMark,
    goals: DeclarationMark,
    /// Workflow #455 RR1: `goal-tables.json`'s, as `goals.json`'s.
    goal_tables: DeclarationMark,
    packages: BTreeMap<String, Vec<DeclarationMark>>,
    catalog: Option<FileMark>,
}

/// Workflow #463 V2 fix round 1: the mark of the game root's `goals.json` in `directory`; Workflow
/// #455 RR1: or of another root file `file` of it the same way.
fn goals_mark(directory: &Path, file: &str) -> DeclarationMark {
    match file_mark(&directory.join(file)) {
        Ok(mark) => DeclarationMark::Read(mark),
        Err(_) => DeclarationMark::Failed,
    }
}

/// Workflow #463 V2 fix round 1 (register §1.382; `contracts/package-variables.md`, "A variable
/// that does not apply"): a game root's `goals.json` as the workbench read it with the contract
/// crate's reader (`parse_standard_pack_goals`), kept in what [`read_declarations`] answers. Fix
/// round 2: public, and kept in the workbench's state from one check to the next
/// ([`StandardPackGoalRoot`]), for a view that must not read the file a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootGoals {
    /// The root holds none.
    Absent,
    /// The reader accepted it: its entries, which take the names they use for anything but a
    /// placement.
    Accepted(StandardPackGoals),
    /// The reader refused it, with its problems in file order and the sha256 of the bytes read
    /// (V1's contract: a refused file applies no entry and takes no name).
    Refused {
        sha256: String,
        issues: Vec<StandardPackRootIssue>,
    },
    /// It could not be read (an I/O failure other than its absence): which names it takes is not
    /// known, so no variable of the root applies (`goals_unreadable`). Fix round 2: the operating
    /// system's failure (`foreign_os_error`), the cause of its `standard_pack_goals_not_applied`.
    Unreadable(Outcome),
}

impl RootGoals {
    /// The root's `goals.json` in `directory` for `game`, read through its bound plus one byte (a
    /// file of any size is then the reader's `goal_out_of_limits`).
    fn read(directory: &Path, game: &str) -> Self {
        let path = directory.join(STANDARD_PACK_GOALS_FILE);
        let unreadable =
            |error: io::Error, op: IoOp| Self::Unreadable(Outcome::from_io_error(&error, op));
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::Absent,
            Err(error) => return unreadable(error, IoOp::Open),
        };
        let mut bytes = Vec::new();
        if let Err(error) = file
            .take(MAX_STANDARD_PACK_GOALS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
        {
            return unreadable(error, IoOp::Read);
        }
        match parse_standard_pack_goals(&bytes, game) {
            Ok(goals) => Self::Accepted(goals),
            Err(issues) => Self::Refused {
                sha256: sha256(&bytes),
                issues,
            },
        }
    }

    /// Fix round 2: what the contract crate's judgement takes for this document.
    fn document(&self) -> RootGoalDocument<'_> {
        match self {
            Self::Absent => RootGoalDocument::Absent,
            Self::Accepted(accepted) => RootGoalDocument::Accepted(accepted),
            Self::Refused { .. } => RootGoalDocument::Refused,
            Self::Unreadable(_) => RootGoalDocument::Unreadable,
        }
    }
}

/// Workflow #455 RR1 (register §1.535; `contracts/standard-pack-goal-tables.md`, "Who reads it"):
/// a game root's `goal-tables.json` as the workbench read it with the contract crate's reader
/// (`parse_standard_pack_goal_tables`), with `goals.json` and kept with it for the generation in
/// force ([`StandardPackGoalRoot`]). The file is parsed once per content: a read whose bytes have
/// the sha256 of what the workbench keeps takes what it keeps. A file that is refused or cannot be
/// read applies no `records` entry of `goals.json`; every other entry applies as before and the
/// root runs. Nothing is computed from it in this release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootGoalTables {
    /// The root holds none.
    Absent,
    /// The reader accepted it: the parsed tables, shared with the read it was kept from, and the
    /// sha256 of its bytes. Workflow #455 RR4a: the parsed tables carry the names the file writes
    /// (`StandardPackGoalTables::names`), kept with them by the same rule; nothing here reads them.
    Accepted {
        sha256: String,
        tables: Arc<StandardPackGoalTables>,
    },
    /// The reader refused it, with its problems in file order and the sha256 of the bytes read.
    Refused {
        sha256: String,
        issues: Vec<StandardPackRootIssue>,
    },
    /// It could not be read (an I/O failure other than its absence): the operating system's
    /// failure, the cause of its `standard_pack_goal_tables_not_applied` (fix round 1).
    Unreadable(Outcome),
}

impl RootGoalTables {
    /// The root's `goal-tables.json` in `directory` for `game`, read through its bound plus one
    /// byte (a file of any size is then the reader's `table_out_of_limits`), and parsed unless
    /// `kept`, what the workbench keeps of the root, was read from bytes of the same sha256.
    fn read(directory: &Path, game: &str, kept: Option<&Self>) -> Self {
        let path = directory.join(STANDARD_PACK_GOAL_TABLES_FILE);
        let unreadable =
            |error: io::Error, op: IoOp| Self::Unreadable(Outcome::from_io_error(&error, op));
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::Absent,
            Err(error) => return unreadable(error, IoOp::Open),
        };
        let mut bytes = Vec::new();
        if let Err(error) = file
            .take(MAX_STANDARD_PACK_GOAL_TABLES_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
        {
            return unreadable(error, IoOp::Read);
        }
        let digest = sha256(&bytes);
        if let Some(same) = kept.filter(|held| held.sha256() == Some(digest.as_str())) {
            return same.clone();
        }
        match parse_standard_pack_goal_tables(&bytes, game) {
            Ok(tables) => Self::Accepted {
                sha256: digest,
                tables: Arc::new(tables),
            },
            Err(issues) => Self::Refused {
                sha256: digest,
                issues,
            },
        }
    }

    /// The sha256 of the bytes the reader read, of a file it accepted or refused.
    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::Accepted { sha256, .. } | Self::Refused { sha256, .. } => Some(sha256),
            Self::Absent | Self::Unreadable(_) => None,
        }
    }

    /// The tables of a file the reader accepted, which a `records` entry of `goals.json` may name;
    /// `None` for any other.
    pub fn accepted(&self) -> Option<&Arc<StandardPackGoalTables>> {
        match self {
            Self::Accepted { tables, .. } => Some(tables),
            Self::Absent | Self::Refused { .. } | Self::Unreadable(_) => None,
        }
    }
}

/// Workflow #463 V2 fix round 2 (`contracts/package-variables.md`, "What the next slice reads"):
/// what the scheduler workbench keeps of one game root for its variables, from one check to the
/// next: its `goals.json` as the contract crate's reader read it (or why it is not applied), and
/// its variables as judged over the whole root at that read. Memory only; no file is read for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackGoalRoot {
    pub goals: RootGoals,
    pub variables: RootVariableJudgement,
    /// Workflow #455 RR1: its `goal-tables.json` as the reader read it, once per content.
    pub goal_tables: RootGoalTables,
}

/// Workflow #463 V2 fix round 2: what the scheduler workbench keeps of every game root it read
/// ([`StandardPackGoalRoot`], by game) and the variable table its last check built from them,
/// which a dispatch reads: a view answers what a dispatch would read with the table's
/// `root_word` and the policy crate's `resolve_variable`, the dispatch's own function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackGoalRoots {
    pub roots: BTreeMap<String, StandardPackGoalRoot>,
    pub table: Arc<VariableTable>,
    /// Workflow #463 V3 fix round 2 (#1731): why the workbench's last check that read the roots
    /// keeps nothing of a game it used, by game ([`RootUnread`]); a game in use that is neither
    /// here nor in `roots` has not been checked since the start.
    pub unread: BTreeMap<String, RootUnread>,
}

/// Workflow #463 V3 fix round 2 (#1731): why the workbench's last check that read the roots
/// keeps nothing of a game in use (no [`StandardPackGoalRoot`]): what a goal page answers instead
/// of `not_checked_yet`, which asking again would not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootUnread {
    /// The game's own root failed at that check (the metadata of its root files, or their
    /// read), and no check since the start read it: the failure the check recorded
    /// (`standard_pack_root_invalid` or `standard_pack_root_unreadable`, with its values).
    Failing(Outcome),
    /// The check found no game root with `schedule.json` for the game (no root directory, no
    /// game root, or a game root without `schedule.json`): nothing of it is checked.
    NoSchedule,
}

/// G-R2s fix round 1, for the gate tests: the declaration files whose metadata reads fail as a
/// file the process may not stat fails (another error than its absence), by path; fix round 3:
/// and the root files a check stats (`schedule.json`, `bundle.json`). Each test names files below
/// its own temporary root, so tests running at once do not meet.
#[cfg(test)]
pub(crate) static DECLARATION_METADATA_FAILS_FOR_TEST: std::sync::Mutex<BTreeSet<PathBuf>> =
    std::sync::Mutex::new(BTreeSet::new());

/// G-R2s fix round 1: whether a gate test makes the metadata of the file at `path` fail
/// ([`DECLARATION_METADATA_FAILS_FOR_TEST`]).
#[cfg(test)]
fn metadata_fails_for_test(path: &Path) -> bool {
    DECLARATION_METADATA_FAILS_FOR_TEST
        .lock()
        .is_ok_and(|failing| failing.contains(path))
}

/// G-R2s fix round 1: outside the gate tests no file's metadata is made to fail.
#[cfg(not(test))]
const fn metadata_fails_for_test(_: &Path) -> bool {
    false
}

/// G-R2s: the marks of the declaration files ([`DECLARATION_FILES`]) of the package whose
/// directory is `package`, in that order.
fn declaration_marks(package: &Path) -> Vec<DeclarationMark> {
    DECLARATION_FILES
        .iter()
        .map(|parts| {
            let path = parts
                .iter()
                .fold(package.to_path_buf(), |path, part| path.join(part));
            match file_mark(&path) {
                Ok(mark) => DeclarationMark::Read(mark),
                Err(_) => DeclarationMark::Failed,
            }
        })
        .collect()
}

/// Workflow #490 ENTRY-A fix round 6 (ruling 4): the game root's files the page recognition of
/// its packages reads beside each package's own (the shared pages, interrupts and navigation),
/// which a placement replaces as root files.
const RECOGNITION_FILES: [&str; 3] = [
    STANDARD_PACK_PAGES_FILE,
    STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_NAVIGATION_FILE,
];

/// Workflow #490 ENTRY-A fix round 6 (ruling 4): what the workbench compares of a game in use to
/// tell that its packages changed without a catalogue's activation, which releases the pairs of
/// its instances (SETASIDE-KEEP, `release_pairs_of_games`): the mark of `bundle.json` (the root's
/// index of its packs, which holds
/// each pack's file and byte counts and no digest, and which `place` writes again only when its
/// bytes change), the marks of the recognition files ([`RECOGNITION_FILES`]) and the marks of
/// each registered package's declaration files ([`DECLARATION_FILES`]; `place` replaces a
/// package's directory whole, so a placement of a package writes both files again).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PairMarks {
    bundle: FileMark,
    recognition: Vec<DeclarationMark>,
    packages: BTreeMap<String, Vec<DeclarationMark>>,
}

impl PairMarks {
    /// The marks of `game_marks`' game, whose root directory is `directory`.
    fn of(game_marks: &GameMarks, directory: &Path) -> Self {
        Self {
            bundle: game_marks.bundle,
            recognition: RECOGNITION_FILES
                .iter()
                .map(|file| match file_mark(&directory.join(file)) {
                    Ok(mark) => DeclarationMark::Read(mark),
                    Err(_) => DeclarationMark::Failed,
                })
                .collect(),
            packages: game_marks.packages.clone(),
        }
    }

    /// Whether these marks tell a change since `kept`: another `bundle.json` or recognition file,
    /// or a package marked both times whose marks differ. A package marked only now (the first
    /// check after a start marks none, the registry not read yet) or only then is no change by
    /// itself: its registration is `bundle.json`'s.
    fn changed_since(&self, kept: &Self) -> bool {
        self.bundle != kept.bundle
            || self.recognition != kept.recognition
            || self.packages.iter().any(|(package_id, marks)| {
                kept.packages
                    .get(package_id)
                    .is_some_and(|then| then != marks)
            })
    }
}

/// The scheduler workbench of one host (composer mode).
pub(super) struct StandardPackWorkbench {
    /// The configuration manifest's subsystems each `requires` must name; `None` when the host
    /// has no manifest (then `requires` is not checked).
    subsystems: Option<BTreeSet<String>>,
    state: Mutex<WorkbenchState>,
    /// RL-1c: notified when a check has ended, for the admission waiting for the first one.
    checked: Condvar,
}

impl StandardPackWorkbench {
    pub(super) fn new(manifest: Option<&RuntimeConfigManifest>) -> Self {
        Self {
            subsystems: enabled_subsystems(manifest),
            state: Mutex::new(WorkbenchState::default()),
            checked: Condvar::new(),
        }
    }
}

/// The enabled subsystems of the configuration manifest, which each `requires` must name; `None`
/// without a manifest.
fn enabled_subsystems(manifest: Option<&RuntimeConfigManifest>) -> Option<BTreeSet<String>> {
    manifest.map(|manifest| {
        manifest
            .subsystems
            .iter()
            .filter(|subsystem| subsystem.enabled)
            .map(|subsystem| subsystem.name.clone())
            .collect()
    })
}

/// What the workbench remembers between two checks (memory only).
#[derive(Default)]
struct WorkbenchState {
    /// The monotonic time of the last check.
    checked_at_ms: Option<u64>,
    /// The bound instances the last composition used.
    bound: BTreeMap<String, StandardPackBinding>,
    /// The marks of each game in use when the last composition read it.
    marks: BTreeMap<String, GameMarks>,
    /// Workflow #490 ENTRY-A fix round 6 (ruling 4): the marks of each game's packages as the
    /// check that last compared them for the entry pairs saw them ([`PairMarks`]), kept apart
    /// from the composition's own, so a change releases its game's pairs at one check only
    /// (SETASIDE-KEEP), whether or not a composition follows.
    pair_marks: BTreeMap<String, PairMarks>,
    /// G-R2s: the packages each game root registered when the workbench last read it, each with
    /// its directory: whose declaration files the next check marks.
    packages: BTreeMap<String, BTreeMap<String, PathBuf>>,
    /// Whether the workbench has read the active generation once (at its first check).
    adopted: bool,
    /// The active generation the workbench last saw, and its composition record when it is a
    /// composed one.
    active_hash: Option<String>,
    active: Option<CompositionRecord>,
    /// The composed procedures of the active composition, by `procedure_ref`.
    procedures: BTreeMap<String, ComposedProcedureRecord>,
    /// Each (game, sha256 or root marks) whose refusal is recorded.
    reported: BTreeSet<(String, String)>,
    /// Each (game, package, sha256) whose `standard_pack_package_unclassified` is recorded.
    unclassified: BTreeSet<(String, String, String)>,
    /// Each static pool reading recorded as unused.
    unused_pools: BTreeSet<String>,
    /// How many times each game's `schedule.json` was opened (acceptance A4).
    schedule_reads: BTreeMap<String, u64>,
    /// Workflow #455 G-R2s round 2: the games in use whose root a check could not compose, set
    /// where the check keeps the active generation ([`note_uncomposed`]; fix round 3: while a
    /// game's own root fails, the failed games and the games the active generation holds
    /// otherwise, [`held_otherwise`]) and cleared by the first composition of every game that
    /// succeeds. Every instance of such a game has no goals in effect.
    uncomposed: BTreeSet<String>,
    /// Workflow #463 V2 fix round 1: the judgement of the variables of each game in use whose
    /// root a check last read with its declarations ([`read_declarations`]), by game; a game
    /// whose root failed at a check keeps the last one (its instances have no goals in effect
    /// meanwhile, so each of its variables reads its default: fix round 2, the table marks its
    /// game unjudged). Fix round 2: with the root's `goals.json` as read.
    roots: BTreeMap<String, StandardPackGoalRoot>,
    /// Workflow #463 V3 fix round 2 (#1731): each game in use of the last check that read the
    /// roots of which [`Self::roots`] keeps nothing, and why ([`RootUnread`]).
    unread_roots: BTreeMap<String, RootUnread>,
    /// Workflow #463 V2 fix round 1: the variable table of those judgements, which the policy
    /// cycle reads from memory after the check ([`HostShared::standard_pack_variables`]). Fix
    /// round 2: built at the end of each check, with the games of [`Self::uncomposed`] unjudged.
    variable_table: StandardPackVariables,
    /// Workflow #515 CATALOG-LOUD: the inputs of the last check whose composition was refused as
    /// a whole; a check that finds them unchanged reads, composes and records nothing. Cleared by
    /// every check that reads the roots, and (fix round 1) by a check that finds the inputs the
    /// active generation was composed from.
    refused_whole: Option<RefusedWhole>,
    /// Workflow #515 CATALOG-LOUD: the key of the refusal as a whole last recorded
    /// ([`whole_refusal_key`]: each composed file's sha256 and the bound instances), so the same
    /// refusal is recorded once, and again for other files or other bound instances. Cleared by a
    /// composition that succeeds and (fix round 1) by a check that finds the inputs the active
    /// generation was composed from, each of which then says so in the daemon's log.
    whole_recorded: Option<String>,
    /// Workflow #515 CATALOG-LOUD, tests only: each daemon line that a recorded refusal as a whole
    /// is over ([`composed_again_line`]), as written.
    #[cfg(test)]
    composed_again: Vec<String>,
}

/// Workflow #515 CATALOG-LOUD: what a check whose composition was refused as a whole composed:
/// the bound instances, and each game's marks as that check read the roots (a switched root's
/// `pack-catalog.json` included).
struct RefusedWhole {
    bound: BTreeMap<String, StandardPackBinding>,
    marks: BTreeMap<String, GameMarks>,
}

/// Workflow #515 CATALOG-LOUD: the key a refusal of the composition as a whole is recorded once
/// under: each composed game's `schedule.json` and, of a switched root, `pack-catalog.json`, by
/// sha256, and the bound instances (alias, game and server).
fn whole_refusal_key(
    schedules: &BTreeMap<String, Vec<u8>>,
    catalogs: &BTreeMap<String, Vec<u8>>,
    bound: &BTreeMap<String, StandardPackBinding>,
) -> String {
    let digests = |files: &BTreeMap<String, Vec<u8>>| {
        files
            .iter()
            .map(|(game, bytes)| (game.clone(), sha256(bytes)))
            .collect::<Vec<_>>()
    };
    format!(
        "composition:{:?} catalogs:{:?} bound:{bound:?}",
        digests(schedules),
        digests(catalogs)
    )
}

/// Workflow #515 CATALOG-LOUD: the daemon's line of a check whose composition succeeded after a
/// refusal as a whole it recorded: the scheduler composes again. The active generation's catalog
/// hash, whether this check activated it (a composition of the rules already active activates
/// nothing), and the bound instances.
fn composed_again_line(catalog_hash: Option<&str>, activated: bool, instances: usize) -> String {
    format!(
        "actingd standard_packs composed_again catalog_hash={} activated={activated} count={instances}",
        catalog_hash.unwrap_or("none")
    )
}

/// Workflow #515 CATALOG-LOUD: writes [`composed_again_line`] of `state` (its active generation
/// and bound instances) to the daemon's log: the refusal as a whole it recorded is over, the
/// generation activated by this check when `activated`. Fix round 1: one writer for a
/// composition that succeeds and for a check that finds the active generation's inputs again.
fn log_composed_again(state: &mut WorkbenchState, activated: bool) {
    let line = composed_again_line(state.active_hash.as_deref(), activated, state.bound.len());
    println!("{line}");
    #[cfg(test)]
    state.composed_again.push(line);
}

/// Workflow #463 V2 fix round 1: the key under which a game's `goals.json` that could not be read
/// is recorded once (`report_once`), cleared when the file reads again.
const GOALS_UNREADABLE_KEY: &str = "goals:unreadable";
/// Workflow #455 RR1: the key under which a game's `goal-tables.json` that could not be read is
/// recorded once, cleared when the file reads again.
const GOAL_TABLES_UNREADABLE_KEY: &str = "goal-tables:unreadable";
/// #503 SPC-1: the prefix of the key under which a rule that names an outcome key its package
/// does not declare is recorded once (`report_once`), the rule's id after it; cleared when the
/// game is composed without it.
const UNDECLARED_OUTCOME_KEY: &str = "outcome-undeclared:";
/// Workflow #506 S4: the prefix of the key under which a rule whose package presses a dialog's
/// maximum and that does not opt in to its dispatch's values is recorded once, the rule's id after
/// it; cleared when the game is composed without it.
const MAXIMUM_NOT_OPTED_IN_KEY: &str = "maximum-not-opted-in:";
/// STOP-LINT: the prefix of the key under which an end on which a run did nothing that a rule,
/// bounded by nothing of its own, does not stop on is recorded once, the rule's id and the end's
/// key after it; cleared when the game is composed without it.
const END_NOT_STOPPED_KEY: &str = "end-not-stopped:";
/// TIME-LINT: the prefix of the key under which a rule whose trigger waits on a clock that fixes a
/// time no reset of the file gives is recorded once, the rule's id after it; cleared when the game
/// is composed without it.
const CLOCK_FIXED_KEY: &str = "clock-fixed:";
/// PROFILE-LINT: the prefix of the key under which a server of a game's rules without an activity
/// profile is recorded once, the server after it; cleared when the game is composed with one.
const PROFILE_MISSING_KEY: &str = "profile-missing:";

/// Workflow #463 V2 fix round 1: the workbench's variable table as the policy cycle holds it,
/// shared with the workbench until its next read of a root replaces it.
pub(super) type StandardPackVariables = Arc<VariableTable>;

/// Workflow #455 G-R2s round 2 (register §1.369; `contracts/resource-targets.md`, "A game whose
/// root cannot be composed"): at a check whose composition is refused (as a whole, or no
/// refused game can be taken out), notes as uncomposed `failed`, the games whose own root failed
/// at this check (fix round 3), and every game in use whose marks this check did not find equal to
/// those of its last composed read (`state.marks`): a game whose files have not changed since is
/// composed in the active generation as it is now, its marks those of its declarations; any other
/// may have changed into something the active generation does not hold. A game whose metadata
/// failed has no marks here, so it is noted too. A failed root whose other games compose is
/// [`held_otherwise`]'s instead.
fn note_uncomposed(
    state: &mut WorkbenchState,
    games: &BTreeSet<String>,
    marks: &BTreeMap<String, GameMarks>,
    failed: &BTreeSet<String>,
) {
    for game in games {
        let current = marks.get(game);
        if failed.contains(game) || current.is_none() || current != state.marks.get(game) {
            state.uncomposed.insert(game.clone());
        }
    }
}

/// Workflow #455 G-R2s fix round 3 (register §1.369; C.1, the coordinator's ruling of 11-14):
/// while a game's own root fails, the games in use whose tasks the active generation `active` does
/// not hold as `composition`, the other games' roots as they are now, composes them: a task of the
/// game (its instance bound to it in `bound`) in `active` that `composition` does not compose with
/// the same id and procedure. Any other game's tasks run in the active generation as its files
/// give them now, so its goals stay in effect, also at the first check after a start (when the
/// workbench holds no marks yet). A game whose root failed is in no `composition`, so each of its
/// tasks in `active` names it too. Fix round 4: the check records each other game voided this way,
/// one `resource_target_root_uncomposed` naming it at each check that voids it. Workflow #455
/// G-R2x (register §1.499): the irreversible mark is compared no more (no composition writes it,
/// and nothing reads it in an active generation of before that carries it).
fn held_otherwise(
    composition: &StandardPackComposition,
    active: Option<&CompiledCatalog>,
    bound: &BTreeMap<String, StandardPackBinding>,
) -> BTreeSet<String> {
    let composed = composition
        .compiled()
        .catalog()
        .tasks
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect::<BTreeMap<_, _>>();
    let mut games = BTreeSet::new();
    for task in active
        .into_iter()
        .flat_map(|catalog| &catalog.catalog().tasks.tasks)
    {
        let actingcommand_policy::ScopeSelector::Instance { instance_id } = &task.scope else {
            continue;
        };
        let Some(binding) = bound.get(instance_id) else {
            continue;
        };
        let held = composed
            .get(task.id.as_str())
            .is_some_and(|now| now.procedure_ref == task.procedure_ref);
        if !held {
            games.insert(binding.game_id.clone());
        }
    }
    games
}

/// G-R2s fix round 3, for the gate tests: the standard-pack roots whose composer refusals the
/// workbench takes as refusals of games no round composed, by root, so that its return without
/// progress ([`take_refused_schedule`]) is reached: a refusal the composer gives names only a game
/// it composed, so no root on disk reaches it. Each test names its own temporary root.
#[cfg(test)]
pub(crate) static REFUSALS_NAME_UNCOMPOSED_FOR_TEST: std::sync::Mutex<BTreeSet<PathBuf>> =
    std::sync::Mutex::new(BTreeSet::new());

/// The `schedule.json` bytes of the refused game `game`, taken out of `schedules`; `None` when no
/// round composed it. G-R2s fix round 3, under the gate tests: `None` for every game below a root
/// [`REFUSALS_NAME_UNCOMPOSED_FOR_TEST`] names, the game taken out all the same.
#[cfg(test)]
fn take_refused_schedule(
    schedules: &mut BTreeMap<String, Vec<u8>>,
    game: &str,
    root: Option<&Path>,
) -> Option<Vec<u8>> {
    let taken = schedules.remove(game);
    let uncomposed = root.is_some_and(|root| {
        REFUSALS_NAME_UNCOMPOSED_FOR_TEST
            .lock()
            .is_ok_and(|roots| roots.contains(root))
    });
    if uncomposed { None } else { taken }
}

/// The `schedule.json` bytes of the refused game `game`, taken out of `schedules`; `None` when no
/// round composed it.
#[cfg(not(test))]
fn take_refused_schedule(
    schedules: &mut BTreeMap<String, Vec<u8>>,
    game: &str,
    _root: Option<&Path>,
) -> Option<Vec<u8>> {
    schedules.remove(game)
}

/// The composition record of a composed generation (`standard-packs.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompositionRecord {
    schema_version: String,
    rules_digest: String,
    /// Each game in use, with the sha256 of the `schedule.json` it composed (`None`: no rules).
    games: BTreeMap<String, Option<String>>,
    procedures: Vec<ComposedProcedureRecord>,
    /// The composed pool ids.
    pools: Vec<String>,
}

/// One composed procedure: the package a `package.<package_id>` procedure runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComposedProcedureRecord {
    procedure_ref: String,
    game_id: String,
    package_id: String,
    directory: String,
}

/// One game root as the composer reads it.
struct ScheduleGame {
    root: StandardPackRoot,
    maintenance: Vec<BundleMaintenance>,
    /// `schedule.json`'s bytes; `None` when the root holds none.
    schedule: Option<Vec<u8>>,
    /// G-R2s: the declarations of every package the root registers, read when the root holds
    /// `schedule.json` (the composer's required input); `None` without it.
    declarations: Option<RootDeclarations>,
    /// Workflow #477 CV-2: of a `schedule.json` that names `catalog_business`, the mark of
    /// `pack-catalog.json` taken just before it was read (`Some(None)`: the root holds none);
    /// `None` for any other root, whose catalog is not looked at.
    catalog_mark: Option<FileMark>,
    /// CV-2: that file's bytes, which the composer takes the rules' business part from.
    catalog: Option<Vec<u8>>,
}

/// G-R2s (register §1.369): one game root's package declarations as the composer takes them.
struct RootDeclarations {
    /// Which packages can do something irreversible, by the whole root, and which could not be
    /// read.
    irreversible: IrreversiblePackages,
    /// The reader's refusal of each package it could not read, by package id.
    refusals: BTreeMap<String, Outcome>,
    /// Each package's directory and the marks of its declaration files, taken just before the
    /// reader read it, by package id: what the workbench's next check compares.
    marks: BTreeMap<String, PackageMarks>,
    /// Workflow #463 V2 fix round 1: the root's `goals.json` as the contract crate's reader read
    /// it, the parsed document or its refusal (the one read of the file a reader of the Runtime
    /// makes).
    goals: RootGoals,
    /// Workflow #463 V2 fix round 1: the root's variables as judged over the whole root (every
    /// package of the registry, `goals.json`; until Workflow #455 G-SLx the rule of
    /// irreversibility too).
    variables: RootVariableJudgement,
    /// Workflow #455 RR1: the root's `goal-tables.json` as the contract crate's reader read it,
    /// with `goals.json`, once per content ([`RootGoalTables::read`]).
    goal_tables: RootGoalTables,
    /// #503 SPC-1 (register §1.567): the outcome keys each package the reader read declares (its
    /// entry task's `scheduling_outcome` mappings), by package id; a package it could not read
    /// has none here, and its rules are not judged.
    outcome_keys: BTreeMap<String, BTreeSet<String>>,
    /// Workflow #506 S4 (register §1.572): of each package the reader read, the operation of its
    /// entry task that presses a dialog's maximum, `None` for one without; a package it could not
    /// read is not here, and its rules are not judged.
    maximum_presses: BTreeMap<String, Option<String>>,
    /// STOP-LINT: of each package the reader read, the keys of its entry task's normal ends on
    /// which a run did nothing; a package it could not read is not here, and its rules are not
    /// judged.
    no_effect_end_keys: BTreeMap<String, Vec<String>>,
}

/// G-R2s: one package's directory and the marks of its declaration files.
struct PackageMarks {
    directory: PathBuf,
    marks: Vec<DeclarationMark>,
}

/// G-R2s (register §1.369; `contracts/standard-pack-schedule.md`, "The irreversible mark"): what
/// every package `root`'s registry lists provides and, fix round 3, what its remedies list
/// (`RemedyDeclarations::declared_capabilities`), each read below the game root `directory`
/// through the reader the goal check uses (`PreparedContainedTask::read_remedy_declarations`), into
/// the one copy of the rule ([`IrreversiblePackages::new`]). Each package's declaration files are
/// marked first ([`declaration_marks`]), so a file that changes after its mark is seen by the next
/// check. A package one of whose marked files could not be stat'ed, or that the reader refuses,
/// could not be read: never "reversible".
///
/// Workflow #463 V2 fix round 1 (register §1.382; `contracts/package-variables.md`, "A variable
/// that does not apply"; the coordinator's ruling): the same read answers the variables each
/// package declares and the fact keys its designated effects read their caps from, and the root's
/// `goals.json` of `game`, read once with the contract crate's reader ([`RootGoals::read`]). The
/// contract crate's judgement of the root's variables (`judge_root_variables`, fix round 2: the
/// one copy of the rules of "does not apply", which `standard-pack check` calls too) then runs
/// over every package of the registry, held ones included, with the goal document as the reader
/// read it (an accepted file's entries take the names they use for anything but a placement, a
/// refused one takes none, one that could not be read keeps every other name of the root from
/// applying, `goals_unreadable`); Workflow #455 G-SLx (register §1.501): no longer with the rule
/// of irreversibility built here, which serves the composer alone since. Fix round 2: each
/// package that could not be read is kept with the state of its files ([`files_state`]). Workflow
/// #455 RR1: and the root's `goal-tables.json`, parsed only when its content is not that of
/// `kept_tables`, what the workbench keeps of the root ([`RootGoalTables::read`]).
fn read_declarations(
    directory: &Path,
    game: &str,
    root: &StandardPackRoot,
    kept_tables: Option<&RootGoalTables>,
) -> RootDeclarations {
    let mut declared = BTreeMap::new();
    let mut refusals = BTreeMap::new();
    let mut marks = BTreeMap::new();
    let mut variables = Vec::new();
    let mut unreadable = BTreeMap::new();
    let mut outcome_keys = BTreeMap::new();
    let mut maximum_presses = BTreeMap::new();
    let mut no_effect_end_keys = BTreeMap::new();
    for package_id in root.registry.package_ids() {
        let Some(entry) = root.registry.get(package_id) else {
            declared.insert(package_id.to_owned(), None);
            unreadable.insert(package_id.to_owned(), files_state(&[], None));
            continue;
        };
        let package = directory.join(&entry.directory);
        #[cfg(test)]
        DECLARATIONS_READ_FOR_TEST.with(|read| read.set(read.get() + 1));
        let package_marks = declaration_marks(&package);
        let capabilities = if package_marks.contains(&DeclarationMark::Failed) {
            unreadable.insert(package_id.to_owned(), files_state(&package_marks, None));
            None
        } else {
            match PreparedContainedTask::read_remedy_declarations(
                DECLARATIONS_LABEL,
                &package,
                Instant::now() + DECLARATIONS_BUDGET,
            ) {
                // Fix round 3: what it provides and what its remedies list.
                Ok(declarations) => {
                    let capabilities = declarations.declared_capabilities();
                    // #503 SPC-1: and the outcome keys it declares.
                    outcome_keys.insert(
                        package_id.to_owned(),
                        declarations
                            .outcome_keys
                            .iter()
                            .cloned()
                            .collect::<BTreeSet<_>>(),
                    );
                    // Workflow #506 S4: and the step that presses a dialog's maximum, if any.
                    maximum_presses.insert(package_id.to_owned(), declarations.maximum_press);
                    // STOP-LINT: and its ends on which a run did nothing.
                    no_effect_end_keys
                        .insert(package_id.to_owned(), declarations.no_effect_end_keys);
                    // Workflow #463 V2 fix round 1: and what it declares of variables.
                    variables.push(RootPackageVariables {
                        package_id: package_id.to_owned(),
                        variables: declarations.variables,
                        cap_fact_keys: declarations.cap_fact_keys,
                    });
                    Some(capabilities)
                }
                Err(error) => {
                    let refusal = error.outcome();
                    unreadable.insert(
                        package_id.to_owned(),
                        files_state(&package_marks, Some(&refusal)),
                    );
                    refusals.insert(package_id.to_owned(), refusal);
                    None
                }
            }
        };
        declared.insert(package_id.to_owned(), capabilities);
        marks.insert(
            package_id.to_owned(),
            PackageMarks {
                directory: package,
                marks: package_marks,
            },
        );
    }
    let irreversible = IrreversiblePackages::new(declared);
    let goals = RootGoals::read(directory, game);
    let judged = judge_root_variables(&variables, goals.document());
    let judgement = RootVariableJudgement::new(&variables, judged, unreadable);
    let goal_tables = RootGoalTables::read(directory, game, kept_tables);
    RootDeclarations {
        irreversible,
        refusals,
        marks,
        goals,
        variables: judgement,
        goal_tables,
        outcome_keys,
        maximum_presses,
        no_effect_end_keys,
    }
}

/// G-R2s: the `standard_pack_package_unreadable` of the package `package_id` of `game` (keys
/// `game`, `package_id`), with the reader's refusal as its cause when `files`' reader refused it
/// (none when one of its declaration files could not be stat'ed): the workbench records it, and
/// check-config shows it (fix round 1).
fn unreadable_package(game: &str, package_id: &str, files: Option<&ScheduleGame>) -> Outcome {
    let outcome = Outcome::new(SharedCode::StandardPackPackageUnreadable)
        .game(game)
        .package_id(package_id);
    match files
        .and_then(|files| files.declarations.as_ref())
        .and_then(|declarations| declarations.refusals.get(package_id))
    {
        Some(refusal) => outcome.caused_by(refusal.clone()),
        None => outcome,
    }
}

/// Workflow #463 V2 fix round 2 (`contracts/package-variables.md`, "A variable that does not
/// apply"): the `standard_pack_goals_not_applied` of `game`'s `goals.json` at `path` for the
/// reason `failure` (keys `game`, `path`, `goals_failure`): the root runs, and only its goal
/// document is not applied. The caller links the cause: the reader's refusal or the operating
/// system's failure.
fn goals_not_applied(game: &str, path: &Path, failure: GoalsFailure) -> Outcome {
    Outcome::new(StandardPackGoalsCode::NotApplied)
        .operation(HostLocation::StandardPackRead)
        .game(game)
        .path(path)
        .goals_failure(failure)
}

/// Workflow #455 RR1 fix round 1 (`contracts/standard-pack-goal-tables.md`, "Who reads it"): the
/// `standard_pack_goal_tables_not_applied` of `game`'s `goal-tables.json` at `path` for the reason
/// `failure`, with the members of [`goals_not_applied`]: the root runs and every entry of its
/// `goals.json` applies but the `records` entries. A code of its own, as its consequence is not
/// `goals.json`'s. The caller links the cause.
fn goal_tables_not_applied(game: &str, path: &Path, failure: GoalsFailure) -> Outcome {
    Outcome::new(StandardPackGoalsCode::TablesNotApplied)
        .operation(HostLocation::StandardPackRead)
        .game(game)
        .path(path)
        .goals_failure(failure)
}

/// ROUT-L RL-1b, pending decision 58 (recommended A): the bound instances whose games are in
/// use. Every configured instance is; an operator pause does not unload a game's rules. Answer B
/// would leave out an instance under a whole-instance pause here.
fn games_in_use(identities: &[(String, String, String)]) -> BTreeMap<String, StandardPackBinding> {
    identities
        .iter()
        .map(|(alias, game_id, server_id)| {
            (
                alias.clone(),
                StandardPackBinding {
                    game_id: game_id.clone(),
                    server_id: server_id.clone(),
                },
            )
        })
        .collect()
}

/// Workflow #513 B1-1b and B1-3a: the procedures of `game_id` the workbench's composition holds,
/// by reference.
fn game_procedures(state: &WorkbenchState, game_id: &str) -> BTreeSet<String> {
    state
        .procedures
        .values()
        .filter(|procedure| procedure.game_id == game_id)
        .map(|procedure| procedure.procedure_ref.clone())
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

/// Workflow #455 RR3 (register §1.538, ruling 1): what the needs computed from stored records read
/// of one game root the workbench keeps: the `records` entries of its accepted `goals.json` (none
/// for a file absent, refused or unreadable) and its accepted `goal-tables.json` with its sha256
/// (none otherwise). Workflow #455 RR4b-1: the goal page's view reads it of the same root, by this
/// one function.
pub(super) fn records_root(root: &StandardPackGoalRoot) -> RecordsRoot {
    let entries = match &root.goals {
        RootGoals::Accepted(goals) => goals
            .entries
            .iter()
            .filter_map(|entry| match &entry.kind {
                DeclaredGoalKind::Records { table, .. } => {
                    Some((entry.name.clone(), table.clone()))
                }
                _ => None,
            })
            .collect(),
        RootGoals::Absent | RootGoals::Refused { .. } | RootGoals::Unreadable(_) => BTreeMap::new(),
    };
    let tables = match &root.goal_tables {
        RootGoalTables::Accepted { sha256, tables } => Some((Arc::clone(tables), sha256.clone())),
        RootGoalTables::Absent | RootGoalTables::Refused { .. } | RootGoalTables::Unreadable(_) => {
            None
        }
    };
    RecordsRoot { entries, tables }
}

/// Workflow #463 V2 fix round 2: the state of the files of a package the workbench could not
/// read, from the marks of its declaration files (`marks`, none for a package without a registry
/// entry) and the reader's refusal when it refused it: what "once" of
/// `goal_value_package_unreadable` is counted by, with the instance and the package. An opaque
/// text, in memory only; it changes when a marked file changes or the refusal does.
fn files_state(marks: &[DeclarationMark], refusal: Option<&Outcome>) -> String {
    let refusal = refusal.map_or("", |refusal| refusal.code().as_str());
    sha256(format!("{marks:?}|{refusal}").as_bytes())
}

/// The mark of the file at `path`. G-R2s fix round 3: under the gate tests, a file the metadata
/// seam names fails as a file the process may not stat ([`DECLARATION_METADATA_FAILS_FOR_TEST`]).
fn file_mark(path: &Path) -> Result<FileMark, RootFailure> {
    if metadata_fails_for_test(path) {
        return Err(RootFailure::Unreadable {
            path: path.to_owned(),
            error: io::Error::from(io::ErrorKind::PermissionDenied),
            op: IoOp::Metadata,
        });
    }
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some((metadata.len(), metadata.modified().ok()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RootFailure::Unreadable {
            path: path.to_owned(),
            error,
            op: IoOp::Metadata,
        }),
    }
}

/// Reads one game root for the composer: its root files by the contract crate's one check, the
/// bundle's maintenance entries, and `schedule.json` when it holds one (counted in `reads`);
/// G-R2s: with `schedule.json`, the declarations of every package its registry lists
/// ([`read_declarations`]; Workflow #455 RR1: `kept_tables` is the `goal-tables.json` the
/// workbench keeps of the root, `None` for a reader that keeps none). `None` when the directory
/// holds no game root.
fn read_schedule_game(
    directory: &Path,
    game: &str,
    reads: &mut BTreeMap<String, u64>,
    kept_tables: Option<&RootGoalTables>,
) -> Result<Option<ScheduleGame>, RootFailure> {
    let path_of = |file: &str| directory.join(file);
    let bundle = read_root_file(&path_of(STANDARD_PACK_BUNDLE_FILE))?;
    let pages = read_root_file(&path_of(STANDARD_PACK_PAGES_FILE))?;
    let interrupts = read_root_file(&path_of(STANDARD_PACK_INTERRUPTS_FILE))?;
    let navigation = read_root_file(&path_of(STANDARD_PACK_NAVIGATION_FILE))?;
    // Workflow #392 DA-4: checked as every reader checks it, so no reader accepts what another
    // refuses.
    let display_layout = read_root_file(&path_of(STANDARD_PACK_DISPLAY_LAYOUT_FILE))?;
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
    let Some(root) = root else {
        return Ok(None);
    };
    let maintenance = bundle
        .as_deref()
        .and_then(|bundle| serde_json::from_slice::<BundleIndex>(bundle).ok())
        .map(|index| index.maintenance().to_vec())
        .unwrap_or_default();
    let schedule_path = path_of(STANDARD_PACK_SCHEDULE_FILE);
    let schedule = if schedule_path.exists() {
        *reads.entry(game.to_owned()).or_default() += 1;
        read_root_file(&schedule_path)?
    } else {
        None
    };
    let declarations = schedule
        .as_ref()
        .map(|_| read_declarations(directory, game, &root, kept_tables));
    // Workflow #477 CV-2: a file that names `catalog_business` is read with `pack-catalog.json`,
    // marked just before it is read, so a change after the mark is seen by the next check.
    let (catalog_mark, catalog) = match &schedule {
        Some(bytes) if standard_pack_schedule_takes_catalog(bytes) => {
            let path = path_of(STANDARD_PACK_CATALOG_FILE);
            let mark = file_mark(&path)?;
            (Some(mark), read_root_file(&path)?)
        }
        _ => (None, None),
    };
    Ok(Some(ScheduleGame {
        root,
        maintenance,
        schedule,
        declarations,
        catalog_mark,
        catalog,
    }))
}

impl CompositionRecord {
    fn of(composition: &StandardPackComposition) -> Self {
        Self {
            schema_version: COMPOSITION_RECORD_SCHEMA.to_owned(),
            rules_digest: composition.rules_digest().to_owned(),
            games: composition
                .games()
                .iter()
                .map(|game| (game.game_id.clone(), game.schedule_sha256.clone()))
                .collect(),
            procedures: composition
                .manifest()
                .iter()
                .map(|procedure| ComposedProcedureRecord {
                    procedure_ref: procedure.procedure_ref.clone(),
                    game_id: procedure.game_id.clone(),
                    package_id: procedure.package_id.clone(),
                    directory: procedure.directory.clone(),
                })
                .collect(),
            pools: composition
                .compiled()
                .catalog()
                .pools
                .pools
                .iter()
                .map(|pool| pool.id.clone())
                .collect(),
        }
    }
}

/// #428 SCHED-C1b: one game's provenance as the composer gives it, as the entries of
/// `config.catalog_provenance`: the fixed values, then the valuations, each by the pack's hand,
/// then by the model's export, each list in file order.
fn provenance_entries(game: &str, provenance: &BenefitProvenance) -> Vec<CatalogProvenanceEntry> {
    let kinds = [
        (CatalogValueKind::FixedValue, &provenance.fixed_value),
        (CatalogValueKind::Valuation, &provenance.valuation),
    ];
    let mut entries = Vec::new();
    for (kind, origins) in kinds {
        for (origin, ids) in [
            (CatalogValueOrigin::Pack, &origins.pack),
            (CatalogValueOrigin::Model, &origins.model),
        ] {
            for id in ids {
                entries.push(CatalogProvenanceEntry {
                    game: game.to_owned(),
                    kind,
                    origin,
                    id: id.clone(),
                });
            }
        }
    }
    entries
}

/// The composer's per-game files of every game of `read` whose rules `schedule` gives (`None`
/// leaves the game out), each with its root, its maintenance entries and, G-R2s, the
/// irreversibility of its packages as [`read_declarations`] read them: a game whose root holds
/// `schedule.json` always has them, so a game without them is left out too. Workflow #477 CV-2:
/// with the `pack-catalog.json` `catalog` gives for it (a switched file's, or none).
fn composer_inputs<'a>(
    read: &'a BTreeMap<String, ScheduleGame>,
    schedule: impl Fn(&str) -> Option<&'a [u8]>,
    catalog: impl Fn(&str) -> Option<&'a [u8]>,
) -> BTreeMap<String, StandardPackGameFiles<'a>> {
    read.iter()
        .filter_map(|(game, files)| {
            let schedule = schedule(game.as_str())?;
            let declarations = files.declarations.as_ref()?;
            Some((
                game.clone(),
                StandardPackGameFiles {
                    schedule,
                    root: &files.root,
                    maintenance: files.maintenance.as_slice(),
                    irreversible: &declarations.irreversible,
                    catalog: catalog(game.as_str()),
                },
            ))
        })
        .collect()
}

/// The refusal record of one issue of `game`'s `schedule.json` at `path`; Workflow #477 CV-2: or
/// of its `pack-catalog.json`, at the path of the file the issue names.
fn schedule_refusal(game: &str, path: &Path, issue: &StandardPackRuleIssue) -> Outcome {
    RootFailure::Invalid {
        path: path.to_owned(),
        issue: issue.issue.clone(),
    }
    .outcome(Some(game))
}

impl HostShared {
    /// ROUT-L RL-1b: the scheduler workbench's keys in effect.
    fn standard_pack_workbench_settings(
        &self,
    ) -> RuntimeHostResult<actingcommand_runtime_config::StandardPackWorkbenchConfig> {
        lock(&self.runtime_config, HostLocation::StandardPackRead)?
            .standard_pack_workbench()
            .map_err(|failure| {
                RuntimeHostError::fatal(
                    failure.failure_code(),
                    HostLocation::StandardPackRead,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// ROUT-L RL-1b (model §3.3): the workbench's check at the start of a policy cycle at
    /// `monotonic_ms`; nothing in configured mode, and nothing until `check_interval_ms` has
    /// passed since the last check. A refused file or root is recorded and never fails the
    /// cycle; only a ledger, store or state failure does.
    pub(super) fn check_standard_pack_rules(&self, monotonic_ms: u64) -> RuntimeHostResult<()> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(());
        };
        let settings = self.standard_pack_workbench_settings()?;
        let mut state = lock(&workbench.state, HostLocation::StandardPackRead)?;
        if state.checked_at_ms.is_some_and(|checked| {
            monotonic_ms.saturating_sub(checked) < settings.check_interval_ms
        }) {
            return Ok(());
        }
        state.checked_at_ms = Some(monotonic_ms);
        let checked = self
            .policy()
            .and_then(|policy| lock(policy, HostLocation::StandardPackRead))
            .and_then(|policy| policy.set_cached_generations(settings.cached_generations))
            .and_then(|()| self.refresh_standard_pack_rules(workbench, &mut state));
        // Workflow #463 V2 fix round 2 (the coordinator's ruling on the review's point 1): the
        // table the policy cycle reads, of the judgements kept, and with every game whose root no
        // check judges now (`uncomposed`: its root failed its check, or its composition was
        // refused or not activated) unjudged, so each of its variables reads its default with
        // `root_unchecked`, as its instances have no goals in effect.
        let table = VariableTable::of_roots(
            state
                .roots
                .iter()
                .map(|(game, kept)| (game, &kept.variables)),
            &state.uncomposed,
        );
        state.variable_table = Arc::new(table);
        // RL-1c: the admission after start waits for the first check; whatever this check's
        // result, the procedure bindings it leaves are the ones to admit.
        drop(state);
        workbench.checked.notify_all();
        checked
    }

    /// ROUT-L RL-1c (#411; `pack_admission.rs`, the admission after start): in composer mode the
    /// procedure bindings are the composition's, which the workbench installs at its first check
    /// (the active composed generation's, then the composition of the files as they are). Waits
    /// until that check has ended and answers `true`, or answers `false` once a stop is
    /// requested first. Without a workbench (configured mode) it answers `true` at once.
    pub(super) fn await_first_standard_pack_check(&self) -> RuntimeHostResult<bool> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(true);
        };
        let mut state = lock(&workbench.state, HostLocation::CheckPackAdmission)?;
        // A check holds the state for its whole run, so a set `checked_at_ms` seen here is a
        // check that has ended.
        while state.checked_at_ms.is_none() {
            if self.fatal.is_shutdown_requested() {
                return Ok(false);
            }
            state = workbench
                .checked
                .wait_timeout(state, FIRST_CHECK_WAIT_TICK)
                .map_err(|_| lock_poison_error(HostLocation::CheckPackAdmission))?
                .0;
        }
        Ok(true)
    }

    /// Workflow #513 B1-1b: in composer mode, waits until a check of the workbench has
    /// composed with `instance_alias` bound (an instance added while the Runtime runs) and answers
    /// the package locations of the procedures of `game_id` that composition binds, the bindings
    /// the admission after start admits for that game; `None` in configured mode, whose bindings
    /// are the configuration's, admitted after the start, and once a stop is requested first. A
    /// check that cannot compose the game keeps it waiting, until a later check does or the stop.
    pub(super) fn await_composed_game_packages(
        &self,
        instance_alias: &str,
        game_id: &str,
    ) -> RuntimeHostResult<Option<BTreeSet<String>>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        let mut state = lock(&workbench.state, HostLocation::CheckPackAdmission)?;
        // A check holds the state for its whole run, so a binding seen here is a check's that
        // has ended.
        while !state.bound.contains_key(instance_alias) {
            if self.fatal.is_shutdown_requested() {
                return Ok(None);
            }
            state = workbench
                .checked
                .wait_timeout(state, FIRST_CHECK_WAIT_TICK)
                .map_err(|_| lock_poison_error(HostLocation::CheckPackAdmission))?
                .0;
        }
        let procedures = game_procedures(&state, game_id);
        drop(state);
        self.bound_package_paths(&procedures).map(Some)
    }

    /// Workflow #513 B1-3a (the coordinator's ruling 78): in composer mode, the package locations
    /// of the procedures of `game_id` the workbench's composition binds now, as
    /// [`Self::await_composed_game_packages`] reads them, without waiting for a check; none in
    /// configured mode, whose bindings are the configuration's.
    pub(super) fn composed_game_packages(
        &self,
        game_id: &str,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(BTreeSet::new());
        };
        let procedures = {
            let state = lock(&workbench.state, HostLocation::CheckPackAdmission)?;
            game_procedures(&state, game_id)
        };
        self.bound_package_paths(&procedures)
    }

    /// The package locations the host's procedure manifest binds `procedures` to.
    fn bound_package_paths(
        &self,
        procedures: &BTreeSet<String>,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        Ok(
            lock(&self.procedure_manifest, HostLocation::CheckPackAdmission)?
                .as_ref()
                .map(|manifest| {
                    manifest
                        .bindings()
                        .filter(|binding| procedures.contains(binding.procedure_ref()))
                        .filter_map(crate::ProcedureBinding::package_path)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    /// Workflow #442 REM-1 (register §1.326; `contracts/remedies.md` section 7.1): at start, in
    /// composer mode, the workbench adopts the active generation `policy` loaded, as its first
    /// check would: the procedure bindings of its composition record are the host's procedure
    /// manifest before the start's remedy recovery builds the table from it. The first check then
    /// finds the generation adopted and does not adopt it again; it still reads every game in use
    /// and composes as before. Nothing in configured mode. A generation that is not a composed
    /// one, or whose record cannot be used, gives the manifest that binds no procedure, as the
    /// check gives it.
    pub(super) fn adopt_standard_pack_generation_on_start(
        &self,
        policy: &PolicyHost,
    ) -> RuntimeHostResult<()> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(());
        };
        let active = policy.active_generation();
        let record = match &active {
            Some(generation) if generation.catalog_id() == STANDARD_PACKS_CATALOG_ID => {
                policy.composition_record(generation.catalog_hash())?
            }
            _ => None,
        };
        let mut state = lock(&workbench.state, HostLocation::StandardPackRead)?;
        self.adopt_active_generation(
            &mut state,
            active.map(|generation| generation.catalog_hash().to_owned()),
            record,
            self.standard_packs.root(),
        )
    }

    /// Adopts the active generation `active_hash` with `record`, its composition record as read
    /// (`None` when it is no composed one or has none): its record when it is one of this schema,
    /// and every game in use read again at the next check. Until a composition succeeds the
    /// cycle runs the active generation's own procedures (none without a composed one): a broken
    /// root never leaves the cycle without a manifest.
    fn adopt_active_generation(
        &self,
        state: &mut WorkbenchState,
        active_hash: Option<String>,
        record: Option<Vec<u8>>,
        root: Option<&Path>,
    ) -> RuntimeHostResult<()> {
        state.adopted = true;
        state.active = record
            .and_then(|bytes| serde_json::from_slice::<CompositionRecord>(&bytes).ok())
            .filter(|record| record.schema_version == COMPOSITION_RECORD_SCHEMA);
        state.active_hash = active_hash;
        state.marks.clear();
        let record = state.active.clone().unwrap_or_else(|| CompositionRecord {
            schema_version: COMPOSITION_RECORD_SCHEMA.to_owned(),
            rules_digest: String::new(),
            games: BTreeMap::new(),
            procedures: Vec::new(),
            pools: Vec::new(),
        });
        self.install_composed_manifest(&record, root)?;
        state.procedures = record
            .procedures
            .iter()
            .map(|procedure| (procedure.procedure_ref.clone(), procedure.clone()))
            .collect();
        Ok(())
    }

    /// SETASIDE-KEEP: the workbench's check found the packages of the games `changed` changed: the
    /// pairs (ENTRY-A's and #503 PACE's) of each instance `bound` (by alias) to one of them are
    /// released with their evidence, and so are those of an instance whose game the check cannot
    /// tell (no binding of its alias); every other pair stays as it is, set aside if it was. A
    /// composition instantiates a game's rules for the instances bound to it alone, so a pair's
    /// game is its instance's.
    fn release_pairs_of_games(
        &self,
        bound: &BTreeMap<String, StandardPackBinding>,
        changed: &BTreeSet<String>,
    ) -> RuntimeHostResult<()> {
        let unchanged = lock(&self.registered_instances, HostLocation::StandardPackRead)?
            .iter()
            .filter(|(_, instance)| {
                bound
                    .get(&instance.instance_alias)
                    .is_some_and(|binding| !changed.contains(&binding.game_id))
            })
            .map(|(instance_id, _)| *instance_id)
            .collect::<BTreeSet<_>>();
        let change = |instance_id: InstanceId, _: &str| {
            if unchanged.contains(&instance_id) {
                PairChange::Kept
            } else {
                PairChange::Released
            }
        };
        self.change_entry_pairs(&change)?;
        self.change_failure_pairs(&change)
    }

    fn refresh_standard_pack_rules(
        &self,
        workbench: &StandardPackWorkbench,
        state: &mut WorkbenchState,
    ) -> RuntimeHostResult<()> {
        let identities = lock(&self.policy_inputs, HostLocation::ReadPolicyInputs)?
            .as_ref()
            .map(|inputs| {
                inputs
                    .instance_identities()
                    .map(|identity| {
                        (
                            identity.instance_id.to_owned(),
                            identity.game_id.to_owned(),
                            identity.server_id.to_owned(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let bound = games_in_use(&identities);
        let root = self.standard_packs.root().map(Path::to_path_buf);
        let active = lock(self.policy()?, HostLocation::StandardPackRead)?.active_generation();
        let active_hash = active
            .as_ref()
            .map(|generation| generation.catalog_hash().to_owned());
        if !state.adopted || state.active_hash != active_hash {
            // The active generation is not the one the workbench last adopted or activated (a
            // switch by another writer; #442 REM-1: the start adopts the one it loads, so its
            // first check does not adopt it again).
            let record = match &active {
                Some(generation) if generation.catalog_id() == STANDARD_PACKS_CATALOG_ID => {
                    lock(self.policy()?, HostLocation::StandardPackRead)?
                        .composition_record(generation.catalog_hash())?
                }
                _ => None,
            };
            self.adopt_active_generation(state, active_hash, record, root.as_deref())?;
        }
        let games = bound
            .values()
            .map(|binding| binding.game_id.clone())
            .collect::<BTreeSet<_>>();
        let mut marks = BTreeMap::new();
        // G-R2s fix round 3 (C.1): the games whose own root failed at this check, its metadata or
        // its read. Each is recorded and left out of this check's reading; the others are marked,
        // read and composed as ever.
        let mut failed_roots = BTreeSet::new();
        // Workflow #463 V3 fix round 2 (#1731): and the failure each recorded, which the goal
        // page of a game no check since the start read names.
        let mut root_failures = BTreeMap::new();
        if let Some(root) = &root {
            for game in &games {
                let directory = root.join(game);
                // Workflow #477 CV-2: and `pack-catalog.json` of a root the last composed read
                // found switched. Workflow #515 CATALOG-LOUD: while the inputs of a refusal as a
                // whole are kept, that refused read's, so unchanged files mark as it marked them.
                let switched = state
                    .refused_whole
                    .as_ref()
                    .map_or(&state.marks, |refused| &refused.marks)
                    .get(game)
                    .is_some_and(|marks| marks.catalog.is_some());
                let read = file_mark(&directory.join(STANDARD_PACK_SCHEDULE_FILE))
                    .and_then(|schedule| {
                        file_mark(&directory.join(STANDARD_PACK_BUNDLE_FILE))
                            .map(|bundle| (schedule, bundle))
                    })
                    .and_then(|(schedule, bundle)| {
                        let catalog = if switched {
                            Some(file_mark(&directory.join(STANDARD_PACK_CATALOG_FILE))?)
                        } else {
                            None
                        };
                        Ok((schedule, bundle, catalog))
                    });
                match read {
                    Ok((schedule, bundle, catalog)) => {
                        // G-R2s: and the declaration files of each package the root registered
                        // when the workbench last read it; a metadata failure there is that
                        // package's own mark and never stops the check.
                        let packages = state
                            .packages
                            .get(game)
                            .map(|packages| {
                                packages
                                    .iter()
                                    .map(|(package_id, package)| {
                                        (package_id.clone(), declaration_marks(package))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        marks.insert(
                            game.clone(),
                            GameMarks {
                                schedule,
                                bundle,
                                // Workflow #463 V2 fix round 1: a change of `goals.json` is read
                                // again too; Workflow #455 RR1: and of `goal-tables.json`.
                                goals: goals_mark(&directory, STANDARD_PACK_GOALS_FILE),
                                goal_tables: goals_mark(&directory, STANDARD_PACK_GOAL_TABLES_FILE),
                                packages,
                                catalog,
                            },
                        );
                    }
                    Err(failure) => {
                        // Recorded once until the game's root composes again (G-R2s fix round
                        // 3: then the key is cleared, so a later failure is recorded too).
                        let outcome = failure.outcome(Some(game.as_str()));
                        root_failures.insert(game.clone(), outcome.clone());
                        self.report_once(state, game, ROOT_METADATA_KEY, outcome)?;
                        // G-R2s fix round 3: this game's root failed; the check goes on for the
                        // games after it, which are marked as ever. The failed game is not read
                        // below and keeps the active generation's rules.
                        failed_roots.insert(game.clone());
                    }
                }
            }
        }
        // Workflow #490 ENTRY-A fix round 5 (ruling 5): a placement can replace a registered
        // package's files without changing the rules a composition activates, and a scheduled run
        // takes its package as the registry places it when it is dispatched, so a pair's packages
        // can change while no catalogue becomes active. SETASIDE-KEEP (it replaces fix round 5's
        // freeing of every pair): the pairs of the instances bound to a game in use whose
        // packages changed since the last check are released with their evidence
        // ([`Self::release_pairs_of_games`]): a pair that waits or is set aside is dispatched
        // again, and its next failure with the same packages counts on. Fix round 6 (ruling 4):
        // compared with the marks this comparison kept last ([`PairMarks`]), not the composition's
        // (which only a composition that succeeds updates), so one change releases the pairs once,
        // while a game root is broken or a composition refused too; a game whose root failed at
        // this check keeps its last marks. Before the check's early return: the recognition files
        // are none of the composition's marks.
        let mut bindings_read = false;
        if let Some(root) = &root {
            let now = marks
                .iter()
                .map(|(game, game_marks)| {
                    (game.clone(), PairMarks::of(game_marks, &root.join(game)))
                })
                .collect::<BTreeMap<_, _>>();
            let changed = now
                .iter()
                .filter(|(game, marked)| {
                    state
                        .pair_marks
                        .get(*game)
                        .is_some_and(|kept| marked.changed_since(kept))
                })
                .map(|(game, _)| game.clone())
                .collect::<BTreeSet<_>>();
            state.pair_marks.retain(|game, _| games.contains(game));
            state.pair_marks.extend(now);
            if !changed.is_empty() {
                // ENTRY-A's pairs and #503 PACE's (register §1.545) alike, of the changed games
                // alone.
                self.release_pairs_of_games(&bound, &changed)?;
                // #503 PLACE-R (register §1.569, rulings 1 and 2): and what the Runtime keeps in
                // memory of the packages' files beside this workbench is read again, whichever
                // game in use changed (not narrowed to the changed games' pairs).
                self.reread_package_files()?;
                bindings_read = true;
            }
        }
        // #503 PLACE-R fix round 1 (register §1.569, ruling 3): at every other check, a
        // recognition maintenance package whose marks could not be read is read again until they
        // read, so a package half written while it was placed does not stay unbound until the next
        // change or start. A read that fails again records nothing.
        if !bindings_read {
            self.reread_fact_refresh_bindings(false)?;
        }
        // G-R2s round 2: while a game is noted uncomposed, the check reads and composes again
        // even when nothing changed, so a root that reads again ends it. Workflow #515
        // CATALOG-LOUD: except while the inputs of a refusal as a whole are found unchanged
        // (below).
        if failed_roots.is_empty()
            && state.active.is_some()
            && state.bound == bound
            && state.marks == marks
            && state.uncomposed.is_empty()
        {
            // Workflow #515 CATALOG-LOUD fix round 1: the inputs the active generation was composed
            // from, found again (an instance added and removed again, a file changed back): a
            // refusal as a whole kept before is over. What the workbench kept of it is forgotten,
            // so the same refusal met again is recorded and logged again, and the daemon's log
            // says that it ended, as a composition that succeeds says it, nothing activated.
            state.refused_whole = None;
            if state.whole_recorded.take().is_some() {
                log_composed_again(state, false);
            }
            return Ok(());
        }
        // Workflow #515 CATALOG-LOUD: the inputs the last check refused as a whole, unchanged (the
        // same bound instances, every file marked as that check read it, no root failing): this
        // check reads, composes and records nothing, and the games that check noted stay
        // uncomposed. A file or the bound instances changed: the roots are read again.
        if failed_roots.is_empty()
            && state
                .refused_whole
                .as_ref()
                .is_some_and(|refused| refused.bound == bound && refused.marks == marks)
        {
            return Ok(());
        }
        state.refused_whole = None;

        let mut read = BTreeMap::new();
        if let Some(root) = &root {
            for game in &games {
                if failed_roots.contains(game) {
                    continue;
                }
                // Workflow #455 RR1: with the `goal-tables.json` the workbench keeps of the root,
                // which a read of the same content takes as it is.
                let kept_tables = state.roots.get(game).map(|kept| &kept.goal_tables);
                match read_schedule_game(
                    &root.join(game),
                    game,
                    &mut state.schedule_reads,
                    kept_tables,
                ) {
                    Ok(Some(files)) => {
                        read.insert(game.clone(), files);
                    }
                    Ok(None) => {}
                    Err(failure) => {
                        // A broken game root keeps the active generation as it is until it is
                        // fixed: its registry is what every rule of the game is placed by.
                        let key = format!("root:{:?}", marks.get(game));
                        let outcome = failure.outcome(Some(game.as_str()));
                        root_failures.insert(game.clone(), outcome.clone());
                        self.report_once(state, game, &key, outcome)?;
                        // G-R2s fix round 3: as at a metadata failure, the check goes on for the
                        // other games.
                        failed_roots.insert(game.clone());
                    }
                }
            }
        }
        // Workflow #477 CV-2: a root read now is marked by what this read found of its catalog:
        // the mark taken just before the catalog was read, of a switched file, else none.
        for (game, files) in &read {
            if let Some(game_marks) = marks.get_mut(game) {
                game_marks.catalog = files.catalog_mark;
            }
        }
        // Workflow #463 V2 fix round 1: the variables of every root this check read, judged over
        // the whole root, for the policy cycle; before any composition, which may not succeed.
        self.keep_root_variables(state, &games, &root_failures, &read, root.as_deref())?;
        let mut schedules = read
            .iter()
            .filter_map(|(game, files)| {
                files
                    .schedule
                    .as_ref()
                    .map(|bytes| (game.clone(), bytes.clone()))
            })
            .collect::<BTreeMap<_, _>>();
        // CV-2: the catalog each switched file composes with, and the switched files, by game.
        let mut catalogs = read
            .iter()
            .filter_map(|(game, files)| {
                files
                    .catalog
                    .as_ref()
                    .map(|bytes| (game.clone(), bytes.clone()))
            })
            .collect::<BTreeMap<_, _>>();
        let switched = read
            .iter()
            .filter(|(_, files)| files.catalog_mark.is_some())
            .map(|(game, _)| game.clone())
            .collect::<BTreeSet<_>>();
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the composition cannot go on without
        // its version, so the position waits for a busy writer.
        let catalog_version = {
            let _waits = self.ledger.waive_reply_limit_on_this_thread();
            self.ledger.latest_sequence()
        }
        .map_err(|_| ledger_error(HostLocation::StandardPackRead))?
        .saturating_add(1);
        let mut fallen_back = BTreeSet::new();
        let composition = loop {
            let inputs = composer_inputs(
                &read,
                |game| schedules.get(game).map(Vec::as_slice),
                |game| catalogs.get(game).map(Vec::as_slice),
            );
            let failure = match compose_standard_pack_rules(&StandardPackComposeInput {
                instances: &bound,
                games: &inputs,
                subsystems: workbench.subsystems.as_ref(),
                catalog_version,
            }) {
                Ok(composition) => break composition,
                Err(failure) => failure,
            };
            let mut failed = BTreeMap::<String, &StandardPackRuleIssue>::new();
            for issue in failure.issues() {
                if let Some(game) = &issue.game_id {
                    failed.entry(game.clone()).or_insert(issue);
                }
            }
            if failed.is_empty() {
                // A refusal of the composition as a whole keeps the active generation. Workflow
                // #515 CATALOG-LOUD: it is its own kind, naming no game (G-R2s fix round 3 gave
                // it as one `standard_pack_root_invalid` `schedule_invalid` of each composed
                // game): one `policy_catalog_compile_failed`, `count` the bound instances, caused
                // by each compiler diagnostic with what the composition holds and the bound
                // ([`StandardPackComposeFailure::whole_refusal`]). One `standard_pack_read`
                // record (an error record, its outcome's category) and the daemon's line, once
                // per set of files composed and bound instances, so an instance added or removed
                // records it again.
                let key = whole_refusal_key(&schedules, &catalogs, &bound);
                if state.whole_recorded.as_deref() != Some(key.as_str())
                    && let Some(refusal) = failure.whole_refusal(bound.len())
                {
                    let refusal = refusal.operation(HostLocation::StandardPackRead);
                    self.record_standard_pack_read(refusal.clone())?;
                    self.fatal.report_warning(&refusal);
                    state.whole_recorded = Some(key);
                }
                // G-R2s round 2: every game not found unchanged has no goals in effect until a
                // composition succeeds; fix round 3: and every game whose own root failed.
                note_uncomposed(state, &games, &marks, &failed_roots);
                // Workflow #515 CATALOG-LOUD: and what it composed, read again only once a file or
                // the bound instances change.
                state.refused_whole = Some(RefusedWhole { bound, marks });
                return Ok(());
            }
            // Each round takes out at least one refused game, so the loop ends; a refusal that
            // names no game this round composed keeps the active generation.
            let mut progressed = false;
            for (game, issue) in failed {
                let Some(bytes) = take_refused_schedule(&mut schedules, &game, root.as_deref())
                else {
                    if let Some(root) = &root {
                        // Workflow #477 CV-2: a refusal in `pack-catalog.json` names that file.
                        let path = root.join(&game).join(issue.issue.file);
                        let refusal = schedule_refusal(&game, &path, issue);
                        self.report_once(state, &game, "unplaced", refusal)?;
                    }
                    continue;
                };
                progressed = true;
                let sha = sha256(&bytes);
                // CV-2: a switched file is composed with its catalog, which is refused with it and
                // recorded once per pair of the two.
                let refused_catalog = catalogs.remove(&game);
                let key = match &refused_catalog {
                    Some(catalog) => format!("{sha}+{}", sha256(catalog)),
                    None => sha.clone(),
                };
                if let Some(root) = &root {
                    let path = root.join(&game).join(issue.issue.file);
                    self.report_once(state, &game, &key, schedule_refusal(&game, &path, issue))?;
                }
                // §3.6: the game keeps its last good `schedule.json`, the active generation's
                // fragment; a game that never had one has no rules. CV-2: a switched file keeps
                // the catalog that generation composed it with too, so a game whose catalog alone
                // is refused or gone keeps its last good rules as well.
                if fallen_back.insert(game.clone())
                    && let (Some(hash), Some(Some(good))) = (
                        state.active_hash.as_deref(),
                        state
                            .active
                            .as_ref()
                            .and_then(|record| record.games.get(&game)),
                    )
                    && (*good != sha || switched.contains(&game))
                {
                    // One lock for both files: a guard of a condition lives through its block.
                    let (fragment, kept) = {
                        let policy = lock(self.policy()?, HostLocation::StandardPackRead)?;
                        (
                            policy.composed_fragment(hash, &game)?,
                            policy.composed_fragment_catalog(hash, &game)?,
                        )
                    };
                    if let Some(fragment) = fragment
                        && (*good != sha || kept != refused_catalog)
                    {
                        schedules.insert(game.clone(), fragment);
                        if let Some(kept) = kept {
                            catalogs.insert(game, kept);
                        }
                    }
                }
            }
            if !progressed {
                // G-R2s round 2: as at a refusal as a whole.
                note_uncomposed(state, &games, &marks, &failed_roots);
                return Ok(());
            }
        };
        // G-R2s fix round 3 (C.2): a game whose root composed records a failure of its root's
        // metadata again.
        for game in read.keys() {
            state
                .reported
                .remove(&(game.clone(), ROOT_METADATA_KEY.to_owned()));
        }

        for game in composition.games() {
            let Some(sha) = &game.schedule_sha256 else {
                continue;
            };
            for package_id in &game.unclassified {
                if state.unclassified.insert((
                    game.game_id.clone(),
                    package_id.clone(),
                    sha.clone(),
                )) {
                    self.record_standard_pack_read(
                        Outcome::new(SharedCode::StandardPackPackageUnclassified)
                            .operation(HostLocation::StandardPackRead)
                            .game(game.game_id.as_str())
                            .package_id(package_id.as_str()),
                    )?;
                }
            }
        }
        // G-R2s (register §1.369): a package of a composed game whose declaration could not be
        // read is recorded once while it stays unreadable, with the reader's refusal as its cause
        // when the reader refused it, and again only after it has read once. G-R2x (register
        // §1.499): it marks no task; this record is what tells a person.
        let unreadable = composition
            .unreadable_packages()
            .iter()
            .flat_map(|(game, packages)| {
                packages
                    .iter()
                    .map(move |package| (game.clone(), package.clone()))
            })
            .collect::<BTreeSet<_>>();
        for (game, files) in &read {
            if files.declarations.is_none() {
                continue;
            }
            for package_id in files.root.registry.package_ids() {
                let key = format!("declaration:{package_id}");
                if !unreadable.contains(&(game.clone(), package_id.to_owned())) {
                    state.reported.remove(&(game.clone(), key));
                    continue;
                }
                let outcome = unreadable_package(game, package_id, Some(files))
                    .operation(HostLocation::StandardPackRead);
                self.report_once(state, game, &key, outcome)?;
            }
        }
        // #503 SPC-1 (register §1.567): a rule of a composed game, held or not, that names an
        // outcome key its package does not declare, by the policy crate's one comparison, is
        // recorded once per rule while it does, and again only after it has been composed
        // without one. A warning beside the problems above: nothing is refused, the generation is
        // activated as without it, and every dispatch of the rule stays refused.
        if let Some(root) = &root {
            for (game, files) in &read {
                self.report_undeclared_outcomes(
                    state,
                    root,
                    game,
                    files,
                    schedules.get(game).map(Vec::as_slice),
                )?;
                // Workflow #506 S4 (register §1.572): and a rule whose package presses a dialog's
                // maximum and that does not opt in to its dispatch's values, once per rule.
                self.report_maximum_not_opted_in(
                    state,
                    root,
                    game,
                    files,
                    schedules.get(game).map(Vec::as_slice),
                )?;
                // STOP-LINT: and an end on which a run did nothing that a rule, bounded by nothing
                // of its own, does not stop on, once per rule and end.
                self.report_ends_not_stopped(
                    state,
                    root,
                    game,
                    files,
                    schedules.get(game).map(Vec::as_slice),
                )?;
                // TIME-LINT: and a rule whose trigger waits on a clock that fixes a time no reset
                // of the file gives, once per rule; PROFILE-LINT: and a server of the rules
                // without an activity profile, once per server.
                self.report_time_lints(
                    state,
                    root,
                    game,
                    files,
                    schedules.get(game).map(Vec::as_slice),
                )?;
            }
        }
        if !failed_roots.is_empty() {
            // G-R2s fix round 3 (C.1): a game whose own root failed keeps the active generation's
            // rules (§3.6), so this composition of the other games is not activated. It tells
            // which of them the active generation already holds as their files give them now
            // ([`held_otherwise`]): those keep their goals; the games whose root failed, and any
            // game the active generation holds otherwise, have none in effect until a
            // composition of every game succeeds.
            let active = lock(self.policy()?, HostLocation::StandardPackRead)?.active_loaded();
            let mut uncomposed = held_otherwise(
                &composition,
                active.as_ref().map(|loaded| loaded.compiled()),
                &bound,
            );
            // G-R2s fix round 4 (the coordinator's ruling: the rule is kept, and recorded): one
            // info record per game this check voids because the active generation holds it
            // otherwise; a game whose own root failed is named by its root's own record.
            for game in uncomposed.difference(&failed_roots) {
                self.record_standard_pack_read(
                    Outcome::new(PolicyCode::ResourceTargetRootUncomposed)
                        .operation(HostLocation::StandardPackRead)
                        .game(game.as_str()),
                )?;
            }
            uncomposed.extend(failed_roots);
            state.uncomposed = uncomposed;
            return Ok(());
        }
        let record = CompositionRecord::of(&composition);
        let unchanged = state
            .active
            .as_ref()
            .is_some_and(|active| active.rules_digest == record.rules_digest);
        if !unchanged {
            let fragments = composition
                .games()
                .iter()
                .filter_map(|game| {
                    schedules
                        .get(&game.game_id)
                        .map(|bytes| (game.game_id.clone(), bytes.clone()))
                })
                .collect::<BTreeMap<_, _>>();
            // Workflow #477 CV-2: and the catalog each switched file was composed with.
            let fragment_catalogs = composition
                .games()
                .iter()
                .filter_map(|game| {
                    catalogs
                        .get(&game.game_id)
                        .map(|bytes| (game.game_id.clone(), bytes.clone()))
                })
                .collect::<BTreeMap<_, _>>();
            let record_bytes = serde_json::to_vec_pretty(&record).map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::CatalogManifestEncodeFailed,
                    HostLocation::StageCatalogGeneration,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let (catalog, previous) = {
                let policy = lock(self.policy()?, HostLocation::StagePolicyCatalog)?;
                if let Some(error) = self.fatal.answer()? {
                    return Err(error);
                }
                (
                    policy.stage_composed(
                        &composition,
                        &fragments,
                        &fragment_catalogs,
                        &record_bytes,
                    )?,
                    policy.active_generation(),
                )
            };
            // §3.5: the existing transition records, with no promotion and no approval.
            let generation = self.switch_policy_catalog(
                catalog,
                previous,
                EventAction::CatalogActivate,
                CatalogTransitionTarget::Activated,
                None,
            )?;
            let before = state.active.as_ref().map(|active| &active.games);
            for game in composition.games() {
                let previous_sha = before.and_then(|games| games.get(&game.game_id)).cloned();
                let Some(sha) = &game.schedule_sha256 else {
                    continue;
                };
                if previous_sha.as_ref() == Some(&Some(sha.clone())) {
                    continue;
                }
                // #428 CW-1 (fix 1, the coordinator's ruling: no new registration record): the
                // record the activation writes for a game whose file changed carries the compile
                // warnings that file gave. A game whose file did not change gets no record; its
                // warnings are in `config.catalog_warnings` with the rest of the generation's.
                let warnings = composition
                    .compile_warnings()
                    .iter()
                    .filter(|warning| warning.game_id.as_deref() == Some(game.game_id.as_str()))
                    .map(|warning| {
                        Record::new()
                            .warning_code(warning.code.code())
                            .json_pointer(warning.pointer.as_str())
                    })
                    .collect::<Vec<_>>();
                let count = read
                    .get(&game.game_id)
                    .map_or(0, |files| files.root.registry.len());
                let registered = Outcome::new(HostCode::StandardPackRegistered)
                    .operation(HostLocation::StandardPackRegister)
                    .game(game.game_id.as_str())
                    .count(count)
                    .schedule_sha256(sha.as_str())
                    .rules(game.tasks)
                    .held(game.held.len())
                    .unclassified(game.unclassified.len());
                self.record_standard_pack_read(if warnings.is_empty() {
                    registered
                } else {
                    registered.compile_warnings(warnings)
                })?;
            }
            state.active_hash = Some(generation.catalog_hash().to_owned());
            state.active = Some(record.clone());
        }
        // #428 CW-1: the active generation's compile warnings, as the overview shows them.
        self.record_catalog_warnings(&composition)?;
        // #428 SCHED-C1b: who wrote its fixed values and valuations, in the same place.
        self.record_catalog_provenance(&composition)?;
        // Item 1 of the RL-1a review: a configured reading of a pool no composed game declares
        // is left out of the evaluation; it is recorded once per pool.
        let configured_pools = lock(&self.policy_inputs, HostLocation::ReadPolicyInputs)?
            .as_ref()
            .map(|inputs| {
                inputs
                    .resources()
                    .pools
                    .iter()
                    .map(|pool| pool.pool_id.clone())
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        for pool_id in configured_pools {
            if !record.pools.contains(&pool_id) && state.unused_pools.insert(pool_id.clone()) {
                self.record_standard_pack_read(
                    Outcome::new(HostCode::PolicyPoolReadingUnused)
                        .operation(HostLocation::StandardPackRead)
                        .pool_id(pool_id.as_str()),
                )?;
            }
        }
        self.install_composed_manifest(&record, root.as_deref())?;
        state.procedures = record
            .procedures
            .iter()
            .map(|procedure| (procedure.procedure_ref.clone(), procedure.clone()))
            .collect();
        state.bound = bound;
        // G-R2s: each composed root's packages as read now, with the marks of their declaration
        // files taken just before each was read, so the next check marks exactly these files and
        // compares them with what this read saw; a root without `schedule.json` marks none.
        state.packages.clear();
        for (game, files) in &read {
            let mut read_marks = BTreeMap::new();
            let mut directories = BTreeMap::new();
            for (package_id, package) in files
                .declarations
                .iter()
                .flat_map(|declarations| &declarations.marks)
            {
                read_marks.insert(package_id.clone(), package.marks.clone());
                directories.insert(package_id.clone(), package.directory.clone());
            }
            // Workflow #490 ENTRY-A fix round 6 (ruling 4): a package the entry pairs' marks do
            // not hold yet (the first check after a start marks no package before the registry is
            // read) is compared from this read's marks at the next check.
            if let Some(kept) = state.pair_marks.get_mut(game) {
                for (package_id, package_marks) in &read_marks {
                    kept.packages
                        .entry(package_id.clone())
                        .or_insert_with(|| package_marks.clone());
                }
            }
            if let Some(game_marks) = marks.get_mut(game) {
                game_marks.packages = read_marks;
            }
            state.packages.insert(game.clone(), directories);
        }
        state.marks = marks;
        // G-R2s round 2: this composition succeeded, so every game in use is composed as it is
        // now; the goals of a game noted uncomposed are in effect again.
        state.uncomposed.clear();
        // Workflow #515 CATALOG-LOUD: after a refusal as a whole it recorded, the daemon's log says
        // that the scheduler composes again; a later refusal is recorded again.
        if state.whole_recorded.take().is_some() {
            log_composed_again(state, !unchanged);
        }
        Ok(())
    }

    /// #503 PLACE-R (register §1.569, rulings 1 and 2): after a check that found the files of a
    /// game in use's packages changed ([`PairMarks::changed_since`], the one comparison; the check
    /// that releases that game's pairs, SETASIDE-KEEP), whether or not it activates a catalogue,
    /// what the Runtime keeps in memory of those files beside this workbench's own reads is what
    /// the files say: the remedy table (each remedy, each provider's capabilities and parameters
    /// with their options and default, the store update tasks, each task's package) is built
    /// again by the next evaluation,
    /// and no reader takes the old one for the table in force meanwhile; the recognition
    /// maintenance packages' marks are read again now ([`Self::reread_fact_refresh_bindings`]).
    /// The runs in flight keep what they were admitted with.
    fn reread_package_files(&self) -> RuntimeHostResult<()> {
        lock(self.policy()?, HostLocation::StandardPackRead)?.note_package_files_changed();
        self.reread_fact_refresh_bindings(true)
    }

    /// #503 PLACE-R (register §1.569): the marks of the recognition maintenance packages the start
    /// kept, read again as the start reads them (`crate::fact_refresh::read_bindings`), each binding
    /// at its own location: every binding when `every` (the files of a game in use's packages
    /// changed), else (fix round 1, ruling 3) only those whose marks could not be read, until they
    /// read; the others keep the marks they hold. Nothing is recorded: a package whose marks cannot
    /// be read binds no key, and every candidate that needs it says so (`fact_refresh_unbound`,
    /// `package_unreadable`), as after the first failed read. Only the marks are read: the start's
    /// judgement of a binding whose marks write a key the configuration's facts also declare, and
    /// its row of `config.subsystems`, are not applied here (register §1.569, known limits). The
    /// files are read under the workbench's state lock, which the check holds, as the check's own
    /// reads of the game roots are, with the bindings' own lock let go. Workflow #513 B1-1b (the
    /// coordinator's ruling: a writer of a shared table never puts back a copy it took before it
    /// let the lock go): the map is then taken again, as it is at that moment, and only the
    /// bindings read here that it still holds are replaced, in that one hold of its lock; a binding
    /// an apply added meanwhile ([`Self::insert_fact_refresh_binding`]) stays as it is. Workflow #513
    /// B1-4 fix round 1: a binding it still holds is replaced only while it is the one this read
    /// began with: an apply that changed the instance's `recognition_package` meanwhile put another
    /// there (its path, its marks), which a read of the package before must not put back.
    fn reread_fact_refresh_bindings(&self, every: bool) -> RuntimeHostResult<()> {
        let began_with = self.fact_refresh_bindings(HostLocation::StandardPackRead)?;
        let locations = began_with
            .iter()
            .filter(|(_, binding)| every || binding.marks.is_none())
            .map(|(alias, binding)| (alias.clone(), binding.path.clone()))
            .collect::<BTreeMap<_, _>>();
        if locations.is_empty() {
            return Ok(());
        }
        let read = crate::fact_refresh::read_bindings(&locations);
        #[cfg(test)]
        self.run_fact_refresh_hook_for_test(FactRefreshHookPoint::AfterReread)?;
        let mut held = lock(&self.fact_refresh_bindings, HostLocation::StandardPackRead)?;
        let mut bindings = (**held).clone();
        for (alias, binding) in read {
            if let Some(kept) = bindings.get_mut(&alias)
                && began_with.get(&alias) == Some(&*kept)
            {
                *kept = binding;
            }
        }
        *held = Arc::new(bindings);
        Ok(())
    }

    /// Workflow #513 B1-1b (`instance_add.rs`): the binding of an instance added while the
    /// Runtime runs (`alias`'s, its marks read as the start reads them), put into the map in one
    /// hold of the map's lock, with every other binding as the map holds it at that moment (the
    /// coordinator's ruling: no writer of a shared table puts back a copy it took before it let
    /// the lock go; [`Self::reread_fact_refresh_bindings`] is the other writer).
    pub(super) fn insert_fact_refresh_binding(
        &self,
        alias: String,
        binding: crate::fact_refresh::FactRefreshBinding,
    ) -> RuntimeHostResult<()> {
        let mut held = lock(
            &self.fact_refresh_bindings,
            HostLocation::ApplyInstanceChange,
        )?;
        let mut bindings = (**held).clone();
        bindings.insert(alias, binding);
        #[cfg(test)]
        self.run_fact_refresh_hook_for_test(FactRefreshHookPoint::WhileInserting)?;
        *held = Arc::new(bindings);
        Ok(())
    }

    /// Workflow #513 B1-3a (`instance_remove.rs`): the binding of an instance removed while the
    /// Runtime runs (`alias`'s) taken out of the map in one hold of the map's lock, every other
    /// binding as the map holds it at that moment. A reread that read the files before writes
    /// only the bindings the map still holds, so it never puts this one back.
    pub(super) fn remove_fact_refresh_binding(&self, alias: &str) -> RuntimeHostResult<()> {
        let mut held = lock(
            &self.fact_refresh_bindings,
            HostLocation::ApplyInstanceChange,
        )?;
        if held.contains_key(alias) {
            let mut bindings = (**held).clone();
            bindings.remove(alias);
            *held = Arc::new(bindings);
        }
        Ok(())
    }

    /// Workflow #384 D2-S4: the recognition maintenance packages the start kept, by instance alias,
    /// with their marks as last read; #503 PLACE-R (register §1.569): read again by
    /// [`Self::reread_fact_refresh_bindings`]; Workflow #513 B1-1b: an instance added while the
    /// Runtime runs adds its own ([`Self::insert_fact_refresh_binding`]). One leaf lock, held only
    /// to take the shared map or, by those two writers, to change it.
    pub(super) fn fact_refresh_bindings(
        &self,
        operation: impl Into<Location>,
    ) -> RuntimeHostResult<Arc<crate::fact_refresh::FactRefreshBindings>> {
        Ok(Arc::clone(&*lock(&self.fact_refresh_bindings, operation)?))
    }

    /// Workflow #455 G-R2s round 2 (register §1.369): the games in use whose root the
    /// workbench's checks could not compose since the last composition that succeeded
    /// ([`note_uncomposed`]); none in configured mode. The policy cycle reads them right after
    /// the check and leaves out the resource target record of each of their instances
    /// (`LeftOutFacts::void_targets`).
    pub(super) fn uncomposed_standard_pack_games(&self) -> RuntimeHostResult<BTreeSet<String>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(BTreeSet::new());
        };
        Ok(lock(&workbench.state, HostLocation::StandardPackRead)?
            .uncomposed
            .clone())
    }

    /// Workflow #463 V2 fix round 1 (register §1.382; `contracts/package-variables.md`, "A
    /// variable that does not apply"): the variable table of the game roots the workbench last
    /// read, judged over each whole root, which the policy cycle reads right after the check, from
    /// memory; `None` without a composed standard pack (configured mode), where the remedy
    /// table's is read.
    pub(super) fn standard_pack_variables(
        &self,
    ) -> RuntimeHostResult<Option<StandardPackVariables>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        Ok(Some(Arc::clone(
            &lock(&workbench.state, HostLocation::StandardPackRead)?.variable_table,
        )))
    }

    /// Workflow #463 V2 fix round 2 ([`RuntimeHost::standard_pack_goal_roots`]): what the
    /// workbench keeps of each game root it read, with the table its last check built; read from
    /// memory, never from a file. `None` without a composed standard pack (configured mode).
    pub(super) fn standard_pack_goal_roots(
        &self,
    ) -> RuntimeHostResult<Option<StandardPackGoalRoots>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        let state = lock_for_read(&workbench.state, HostLocation::StandardPackRead)?;
        Ok(Some(StandardPackGoalRoots {
            roots: state.roots.clone(),
            table: Arc::clone(&state.variable_table),
            unread: state.unread_roots.clone(),
        }))
    }

    /// POOL-VIEW fix round 1: the accepted `goal-tables.json` the workbench keeps of the root of
    /// `game` alone, the one shared copy ([`RootGoalTables::accepted`]), read from memory under the
    /// workbench's state, never from a file and nothing else of any root cloned; `None` without a
    /// composed standard pack (configured mode), without a root of `game`, and for a file absent,
    /// refused or unreadable. Read before the policy, as the goal page reads the roots (the
    /// workbench's check holds its state while it locks the policy).
    pub(super) fn standard_pack_goal_tables(
        &self,
        game: &str,
    ) -> RuntimeHostResult<Option<Arc<StandardPackGoalTables>>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        let state = lock_for_read(&workbench.state, HostLocation::StandardPackRead)?;
        Ok(state
            .roots
            .get(game)
            .and_then(|root| root.goal_tables.accepted())
            .cloned())
    }

    /// Workflow #455 RR3 (register §1.538, ruling 1): what the workbench keeps of each game root it
    /// read that the needs computed from stored records read, by game, from memory: the `records`
    /// entries of its accepted `goals.json` (none for a file absent, refused or unreadable) and its
    /// accepted `goal-tables.json` with its sha256 (none otherwise), for the generation in force.
    /// Empty without a composed standard pack. Read before the policy, as the goal page reads the
    /// roots (the workbench's check holds its state while it locks the policy).
    pub(super) fn goal_record_roots(&self) -> RuntimeHostResult<RecordRoots> {
        #[cfg(test)]
        {
            let overridden = lock(
                &self.goal_record_roots_for_test,
                HostLocation::StandardPackRead,
            )?
            .clone();
            if let Some(roots) = overridden {
                return Ok(roots);
            }
        }
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(RecordRoots::new());
        };
        let state = lock(&workbench.state, HostLocation::StandardPackRead)?;
        Ok(state
            .roots
            .iter()
            .map(|(game, root)| (game.clone(), records_root(root)))
            .collect())
    }

    /// Workflow #463 V2 fix round 1: keeps the variables' judgement of every root of `read` (this
    /// check's reads of the games in use `games`) that holds its declarations, with its
    /// `goals.json` as read (fix round 2), drops it for a game no longer in use or whose root
    /// holds no `schedule.json` or no game root, and keeps the last one of a game whose root
    /// failed at this check (`failed`). Fix round 2: a `goals.json` the reader refused, or that
    /// could not be read, is not applied while the root runs: one `standard_pack_goals_not_applied`
    /// ([`goals_not_applied`]) says which, recorded once per sha256 of a refused file and once
    /// until an unreadable one reads again; its variables are judged as [`read_declarations`]
    /// says. Workflow #463 V3 fix round 2 (#1731): `failed` holds each failed root's recorded
    /// failure, and every game in use it then keeps nothing of is kept with why
    /// ([`RootUnread`]): its root failed, or it holds no `schedule.json`.
    fn keep_root_variables(
        &self,
        state: &mut WorkbenchState,
        games: &BTreeSet<String>,
        failed: &BTreeMap<String, Outcome>,
        read: &BTreeMap<String, ScheduleGame>,
        root: Option<&Path>,
    ) -> RuntimeHostResult<()> {
        state.roots.retain(|game, _| {
            games.contains(game) && (read.contains_key(game) || failed.contains_key(game))
        });
        for (game, files) in read {
            let Some(declarations) = &files.declarations else {
                state.roots.remove(game);
                continue;
            };
            if !matches!(declarations.goals, RootGoals::Unreadable(_)) {
                // A file that reads again is recorded again the next time it cannot be read.
                state
                    .reported
                    .remove(&(game.clone(), GOALS_UNREADABLE_KEY.to_owned()));
            }
            let goals_path =
                root.map(|directory| directory.join(game).join(STANDARD_PACK_GOALS_FILE));
            match (&declarations.goals, &goals_path) {
                (
                    RootGoals::Refused {
                        sha256: digest,
                        issues,
                    },
                    Some(refused_path),
                ) => {
                    if let Some(issue) = issues.first() {
                        let refusal = RootFailure::Invalid {
                            path: refused_path.clone(),
                            issue: issue.clone(),
                        }
                        .outcome(Some(game.as_str()));
                        let outcome = goals_not_applied(game, refused_path, GoalsFailure::Refused)
                            .caused_by(refusal);
                        self.report_once(state, game, &format!("goals:{digest}"), outcome)?;
                    }
                }
                (RootGoals::Unreadable(failure), Some(unreadable_path)) => {
                    let outcome =
                        goals_not_applied(game, unreadable_path, GoalsFailure::Unreadable)
                            .caused_by(failure.clone());
                    self.report_once(state, game, GOALS_UNREADABLE_KEY, outcome)?;
                }
                (RootGoals::Absent | RootGoals::Accepted(_), _)
                | (RootGoals::Refused { .. } | RootGoals::Unreadable(_), None) => {}
            }
            // Workflow #455 RR1: a `goal-tables.json` the reader refused, or that could not be
            // read, applies no records entry while the root runs: one record names it, once per
            // sha256 of a refused file and once until an unreadable one reads again. Fix round 1:
            // `standard_pack_goal_tables_not_applied`, the file's own code.
            if !matches!(declarations.goal_tables, RootGoalTables::Unreadable(_)) {
                state
                    .reported
                    .remove(&(game.clone(), GOAL_TABLES_UNREADABLE_KEY.to_owned()));
            }
            let tables_path =
                root.map(|directory| directory.join(game).join(STANDARD_PACK_GOAL_TABLES_FILE));
            match (&declarations.goal_tables, &tables_path) {
                (
                    RootGoalTables::Refused {
                        sha256: digest,
                        issues,
                    },
                    Some(refused_path),
                ) => {
                    if let Some(issue) = issues.first() {
                        let refusal = RootFailure::Invalid {
                            path: refused_path.clone(),
                            issue: issue.clone(),
                        }
                        .outcome(Some(game.as_str()));
                        let outcome =
                            goal_tables_not_applied(game, refused_path, GoalsFailure::Refused)
                                .caused_by(refusal);
                        self.report_once(state, game, &format!("goal-tables:{digest}"), outcome)?;
                    }
                }
                (RootGoalTables::Unreadable(failure), Some(unreadable_path)) => {
                    let outcome =
                        goal_tables_not_applied(game, unreadable_path, GoalsFailure::Unreadable)
                            .caused_by(failure.clone());
                    self.report_once(state, game, GOAL_TABLES_UNREADABLE_KEY, outcome)?;
                }
                (RootGoalTables::Absent | RootGoalTables::Accepted { .. }, _)
                | (RootGoalTables::Refused { .. } | RootGoalTables::Unreadable(_), None) => {}
            }
            state.roots.insert(
                game.clone(),
                StandardPackGoalRoot {
                    goals: declarations.goals.clone(),
                    variables: declarations.variables.clone(),
                    goal_tables: declarations.goal_tables.clone(),
                },
            );
        }
        let unread = games
            .iter()
            .filter(|game| !state.roots.contains_key(game.as_str()))
            .map(|game| {
                let why = match failed.get(game) {
                    Some(failure) => RootUnread::Failing(failure.clone()),
                    None => RootUnread::NoSchedule,
                };
                (game.clone(), why)
            })
            .collect();
        state.unread_roots = unread;
        Ok(())
    }

    /// #503 SPC-1 (register §1.567): one `standard_pack_rule_outcome_undeclared` per rule of
    /// `game`'s composed `schedule.json` (`schedule`, its bytes; the root `files` as this check
    /// read it, below `root`) that names an outcome key its package does not declare, by the
    /// policy crate's one comparison over the outcome keys `files`' declarations read: the first
    /// such member of the rule, recorded once while the rule names one ([`Self::report_once`]),
    /// and again only after a composition of the game in which it names none. A file the reader
    /// refuses is the composer's (a refused file is not composed); a package whose declaration
    /// could not be read is recorded as such above, and its rules are not judged.
    fn report_undeclared_outcomes(
        &self,
        state: &mut WorkbenchState,
        root: &Path,
        game: &str,
        files: &ScheduleGame,
        schedule: Option<&[u8]>,
    ) -> RuntimeHostResult<()> {
        let (Some(declarations), Some(bytes)) = (&files.declarations, schedule) else {
            return Ok(());
        };
        let Ok(schedule) = parse_standard_pack_schedule(bytes) else {
            return Ok(());
        };
        let undeclared = standard_pack_undeclared_outcomes(&schedule, |package_id| {
            Ok::<_, Infallible>(declarations.outcome_keys.get(package_id).cloned())
        })
        .unwrap_or_else(|never| match never {});
        let path = root.join(game).join(STANDARD_PACK_SCHEDULE_FILE);
        let mut named = BTreeSet::new();
        for found in &undeclared {
            let key = format!("{UNDECLARED_OUTCOME_KEY}{}", found.reference.task_id);
            if !named.insert(key.clone()) {
                continue;
            }
            let outcome = Outcome::new(SharedCode::StandardPackRuleOutcomeUndeclared)
                .operation(HostLocation::StandardPackRead)
                .game(game)
                .path(&path)
                .json_pointer(found.reference.file_pointer())
                .task_id(found.reference.task_id.as_str())
                .package_id(found.package_id.as_str())
                .outcome_key(found.reference.outcome_key.as_str());
            self.report_once(state, game, &key, outcome)?;
        }
        state.reported.retain(|(reported, key)| {
            reported != game || !key.starts_with(UNDECLARED_OUTCOME_KEY) || named.contains(key)
        });
        Ok(())
    }

    /// Workflow #506 S4 (register §1.572; `contracts/standard-pack-schedule.md`, "A maximum press
    /// and the opt-in"): one `standard_pack_rule_maximum_not_opted_in` per rule of `game`'s
    /// composed `schedule.json` (`schedule`, its bytes; the root `files` as this check read it,
    /// below `root`), held or not, that does not opt in to its dispatch's values while its package
    /// presses a dialog's maximum, by the policy crate's one comparison over the steps `files`'
    /// declarations read: recorded once while the rule does ([`Self::report_once`]), and again
    /// only after a composition of the game in which it does not. A warning: nothing is refused
    /// and the generation is activated as without it; every scheduled run of the rule is refused
    /// before it touches the device (`contained_task_spend_unbounded_refused`). A package whose
    /// declaration could not be read is recorded as such above, and its rules are not judged.
    fn report_maximum_not_opted_in(
        &self,
        state: &mut WorkbenchState,
        root: &Path,
        game: &str,
        files: &ScheduleGame,
        schedule: Option<&[u8]>,
    ) -> RuntimeHostResult<()> {
        let (Some(declarations), Some(bytes)) = (&files.declarations, schedule) else {
            return Ok(());
        };
        let Ok(schedule) = parse_standard_pack_schedule(bytes) else {
            return Ok(());
        };
        let found = standard_pack_maximum_not_opted_in(&schedule, |package_id| {
            Ok::<_, Infallible>(
                declarations
                    .maximum_presses
                    .get(package_id)
                    .cloned()
                    .flatten(),
            )
        })
        .unwrap_or_else(|never| match never {});
        let path = root.join(game).join(STANDARD_PACK_SCHEDULE_FILE);
        let mut named = BTreeSet::new();
        for rule in &found {
            let key = format!("{MAXIMUM_NOT_OPTED_IN_KEY}{}", rule.task_id);
            if !named.insert(key.clone()) {
                continue;
            }
            let outcome = Outcome::new(SharedCode::StandardPackRuleMaximumNotOptedIn)
                .operation(HostLocation::StandardPackRead)
                .game(game)
                .path(&path)
                .json_pointer(rule.file_pointer())
                .task_id(rule.task_id.as_str())
                .package_id(rule.package_id.as_str())
                .pack_operation_id(rule.pack_operation_id.as_str());
            self.report_once(state, game, &key, outcome)?;
        }
        state.reported.retain(|(reported, key)| {
            reported != game || !key.starts_with(MAXIMUM_NOT_OPTED_IN_KEY) || named.contains(key)
        });
        Ok(())
    }

    /// STOP-LINT (`contracts/standard-pack-schedule.md`, "A rule that runs again after nothing was
    /// done"): one `standard_pack_rule_end_not_stopped` per rule of `game`'s composed
    /// `schedule.json` (`schedule`, its bytes; the root `files` as this check read it, below
    /// `root`), held or not, and per end of its package on which a run did nothing that the rule,
    /// bounded by nothing of its own, neither stops on nor names in its trigger, by the policy
    /// crate's one comparison over the ends `files`' declarations read: recorded once while the
    /// rule does not ([`Self::report_once`]), and again only after a composition of the game in
    /// which it does. A warning: nothing is refused, the generation is activated as without it, and
    /// the rule is dispatched as before. A package whose declaration could not be read is recorded
    /// as such above, and its rules are not judged.
    fn report_ends_not_stopped(
        &self,
        state: &mut WorkbenchState,
        root: &Path,
        game: &str,
        files: &ScheduleGame,
        schedule: Option<&[u8]>,
    ) -> RuntimeHostResult<()> {
        let (Some(declarations), Some(bytes)) = (&files.declarations, schedule) else {
            return Ok(());
        };
        let Ok(schedule) = parse_standard_pack_schedule(bytes) else {
            return Ok(());
        };
        let found = standard_pack_ends_not_stopped(&schedule, |package_id| {
            Ok::<_, Infallible>(declarations.no_effect_end_keys.get(package_id).cloned())
        })
        .unwrap_or_else(|never| match never {});
        let path = root.join(game).join(STANDARD_PACK_SCHEDULE_FILE);
        let mut named = BTreeSet::new();
        for end in &found {
            let key = format!("{END_NOT_STOPPED_KEY}{}#{}", end.task_id, end.outcome_key);
            if !named.insert(key.clone()) {
                continue;
            }
            let outcome = Outcome::new(SharedCode::StandardPackRuleEndNotStopped)
                .operation(HostLocation::StandardPackRead)
                .game(game)
                .path(&path)
                .json_pointer(end.file_pointer())
                .task_id(end.task_id.as_str())
                .package_id(end.package_id.as_str())
                .outcome_key(end.outcome_key.as_str());
            self.report_once(state, game, &key, outcome)?;
        }
        state.reported.retain(|(reported, key)| {
            reported != game || !key.starts_with(END_NOT_STOPPED_KEY) || named.contains(key)
        });
        Ok(())
    }

    /// TIME-LINT and PROFILE-LINT (`contracts/standard-pack-schedule.md`, "A time a rule's trigger
    /// fixes", "A server without an activity profile"): of `game`'s composed `schedule.json`
    /// (`schedule`, its bytes; the root `files` as this check read it, below `root`), by the policy
    /// crate's two functions: one `standard_pack_rule_clock_fixed` per rule, held or not, whose
    /// trigger waits on a clock that fixes a time no reset of the file gives (its first such
    /// clock), and one `standard_pack_activity_profile_missing` per server of `files`' registry
    /// some rules belong to without an activity profile; each recorded once while it stays so
    /// ([`Self::report_once`]), and again only after a composition of the game without it.
    /// Warnings: nothing is refused, the generation is activated as without them, and every rule
    /// is dispatched as before. Neither needs the packages' declarations.
    fn report_time_lints(
        &self,
        state: &mut WorkbenchState,
        root: &Path,
        game: &str,
        files: &ScheduleGame,
        schedule: Option<&[u8]>,
    ) -> RuntimeHostResult<()> {
        let Some(bytes) = schedule else {
            return Ok(());
        };
        let Ok(schedule) = parse_standard_pack_schedule(bytes) else {
            return Ok(());
        };
        let path = root.join(game).join(STANDARD_PACK_SCHEDULE_FILE);
        let mut named = BTreeSet::new();
        for clock in standard_pack_fixed_clocks(&schedule) {
            let key = format!("{CLOCK_FIXED_KEY}{}", clock.task_id);
            if !named.insert(key.clone()) {
                continue;
            }
            let outcome = Outcome::new(SharedCode::StandardPackRuleClockFixed)
                .operation(HostLocation::StandardPackRead)
                .game(game)
                .path(&path)
                .json_pointer(clock.pointer)
                .task_id(clock.task_id);
            self.report_once(state, game, &key, outcome)?;
        }
        for missing in standard_pack_servers_without_profile(&schedule, &files.root.registry) {
            let key = format!("{PROFILE_MISSING_KEY}{}", missing.server);
            if !named.insert(key.clone()) {
                continue;
            }
            let outcome = Outcome::new(SharedCode::StandardPackActivityProfileMissing)
                .operation(HostLocation::StandardPackRead)
                .game(game)
                .path(&path)
                .json_pointer(missing.file_pointer())
                .server(missing.server)
                .count(missing.rules);
            self.report_once(state, game, &key, outcome)?;
        }
        let ours =
            |key: &str| key.starts_with(CLOCK_FIXED_KEY) || key.starts_with(PROFILE_MISSING_KEY);
        state
            .reported
            .retain(|(reported, key)| reported != game || !ours(key) || named.contains(key));
        Ok(())
    }

    /// Records `outcome` once per (`game`, `key`).
    fn report_once(
        &self,
        state: &mut WorkbenchState,
        game: &str,
        key: &str,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        if state.reported.insert((game.to_owned(), key.to_owned())) {
            self.record_standard_pack_read(outcome)?;
        }
        Ok(())
    }

    /// #428 CW-1 (register §1.290): records `config.catalog_warnings`, the compile warnings of
    /// `composition`, which the active generation holds (it was just activated, or its rules
    /// digest is the active one's): every game's, a game whose file did not change and so has no
    /// new `standard_pack_registered` record included (fix 1). Nothing is recorded when the stored value is the same, nor
    /// while the fact is absent and the composition has no warning, so a Runtime whose composed
    /// generations never had one records nothing new; one that had some records the fact empty.
    fn record_catalog_warnings(
        &self,
        composition: &StandardPackComposition,
    ) -> RuntimeHostResult<()> {
        let warnings = composition
            .compile_warnings()
            .iter()
            .map(StandardPackCompileWarning::to_contract)
            .collect::<Vec<_>>();
        let warnings = ConfigCatalogWarnings::of(&warnings);
        let record = warnings.to_fact_record(0, OriginModule::Policy);
        let unchanged = match lock(&self.runtime_facts, HostLocation::StandardPackRead)?
            .get(&RuntimeFactScope::Runtime, CONFIG_CATALOG_WARNINGS_FACT_KEY)
        {
            Some(stored) => stored.value == record.value,
            None => warnings.is_empty(),
        };
        if unchanged {
            return Ok(());
        }
        self.record_config_fact(record)
    }

    /// #428 SCHED-C1b (register §1.299; `contracts/standard-pack-schedule.md`, "Provenance"):
    /// records `config.catalog_provenance`, who wrote the fixed values and the valuation blocks of
    /// `composition`, which the active generation holds, every game's, as the composer gives them
    /// ([`StandardPackComposition::benefit_provenance`]). As `record_catalog_warnings` does:
    /// after the same compositions, so also when only an origin changed (no digest changes),
    /// nothing when the stored value is the same nor while the fact is absent and the composition
    /// has no such value, and the fact recorded empty once the active generation has none. No
    /// record of its own: the fact's `runtime.fact_recorded` is all the ledger gets.
    fn record_catalog_provenance(
        &self,
        composition: &StandardPackComposition,
    ) -> RuntimeHostResult<()> {
        let entries = composition
            .benefit_provenance()
            .iter()
            .flat_map(|(game, provenance)| provenance_entries(game, provenance))
            .collect::<Vec<_>>();
        let provenance = ConfigCatalogProvenance::of(&entries);
        let record = provenance.to_fact_record(0, OriginModule::Policy);
        let unchanged = match lock(&self.runtime_facts, HostLocation::StandardPackRead)?.get(
            &RuntimeFactScope::Runtime,
            CONFIG_CATALOG_PROVENANCE_FACT_KEY,
        ) {
            Some(stored) => stored.value == record.value,
            None => provenance.is_empty(),
        };
        if unchanged {
            return Ok(());
        }
        self.record_config_fact(record)
    }

    /// ROUT-L RL-1b (model §3.4): the host's procedure manifest is the composition's: one
    /// binding per composed procedure, the Runtime's package operation, no yield points, and its
    /// package's place as the binding's location.
    fn install_composed_manifest(
        &self,
        record: &CompositionRecord,
        root: Option<&Path>,
    ) -> RuntimeHostResult<()> {
        let manifest = composed_manifest(
            record.procedures.iter().map(|procedure| {
                (
                    procedure.procedure_ref.as_str(),
                    procedure.game_id.as_str(),
                    procedure.directory.as_str(),
                )
            }),
            root,
        )?;
        *lock(
            &self.procedure_manifest,
            HostLocation::ReadProcedureManifest,
        )? = Some(manifest);
        Ok(())
    }

    /// [`RuntimeHost::standard_pack_request`].
    pub(super) fn standard_pack_request(
        &self,
        procedure_ref: &str,
    ) -> RuntimeHostResult<Option<ContainedTaskRequest>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        let Some(procedure) = lock(&workbench.state, HostLocation::StandardPackRead)?
            .procedures
            .get(procedure_ref)
            .cloned()
        else {
            return Ok(None);
        };
        let Some(root) = self.standard_packs.root() else {
            return Ok(None);
        };
        // The registry as it is now: a package replaced or moved in place is found by the next
        // run. Without a usable registry the composed place is named, and the run's preparation
        // refuses a missing package with that package's own code.
        let path = match self.peek_game_registry(&procedure.game_id) {
            Ok(registry) => registry.package_path(&procedure.package_id).ok(),
            Err(_) => None,
        }
        .unwrap_or_else(|| root.join(&procedure.game_id).join(&procedure.directory));
        composed_request(&procedure.game_id, &path).map(Some)
    }

    /// ROUT-L RL-1b, acceptance A4: how many times the workbench opened `game`'s
    /// `schedule.json`.
    #[cfg(test)]
    pub(super) fn standard_pack_schedule_reads(&self, game: &str) -> RuntimeHostResult<u64> {
        Ok(match self.standard_packs.schedule.as_ref() {
            Some(workbench) => lock(&workbench.state, HostLocation::StandardPackRead)?
                .schedule_reads
                .get(game)
                .copied()
                .unwrap_or(0),
            None => 0,
        })
    }

    /// Workflow #515 CATALOG-LOUD, tests only: the daemon lines that a recorded refusal as a whole
    /// is over, as written, in order.
    #[cfg(test)]
    pub(super) fn standard_pack_composed_again(&self) -> RuntimeHostResult<Vec<String>> {
        Ok(match self.standard_packs.schedule.as_ref() {
            Some(workbench) => lock(&workbench.state, HostLocation::StandardPackRead)?
                .composed_again
                .clone(),
            None => Vec::new(),
        })
    }

    /// Workflow #515 CATALOG-LOUD fix round 1, tests only: the monotonic time of the workbench's
    /// last check (`None` before the first, and in configured mode).
    #[cfg(test)]
    pub(super) fn standard_pack_checked_at(&self) -> RuntimeHostResult<Option<u64>> {
        Ok(match self.standard_packs.schedule.as_ref() {
            Some(workbench) => {
                lock(&workbench.state, HostLocation::StandardPackRead)?.checked_at_ms
            }
            None => None,
        })
    }
}

/// The request of a scheduled run of `game`'s package at `path`, with the longest response
/// deadline. A place no request can carry (past the request's bound, or with a NUL) is
/// `standard_pack_root_unreadable`, naming the game and that place as a root's read failure does.
fn composed_request(game: &str, path: &Path) -> RuntimeHostResult<ContainedTaskRequest> {
    ContainedTaskRequest::new(path.to_string_lossy().into_owned())
        .and_then(|request| {
            request.with_response_deadline_ms(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS)
        })
        .map_err(|_| {
            RuntimeHostError::request(
                HostCode::StandardPackRootUnreadable,
                HostLocation::StandardPackRead,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_outcome_values(|outcome| outcome.game(game).path(path))
        })
}

/// ROUT-L RL-1b (model §3.4): the procedure bindings of a composition, each `(procedure_ref,
/// game, directory)`: the Runtime's package operation, no yield points, and its package's place
/// below `root` as the binding's location. It may bind no procedure.
fn composed_manifest<'a>(
    procedures: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
    root: Option<&Path>,
) -> RuntimeHostResult<ProcedureManifest> {
    let bindings = procedures
        .into_iter()
        .map(|(procedure_ref, game_id, directory)| {
            crate::ProcedureBinding::new(procedure_ref, STANDARD_PACK_OPERATION_ID, Vec::new()).map(
                |binding| match root {
                    Some(root) => binding.with_package_path(
                        root.join(game_id)
                            .join(directory)
                            .to_string_lossy()
                            .into_owned(),
                    ),
                    None => binding,
                },
            )
        })
        .collect::<RuntimeHostResult<Vec<_>>>()?;
    ProcedureManifest::composed(bindings)
}

/// ROUT-L RL-1c (#411; board 6432236193, 6435964241): what a composer-mode configuration
/// schedules, for the readers outside the running Runtime: the composition the scheduler workbench
/// makes for the configured instances from the game roots below `standard_packs.root`, with the
/// same composer and the same games in use, and the configuration with the composition's
/// procedure bindings installed, as the workbench installs them. check-config computes over it
/// what catalog mode computes over `policy.catalog` (the missing fact readers, the remedy
/// declarations and the task package admission). Since 0.12.205 `actingd suspended` reads its
/// report against the composition the Runtime already made and uses, which composes nothing
/// ([`standard_pack_schedule_in_use`]), and against this one only without it. Read only; nothing is
/// recorded.
pub struct ConfiguredStandardPackSchedule {
    compiled: Option<Arc<CompiledCatalog>>,
    host: crate::RuntimeHostConfig,
    problems: Vec<Outcome>,
    warnings: Vec<String>,
    basis: ScheduleBasis,
}

/// Since 0.12.205: which composition a [`ConfiguredStandardPackSchedule`] is, as `actingd
/// suspended` says it (`schedule`).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "basis", rename_all = "snake_case")]
pub(crate) enum ScheduleBasis {
    /// The generation the Runtime uses, read from the state root.
    ActiveGeneration {
        catalog_id: String,
        catalog_version: u64,
        catalog_hash: String,
    },
    /// Composed now from the game roots; `why` the generation in use was not read, where it was
    /// asked for, and the failure of its read, if one failed.
    ComposedNow {
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<ComposedNowWhy>,
        #[serde(skip_serializing_if = "Option::is_none")]
        failure: Option<Outcome>,
    },
}

/// Since 0.12.205: why a composition was made now instead of reading the one in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComposedNowWhy {
    /// The state root has no active generation (no Runtime composed one yet).
    NoActiveGeneration,
    /// The active generation is no composition of the scheduler workbench's, or its composition
    /// record is not one this build reads.
    ActiveNotComposed,
    /// The active generation could not be read, or the ledger does not name it as the one in use.
    ActiveUnverified,
}

impl ComposedNowWhy {
    const fn as_str(self) -> &'static str {
        match self {
            Self::NoActiveGeneration => "no_active_generation",
            Self::ActiveNotComposed => "active_not_composed",
            Self::ActiveUnverified => "active_unverified",
        }
    }
}

impl ConfiguredStandardPackSchedule {
    /// RL-1c fix 1 (#411 M1): each of [`Self::problems`] as `<code>:<game>:sha256:<hex>` (the
    /// game's `schedule.json` as read, `unread` when none was read): why a game has no rows, or
    /// why its paused pairs are `task_not_in_catalog`, in `actingd suspended`'s warnings. Since
    /// 0.12.205 first `schedule_composed_now:<why>` when the composition in use was asked for and
    /// could not be read, and none for the composition in use.
    pub fn problem_warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Since 0.12.205: which composition this is.
    pub(crate) fn basis(&self) -> &ScheduleBasis {
        &self.basis
    }

    /// The composed catalog; `None` when the composition as a whole is refused (its problems
    /// say why).
    pub fn compiled(&self) -> Option<&CompiledCatalog> {
        self.compiled.as_deref()
    }

    /// The configuration with the composition's procedure bindings (none without a
    /// composition): the bindings check-config admits and the report reads.
    pub fn host(&self) -> &crate::RuntimeHostConfig {
        &self.host
    }

    /// Each refusal met while composing, in order: a game root that cannot be read
    /// (`standard_pack_root_unreadable`) or is broken, and each refused `schedule.json`
    /// (`standard_pack_root_invalid`). The game is left out and the others are composed, as the
    /// workbench composes them; offline there is no last good file to keep. Workflow #515
    /// CATALOG-LOUD: last, a refusal of the composition as a whole, one problem naming no game
    /// (`policy_catalog_compile_failed`, caused by the compiler's diagnostics).
    pub fn problems(&self) -> &[Outcome] {
        &self.problems
    }
}

/// ROUT-L RL-1c: [`ConfiguredStandardPackSchedule`] of `config`: its policy inputs' instances,
/// its `standard_packs.root` and its configuration manifest's subsystems, as the workbench of a
/// Runtime started from it reads them. A refused game is left out and each round of the
/// composition takes out at least one, so it ends; a refusal of the composition as a whole leaves
/// no composition. Only a binding the composition cannot make fails.
pub fn compose_configured_standard_packs(
    config: &crate::RuntimeHostConfig,
) -> RuntimeHostResult<ConfiguredStandardPackSchedule> {
    let identities = config
        .policy_inputs()
        .map(|inputs| {
            inputs
                .instance_identities()
                .map(|identity| {
                    (
                        identity.instance_id.to_owned(),
                        identity.game_id.to_owned(),
                        identity.server_id.to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let bound = games_in_use(&identities);
    let subsystems = enabled_subsystems(config.config_manifest.as_ref());
    let root = config.standard_packs_root();
    let mut problems = Vec::new();
    let mut read = BTreeMap::new();
    if let Some(root) = root {
        let games = bound
            .values()
            .map(|binding| binding.game_id.clone())
            .collect::<BTreeSet<_>>();
        let mut reads = BTreeMap::new();
        for game in &games {
            // Workflow #455 RR1: an offline reader keeps no `goal-tables.json` of before.
            match read_schedule_game(&root.join(game), game, &mut reads, None) {
                Ok(Some(files)) => {
                    read.insert(game.clone(), files);
                }
                Ok(None) => {}
                Err(failure) => problems.push(failure.outcome(Some(game.as_str()))),
            }
        }
    }
    let mut schedules = read
        .iter()
        .filter_map(|(game, files)| {
            files
                .schedule
                .as_ref()
                .map(|bytes| (game.clone(), bytes.as_slice()))
        })
        .collect::<BTreeMap<_, _>>();
    let composition = loop {
        // G-R2s: with each game's package declarations, read as the workbench reads them;
        // Workflow #477 CV-2: and a switched file's catalog.
        let inputs = composer_inputs(
            &read,
            |game| schedules.get(game).copied(),
            |game| read.get(game).and_then(|files| files.catalog.as_deref()),
        );
        let failure = match compose_standard_pack_rules(&StandardPackComposeInput {
            instances: &bound,
            games: &inputs,
            subsystems: subsystems.as_ref(),
            catalog_version: 1,
        }) {
            Ok(composition) => break Some(composition),
            Err(failure) => failure,
        };
        let mut refused = BTreeSet::new();
        for issue in failure.issues() {
            // A refused file names its game and the file (CV-2: the file the issue names,
            // `pack-catalog.json` for a refusal there).
            let Some(game) = &issue.game_id else {
                continue;
            };
            if let Some(root) = root {
                problems.push(
                    RootFailure::Invalid {
                        path: root.join(game).join(issue.issue.file),
                        issue: issue.issue.clone(),
                    }
                    .outcome(Some(game.as_str())),
                );
            }
            refused.insert(game.clone());
        }
        let before = schedules.len();
        schedules.retain(|game, _| !refused.contains(game));
        if schedules.len() == before {
            // A refusal of the composition as a whole, or one naming no game this round
            // composed: no composition. Workflow #515 CATALOG-LOUD: the refusal as a whole is one
            // problem naming no game ([`StandardPackComposeFailure::whole_refusal`]; until then one
            // `standard_pack_root_invalid` of each composed game); a round that takes out a game
            // gives none, the next round tells whether the composition is still refused.
            problems.extend(
                failure
                    .whole_refusal(bound.len())
                    .map(|refusal| refusal.operation(HostLocation::StandardPackRead)),
            );
            break None;
        }
    };
    let manifest = composed_manifest(
        composition
            .iter()
            .flat_map(StandardPackComposition::manifest)
            .map(|procedure| {
                (
                    procedure.procedure_ref.as_str(),
                    procedure.game_id.as_str(),
                    procedure.directory.as_str(),
                )
            }),
        root,
    )?;
    // RL-1c fix 1 (#411 M1): each problem as an offline reader's warning: its code, its game and
    // the sha256 of the `schedule.json` read for that game (`unread` when none was read).
    let warnings = problems
        .iter()
        .map(|problem| {
            let game = problem.value("game").and_then(serde_json::Value::as_str);
            let digest = game
                .and_then(|game| read.get(game))
                .and_then(|files| files.schedule.as_deref())
                .map_or_else(|| "unread".to_owned(), sha256);
            format!("{}:{}:{digest}", problem.code(), game.unwrap_or("-"))
        })
        .collect();
    Ok(ConfiguredStandardPackSchedule {
        host: config.clone().with_procedure_manifest(manifest),
        compiled: composition.map(|composition| Arc::new(composition.compiled().clone())),
        problems,
        warnings,
        basis: ScheduleBasis::ComposedNow {
            why: None,
            failure: None,
        },
    })
}

/// Since 0.12.205 (`contracts/policy-suspension.md`, "`actingd suspended`"): the
/// [`ConfiguredStandardPackSchedule`] a report is judged against: the composition the Runtime of
/// `config`'s state root made and uses, read from its generation directory and checked against the
/// ledger (`crate::policy_host::read_catalog_in_use`), with its composition record's procedure
/// bindings below `config`'s `standard_packs.root`, as a start adopts it
/// (`adopt_standard_pack_generation_on_start`). No game root and no package is read, so the time it
/// takes does not follow the number of packages. Without such a generation the configuration's
/// rules are composed now ([`compose_configured_standard_packs`]), which reads and compiles every
/// registered package, and the schedule says why (`schedule_composed_now:<why>`, first among
/// [`ConfiguredStandardPackSchedule::problem_warnings`]). `budget` bounds the ledger's reads alone.
pub fn standard_pack_schedule_in_use(
    config: &crate::RuntimeHostConfig,
    budget: crate::SuspendedReadBudget,
) -> RuntimeHostResult<ConfiguredStandardPackSchedule> {
    let in_use = crate::policy_host::read_catalog_in_use(
        config.state_root(),
        budget.ends_at(),
        budget.check_vm_steps,
    );
    let (why, failure) = match in_use {
        Ok(Some(in_use)) => {
            let record = in_use
                .composition_record
                .filter(|_| in_use.generation.catalog_id() == STANDARD_PACKS_CATALOG_ID)
                .and_then(|bytes| serde_json::from_slice::<CompositionRecord>(&bytes).ok())
                .filter(|record| record.schema_version == COMPOSITION_RECORD_SCHEMA);
            if let Some(record) = record {
                let manifest = composed_manifest(
                    record.procedures.iter().map(|procedure| {
                        (
                            procedure.procedure_ref.as_str(),
                            procedure.game_id.as_str(),
                            procedure.directory.as_str(),
                        )
                    }),
                    config.standard_packs_root(),
                )?;
                return Ok(ConfiguredStandardPackSchedule {
                    host: config.clone().with_procedure_manifest(manifest),
                    compiled: Some(in_use.compiled),
                    problems: Vec::new(),
                    warnings: Vec::new(),
                    basis: ScheduleBasis::ActiveGeneration {
                        catalog_id: in_use.generation.catalog_id().to_owned(),
                        catalog_version: in_use.generation.catalog_version(),
                        catalog_hash: in_use.generation.catalog_hash().to_owned(),
                    },
                });
            }
            (ComposedNowWhy::ActiveNotComposed, None)
        }
        Ok(None) => (ComposedNowWhy::NoActiveGeneration, None),
        Err(error) => (ComposedNowWhy::ActiveUnverified, Some(error.outcome())),
    };
    let mut schedule = compose_configured_standard_packs(config)?;
    schedule
        .warnings
        .insert(0, format!("schedule_composed_now:{}", why.as_str()));
    schedule.basis = ScheduleBasis::ComposedNow {
        why: Some(why),
        failure,
    };
    Ok(schedule)
}

/// Tests (since 0.12.205): the packages whose files this thread read for a game root's
/// declarations.
#[cfg(test)]
thread_local! {
    pub(crate) static DECLARATIONS_READ_FOR_TEST: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}

/// Workflow #515 CATALOG-PREFLIGHT (`contracts/standard-pack-schedule.md`, "A composition refused
/// as a whole"): the refusal as a whole of the composition of the game roots below `root`, as they
/// are now, for the instances `bound` with `subsystems`, composed as the offline readers compose
/// ([`compose_configured_standard_packs`]): a game whose root cannot be read is left out, and so is
/// a game whose own file is refused, the others composed again, so only a composition no such
/// round makes is refused. The one result `StandardPackComposeFailure::whole_refusal` gives,
/// naming no game (`policy_catalog_compile_failed`, `count` the instances `bound`); `None` when the
/// composition succeeds, when only games' own files are refused, and without a root. Read only:
/// nothing is recorded.
fn standard_pack_whole_refusal(
    root: Option<&Path>,
    bound: &BTreeMap<String, StandardPackBinding>,
    subsystems: Option<&BTreeSet<String>>,
) -> Option<Outcome> {
    let root = root?;
    let games = bound
        .values()
        .map(|binding| binding.game_id.clone())
        .collect::<BTreeSet<_>>();
    let mut reads = BTreeMap::new();
    let mut read = BTreeMap::new();
    for game in &games {
        if let Ok(Some(files)) = read_schedule_game(&root.join(game), game, &mut reads, None) {
            read.insert(game.clone(), files);
        }
    }
    let mut schedules = read
        .iter()
        .filter_map(|(game, files)| {
            files
                .schedule
                .as_ref()
                .map(|bytes| (game.clone(), bytes.as_slice()))
        })
        .collect::<BTreeMap<_, _>>();
    loop {
        let inputs = composer_inputs(
            &read,
            |game| schedules.get(game).copied(),
            |game| read.get(game).and_then(|files| files.catalog.as_deref()),
        );
        let failure = match compose_standard_pack_rules(&StandardPackComposeInput {
            instances: bound,
            games: &inputs,
            subsystems,
            catalog_version: 1,
        }) {
            Ok(_) => return None,
            Err(failure) => failure,
        };
        let refused = failure
            .issues()
            .iter()
            .filter_map(|issue| issue.game_id.clone())
            .collect::<BTreeSet<_>>();
        let before = schedules.len();
        schedules.retain(|game, _| !refused.contains(game));
        if schedules.len() == before {
            return failure.whole_refusal(bound.len());
        }
    }
}

impl HostShared {
    /// Workflow #515 CATALOG-PREFLIGHT (`instance_change.rs`, its dry run): in composer mode, the
    /// refusal as a whole of the composition the scheduler workbench would make with the instance
    /// `alias` bound to `game` and `server` beside the other instances its policy inputs bind now,
    /// of the game roots as they are, with the workbench's subsystems
    /// ([`standard_pack_whole_refusal`]); `None` when that composition is not refused as a whole,
    /// and in configured mode. Read only: nothing is recorded and the workbench is not touched.
    pub(super) fn standard_pack_refusal_with(
        &self,
        alias: &str,
        game: &str,
        server: &str,
    ) -> RuntimeHostResult<Option<Outcome>> {
        let Some(workbench) = self.standard_packs.schedule.as_ref() else {
            return Ok(None);
        };
        let mut identities = lock(&self.policy_inputs, HostLocation::ApplyInstanceChange)?
            .as_ref()
            .map(|inputs| {
                inputs
                    .instance_identities()
                    .filter(|identity| identity.instance_id != alias)
                    .map(|identity| {
                        (
                            identity.instance_id.to_owned(),
                            identity.game_id.to_owned(),
                            identity.server_id.to_owned(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        identities.push((alias.to_owned(), game.to_owned(), server.to_owned()));
        Ok(standard_pack_whole_refusal(
            self.standard_packs.root(),
            &games_in_use(&identities),
            workbench.subsystems.as_ref(),
        ))
    }
}

/// ROUT-L RL-1b (model §6.4 step 1, §7.2): what check-config shows of the composition the
/// workbench would make: the games in use with their rules and classification, the composed
/// counts, and each problem. Read only; nothing is recorded.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackSchedulePreview {
    /// Whether the configuration names no catalog, so the workbench composes the rules.
    pub composer_mode: bool,
    pub games: Vec<actingcommand_policy::ComposedGame>,
    pub rules: usize,
    pub pools: usize,
    pub profiles: usize,
    pub events: usize,
    pub unclassified: usize,
    /// One `standard_pack_root_invalid` per refusal of a `schedule.json`; Workflow #455 G-R2s fix
    /// round 1: and one `standard_pack_package_unreadable` per package of a composed game whose
    /// declaration could not be read (G-R2x: it marks no task), with the reader's refusal as its
    /// cause, by game, then package id. Workflow #515 CATALOG-LOUD: and a composition refused as
    /// a whole, one `policy_catalog_compile_failed` naming no game, after them.
    pub problems: Vec<Outcome>,
    /// The games in use whose game root is broken (listed with their problem in check-config's
    /// `standard_packs`), left out of the preview.
    pub left_out: Vec<String>,
    /// Workflow #453 S5b (register §1.474): the composition's rules digest
    /// ([`StandardPackComposition::rules_digest`]), the one the workbench records as its
    /// generation's `rules_digest` and compares to decide whether a check activates a new
    /// generation; `None` when the composition is refused. The catalog version (1 here, the
    /// ledger head plus one in the workbench) does not enter it: the digest covers the compiled
    /// items and the manifest, not the documents' catalog descriptor. The rescue module's check
    /// after a placement compares it with the running Runtime's generation.
    pub rules_digest: Option<String>,
}

/// ROUT-L RL-1b: check-config's preview of the composition for the bound instances
/// `(alias, game, server)` below `root`, with the `subsystems` the configuration names.
pub fn preview_standard_pack_schedule(
    root: Option<&Path>,
    instances: &[(String, String, String)],
    subsystems: Option<&BTreeSet<String>>,
    composer_mode: bool,
) -> StandardPackSchedulePreview {
    let mut preview = StandardPackSchedulePreview {
        composer_mode,
        games: Vec::new(),
        rules: 0,
        pools: 0,
        profiles: 0,
        events: 0,
        unclassified: 0,
        problems: Vec::new(),
        left_out: Vec::new(),
        rules_digest: None,
    };
    let Some(root) = root else {
        return preview;
    };
    let bound = games_in_use(instances);
    let games = bound
        .values()
        .map(|binding| binding.game_id.clone())
        .collect::<BTreeSet<_>>();
    let mut reads = BTreeMap::new();
    let mut read = BTreeMap::new();
    for game in &games {
        // Workflow #455 RR1: an offline reader keeps no `goal-tables.json` of before.
        match read_schedule_game(&root.join(game), game, &mut reads, None) {
            Ok(Some(files)) => {
                read.insert(game.clone(), files);
            }
            Ok(None) => {}
            // A broken game root is check-config's `standard_packs` problem (and its note)
            // already; here the game is left out, as the workbench keeps its rules.
            Err(_) => preview.left_out.push(game.clone()),
        }
    }
    // G-R2s: with each game's package declarations, read as the workbench reads them; Workflow
    // #477 CV-2: and a switched file's catalog.
    let inputs = composer_inputs(
        &read,
        |game| read.get(game).and_then(|files| files.schedule.as_deref()),
        |game| read.get(game).and_then(|files| files.catalog.as_deref()),
    );
    match compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &bound,
        games: &inputs,
        subsystems,
        catalog_version: 1,
    }) {
        Ok(composition) => {
            let catalog = composition.compiled().catalog();
            preview.rules = catalog.tasks.tasks.len();
            preview.pools = catalog.pools.pools.len();
            preview.profiles = catalog.activity.profiles.len();
            preview.events = catalog.timeline.events.len();
            preview.unclassified = composition
                .games()
                .iter()
                .map(|game| game.unclassified.len())
                .sum();
            preview.games = composition.games().to_vec();
            // Workflow #453 S5b: the digest the workbench's `CompositionRecord::of` records.
            preview.rules_digest = Some(composition.rules_digest().to_owned());
            // G-R2s fix round 1: check-config shows each package of a composed game whose
            // declaration could not be read, with the reader's refusal as its cause (G-R2x: it
            // marks no task).
            for (game, packages) in composition.unreadable_packages() {
                for package_id in packages {
                    preview
                        .problems
                        .push(unreadable_package(game, package_id, read.get(game)));
                }
            }
        }
        Err(failure) => {
            for issue in failure.issues() {
                // A refused file names its game and the file.
                let Some(game) = &issue.game_id else {
                    continue;
                };
                // Workflow #477 CV-2: at the file the issue names.
                preview.problems.push(
                    RootFailure::Invalid {
                        path: root.join(game).join(issue.issue.file),
                        issue: issue.issue.clone(),
                    }
                    .outcome(Some(game.as_str())),
                );
            }
            // Workflow #515 CATALOG-LOUD: a refusal of the composition as a whole is one problem
            // naming no game, as `compose_configured_standard_packs` and the workbench give it:
            // `policy_catalog_compile_failed` caused by the compiler's diagnostics with what the
            // composition holds and the bound (G-R2s fix round 3 gave it as one
            // `standard_pack_root_invalid` `schedule_invalid` of each composed game).
            preview.problems.extend(
                failure
                    .whole_refusal(bound.len())
                    .map(|refusal| refusal.operation(HostLocation::StandardPackRead)),
            );
        }
    }
    preview
}

/// Workflow #513 B1-1b, tests only: a step a test runs inside a writer of the recognition
/// bindings' map, given the host.
#[cfg(test)]
pub(super) type FactRefreshHookForTest =
    Box<dyn FnOnce(&HostShared) -> RuntimeHostResult<()> + Send>;

/// Workflow #513 B1-1b, tests only: where a writer of the recognition bindings' map runs a test's
/// step.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FactRefreshHookPoint {
    /// The reread, after it read the files and before it takes the map again.
    AfterReread,
    /// The insert of an added instance's binding, while it holds the map.
    WhileInserting,
}

/// Workflow #513 B1-1b, tests only: the steps a test set, each run once by its writer.
#[cfg(test)]
#[derive(Default)]
pub(super) struct FactRefreshHooksForTest {
    after_reread: Option<FactRefreshHookForTest>,
    while_inserting: Option<FactRefreshHookForTest>,
}

#[cfg(test)]
impl FactRefreshHooksForTest {
    fn slot(&mut self, point: FactRefreshHookPoint) -> &mut Option<FactRefreshHookForTest> {
        match point {
            FactRefreshHookPoint::AfterReread => &mut self.after_reread,
            FactRefreshHookPoint::WhileInserting => &mut self.while_inserting,
        }
    }
}

#[cfg(test)]
impl HostShared {
    /// Tests: runs the step a test set at `point`, once, with no lock of the hooks held.
    fn run_fact_refresh_hook_for_test(&self, point: FactRefreshHookPoint) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.fact_refresh_hooks_for_test,
            HostLocation::StandardPackRead,
        )?
        .slot(point)
        .take();
        match hook {
            Some(hook) => hook(self),
            None => Ok(()),
        }
    }

    /// Tests: sets the step `hook` at `point`.
    fn set_fact_refresh_hook_for_test(
        &self,
        point: FactRefreshHookPoint,
        hook: Option<FactRefreshHookForTest>,
    ) -> RuntimeHostResult<()> {
        *lock(
            &self.fact_refresh_hooks_for_test,
            HostLocation::StandardPackRead,
        )?
        .slot(point) = hook;
        Ok(())
    }
}

/// Workflow #513 B1-1b, tests only: the recognition bindings' map and its two writers, each met in
/// the middle of the other.
#[cfg(test)]
impl RuntimeHost {
    /// The recognition bindings' map as the host holds it.
    pub(crate) fn fact_refresh_bindings_for_test(
        &self,
    ) -> RuntimeHostResult<crate::fact_refresh::FactRefreshBindings> {
        Ok(self
            .shared_ref(HostLocation::StandardPackRead)?
            .fact_refresh_bindings(HostLocation::StandardPackRead)?
            .as_ref()
            .clone())
    }

    /// The map replaced by `bindings`, as a start that kept them leaves it.
    pub(crate) fn set_fact_refresh_bindings_for_test(
        &self,
        bindings: crate::fact_refresh::FactRefreshBindings,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        *lock(
            &shared.fact_refresh_bindings,
            HostLocation::StandardPackRead,
        )? = Arc::new(bindings);
        Ok(())
    }

    /// A reread of every binding's marks (as after a check that found the files of a game in
    /// use's packages changed) during which `alias`'s `binding` is inserted as an apply inserts
    /// it, after the reread read the files and before it takes the map again.
    pub(crate) fn reread_fact_refresh_bindings_meeting_an_insert_for_test(
        &self,
        alias: &str,
        binding: crate::fact_refresh::FactRefreshBinding,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        let alias = alias.to_owned();
        shared.set_fact_refresh_hook_for_test(
            FactRefreshHookPoint::AfterReread,
            Some(Box::new(move |shared: &HostShared| {
                shared.insert_fact_refresh_binding(alias, binding)
            })),
        )?;
        shared.reread_fact_refresh_bindings(true)
    }

    /// Workflow #513 B1-4 fix round 1: a reread of every binding's marks that runs `meanwhile` (a
    /// test's wait for an apply on another thread) after it read the files and before it takes the
    /// map again.
    pub(crate) fn reread_fact_refresh_bindings_meeting_for_test(
        &self,
        meanwhile: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        shared.set_fact_refresh_hook_for_test(
            FactRefreshHookPoint::AfterReread,
            Some(Box::new(move |_: &HostShared| {
                meanwhile();
                Ok(())
            })),
        )?;
        shared.reread_fact_refresh_bindings(true)
    }

    /// `alias`'s `binding` inserted as an apply inserts it while a reread of every binding's marks
    /// runs on another thread: the reread read the files before the insert took the map, and it
    /// goes on to take the map again only once the insert holds it, so it writes after the insert
    /// took the map. `wait` bounds the wait for the reread to have read the files.
    pub(crate) fn insert_fact_refresh_binding_meeting_a_reread_for_test(
        &self,
        alias: &str,
        binding: crate::fact_refresh::FactRefreshBinding,
        wait: Duration,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        let owned = shared
            .own_handle
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| lock_poison_error(HostLocation::StandardPackRead))?;
        let (read_sender, read) = std::sync::mpsc::channel::<()>();
        let (go_sender, go) = std::sync::mpsc::channel::<()>();
        shared.set_fact_refresh_hook_for_test(
            FactRefreshHookPoint::AfterReread,
            Some(Box::new(move |_: &HostShared| {
                let _ = read_sender.send(());
                let _ = go.recv();
                Ok(())
            })),
        )?;
        shared.set_fact_refresh_hook_for_test(
            FactRefreshHookPoint::WhileInserting,
            Some(Box::new(move |_: &HostShared| {
                let _ = go_sender.send(());
                Ok(())
            })),
        )?;
        let reread = thread::spawn(move || owned.reread_fact_refresh_bindings(true));
        let inserted = match read.recv_timeout(wait) {
            Ok(()) => shared.insert_fact_refresh_binding(alias.to_owned(), binding),
            Err(_) => {
                // The reread never read: the insert's step is dropped, so a reread that waits for
                // it goes on.
                shared
                    .set_fact_refresh_hook_for_test(FactRefreshHookPoint::WhileInserting, None)?;
                Err(lock_poison_error(HostLocation::StandardPackRead))
            }
        };
        let reread = reread
            .join()
            .map_err(|_| lock_poison_error(HostLocation::StandardPackRead))?;
        inserted?;
        reread
    }
}

#[cfg(test)]
mod tests {
    use super::composed_request;
    use actingcommand_contract::outcome::Detail;
    use std::path::Path;

    /// `standard_pack_root_unreadable` requires `path`, and names a game unless the root itself is
    /// meant: the refusal of a package's place that no run request can carry (here one with a NUL)
    /// carries both, on the outcome actingd writes.
    #[test]
    fn a_place_no_run_request_can_carry_is_refused_with_its_game_and_path() {
        const GAME: &str = "fixture-game-a";
        let place = Path::new("packs").join(GAME).join("fixture\0observe");
        let error = composed_request(GAME, &place).expect_err("a path with a NUL");
        assert!(!error.is_fatal());
        let outcome = error.daemon_outcome();
        // A debug build panics here for an outcome without a key its code requires.
        let envelope = serde_json::to_value(outcome.envelope(Detail::Full)).expect("the envelope");
        assert_eq!(envelope["code"], "standard_pack_root_unreadable");
        assert_eq!(envelope["values"]["game"], GAME);
        assert_eq!(envelope["values"]["path"].as_str(), place.to_str());
        assert_eq!(envelope["values"]["operation"], "standard_pack_read");
        let packed = Path::new("packs").join(GAME).join("fixture.observe");
        assert!(composed_request(GAME, &packed).is_ok());
    }
}
