// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `place` (Workflow #434 LAB-3; `contracts/lab-two-entries.md` §7;
//! `contracts/install-cli.md`, "The Lab's rescue module", `place`): one game's standard-package
//! bundle zip placed into the configuration's standard-pack root, `<standard_packs.root>\<game>`,
//! while the Runtime runs or (Workflow #453 S6) while it is stopped. The game comes from the
//! bundle's `bundle.json`; no game is named here.
//!
//! - **The plan** (read-only): the zip's SHA-256 (against `SHA256SUMS` when given),
//!   `bundle.json` as the contract crate validates it, the package interface the bundle declares
//!   (`interfaces.json`, its maximum within the running installer's `package` range; Workflow
//!   #444 NOTICES-2: checked before the layout, so a bundle of a later revision is refused through
//!   `package`; Workflow #451 PLACE-PKG: read by the bundle's own rule, its schema, every value
//!   under `speaks` a pair and `speaks.package` named), its layout (the root files,
//!   `packs/<listed id>/…`, `tables/<listed id>.json`, the notices directory `notices/…`, held to
//!   the contract crate's notices rules, and, Workflow #451 LOAD-P, the loading templates
//!   directory `loading/<file>`, exactly the templates the zip's own `loading.json` declares;
//!   Workflow #455 G-R1 fix round 1: a zip that carries `goals.json` declares `package` 12 at
//!   least, `goal_undeclared` otherwise, 14 since Workflow #463 V1 fix round 3 (the revision of
//!   version 2, the version this build reads); Workflow #463 V1 fix round 1: a zip whose packs'
//!   `control.json` declare `variables` declares `package` 14 at least, `variable_undeclared`
//!   otherwise; Realtime S1: a zip that carries `realtime.json` declares `package` 53 at least,
//!   `realtime_undeclared` otherwise; Workflow #522 C2a: a zip that carries
//!   `display-calibration.json` declares `package` 56 at least, `display_calibration_undeclared`
//!   otherwise), the root files as every reader checks them
//!   ([`read_standard_pack_root`]), each pack's file count and size, and per item `new`,
//!   `replace`, `unchanged` or, for a reader's root file, the notices directory or the loading
//!   templates directory the zip no longer carries, `retire`. The notices directory is one item
//!   of kind `notices`, placed first; the loading templates directory one item of kind `loading`,
//!   placed after the packs and before the root files. The plan id is `plan-` and the first 16
//!   hex digits of the SHA-256 of the canonical plan document. Workflow #477 PC-1 (register
//!   §1.438): the root file `pack-catalog.json` is placed last and set aside when a later zip
//!   carries none; its business part is read as every reader reads it (the contract crate's reader
//!   against the zip's `bundle.json` and `schedule.json`), a wrong one refused like a root file;
//!   `ui.json`, which no program reads any more, is no root file of a zip, and an installed one is
//!   set aside by every placement. #503 SPC-1 (register §1.567): a rule of the zip's
//!   `schedule.json`, held or not, whose outcome a member names by a key the rule's pack does not
//!   declare refuses the placement in the plan ([`check_rule_outcomes`]), and so does (fix round
//!   1) such a rule's pack whose declaration cannot be read.
//! - **The packages that enter or leave scheduling** (Workflow #463 S3-1, read only): the plan
//!   classifies the packages of the bundle's game on the installed game root and on the zip's
//!   root with the contract crate's own functions ([`standard_pack_maintenance_packages`],
//!   [`classify_standard_pack_packages`], the ones readiness calls), and its answer's member
//!   `schedule_changes` lists each package whose part in scheduling or whose content changes
//!   (`before`, `after`, `content`) and the sorted package ids that `enters`, `leaves` and changes
//!   `content_only` ([`ScheduleChanges`]). The plan document, its id, its items and every check
//!   are as before; a root that cannot be read for it refuses nothing and is named under
//!   `unread`. Fix round 3: `enters` lists the packages that, by the schedule, the root files and
//!   the prerequisite chains of the two sides, will be dispatched or used after the placement and
//!   were not before. The plan does not run the composer, so a root the composer refuses for
//!   another reason than the contract crate's reader and its reference check is counted as
//!   composed (`contracts/install-cli.md` names those reasons). Fix round 2: a side the scheduler
//!   does not compose (its root holds no `schedule.json`) counts no package as scheduled or as
//!   holding a role; a side whose `schedule.json` the contract crate's reader or the composer's own
//!   reference check refuses is unread; an unread installed side counts nothing before; with the
//!   zip's side unread no list is answered (`enters` `None`). Roles are readiness's words, found by
//!   the contract crate's function on one use or one list at a time, and (fix round 3) the plan's
//!   own `prerequisite`, of a layer of the prerequisite chain of a package that is scheduled or
//!   holds one of readiness's words ([`with_prerequisites`]).
//! - **The authorization a placement names** (Workflow #463 S3-2, [`authorize`]): a placement
//!   whose plan changes something names, by `--authorization`, the reference of the authorization
//!   it acts under, and, by `--enables`, every package of the plan's `enters`; before the hold and
//!   before any write, hot and cold alike, one is refused without a reference
//!   (`place_authorization_missing`), then when the plan answers no `enters` (`None`: the zip's
//!   side could not be read; `place_enables_unknown`, the plan's `schedule_changes` beside it),
//!   then when `--enables` is not exactly `enters` (`place_enables_mismatch`, the answer's
//!   `expected` and `given`). The journal's inputs record both (`authorization`, `enabled`). The
//!   tool records the reference and grants nothing: it does not judge it, and a plan that lists
//!   `enters` is no authorization.
//! - **What the undo of a placement changes of scheduling** (Workflow #463 S3-18, [`undone`]):
//!   before it moves anything, `undo` of a `pack_place` operation computes the plan's
//!   `schedule_changes` from the game root as it is to the game root as the undo leaves it, by the
//!   one judgement ([`ScheduleChanges::between`]) over sides built by the one reading of a game
//!   root ([`side_read_by`]), the side after the undo reading at each place the undo changes what
//!   it leaves there ([`undone_items`]). It answers it, warns when packages enter, or when the side
//!   after the undo cannot be read, and records the two lists; it asks for no authorization. Fix
//!   round 1: once the undo record holds the lists, they are what an undo run again after it
//!   stopped, its plan form and `op resume` of an undo that ended its steps answer and warn of;
//!   nothing is computed again from a game root half undone.
//! - **The operation** (`kind` `pack_place`, journalled) while a Runtime runs: the hold of the
//!   instances bound to the bundle's game (`pause`), then each item that changes (`pack_item`:
//!   written to
//!   `<dst>.new-<ms>.part`, the item in place renamed `<dst>.old-<ms>` and kept, the part renamed
//!   in, the content checked; a root file, the notices directory or the loading templates
//!   directory the zip no longer carries renamed `<dst>.old-<ms>`), the first item waiting until
//!   those instances are idle (PLACE-OWN-PAUSE: a queue that has been quiet for long enough under
//!   the operation's own pause does not count, [`super::hold::QuietQueues`]) within
//!   `install.hot.idle_wait_ms` (`instances_not_idle` otherwise; nothing changed yet, so the
//!   operation's own pauses are
//!   handed back at once, LAB-3 fix 1); then the checks after the placement (`post_check`: the
//!   plan of the same bundle again, every item now unchanged; the Tools' `actinglab.exe
//!   standard-pack check` of the game root; the new composition, the catalog the Runtime's
//!   latest evaluation ran under changed within `standard_packs.check_interval_ms` plus
//!   `install.hot.idle_wait_ms` when the game's `schedule.json` changed and, Workflow #453 S5, an
//!   instance was bound to the game when the operation began, the input `bound`; with none bound
//!   the workbench never reads the game root, so the catalog is expected unchanged; a journal
//!   without `bound`, which an earlier build began, keeps the wait; Workflow #453 S5b: with
//!   `bound` not empty, the live build's check-config of the live configuration too, whose
//!   preview gives the rules digest the placed root composes (fix round 1: run for that digest
//!   alone, its result no row of these checks), and the row passes once the generation the
//!   Runtime's latest evaluation ran under has that digest, at its first read when it is the
//!   digest of the generation read before the hold, `expected` `unchanged`; without a digest it
//!   fails only when check-config names the placed game, else it is `not_evaluated`), a
//!   failed check ending the command `post_check_failed` with the instances staying paused (the
//!   items are placed:
//!   `undo`, then `release-hold`); then the release of the hold (`release_hold`: only the
//!   instances the pause step paused, each while it shows the revision recorded).
//! - **The operation while the Runtime is stopped** (Workflow #453 S6; the caller applies the
//!   stopped rule under the writer lock, `crate::rescue`): the same plan and plan id, the input
//!   `cold`, and only the items that change (`pack_item`, none waiting for idle instances) and the
//!   checks after the placement (`post_check`): no `pause` and no `release_hold`. The checks are
//!   the plan again and `standard-pack check` as above, the live build's check-config of the live
//!   configuration (`check_config`: its result, and, fix 1, its notes that name the bundle's game;
//!   with no instance the configuration binds to the game, the input `bound` empty, it says that
//!   the game's composition was not previewed; fix 2, the game judged from check-config's report,
//!   which the outcome's bounds do not cut, a composition refused as a whole and a collision
//!   across games failing it too), and the composition `not_evaluated` (no Runtime to
//!   ask); a failed check ends the command `post_check_failed` with the items placed and `next`
//!   naming `undo`, no hold kept. Its `undo` and its `resume` apply the stopped rule again under
//!   the writer lock (`super::undo`, `super::update::resume`).
//! - **A failed check** (fix 1, as Workflow #454 closes the post-start checks), with a Runtime or
//!   without one, closes its `post_check` step `done` with what it read (`game`, `checks`,
//!   `failed`) in the write that ends the operation.
//! - **check-config beside an activation** (C1, the coordinator's ruling of 12-08 on the Lab's
//!   gaps, second slice, as its fix round 1 settled it): the check-config the row `composition`
//!   runs for its expected digest reads the ledger and then the State's active pointer without
//!   the daemon's lock; a generation the Runtime activates between the two reads is read again
//!   in that check-config's own preview, which answers the new generation. The row knows no code
//!   of the Runtime's for it: an answer without a digest is judged as any other
//!   ([`composed_row`], [`undigested_row`]).
//! - **Only the checks** (C2, the same ruling; `place --check`, `crate::rescue`): the plan of a
//!   bundle that changes nothing, then the three checks of a placement over the game root as it is
//!   ([`check_in_place`]): no journal, no hold, no write.
//! - **The variables of the packs** (D2, the same ruling): the plan holds the variables the zip's
//!   packs declare to each other and to its `goals.json` by the contract crate's judgement of a
//!   root's variables ([`check_variables_judged`]): `variable_conflict` and
//!   `variable_out_of_limits` refuse the placement before anything is held or written;
//!   `variable_cap_range` is the post check's (`standard-pack check`), whose reading of caps lives
//!   in the execution kernel.
//!
//! Nothing is deleted: every replaced item is kept beside its place, and `undo` puts them back.

use super::deploy::{StepEnd, hold_kept};
use super::files;
use super::host::Host;
use super::journal::{
    Opening, Operation, PlannedStep, Previous, Step, StepKind, StepState, UndoSchedule,
};
use super::manifest;
use super::plan::Loaded;
use super::programs::{self, Deadline};
use super::state::{KindLocation, OperationKind, Paths};
use crate::cli_line::{self, Exit};
use crate::codes::{ArgumentProblem, InstallCaveat, InstallLocation, InstallRefusal};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome};
use actingcommand_contract::{
    BundleIndex, BundleMaintenance, BundleRevisionNeed, CATALOG_GENERATIONS_DIRECTORY,
    CATALOG_STORE_PATH, CatalogScheduleFacts, InterruptThen, LOADING_PREFIX, LoadingTarget,
    MAX_NOTICE_FILE_BYTES, MaintenanceUse, NavigationRole, NoticeBound, NoticeEntry, NoticeIssue,
    PackageVariable, ProvidedCapability, RESERVED_TABLES_DIRECTORY, RootGoalDocument,
    RootPackageVariables, STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_COMPOSITION_RECORD_FILE, STANDARD_PACK_COMPOSITION_RECORD_SCHEMA,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE, STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    STANDARD_PACK_GOAL_TABLES_FILE, STANDARD_PACK_GOALS_FILE, STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_LOADING_DIRECTORY, STANDARD_PACK_LOADING_FILE, STANDARD_PACK_NAVIGATION_FILE,
    STANDARD_PACK_NOTICES_DIRECTORY, STANDARD_PACK_PAGES_FILE, STANDARD_PACK_REALTIME_FILE,
    STANDARD_PACK_RETIRED_UI_FILE, STANDARD_PACK_SCHEDULE_FILE, SchedulingOutcomeDeclaration,
    StandardPackProblem, StandardPackRegistry, StandardPackRoot, StandardPackRootBytes,
    StandardPackRootIssue, StandardPackSchedule, check_notice_listing, check_notice_pack_ids,
    check_notice_size, check_notice_text, classify_standard_pack_packages,
    control_declares_variables, judge_root_variables, notice_relative_path, package_edge_holds,
    parse_package_variables, parse_standard_pack_catalog_with, parse_standard_pack_goals,
    parse_standard_pack_loading, parse_standard_pack_schedule, read_standard_pack_root,
    standard_pack_maintenance_packages, standard_pack_prerequisite_packages,
    validate_standard_pack_schedule_references,
};
use actingcommand_policy::{standard_pack_uncertain_stops, standard_pack_undeclared_outcomes};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The command of every outcome here.
pub(crate) const PLACE: InstallLocation = InstallLocation::PackPlace;
/// The applications table `package bundle` writes beside `bundle.json`; no Runtime reader opens it.
const APPLICATIONS_FILE: &str = "applications.json";
/// The bundle's package interface declaration: checked, never placed.
const INTERFACES_FILE: &str = "interfaces.json";
/// The folder of a bundle's packs, `packs/<package_id>/`.
const PACKS_DIRECTORY: &str = "packs";
/// The file every pack carries.
const PACK_CONTROL_FILE: &str = "control.json";
/// #503 SPC-1: the one resource root of a pack's `control.json` the Runtime's package reader
/// takes, and its default (the pack containment's), below which a pack's entry task lies.
const PACK_RESOURCE_ROOT: &str = "resources";
/// The configuration's standard-pack root (`contracts/runtime-config.md`).
const ROOT_KEY: &str = "standard_packs.root";
/// The least time between two checks of the scheduler workbench.
const CHECK_INTERVAL_KEY: &str = "standard_packs.check_interval_ms";
/// The period of the waits' reads (the hold's busy-read period, fixed by the contract).
const POLL_MS: u64 = 500;
/// Workflow #463 S3-1 fix round 2: the most of one root file of the installed game root the plan
/// reads, the bound readiness reads a game root's file with (the resource tools' buffered payload
/// bound, 32 MiB); a file beyond it leaves the installed side unread.
const ROOT_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Workflow #463 S3-1 fix round 3: the member of a pack's `control.json` that names the package
/// the host runs as a layer of the pack's runs (`contracts/linear-steps.md`, "Prerequisite
/// packages"; the execution kernel's `TaskControl`, which the rescue module does not link).
const PREREQUISITE_MEMBER: &str = "prerequisite_package_id";
/// Workflow #463 S3-1 fix round 3: the most layers of a prerequisite chain the host resolves below
/// the package of a run, the execution kernel's `MAX_PREREQUISITE_DEPTH` (its
/// `PrerequisiteChain::begin` refuses a fourth declared layer,
/// `contained_task_prerequisite_depth_exceeded`); the rescue module does not link the kernel.
const PREREQUISITE_LAYERS: usize = 3;
/// Workflow #463 S3-1 fix round 3: the plan's word of a package used as a layer of a prerequisite
/// chain ([`Role::Prerequisite`]), not one of readiness's.
const PREREQUISITE_ROLE: &str = "prerequisite";
/// The Tools' Lab program, which runs `standard-pack check`.
const LAB_PROGRAM: &str = "actinglab.exe";
/// The root files a bundle zip may carry, in the order they are placed: `bundle.json` first (the
/// others name its packs), the files the Runtime's readers open, `applications.json`,
/// `schedule.json` (its rules name packs the placed `bundle.json` lists), (Workflow #455 RR1,
/// `package` 28) `goal-tables.json` (its items name the schedule's pools), (Workflow #455 G-R1,
/// `package` 12; version 2 at `package` 14 since Workflow #463 V1 fix round 3, version 3 at 28
/// since Workflow #455 RR1) `goals.json` (its entries name the schedule's pools and rules, the
/// variables of the bundle's packs and the tables of `goal-tables.json`), (Realtime S1, `package`
/// 53) `realtime.json` (its entries name the bundle's packs, their pages and targets), (Workflow
/// #522 C2a, `package` 56) `display-calibration.json` (its pages are pages of `pages.json`, its
/// marks targets of the feature packages) and (Workflow #477 PC-1, no revision: the Runtime reads
/// no member of it) `pack-catalog.json` last (its entries name the bundle's packs and the
/// schedule's pools). `ui.json` is none of them since PC-1: a zip that carries it is refused as a
/// member no layout knows.
const ROOT_FILES: [&str; 13] = [
    STANDARD_PACK_BUNDLE_FILE,
    STANDARD_PACK_PAGES_FILE,
    STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_NAVIGATION_FILE,
    STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    STANDARD_PACK_LOADING_FILE,
    APPLICATIONS_FILE,
    STANDARD_PACK_SCHEDULE_FILE,
    STANDARD_PACK_GOAL_TABLES_FILE,
    STANDARD_PACK_GOALS_FILE,
    STANDARD_PACK_REALTIME_FILE,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
    STANDARD_PACK_CATALOG_FILE,
];
/// The root files the Runtime's readers open and those the Tools read beside them, set aside when
/// the new zip no longer carries them (they would be read against the new registry), in this
/// order: (Workflow #477 PC-1) `pack-catalog.json` first, then (Workflow #522 C2a)
/// `display-calibration.json`, whose pages and marks the Tools' check holds to the placed root's
/// page list and feature packages, then (Realtime S1) `realtime.json`, whose entries the Tools'
/// check holds to the placed root's packs, then (Workflow #455 G-R1) `goals.json`, whose entries
/// the Tools' check holds to the placed root, then (Workflow #455 RR1) `goal-tables.json`, whose
/// tables `goals.json` names; PC-1: `ui.json`, which no zip carries any more, is set aside by every
/// placement of a root that still holds it.
const RETIRED_WHEN_ABSENT: [&str; 12] = [
    STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
    STANDARD_PACK_REALTIME_FILE,
    STANDARD_PACK_GOALS_FILE,
    STANDARD_PACK_GOAL_TABLES_FILE,
    STANDARD_PACK_SCHEDULE_FILE,
    STANDARD_PACK_RETIRED_UI_FILE,
    STANDARD_PACK_LOADING_FILE,
    STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    STANDARD_PACK_NAVIGATION_FILE,
    STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_PAGES_FILE,
];

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemKind {
    /// `tables/<table_id>.json`.
    Table,
    /// `<package_id>\`, a folder.
    Pack,
    /// A root file of the game root.
    Root,
    /// Workflow #444 NOTICES-2: `notices\`, the bundle's notices directory, a folder digested as
    /// a pack's is.
    Notices,
    /// Workflow #451 LOAD-P: `loading\`, the templates the bundle's `loading.json` declares, a
    /// folder digested as a pack's is.
    Loading,
}

/// What the placement does to an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemState {
    New,
    Replace,
    Unchanged,
    /// A reader's root file, (Workflow #444 NOTICES-2) the notices directory or (Workflow #451
    /// LOAD-P) the loading templates directory, the zip no longer carries: set aside.
    Retire,
}

/// One item of a placement, as the plan lists it and as its `pack_item` step's intent records it
/// (with the zip, the part and the kept name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Item {
    /// The table id, the pack id, the root file's name or the directory's (`notices`, `loading`).
    pub(crate) item: String,
    pub(crate) kind: ItemKind,
    pub(crate) state: ItemState,
    /// Its place.
    pub(crate) dst: String,
    /// The new content: a file's SHA-256, a pack folder's listing digest ([`listing_digest`]);
    /// none for a root file set aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) digest: Option<String>,
    /// Each file of the new content by its path below `dst` (`""` for a file item) and its zip
    /// member.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) members: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) zip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) old: Option<String>,
    /// The operation's first item, which waits until the held instances are idle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) first: bool,
}

/// A placement's plan.
#[derive(Debug, Clone)]
pub(crate) struct Placement {
    pub(crate) id: String,
    pub(crate) document: Value,
    pub(crate) game: String,
    pub(crate) game_root: PathBuf,
    pub(crate) zip: PathBuf,
    pub(crate) zip_sha256: String,
    pub(crate) items: Vec<Item>,
    /// Workflow #463 S3-1: the packages the placement makes enter or leave scheduling, answered
    /// as the plan's `schedule_changes`; no step or check reads it. Workflow #463 S3-2: the
    /// placement's authorization ([`authorize`]) holds `--enables` to its `enters`.
    pub(crate) scheduling: ScheduleChanges,
}

impl Placement {
    /// The items that change, in the order they are placed.
    pub(crate) fn changes(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .filter(|item| item.state != ItemState::Unchanged)
    }

    /// Whether the game's `schedule.json` changes (placed, replaced or set aside): the
    /// placement then waits for a new composition. The file, not the answer's
    /// `schedule_changes` (Workflow #463 S3-1, [`Placement::scheduling`]).
    pub(crate) fn schedule_changes(&self) -> bool {
        self.changes()
            .any(|item| item.kind == ItemKind::Root && item.item == STANDARD_PACK_SCHEDULE_FILE)
    }

    /// The plan as an answer lists it.
    pub(crate) fn value(&self) -> Value {
        json!({
            "plan_id": self.id,
            "game": self.game,
            "game_root": files::plain(&self.game_root),
            "zip": files::plain(&self.zip),
            "zip_sha256": self.zip_sha256,
            "items": self.items.iter().map(|item| json!({
                "item": item.item,
                "kind": item.kind,
                "state": item.state,
                "dst": item.dst,
            })).collect::<Vec<_>>(),
            "schedule_changes": self.scheduling.value(),
        })
    }
}

/// Workflow #463 S3-1: how a package takes part in scheduling as one game root gives it, from the
/// sets of the contract crate's [`classify_standard_pack_packages`]. A package both held or
/// scheduled and maintenance-role is `held` or `scheduled`, its roles beside the word. Fix round
/// 2: on a side the scheduler does not compose (its root holds no `schedule.json`) the word is
/// what the root files say, and it counts for nothing ([`Side::used`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Standing {
    /// Named by a rule and not held.
    Scheduled,
    /// Held: its entry's reason and reference beside the word.
    Held,
    /// A maintenance role only: neither named by a rule nor held.
    MaintenanceRole,
    /// In none of the other sets: not scheduled. Workflow #482 P: also a package the
    /// classification sets apart as another package's prerequisite; the plan's own role
    /// `prerequisite`, of its chains, says when the scheduler uses it.
    Unclassified,
    /// Not a package of the root's registry (a game's first root, a pack the zip does not carry).
    Absent,
    /// The root could not be read for it: its files, or (with its roles known) its
    /// `schedule.json`, which the contract crate's reader or (fix round 2) the composer's own
    /// reference check refuses; the failure under `unread`.
    Unread,
}

/// Workflow #463 S3-1 fix round 2: a supporting part a root file gives a package, named by
/// readiness's words (the vocabulary `readiness_role`, `contracts/standard-pack-schedule.md`,
/// "Readiness"), which are the contract crate's own: a `bundle.json` `maintenance[]` entry's use
/// ([`MaintenanceUse`]: `startup`, `return_home`, `recognition`, `standby`) or the part one list of the root
/// files gives it in a run ([`NavigationRole`]: `features`, `edge`, `chain`, `handler`,
/// `then_run`). Fix round 3: and, apart from those nine, the plan's own `prerequisite`. Ordered
/// in this order: `startup`, `return_home`, `recognition`, `standby`, `features`, `edge`, `chain`,
/// `handler`, `then_run`, `prerequisite`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Use(MaintenanceUse),
    Run(NavigationRole),
    /// Fix round 3: a layer of the prerequisite chain of a package that is scheduled or holds one
    /// of the other words ([`with_prerequisites`]); not one of readiness's words.
    Prerequisite,
}

impl Role {
    /// Its word.
    fn value(self) -> Value {
        match self {
            Self::Use(purpose) => json!(purpose),
            Self::Run(role) => json!(role.as_str()),
            Self::Prerequisite => json!(PREREQUISITE_ROLE),
        }
    }
}

/// Workflow #463 S3-1: a package's part in scheduling on one side of a placement.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    standing: Standing,
    /// Fix round 2: the supporting parts the root files give it ([`Role`]), and (fix round 3) its
    /// place in a prerequisite chain; `None` when the root's files could not be read.
    roles: Option<BTreeSet<Role>>,
    /// Of a held package, its entry's `reason` and `reference`.
    held: Option<(String, Option<String>)>,
}

impl Part {
    /// `{state, reason?, reference?, roles?}`, `roles` only when there is one.
    fn value(&self) -> Value {
        let mut value = json!({"state": self.standing});
        if let Some((reason, reference)) = &self.held {
            value["reason"] = json!(reason);
            if let Some(text) = reference {
                value["reference"] = json!(text);
            }
        }
        if let Some(roles) = self.roles.as_ref().filter(|roles| !roles.is_empty()) {
            value["roles"] = Value::Array(roles.iter().map(|role| role.value()).collect());
        }
        value
    }
}

/// Workflow #463 S3-1: one side of a placement, the installed game root or the zip's root, as
/// the contract crate classifies its packages.
#[derive(Debug, Clone)]
struct Side {
    /// Each package of the side's registry.
    parts: BTreeMap<String, Part>,
    /// What a package the side does not list is: `absent`, or `unread` when the side's root files
    /// could not be read (its registry is then not known).
    missing: Standing,
    /// Fix round 2: whether the scheduler composes the side: its root holds a `schedule.json` that
    /// the contract crate's reader and the composer's own reference check take. Otherwise the
    /// scheduler dispatches no package of it and uses none in a role ([`Side::used`]).
    composed: bool,
    /// Why the side's files or its `schedule.json` could not be read.
    unread: Option<Outcome>,
}

impl Side {
    /// The side's root files could not be read: every package `unread`, the failure kept.
    fn unreadable(failure: Outcome) -> Self {
        Self {
            parts: BTreeMap::new(),
            missing: Standing::Unread,
            composed: false,
            unread: Some(failure),
        }
    }

    /// The part of `package_id`.
    fn part(&self, package_id: &str) -> Part {
        match self.parts.get(package_id) {
            Some(part) => part.clone(),
            None => Part {
                standing: self.missing,
                roles: (self.missing == Standing::Absent).then(BTreeSet::new),
                held: None,
            },
        }
    }

    /// Fix round 2: what the scheduler uses of `part` on this side: whether it dispatches it, and
    /// the roles it uses it in; nothing on a side it does not compose (no `schedule.json`, or one
    /// refused, or root files that could not be read).
    fn used(&self, part: &Part) -> (bool, BTreeSet<Role>) {
        if !self.composed {
            return (false, BTreeSet::new());
        }
        (
            part.standing == Standing::Scheduled,
            part.roles.clone().unwrap_or_default(),
        )
    }
}

/// Workflow #463 S3-1: one package whose part in scheduling or whose content the placement
/// changes, or that one of the lists names.
#[derive(Debug, Clone)]
struct Change {
    package_id: String,
    before: Part,
    after: Part,
    /// The state of its pack item (`new`, `replace`, `unchanged`); none for a pack the zip does
    /// not carry.
    content: Option<ItemState>,
}

/// Workflow #463 S3-1: what a placement changes of its game's scheduling, the plan's
/// `schedule_changes`. Read only: no step or check of a placement reads it; (Workflow #463 S3-2)
/// its authorization ([`authorize`]) reads `enters`, `None` included.
#[derive(Debug, Clone)]
pub(crate) struct ScheduleChanges {
    /// Each package whose part or content changes, or that a list names, by package id.
    packages: Vec<Change>,
    /// Fix round 3: the package ids, sorted, that, by the schedule, the root files and the
    /// prerequisite chains of the two sides, will be dispatched or used after the placement and
    /// were not before (scheduled after and not before, or a role after, `prerequisite` included,
    /// that it did not hold before; a side the scheduler does not compose, and an installed side
    /// that could not be read, count none). The composer is not run: a root it refuses for another
    /// reason than the reader and the reference check is counted as composed. `None` when the
    /// zip's side could not be read: then no list is answered.
    pub(crate) enters: Option<Vec<String>>,
    /// Those that leave it: scheduled before and not after, a role before that they do not hold
    /// after, or no longer carried by the zip. Answered only with `enters`.
    leaves: Vec<String>,
    /// Those that the scheduler uses before and after in the same way and whose pack is replaced.
    /// Answered only with `enters`.
    content_only: Vec<String>,
    /// The sides that could not be read (`installed`, `bundle`) with the failure.
    unread: Vec<(&'static str, Outcome)>,
}

impl ScheduleChanges {
    /// The changes from the installed game root `before` to the zip's root `after`, the content of
    /// each pack from the plan's `items`.
    fn between(before: Side, after: Side, items: &[Item]) -> Self {
        let contents = items
            .iter()
            .filter(|item| item.kind == ItemKind::Pack)
            .map(|item| (item.item.as_str(), item.state))
            .collect::<BTreeMap<_, _>>();
        let ids = before
            .parts
            .keys()
            .chain(after.parts.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        // Fix round 2: with the zip's side unread nothing after is known, so no list is answered.
        let listing = after.unread.is_none();
        let mut packages = Vec::new();
        let mut enters = Vec::new();
        let mut leaves = Vec::new();
        let mut content_only = Vec::new();
        for package_id in ids {
            let was = before.part(&package_id);
            let will = after.part(&package_id);
            let content = contents.get(package_id.as_str()).copied();
            let (was_scheduled, had) = before.used(&was);
            let (is_scheduled, has) = after.used(&will);
            let entering = (is_scheduled && !was_scheduled) || !has.is_subset(&had);
            let leaving = (was_scheduled && !is_scheduled)
                || !had.is_subset(&has)
                || (will.standing == Standing::Absent && was.standing != Standing::Absent);
            let replaced_only = !entering
                && !leaving
                && content == Some(ItemState::Replace)
                && (was_scheduled || !had.is_empty());
            if listing && entering {
                enters.push(package_id.clone());
            }
            if listing && leaving {
                leaves.push(package_id.clone());
            }
            if listing && replaced_only {
                content_only.push(package_id.clone());
            }
            let listed = listing && (entering || leaving || replaced_only);
            if listed || was != will || content.is_some_and(|state| state != ItemState::Unchanged) {
                packages.push(Change {
                    package_id,
                    before: was,
                    after: will,
                    content,
                });
            }
        }
        let unread = [("installed", before.unread), ("bundle", after.unread)]
            .into_iter()
            .filter_map(|(side, failure)| failure.map(|outcome| (side, outcome)))
            .collect();
        Self {
            packages,
            enters: listing.then_some(enters),
            leaves,
            content_only,
            unread,
        }
    }

    /// `{packages, enters?, leaves?, content_only?, unread?}`: the three lists only when the zip's
    /// side was read (`enters` is not `None`); `unread` only when a side could not be read, each
    /// `{root, failure}` with the failure as a warning.
    fn value(&self) -> Value {
        let packages = self
            .packages
            .iter()
            .map(|change| {
                let mut value = json!({
                    "package_id": change.package_id,
                    "before": change.before.value(),
                    "after": change.after.value(),
                });
                if let Some(content) = change.content {
                    value["content"] = json!(content);
                }
                value
            })
            .collect::<Vec<_>>();
        let mut value = json!({"packages": packages});
        if let Some(enters) = &self.enters {
            value["enters"] = json!(enters);
            value["leaves"] = json!(self.leaves);
            value["content_only"] = json!(self.content_only);
        }
        if !self.unread.is_empty() {
            value["unread"] = json!(
                self.unread
                    .iter()
                    .map(|(side, failure)| json!({
                        "root": side,
                        "failure": crate::cli_line::warning(failure),
                    }))
                    .collect::<Vec<_>>()
            );
        }
        value
    }

    /// Workflow #463 S3-18: the changes of the undo of a placement ([`undone`]), whose second side
    /// is the game root as the undo leaves it: `unread` names that side [`UNDONE_SIDE`] where the
    /// plan names its second side, the zip's, `bundle`. Nothing else differs.
    fn of_undo(mut self) -> Self {
        for (side, _) in &mut self.unread {
            if *side == "bundle" {
                *side = UNDONE_SIDE;
            }
        }
        self
    }
}

/// `pack_invalid` of `place` with `path`.
fn invalid(path: &Path) -> Outcome {
    super::refusal(PLACE, InstallRefusal::PackInvalid).path(path)
}

/// The bundle zip, opened.
struct Archive {
    path: PathBuf,
    zip: zip::ZipArchive<File>,
}

impl Archive {
    fn open(path: &Path) -> Result<Self, Outcome> {
        let file = File::open(path).map_err(|error| files::os_failure(path, &error, IoOp::Open))?;
        let zip = zip::ZipArchive::new(file)
            .map_err(|error| invalid(path).caused_by(files::zip_failure(&error).path(path)))?;
        Ok(Self {
            path: path.to_path_buf(),
            zip,
        })
    }

    /// Every file member by its name, with its size; a member whose name leaves the zip's root
    /// (absolute, `..`, a drive) refuses `pack_invalid`.
    fn members(&mut self) -> Result<BTreeMap<String, u64>, Outcome> {
        let mut members = BTreeMap::new();
        for index in 0..self.zip.len() {
            let entry = self.zip.by_index(index).map_err(|error| {
                invalid(&self.path).caused_by(files::zip_failure(&error).path(&self.path))
            })?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            if entry.enclosed_name().is_none()
                || !files::is_plain_relative(&name)
                || members.insert(name.clone(), entry.size()).is_some()
            {
                return Err(invalid(&self.path.join(&name)));
            }
        }
        Ok(members)
    }

    /// The bytes of the member `name`.
    fn read(&mut self, name: &str) -> Result<Vec<u8>, Outcome> {
        let mut entry = self.zip.by_name(name).map_err(|error| {
            invalid(&self.path).caused_by(files::zip_failure(&error).path(&self.path))
        })?;
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| files::os_failure(&self.path, &error, IoOp::Read))?;
        Ok(bytes)
    }

    /// Workflow #444 NOTICES-2: the bytes of the member `name`, at most `limit` of them, whatever
    /// size the zip declares for it.
    fn read_at_most(&mut self, name: &str, limit: u64) -> Result<Vec<u8>, Outcome> {
        let entry = self.zip.by_name(name).map_err(|error| {
            invalid(&self.path).caused_by(files::zip_failure(&error).path(&self.path))
        })?;
        let mut bytes = Vec::new();
        entry
            .take(limit)
            .read_to_end(&mut bytes)
            .map_err(|error| files::os_failure(&self.path, &error, IoOp::Read))?;
        Ok(bytes)
    }

    /// The bytes of the member `name` of an item of `kind`: a file of the notices directory
    /// through its bound plus one byte (Workflow #444 NOTICES-2), any other member whole (a
    /// template of the loading templates directory too, as a pack's file: the contract crate
    /// states no bound for one, Workflow #451 LOAD-P).
    fn read_of(&mut self, kind: ItemKind, name: &str) -> Result<Vec<u8>, Outcome> {
        if kind == ItemKind::Notices {
            self.read_at_most(name, MAX_NOTICE_FILE_BYTES + 1)
        } else {
            self.read(name)
        }
    }
}

/// The digest of a folder's listing: the SHA-256 of each `<path>\n<sha256>\n`, in path order.
fn listing_digest(listing: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    for (path, sha256) in listing {
        text.push_str(path);
        text.push('\n');
        text.push_str(sha256);
        text.push('\n');
    }
    files::sha256_bytes(text.as_bytes())
}

/// What `dst` holds now as an item of `kind`: a file's SHA-256, a folder's listing digest;
/// `None` when nothing is there, an empty digest when something of the other kind is.
fn disk_digest(kind: ItemKind, dst: &Path) -> Result<Option<String>, Outcome> {
    if !dst.exists() {
        return Ok(None);
    }
    let read = |path: &Path| {
        files::sha256_file(path)
            .map(|(sha256, _)| sha256)
            .map_err(|error| files::os_failure(path, &error, IoOp::Read))
    };
    match kind {
        ItemKind::Pack | ItemKind::Notices | ItemKind::Loading if dst.is_dir() => {
            let mut listing = BTreeMap::new();
            for relative in files::list_files(dst)? {
                let path = files::join_relative(dst, &relative);
                listing.insert(relative, read(&path)?);
            }
            Ok(Some(listing_digest(&listing)))
        }
        ItemKind::Table | ItemKind::Root if dst.is_file() => read(dst).map(Some),
        _ => Ok(Some(String::new())),
    }
}

/// The new content's digest of an item from the zip.
fn zip_digest(
    archive: &mut Archive,
    kind: ItemKind,
    members: &BTreeMap<String, String>,
) -> Result<String, Outcome> {
    match kind {
        ItemKind::Pack | ItemKind::Notices | ItemKind::Loading => {
            let mut listing = BTreeMap::new();
            for (relative, member) in members {
                listing.insert(
                    relative.clone(),
                    files::sha256_bytes(&archive.read_of(kind, member)?),
                );
            }
            Ok(listing_digest(&listing))
        }
        ItemKind::Table | ItemKind::Root => {
            let member = members.get("").cloned().unwrap_or_default();
            Ok(files::sha256_bytes(&archive.read(&member)?))
        }
    }
}

/// The configuration's standard-pack root: `standard_packs.root`, a relative one against the
/// configuration file's folder (the root); a configuration without it refuses `pack_invalid`
/// with the key. Workflow #463 S3-15a: `crate::rescue::placements_enabling` finds an installed
/// game root by it too.
pub(crate) fn packs_root(paths: &Paths, config: &Value) -> Result<PathBuf, Outcome> {
    let root = actingcommand_runtime_config::member(config, ROOT_KEY)
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            super::refusal(PLACE, InstallRefusal::PackInvalid)
                .path(paths.config())
                .config_key(ROOT_KEY)
        })?;
    Ok(if root.is_absolute() {
        root
    } else {
        paths.root.join(root)
    })
}

/// Checks `zip` against `SHA256SUMS` (`<sha256 hex>  <file name>` lines): its name listed with
/// its own digest, else `pack_invalid`.
fn check_sums(zip: &Path, zip_sha256: &str, sums: &Path) -> Result<(), Outcome> {
    let text = String::from_utf8(files::read_all(sums)?).map_err(|_| invalid(sums))?;
    match listed_digest(&text, zip) {
        Some(digest) if digest == zip_sha256 => Ok(()),
        _ => Err(invalid(zip).path(sums)),
    }
}

/// The digest the `SHA256SUMS` `text` lists for the file `zip` by its name, in lowercase as it is
/// written there; `None` when it does not list it. External runners L3: the attachment of a host is
/// checked by it too.
pub(crate) fn listed_digest(text: &str, zip: &Path) -> Option<String> {
    let name = zip.file_name()?.to_string_lossy().into_owned();
    text.lines().find_map(|line| {
        let (digest, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| digest.to_ascii_lowercase())
    })
}

/// One item of the plan: its new content from the zip, and what its place holds now.
fn planned_item(
    archive: &mut Archive,
    item: String,
    kind: ItemKind,
    dst: &Path,
    members: BTreeMap<String, String>,
) -> Result<Item, Outcome> {
    let digest = zip_digest(archive, kind, &members)?;
    let state = match disk_digest(kind, dst)? {
        None => ItemState::New,
        Some(held) if held == digest => ItemState::Unchanged,
        Some(_) => ItemState::Replace,
    };
    Ok(Item {
        item,
        kind,
        state,
        dst: files::plain(dst),
        digest: Some(digest),
        members,
        zip: None,
        part: None,
        old: None,
        first: false,
    })
}

/// An item the zip no longer carries, set aside: a reader's root file, (Workflow #444
/// NOTICES-2) the notices directory or (Workflow #451 LOAD-P) the loading templates directory.
fn retired_item(item: &str, kind: ItemKind, dst: &Path) -> Item {
    Item {
        item: item.to_owned(),
        kind,
        state: ItemState::Retire,
        dst: files::plain(dst),
        digest: None,
        members: BTreeMap::new(),
        zip: None,
        part: None,
        old: None,
        first: false,
    }
}

/// Workflow #444 NOTICES-2: `pack_invalid` of the bundle `zip` of `game` for a broken notices
/// rule, caused by `standard_pack_root_invalid` as a root file's problem is: `path` the member the
/// issue names below the zip (`<zip>\notices\…`, `<zip>\notices` for the count or the total,
/// `<zip>\bundle.json` with `package_id` for a pack), `json_pointer` empty, and the bound with the
/// value found where the rule has one.
fn notice_refusal(zip: &Path, game: &str, issue: &NoticeIssue) -> Outcome {
    let mut cause = Outcome::new(SharedCode::StandardPackRootInvalid)
        .game(game)
        .path(files::join_relative(zip, &issue.member()))
        .standard_pack_problem(issue.problem)
        .json_pointer(String::new());
    if let Some(package_id) = issue.package_id() {
        cause = cause.package_id(package_id);
    }
    cause = match issue.bound {
        Some(NoticeBound::Count { limit, found }) => cause.limit_count(limit).count(found),
        Some(NoticeBound::Bytes { limit, found }) => cause.limit_bytes(limit).actual_bytes(found),
        None => cause,
    };
    invalid(zip).caused_by(cause)
}

/// Workflow #444 NOTICES-2: the notices directory of the bundle `zip` of `game`, `notices` (each
/// file's path below the directory and its member), held to the contract crate's rules before
/// anything is held or written: a bundle that carries it declares a `package` maximum
/// (`package[1]`) of the contract crate's `NOTICES_PACKAGE_REVISION` at least (`notice_undeclared`,
/// at `<zip>\interfaces.json`; Workflow #464 P3: the contract crate's rule
/// [`BundleRevisionNeed::Notices`], which the readiness item I2 calls too); the listing with the
/// sizes the zip declares (`sizes`, by member)
/// keeps the set rule; no pack of `package_ids` is named like the directory; and each file, read
/// through its bound plus one byte, keeps the size and text rules with what was read.
fn check_notices<'a>(
    archive: &mut Archive,
    zip: &Path,
    game: &str,
    package: [u64; 2],
    sizes: &BTreeMap<String, u64>,
    notices: &BTreeMap<String, String>,
    package_ids: impl IntoIterator<Item = &'a str>,
) -> Result<(), Outcome> {
    let need = BundleRevisionNeed::Notices;
    if !need.declared_by(package) {
        return Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRootInvalid)
                .game(game)
                .path(zip.join(INTERFACES_FILE))
                .standard_pack_problem(need.problem())
                .json_pointer(String::new()),
        ));
    }
    let listing = notices
        .iter()
        .map(|(path, member)| NoticeEntry {
            path,
            bytes: sizes.get(member).copied().unwrap_or(0),
        })
        .collect::<Vec<_>>();
    check_notice_listing(&listing).map_err(|issue| notice_refusal(zip, game, &issue))?;
    check_notice_pack_ids(true, package_ids).map_err(|issue| notice_refusal(zip, game, &issue))?;
    for (path, member) in notices {
        let bytes = archive.read_of(ItemKind::Notices, member)?;
        check_notice_size(path, bytes.len() as u64)
            .and_then(|()| check_notice_text(path, &bytes))
            .map_err(|issue| notice_refusal(zip, game, &issue))?;
    }
    Ok(())
}

/// Workflow #455 G-R1 fix round 1: a bundle zip of `game` that carries `goals.json` declares a
/// `package` maximum (`package[1]`) of the contract crate's `GOALS_PACKAGE_REVISION` at least, as
/// one that carries the notices directory declares `NOTICES_PACKAGE_REVISION` ([`check_notices`]):
/// otherwise `pack_invalid` caused by `standard_pack_root_invalid` with `goal_undeclared` at
/// `<zip>\interfaces.json`, the pointer empty, before anything is held or written. Workflow #463
/// V1 fix round 3: the revision is 14, which brought version 2, the one version this build reads
/// (12 brought version 1, which it reads no more); only the file's name is read here, so a zip
/// that carries `goals.json` of any version declares 14, and the version is the check's
/// (`goal_version_retired`), which `post_check` runs through `standard-pack check`. Workflow #464
/// P3: the contract crate's rule [`BundleRevisionNeed::Goals`], which the readiness item I2 calls
/// too. Workflow #455 RR1: version 3 and revision 28 since; and `goal-tables.json` by the same
/// rule, [`BundleRevisionNeed::GoalTables`] (`goal_tables_undeclared`), each the `need` of the
/// root file the zip carries.
fn check_goals_declared(
    zip: &Path,
    game: &str,
    package: [u64; 2],
    need: BundleRevisionNeed,
) -> Result<(), Outcome> {
    if !need.declared_by(package) {
        return Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRootInvalid)
                .game(game)
                .path(zip.join(INTERFACES_FILE))
                .standard_pack_problem(need.problem())
                .json_pointer(String::new()),
        ));
    }
    Ok(())
}

/// Workflow #463 V1 fix round 1: a bundle zip of `game` whose packs declare variables (a pack's
/// `control.json`, its member of `pack_members`, an object with the top-level member
/// `variables`) declares a `package` maximum (`package[1]`) of the contract crate's
/// `VARIABLES_PACKAGE_REVISION` at least, as one that carries `goals.json` declares
/// `GOALS_PACKAGE_REVISION` ([`check_goals_declared`]): otherwise `pack_invalid` caused by
/// `standard_pack_root_invalid` with `variable_undeclared` at `<zip>\interfaces.json`, the pointer
/// empty, naming the first such pack in the order of `package_ids`, before anything is held or
/// written. Only the member's presence is read here: what the variables declare, and a
/// `control.json` that is no JSON object, are admission's, which `post_check` runs through
/// `standard-pack check`. Workflow #464 P3: the contract crate's rule
/// ([`BundleRevisionNeed::Variables`], [`control_declares_variables`]), which the readiness item
/// I2 calls too.
fn check_variables_declared<'a>(
    archive: &mut Archive,
    zip: &Path,
    game: &str,
    package: [u64; 2],
    pack_members: &BTreeMap<String, BTreeMap<String, String>>,
    package_ids: impl IntoIterator<Item = &'a str>,
) -> Result<(), Outcome> {
    let need = BundleRevisionNeed::Variables;
    if need.declared_by(package) {
        return Ok(());
    }
    for package_id in package_ids {
        let Some(member) = pack_members
            .get(package_id)
            .and_then(|members| members.get(PACK_CONTROL_FILE))
        else {
            continue;
        };
        let control = archive.read(member)?;
        if control_declares_variables(&control) {
            return Err(invalid(zip).caused_by(
                Outcome::new(SharedCode::StandardPackRootInvalid)
                    .game(game)
                    .path(zip.join(INTERFACES_FILE))
                    .standard_pack_problem(need.problem())
                    .json_pointer(String::new())
                    .package_id(package_id),
            ));
        }
    }
    Ok(())
}

/// D2 (the coordinator's ruling of 12-08 on the Lab's gaps, second slice): the variables the packs
/// of the bundle `zip` of `game` declare, held to each other and to the zip's `goals.json`
/// (`goals`, its bytes when the zip carries it) by the contract crate's one judgement of a game
/// root's variables ([`judge_root_variables`], which `standard-pack check` and the Runtime's
/// scheduler workbench call), before anything is held or written. Its first problem refuses the
/// placement: `pack_invalid` caused by `standard_pack_root_invalid` with `path` the pack's
/// `control.json` below the zip, the problem (`variable_conflict` or `variable_out_of_limits`),
/// its `json_pointer`, the `game` and the `package_id`. Each pack of the zip's `registry`, in its
/// order, is read from its `control.json` (its member of `pack_members`) by
/// [`declared_variables`]; a pack whose declaration does not read counts no variable here (its
/// admission is the post check's, `standard-pack check`). The fact keys a pack reads its caps from are the execution kernel's
/// reading, which the rescue module does not link, so no pack counts one here and
/// `variable_cap_range` is the post check's alone.
fn check_variables_judged(
    archive: &mut Archive,
    zip: &Path,
    game: &str,
    registry: &StandardPackRegistry,
    pack_members: &BTreeMap<String, BTreeMap<String, String>>,
    goals: Option<&[u8]>,
) -> Result<(), Outcome> {
    let mut packages = Vec::new();
    for package_id in registry.package_ids() {
        let Some(member) = pack_members
            .get(package_id)
            .and_then(|members| members.get(PACK_CONTROL_FILE))
        else {
            continue;
        };
        let control = archive.read(member)?;
        if let Some(variables) = declared_variables(&control) {
            packages.push(RootPackageVariables {
                package_id: package_id.to_owned(),
                variables,
                cap_fact_keys: Vec::new(),
            });
        }
    }
    if packages.is_empty() {
        return Ok(());
    }
    let read = goals.map(|bytes| parse_standard_pack_goals(bytes, game));
    let document = match &read {
        None => RootGoalDocument::Absent,
        Some(Ok(accepted)) => RootGoalDocument::Accepted(accepted),
        Some(Err(_)) => RootGoalDocument::Refused,
    };
    let judged = judge_root_variables(&packages, document);
    let Some(found) = judged.checked.issues.first() else {
        return Ok(());
    };
    Err(invalid(zip).caused_by(
        Outcome::new(SharedCode::StandardPackRootInvalid)
            .game(game)
            .path(
                zip.join(PACKS_DIRECTORY)
                    .join(&found.package_id)
                    .join(PACK_CONTROL_FILE),
            )
            .standard_pack_problem(found.issue.problem)
            .json_pointer(found.issue.pointer.clone())
            .package_id(found.package_id.as_str()),
    ))
}

/// D2: the variables a pack's `control.json` (`control`, its bytes, a UTF-8 byte order mark
/// allowed) declares, read by the contract crate's reader of the member `variables`
/// ([`parse_package_variables`]) against the capabilities its `provides` declares (none without
/// it), as admission reads them; `None` when the file is no JSON object, declares no `variables`,
/// or its `provides` or its `variables` does not read.
fn declared_variables(control: &[u8]) -> Option<Vec<PackageVariable>> {
    let document = serde_json::from_slice::<Value>(files::without_bom(control)).ok()?;
    let declared = document.get("variables")?;
    let provides = match document.get("provides") {
        None => Vec::new(),
        Some(provides) => {
            serde_json::from_value::<Vec<ProvidedCapability>>(provides.clone()).ok()?
        }
    };
    parse_package_variables(declared, &provides).ok()
}

/// Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): the `pack-catalog.json` of the
/// bundle `zip` of `game` (`catalog`, its bytes), read by the contract crate's reader against the
/// zip's `registry` and the pools the zip's `schedule.json` (`schedule`, its bytes) declares (none
/// without it; not judged when the reader refuses that file, which the placement's post check
/// refuses). Its first error refuses the placement before anything is held or written,
/// `pack_invalid` caused by `standard_pack_root_invalid` at its pointer, as a root file every
/// reader refuses; its display defects refuse nothing (`standard-pack check`, the post check,
/// reports them).
fn check_catalog(
    zip: &Path,
    game: &str,
    catalog: &[u8],
    registry: &StandardPackRegistry,
    schedule: Option<&[u8]>,
) -> Result<(), Outcome> {
    // Workflow #477 CV-1: and, of a version 2 file, the zip's rules and valuations.
    let facts = CatalogScheduleFacts::from_schedule_bytes(schedule);
    match parse_standard_pack_catalog_with(catalog, game, registry, facts.as_ref()) {
        Ok(_) => Ok(()),
        Err(issues) => {
            let whole = StandardPackRootIssue {
                file: STANDARD_PACK_CATALOG_FILE,
                problem: StandardPackProblem::Malformed,
                pointer: String::new(),
            };
            Err(root_refusal(zip, game, issues.first().unwrap_or(&whole)))
        }
    }
}

/// #503 SPC-1 (register §1.567; contracts/install-cli.md, "The Lab's rescue module", `place`): the
/// zip's `schedule.json` (`schedule`, its bytes) names, of the outcome of each of its rules, held
/// or not, only outcome keys the rule's pack declares, by the policy crate's one comparison
/// (`standard_pack_undeclared_outcomes`) over the declarations the zip's packs carry
/// ([`declared_outcome_keys`], each read once, only for a rule whose outcome something names).
/// The first that it does not refuses the placement before anything is held or written:
/// `pack_invalid` caused by `standard_pack_rule_outcome_undeclared` (`path` the zip's
/// `schedule.json`, the key's `json_pointer`, the rule, its pack and the key). A file the reader
/// refuses is not judged here (the placement's post check refuses it), as [`check_catalog`] leaves
/// it. Fix round 1 (ruling 3): a pack of the zip whose declaration cannot be read refuses the
/// placement here too, before anything is held or written ([`declared_outcome_keys`]). Workflow
/// #482 K1-C: then, by the policy crate's comparison of the stops (`standard_pack_uncertain_stops`)
/// over the keys the same declarations mark `"uncertain": true`, the first rule's `feedback_stop`,
/// held or not, that names an uncertain end of a rule refuses the placement alike, `pack_invalid`
/// caused by `standard_pack_rule_stop_uncertain` with the same values.
fn check_rule_outcomes(
    archive: &mut Archive,
    zip: &Path,
    game: &str,
    schedule: &[u8],
    pack_members: &BTreeMap<String, BTreeMap<String, String>>,
) -> Result<(), Outcome> {
    let Ok(schedule) = parse_standard_pack_schedule(schedule) else {
        return Ok(());
    };
    let undeclared = standard_pack_undeclared_outcomes(&schedule, |package_id| {
        declared_outcome_keys(
            &mut *archive,
            zip,
            game,
            package_id,
            pack_members.get(package_id),
        )
        .map(|read| read.map(|ends| ends.into_iter().map(|(key, _)| key).collect()))
    })?;
    if let Some(first) = undeclared.first() {
        return Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRuleOutcomeUndeclared)
                .game(game)
                .path(zip.join(STANDARD_PACK_SCHEDULE_FILE))
                .json_pointer(first.reference.file_pointer())
                .task_id(first.reference.task_id.as_str())
                .package_id(first.package_id.as_str())
                .outcome_key(first.reference.outcome_key.as_str()),
        ));
    }
    // Workflow #482 K1-C: and no rule's `feedback_stop` names an uncertain end.
    let uncertain = standard_pack_uncertain_stops(&schedule, |package_id| {
        declared_outcome_keys(
            &mut *archive,
            zip,
            game,
            package_id,
            pack_members.get(package_id),
        )
        .map(|read| {
            read.map(|ends| {
                ends.into_iter()
                    .filter(|(_, uncertain)| *uncertain)
                    .map(|(key, _)| key)
                    .collect()
            })
        })
    })?;
    match uncertain.first() {
        Some(first) => Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRuleStopUncertain)
                .game(game)
                .path(zip.join(STANDARD_PACK_SCHEDULE_FILE))
                .json_pointer(first.reference.file_pointer())
                .task_id(first.reference.task_id.as_str())
                .package_id(first.package_id.as_str())
                .outcome_key(first.reference.outcome_key.as_str()),
        )),
        None => Ok(()),
    }
}

/// #503 SPC-1: the outcome keys the pack `package_id` of the zip `zip` of `game` declares
/// (Workflow #482 K1-C: each with whether its mapping declares `"uncertain": true`, in mapping
/// order) (`members`, its files below `packs/<package_id>/` by their path there), as the Runtime's
/// package reader reads its entry task: the pack's `control.json` names the task
/// (`entry_task_id`) under its resource root (`resource_root`, [`PACK_RESOURCE_ROOT`] when it
/// writes none; the reader takes no other), whose document
/// `<resource root>/operations/<task>/task.json` declares them in its `scheduling_outcome`
/// mappings, none without the member. Fix round 1 (ruling 3): a declaration that cannot be read
/// refuses the placement in the plan, `pack_invalid` with `package_id`, `game` and `path` the
/// pack's file that does not say: the pack's directory when it has no `control.json` (as the
/// plan's count of the pack's files refuses it), its `control.json` when that is no JSON naming
/// the entry task under the one resource root, the entry task's document when it is missing, no
/// JSON, or holds a `scheduling_outcome` that does not read. This is a second reader of the
/// declaration beside the Runtime's metadata reader, which `standard-pack check` runs: the plan
/// reads the zip in memory and writes nothing before its checks pass, while that reader reads a
/// package directory on disk and lives in the execution kernel, which the rescue module does not
/// link; both read the declaration as the contract crate's `SchedulingOutcomeDeclaration` and its
/// `outcome_keys`. `None` only when the zip's `bundle.json` lists no pack `package_id`
/// (`members` `None`): a rule of such a package is the composer's reference check's
/// (`rule_package_unregistered`, which the post check runs), not judged here.
fn declared_outcome_keys(
    archive: &mut Archive,
    zip: &Path,
    game: &str,
    package_id: &str,
    members: Option<&BTreeMap<String, String>>,
) -> Result<Option<Vec<(String, bool)>>, Outcome> {
    let Some(members) = members else {
        return Ok(None);
    };
    let pack = zip.join(PACKS_DIRECTORY).join(package_id);
    let unreadable = |path: PathBuf| {
        super::refusal(PLACE, InstallRefusal::PackInvalid)
            .path(path)
            .package_id(package_id)
            .game(game)
    };
    let Some(control_member) = members.get(PACK_CONTROL_FILE) else {
        return Err(unreadable(pack));
    };
    let control_path = pack.join(PACK_CONTROL_FILE);
    let control = archive.read(control_member)?;
    let Ok(control) = serde_json::from_slice::<Value>(files::without_bom(&control)) else {
        return Err(unreadable(control_path));
    };
    let resource_root = match control.get("resource_root") {
        None => PACK_RESOURCE_ROOT,
        Some(Value::String(root)) if root == PACK_RESOURCE_ROOT => PACK_RESOURCE_ROOT,
        Some(_) => return Err(unreadable(control_path)),
    };
    let Some(task) = control.get("entry_task_id").and_then(Value::as_str) else {
        return Err(unreadable(control_path));
    };
    let relative = format!("{resource_root}/operations/{task}/task.json");
    let task_path = relative.split('/').fold(pack, |path, part| path.join(part));
    let Some(task_member) = members.get(&relative) else {
        return Err(unreadable(task_path));
    };
    let document = archive.read(task_member)?;
    let Ok(document) = serde_json::from_slice::<Value>(files::without_bom(&document)) else {
        return Err(unreadable(task_path));
    };
    match document.get("scheduling_outcome") {
        None | Some(Value::Null) => Ok(Some(Vec::new())),
        Some(declaration) => {
            serde_json::from_value::<SchedulingOutcomeDeclaration>(declaration.clone())
                .map(|declaration| {
                    Some(
                        declaration
                            .mappings()
                            .iter()
                            .map(|mapping| (mapping.outcome_key().to_owned(), mapping.uncertain()))
                            .collect(),
                    )
                })
                .map_err(|_| unreadable(task_path))
        }
    }
}

/// `pack_invalid` of the bundle `zip` of `game` for a root file's problem `issue`, caused by
/// `standard_pack_root_invalid` with `path` the file below the zip, its problem and its pointer.
fn root_refusal(zip: &Path, game: &str, issue: &StandardPackRootIssue) -> Outcome {
    invalid(zip).caused_by(
        Outcome::new(SharedCode::StandardPackRootInvalid)
            .game(game)
            .path(zip.join(issue.file))
            .standard_pack_problem(issue.problem)
            .json_pointer(issue.pointer.clone()),
    )
}

/// Workflow #451 LOAD-P: the loading templates directory of the bundle `zip` of `game`, `loading`
/// (each member's path below the directory and the member), held to the zip's own `loading.json`
/// (`declaring`, its bytes when the zip carries it) before anything is held or written. Without
/// the file, every member of the directory is one no layout knows (`pack_invalid` naming the
/// first). With it, the file is read by the contract crate's reader, a problem refused as a root
/// file's is; then a member that is not a template the file declares (a deeper path never is) is
/// one no layout knows; a template the file declares that the zip lacks is
/// `loading_template_invalid`, as `standard-pack check` answers it (at the pointer of the first
/// target that reads it), `path` the missing member below the zip; and a bundle that carries the
/// directory lists no pack of `package_ids` named `loading` in any ASCII case
/// (`loading_pack_name`, `path` `<zip>\bundle.json`, with `package_id`). Only the declaration and
/// the names are read: what a template shows is `standard-pack check`'s, which `post_check` runs
/// on the placed game root.
fn check_loading<'a>(
    zip: &Path,
    game: &str,
    declaring: Option<&[u8]>,
    loading: &BTreeMap<String, String>,
    package_ids: impl IntoIterator<Item = &'a str>,
) -> Result<(), Outcome> {
    let Some(bytes) = declaring else {
        return match loading.values().next() {
            Some(member) => Err(invalid(&zip.join(member))),
            None => Ok(()),
        };
    };
    let declaration =
        parse_standard_pack_loading(bytes, Some(game)).map_err(|issues| match issues.first() {
            Some(issue) => root_refusal(zip, game, issue),
            None => invalid(&zip.join(STANDARD_PACK_LOADING_FILE)),
        })?;
    let declared = declaration
        .targets
        .iter()
        .filter_map(LoadingTarget::template)
        .collect::<BTreeSet<_>>();
    if let Some(member) = loading
        .values()
        .find(|member| !declared.contains(member.as_str()))
    {
        return Err(invalid(&zip.join(member)));
    }
    let carried = loading
        .values()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let missing = declaration.targets.iter().find_map(|target| {
        target
            .template()
            .filter(|template| !carried.contains(template))
            .map(|template| (target, template))
    });
    if let Some((target, template)) = missing {
        return Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRootInvalid)
                .game(game)
                .path(files::join_relative(zip, template))
                .standard_pack_problem(StandardPackProblem::LoadingTemplateInvalid)
                .json_pointer(
                    declaration
                        .target_pointer(target.id(), "template")
                        .unwrap_or_default(),
                ),
        ));
    }
    if !loading.is_empty()
        && let Some(package_id) = package_ids
            .into_iter()
            .find(|id| id.eq_ignore_ascii_case(STANDARD_PACK_LOADING_DIRECTORY))
    {
        return Err(invalid(zip).caused_by(
            Outcome::new(SharedCode::StandardPackRootInvalid)
                .game(game)
                .path(zip.join(STANDARD_PACK_BUNDLE_FILE))
                .standard_pack_problem(StandardPackProblem::LoadingPackName)
                .json_pointer(String::new())
                .package_id(package_id),
        ));
    }
    Ok(())
}

/// Workflow #463 S3-1: a root file's problem `issue` of `game` as the failure of a side that cannot
/// be read: `standard_pack_root_invalid` with the file below `base`, its problem and its pointer.
fn root_issue(game: &str, base: &Path, issue: &StandardPackRootIssue) -> Outcome {
    Outcome::new(SharedCode::StandardPackRootInvalid)
        .game(game)
        .path(base.join(issue.file))
        .standard_pack_problem(issue.problem)
        .json_pointer(issue.pointer.clone())
}

/// Workflow #463 S3-1 fix round 2: a root with no file and an empty registry, the base of the
/// roots [`maintenance_roles`] hands the contract crate's function one list at a time.
fn bare_root() -> StandardPackRoot {
    StandardPackRoot {
        registry: StandardPackRegistry::default(),
        pages: None,
        interrupts: None,
        navigation: None,
        display_layout: None,
    }
}

/// Workflow #463 S3-1 fix round 2: `root` with only the list that gives the part `role` in a run
/// (the features of `pages.json`, the edges or the recovery chain of `navigation.json`, the
/// handlers or the `then.run` packages of `interrupts.json`), every other list and file left out.
fn only_list(root: &StandardPackRoot, role: NavigationRole) -> StandardPackRoot {
    let mut only = bare_root();
    match role {
        NavigationRole::Features => only.pages.clone_from(&root.pages),
        NavigationRole::Edge | NavigationRole::Chain => {
            only.navigation = root.navigation.clone().map(|mut navigation| {
                if role == NavigationRole::Edge {
                    navigation.recovery_chain.clear();
                } else {
                    navigation.edges.clear();
                }
                navigation
            });
        }
        NavigationRole::Handler | NavigationRole::ThenRun => {
            only.interrupts = root.interrupts.clone().map(|mut interrupts| {
                for interrupt in &mut interrupts.interrupts {
                    if role == NavigationRole::Handler {
                        interrupt.then = InterruptThen::Resume;
                    } else {
                        interrupt.handlers.clear();
                    }
                }
                interrupts
            });
        }
    }
    only
}

/// Workflow #463 S3-1: the supporting parts of the packages of `root` with the bundle's entries
/// `maintenance`. Fix round 2: each named by readiness's word ([`Role`]) and found as readiness
/// finds it, by the contract crate's [`standard_pack_maintenance_packages`] called on the entries
/// of one use at a time and then on one list of the root files at a time ([`only_list`]), so that
/// a part gained inside one file is a part gained.
fn maintenance_roles(
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
) -> BTreeMap<String, BTreeSet<Role>> {
    let bare = bare_root();
    let uses = maintenance
        .iter()
        .flat_map(|entry| entry.uses.iter().copied())
        .collect::<BTreeSet<_>>();
    let mut sources = Vec::new();
    for purpose in uses {
        let entries = maintenance
            .iter()
            .filter(|entry| entry.uses.contains(&purpose))
            .cloned()
            .collect::<Vec<_>>();
        sources.push((
            Role::Use(purpose),
            standard_pack_maintenance_packages(&entries, &bare),
        ));
    }
    for role in NavigationRole::ALL.iter().copied() {
        sources.push((
            Role::Run(role),
            standard_pack_maintenance_packages(&[], &only_list(root, role)),
        ));
    }
    let mut roles: BTreeMap<String, BTreeSet<Role>> = BTreeMap::new();
    for (role, packages) in sources {
        for package_id in packages {
            roles.entry(package_id).or_default().insert(role);
        }
    }
    roles
}

/// Workflow #463 S3-1 fix round 3: the package a pack's `control.json`, its bytes `control` (a
/// UTF-8 byte order mark allowed), names in its member `prerequisite_package_id`
/// ([`PREREQUISITE_MEMBER`]); `None` when it names none, or when the file is no JSON object or the
/// member no string, which the package's admission refuses (another check's refusal).
fn prerequisite_of(control: &[u8]) -> Option<String> {
    let document = serde_json::from_slice::<Value>(files::without_bom(control)).ok()?;
    document
        .get(PREREQUISITE_MEMBER)?
        .as_str()
        .map(str::to_owned)
}

/// Workflow #463 S3-1 fix round 3: the prerequisite each package of `registry` names, by package
/// id: the `control.json` of the package's directory the registry gives (the lookup the host's
/// `GameRegistry::package_path` makes when a run is prepared), its bytes read by `control` from
/// that directory's name (`None`: the side holds no such file), read by [`prerequisite_of`]. A
/// file `control` cannot read is its failure.
fn declared_prerequisites(
    registry: &StandardPackRegistry,
    mut control: impl FnMut(&str) -> Result<Option<Vec<u8>>, Outcome>,
) -> Result<BTreeMap<String, String>, Outcome> {
    let mut declared = BTreeMap::new();
    for package_id in registry.package_ids() {
        let Some(entry) = registry.get(package_id) else {
            continue;
        };
        let Some(bytes) = control(entry.directory.as_str())? else {
            continue;
        };
        if let Some(prerequisite) = prerequisite_of(&bytes) {
            declared.insert(package_id.to_owned(), prerequisite);
        }
    }
    Ok(declared)
}

/// Workflow #463 S3-1 fix round 3: gives the role `prerequisite` ([`Role::Prerequisite`]) to each
/// package of `parts` that is a layer of the prerequisite chain of a package that is scheduled or
/// holds one of readiness's words, as the host resolves the chain when a run is prepared: from
/// that package, the prerequisite its `control.json` names (`declared`), looked up in the side's
/// registry, then that package's own, at most [`PREREQUISITE_LAYERS`] layers. A layer the
/// registry does not list, or one already in the chain, ends it and counts nothing: the host
/// refuses that run at preparation, another check's refusal. A package that holds only the role
/// `prerequisite` starts no chain of its own.
fn with_prerequisites(parts: &mut BTreeMap<String, Part>, declared: &BTreeMap<String, String>) {
    let owners = parts
        .iter()
        .filter(|(_, part)| {
            part.standing == Standing::Scheduled
                || part.roles.as_ref().is_some_and(|roles| !roles.is_empty())
        })
        .map(|(package_id, _)| package_id.clone())
        .collect::<Vec<_>>();
    let mut layers = BTreeSet::new();
    for owner in owners {
        let mut chain = BTreeSet::from([owner.clone()]);
        let mut dependent = owner;
        for _ in 0..PREREQUISITE_LAYERS {
            let Some(layer) = declared.get(&dependent) else {
                break;
            };
            if !parts.contains_key(layer) || !chain.insert(layer.clone()) {
                break;
            }
            layers.insert(layer.clone());
            dependent.clone_from(layer);
        }
    }
    for layer in layers {
        if let Some(roles) = parts.get_mut(&layer).and_then(|part| part.roles.as_mut()) {
            roles.insert(Role::Prerequisite);
        }
    }
}

/// Workflow #463 S3-1: the side of the root files `root` of `game` (`None`: the root holds none),
/// with the bundle's maintenance entries `maintenance` and the bytes of its `schedule.json`
/// (`None`: it holds none), classified by the contract crate's [`classify_standard_pack_packages`]
/// over [`standard_pack_maintenance_packages`], as readiness calls them. Fix round 2: a root
/// without `schedule.json` is not composed (its packages keep the standing and the roles its root
/// files give them, and count for nothing); a `schedule.json` that the contract crate's reader or
/// the composer's own reference check ([`validate_standard_pack_schedule_references`]) refuses
/// leaves each package `unread` with its roles, the refusal kept with the file below `base`. Fix
/// round 3: with the prerequisites its packs' `control.json` name, `prerequisites` (by package
/// id, [`declared_prerequisites`]), each layer of a chain holding the role `prerequisite`
/// ([`with_prerequisites`]).
fn classified_side(
    game: &str,
    root: Option<&StandardPackRoot>,
    maintenance: &[BundleMaintenance],
    schedule_bytes: Option<&[u8]>,
    prerequisites: &BTreeMap<String, String>,
    base: &Path,
) -> Side {
    let Some(root) = root else {
        return Side {
            parts: BTreeMap::new(),
            missing: Standing::Absent,
            composed: false,
            unread: None,
        };
    };
    let roles = maintenance_roles(root, maintenance);
    let roles_of = |package_id: &str| Some(roles.get(package_id).cloned().unwrap_or_default());
    let read = schedule_bytes.map(|bytes| {
        parse_standard_pack_schedule(bytes).and_then(|schedule| {
            validate_standard_pack_schedule_references(&root.registry, &schedule).map(|()| schedule)
        })
    });
    let schedule = match read {
        None => StandardPackSchedule::default(),
        Some(Ok(schedule)) => schedule,
        Some(Err(issue)) => {
            let mut parts = root
                .registry
                .package_ids()
                .map(|package_id| {
                    let part = Part {
                        standing: Standing::Unread,
                        roles: roles_of(package_id),
                        held: None,
                    };
                    (package_id.to_owned(), part)
                })
                .collect::<BTreeMap<_, _>>();
            with_prerequisites(&mut parts, prerequisites);
            return Side {
                parts,
                missing: Standing::Absent,
                composed: false,
                unread: Some(root_issue(game, base, &issue)),
            };
        }
    };
    let all = standard_pack_maintenance_packages(maintenance, root);
    // Workflow #482 P: with the prerequisites the side's packs name, as every reader classifies.
    // A package the classification sets apart for it stands `unclassified` here, as before: the
    // plan says its use by its own role `prerequisite`, of its chains (`with_prerequisites`).
    let named = standard_pack_prerequisite_packages(
        prerequisites
            .iter()
            .map(|(package_id, prerequisite)| (package_id.as_str(), prerequisite.as_str())),
    );
    let classification = classify_standard_pack_packages(&root.registry, &all, &named, &schedule);
    let mut parts = root
        .registry
        .package_ids()
        .map(|package_id| {
            let standing = if classification.held.contains(package_id) {
                Standing::Held
            } else if classification.scheduled.contains(package_id) {
                Standing::Scheduled
            } else if classification.maintenance.contains(package_id) {
                Standing::MaintenanceRole
            } else {
                Standing::Unclassified
            };
            let held = if standing == Standing::Held {
                schedule
                    .held
                    .iter()
                    .find(|entry| entry.package_id == package_id)
                    .map(|entry| (entry.rationale.clone(), entry.reference.clone()))
            } else {
                None
            };
            let part = Part {
                standing,
                roles: roles_of(package_id),
                held,
            };
            (package_id.to_owned(), part)
        })
        .collect::<BTreeMap<_, _>>();
    with_prerequisites(&mut parts, prerequisites);
    Side {
        parts,
        missing: Standing::Absent,
        composed: schedule_bytes.is_some(),
        unread: None,
    }
}

/// Workflow #463 S3-1 fix round 2: the root file `path` of the installed game root, read as
/// readiness reads a game root's file: at most [`ROOT_FILE_BYTES`] and one byte; `None` when it
/// is not there. A file beyond the bound is `foreign_os_error` with `io_kind` `file_too_large`.
fn read_root_file(path: &Path) -> Result<Option<Vec<u8>>, Outcome> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(files::os_failure(path, &error, IoOp::Open)),
    };
    let mut bytes = Vec::new();
    file.take(ROOT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| files::os_failure(path, &error, IoOp::Read))?;
    if bytes.len() as u64 > ROOT_FILE_BYTES {
        let beyond = std::io::Error::from(std::io::ErrorKind::FileTooLarge);
        return Err(files::os_failure(path, &beyond, IoOp::Read));
    }
    Ok(Some(bytes))
}

/// Workflow #463 S3-1: the installed game root `game_root` of `game` as it is, classified
/// ([`classified_side`]): its root files read as every reader reads them
/// ([`read_standard_pack_root`]), its bundle's maintenance entries (from the `bundle.json` the
/// reader took) and its `schedule.json`, each file read as readiness reads it
/// ([`read_root_file`], fix round 2). Fix round 3: and the `control.json` of each package's
/// directory the registry gives, read the same way, for its prerequisite
/// ([`declared_prerequisites`]). A file that cannot be read, or root files the reader refuses,
/// leave the side unread; nothing is refused.
fn installed_side(game: &str, game_root: &Path) -> Side {
    side_read_by(game, game_root, read_root_file)
}

/// Workflow #463 S3-18: [`installed_side`]'s reading of the game root `game_root` of `game`, each
/// file of it (its root files, each pack's `control.json`) given by `read_file` from its path
/// (`None`: no such file): [`read_root_file`] for the game root as it is, and for the game root as
/// the undo of a placement leaves it the file that will be there ([`undone`]). The one way a side
/// of a game root is built; the classification is [`classified_side`]'s.
fn side_read_by(
    game: &str,
    game_root: &Path,
    read_file: impl Fn(&Path) -> Result<Option<Vec<u8>>, Outcome>,
) -> Side {
    let mut present = BTreeMap::new();
    for name in [
        STANDARD_PACK_BUNDLE_FILE,
        STANDARD_PACK_PAGES_FILE,
        STANDARD_PACK_INTERRUPTS_FILE,
        STANDARD_PACK_NAVIGATION_FILE,
        STANDARD_PACK_DISPLAY_LAYOUT_FILE,
        STANDARD_PACK_SCHEDULE_FILE,
    ] {
        match read_file(&game_root.join(name)) {
            Ok(Some(bytes)) => {
                present.insert(name, bytes);
            }
            Ok(None) => {}
            Err(failure) => return Side::unreadable(failure),
        }
    }
    let bytes = |name: &str| present.get(name).map(Vec::as_slice);
    let root = match read_standard_pack_root(
        StandardPackRootBytes {
            bundle: bytes(STANDARD_PACK_BUNDLE_FILE),
            pages: bytes(STANDARD_PACK_PAGES_FILE),
            interrupts: bytes(STANDARD_PACK_INTERRUPTS_FILE),
            navigation: bytes(STANDARD_PACK_NAVIGATION_FILE),
            tables: false,
            display_layout: bytes(STANDARD_PACK_DISPLAY_LAYOUT_FILE),
        },
        game,
    ) {
        Ok(root) => root,
        Err(issue) => return Side::unreadable(root_issue(game, game_root, &issue)),
    };
    let maintenance = match bytes(STANDARD_PACK_BUNDLE_FILE)
        .map(serde_json::from_slice::<BundleIndex>)
        .transpose()
    {
        Ok(index) => index
            .map(|found| found.maintenance().to_vec())
            .unwrap_or_default(),
        Err(error) => {
            return Side::unreadable(
                files::json_failure(&error).path(game_root.join(STANDARD_PACK_BUNDLE_FILE)),
            );
        }
    };
    let prerequisites = match &root {
        Some(read) => match declared_prerequisites(&read.registry, |directory| {
            read_file(&game_root.join(directory).join(PACK_CONTROL_FILE))
        }) {
            Ok(declared) => declared,
            Err(failure) => return Side::unreadable(failure),
        },
        None => BTreeMap::new(),
    };
    classified_side(
        game,
        root.as_ref(),
        &maintenance,
        bytes(STANDARD_PACK_SCHEDULE_FILE),
        &prerequisites,
        game_root,
    )
}

/// The plan of placing the bundle `zip` (see the module's description). `sums` is the
/// `SHA256SUMS` the zip is checked against, when given.
pub(crate) fn plan(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    zip: &Path,
    sums: Option<&Path>,
) -> Result<Placement, Outcome> {
    let zip = std::fs::canonicalize(zip).map_err(|error| {
        super::unusable("<bundle>").caused_by(files::os_failure(zip, &error, IoOp::Canonicalize))
    })?;
    let (zip_sha256, _) =
        files::sha256_file(&zip).map_err(|error| files::os_failure(&zip, &error, IoOp::Read))?;
    if let Some(sums) = sums {
        check_sums(&zip, &zip_sha256, sums)?;
    }
    let mut archive = Archive::open(&zip)?;
    let members = archive.members()?;
    // bundle.json, as the contract crate validates it.
    let bundle_bytes = archive.read(STANDARD_PACK_BUNDLE_FILE)?;
    let bundle: BundleIndex = serde_json::from_slice(files::without_bom(&bundle_bytes))
        .map_err(|error| invalid(&zip).caused_by(files::json_failure(&error)))?;
    bundle
        .validate()
        .map_err(|error| invalid(&zip).caused_by(Outcome::new(error.code())))?;
    let game = bundle.game.clone();
    // The package interface the bundle declares: its maximum within this installer's range.
    // Workflow #444 NOTICES-2: checked before the layout, so that a bundle of a later revision is
    // refused through `package` and not through a member this installer does not know. Workflow
    // #451 PLACE-PKG: read by the bundle's own rule (the schema, every value under `speaks` a pair,
    // `speaks.package` named), not by the rule of a Runtime's declaration, which names all six v1
    // interfaces; a missing, unreadable or malformed file is the refusal below. Workflow #464 P3:
    // the edge is the contract crate's rule, which the readiness item I2 calls too.
    let declared = archive
        .read(INTERFACES_FILE)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(files::without_bom(&bytes)).ok())
        .and_then(|value| manifest::parse_bundle_package(&value));
    let own = host
        .installer_speaks()
        .and_then(|speaks| speaks.get("package").copied());
    let package = match (declared, own) {
        (Some(declared), Some(own)) if package_edge_holds(own, declared) => declared,
        _ => {
            return Err(super::refusal(PLACE, InstallRefusal::InterfaceEdge)
                .path(zip.join(INTERFACES_FILE))
                .game(game.clone()));
        }
    };
    let pack_ids = bundle
        .packs
        .iter()
        .map(|pack| pack.package_id.clone())
        .collect::<BTreeSet<_>>();
    let tables = bundle.tables.clone().unwrap_or_default();
    // The layout: the root files, `packs/<listed id>/…`, `tables/<listed id>.json`, (Workflow
    // #444 NOTICES-2) the notices directory's files `notices/<path>` and (Workflow #451 LOAD-P)
    // the loading templates directory's `loading/<path>`, each by its path below its directory.
    let mut roots = BTreeSet::new();
    let mut pack_members: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut notice_members: BTreeMap<String, String> = BTreeMap::new();
    let mut loading_members: BTreeMap<String, String> = BTreeMap::new();
    for name in members.keys() {
        if let Some(path) = notice_relative_path(name) {
            notice_members.insert(path.to_owned(), name.clone());
            continue;
        }
        if let Some(path) = name.strip_prefix(LOADING_PREFIX) {
            loading_members.insert(path.to_owned(), name.clone());
            continue;
        }
        let parts = name.split('/').collect::<Vec<_>>();
        match parts.as_slice() {
            [file] if ROOT_FILES.contains(file) => {
                roots.insert((*file).to_owned());
            }
            [file] if *file == INTERFACES_FILE => {}
            [packs, id, rest @ ..]
                if *packs == PACKS_DIRECTORY && pack_ids.contains(*id) && !rest.is_empty() =>
            {
                pack_members
                    .entry((*id).to_owned())
                    .or_default()
                    .insert(rest.join("/"), name.clone());
            }
            [directory, file]
                if *directory == RESERVED_TABLES_DIRECTORY
                    && file
                        .strip_suffix(".json")
                        .is_some_and(|table| tables.iter().any(|known| known == table)) => {}
            _ => return Err(invalid(&zip.join(name))),
        }
    }
    // Workflow #444 NOTICES-2: the notices directory, by the contract crate's rules.
    if !notice_members.is_empty() {
        check_notices(
            &mut archive,
            &zip,
            &game,
            package,
            &members,
            &notice_members,
            bundle.packs.iter().map(|pack| pack.package_id.as_str()),
        )?;
    }
    // Workflow #455 G-R1 fix round 1: `goals.json` with the revision that brings it; Workflow
    // #455 RR1: and `goal-tables.json`.
    if roots.contains(STANDARD_PACK_GOALS_FILE) {
        check_goals_declared(&zip, &game, package, BundleRevisionNeed::Goals)?;
    }
    if roots.contains(STANDARD_PACK_GOAL_TABLES_FILE) {
        check_goals_declared(&zip, &game, package, BundleRevisionNeed::GoalTables)?;
    }
    // Realtime S1: `realtime.json` with the revision that brings it, by the same rule.
    if roots.contains(STANDARD_PACK_REALTIME_FILE) {
        check_goals_declared(&zip, &game, package, BundleRevisionNeed::Realtime)?;
    }
    // Workflow #522 C2a: `display-calibration.json` with the revision that brings it, by the same
    // rule.
    if roots.contains(STANDARD_PACK_DISPLAY_CALIBRATION_FILE) {
        check_goals_declared(&zip, &game, package, BundleRevisionNeed::DisplayCalibration)?;
    }
    // Workflow #463 V1 fix round 1: packs that declare variables with the revision that brings
    // them.
    check_variables_declared(
        &mut archive,
        &zip,
        &game,
        package,
        &pack_members,
        bundle.packs.iter().map(|pack| pack.package_id.as_str()),
    )?;
    // Workflow #451 LOAD-P: the loading templates directory, held to the zip's own
    // `loading.json`; neither is read when the zip carries neither.
    let declaring = if roots.contains(STANDARD_PACK_LOADING_FILE) {
        Some(archive.read(STANDARD_PACK_LOADING_FILE)?)
    } else {
        None
    };
    check_loading(
        &zip,
        &game,
        declaring.as_deref(),
        &loading_members,
        bundle.packs.iter().map(|pack| pack.package_id.as_str()),
    )?;
    // The root files as every reader checks them.
    let mut root_bytes = BTreeMap::new();
    for file in &roots {
        root_bytes.insert(file.clone(), archive.read(file)?);
    }
    let bytes_of = |file: &str| root_bytes.get(file).map(Vec::as_slice);
    // Workflow #463 S3-1: the root read is kept for the classification of the zip's packages.
    let zip_root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle_bytes.as_slice()),
            pages: bytes_of(STANDARD_PACK_PAGES_FILE),
            interrupts: bytes_of(STANDARD_PACK_INTERRUPTS_FILE),
            navigation: bytes_of(STANDARD_PACK_NAVIGATION_FILE),
            tables: !tables.is_empty(),
            display_layout: bytes_of(STANDARD_PACK_DISPLAY_LAYOUT_FILE),
        },
        &game,
    )
    .map_err(|issue| root_refusal(&zip, &game, &issue))?;
    // Workflow #477 PC-1: the package declaration's business part, as every reader checks it.
    if let Some(catalog) = bytes_of(STANDARD_PACK_CATALOG_FILE)
        && let Some(root) = zip_root.as_ref()
    {
        check_catalog(
            &zip,
            &game,
            catalog,
            &root.registry,
            bytes_of(STANDARD_PACK_SCHEDULE_FILE),
        )?;
    }
    // #503 SPC-1: every outcome key the zip's rules name of a rule's outcome, held or not, is one
    // the rule's pack declares.
    if let Some(schedule) = bytes_of(STANDARD_PACK_SCHEDULE_FILE) {
        check_rule_outcomes(&mut archive, &zip, &game, schedule, &pack_members)?;
    }
    // Each pack: its files as `bundle.json` counts them, its `control.json` among them.
    for pack in &bundle.packs {
        let listed = pack_members.get(&pack.package_id);
        let count = listed.map_or(0, BTreeMap::len) as u64;
        let size = listed.map_or(0, |listed| {
            listed
                .values()
                .map(|member| members.get(member).copied().unwrap_or(0))
                .sum::<u64>()
        });
        if count != pack.file_count
            || size != pack.byte_count
            || !listed.is_some_and(|listed| listed.contains_key(PACK_CONTROL_FILE))
        {
            return Err(super::refusal(PLACE, InstallRefusal::PackInvalid)
                .path(zip.join(PACKS_DIRECTORY).join(&pack.package_id))
                .package_id(pack.package_id.clone())
                .game(game.clone()));
        }
    }
    // D2: the variables the packs declare, held to each other and to the zip's `goals.json`.
    if let Some(root) = zip_root.as_ref() {
        check_variables_judged(
            &mut archive,
            &zip,
            &game,
            &root.registry,
            &pack_members,
            bytes_of(STANDARD_PACK_GOALS_FILE),
        )?;
    }
    let game_root = packs_root(paths, &loaded.config)?.join(&game);
    // A part another run left refuses: nothing here removes it.
    for directory in [game_root.clone(), game_root.join(RESERVED_TABLES_DIRECTORY)] {
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().ends_with(".part") {
                    return Err(
                        super::refusal(PLACE, InstallRefusal::ForeignPart).path(entry.path())
                    );
                }
            }
        }
    }
    let mut items = Vec::new();
    // Workflow #444 NOTICES-2: the notices directory first, so that the texts are in place before
    // the material they accompany; set aside, as a reader's root file is, when the game root holds
    // one and the zip carries none (unless a pack of the bundle takes that folder's name).
    let notices = game_root.join(STANDARD_PACK_NOTICES_DIRECTORY);
    if !notice_members.is_empty() {
        items.push(planned_item(
            &mut archive,
            STANDARD_PACK_NOTICES_DIRECTORY.to_owned(),
            ItemKind::Notices,
            &notices,
            notice_members,
        )?);
    } else if notices.exists()
        && !pack_ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(STANDARD_PACK_NOTICES_DIRECTORY))
    {
        items.push(retired_item(
            STANDARD_PACK_NOTICES_DIRECTORY,
            ItemKind::Notices,
            &notices,
        ));
    }
    for table in &tables {
        let file = format!("{table}.json");
        let member = format!("{RESERVED_TABLES_DIRECTORY}/{file}");
        if !members.contains_key(&member) {
            return Err(invalid(&zip.join(&member)));
        }
        items.push(planned_item(
            &mut archive,
            table.clone(),
            ItemKind::Table,
            &game_root.join(RESERVED_TABLES_DIRECTORY).join(file),
            BTreeMap::from([(String::new(), member)]),
        )?);
    }
    for pack in &bundle.packs {
        items.push(planned_item(
            &mut archive,
            pack.package_id.clone(),
            ItemKind::Pack,
            &game_root.join(&pack.package_id),
            pack_members.remove(&pack.package_id).unwrap_or_default(),
        )?);
    }
    // Workflow #451 LOAD-P: the loading templates directory after the packs and before the root
    // files, so that the templates are in place before the `loading.json` that declares them; set
    // aside, as `loading.json` is, when the game root holds one and the zip carries none (unless a
    // pack of the bundle takes that folder's name).
    let loading = game_root.join(STANDARD_PACK_LOADING_DIRECTORY);
    if !loading_members.is_empty() {
        items.push(planned_item(
            &mut archive,
            STANDARD_PACK_LOADING_DIRECTORY.to_owned(),
            ItemKind::Loading,
            &loading,
            loading_members,
        )?);
    } else if loading.exists()
        && !pack_ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(STANDARD_PACK_LOADING_DIRECTORY))
    {
        items.push(retired_item(
            STANDARD_PACK_LOADING_DIRECTORY,
            ItemKind::Loading,
            &loading,
        ));
    }
    for file in RETIRED_WHEN_ABSENT {
        let dst = game_root.join(file);
        if !roots.contains(file) && dst.exists() {
            items.push(retired_item(file, ItemKind::Root, &dst));
        }
    }
    for file in ROOT_FILES {
        if roots.contains(file) {
            items.push(planned_item(
                &mut archive,
                file.to_owned(),
                ItemKind::Root,
                &game_root.join(file),
                BTreeMap::from([(String::new(), file.to_owned())]),
            )?);
        }
    }
    let document = json!({
        "game": game,
        "zip_sha256": zip_sha256,
        "package": package,
        "items": items.iter().map(|item| json!({
            "item": item.item,
            "kind": item.kind,
            "state": item.state,
            "digest": item.digest,
        })).collect::<Vec<_>>(),
    });
    let canonical = actingcommand_runtime_config::canonical_json(&document);
    let id = format!("plan-{}", &files::sha256_bytes(canonical.as_bytes())[..16]);
    // Workflow #463 S3-1: the packages that enter or leave scheduling, the installed game root
    // against the zip's root, read only; nothing above reads it, so the document, its id and the
    // items are as before. Fix round 3: with the prerequisite each of the zip's packs names, from
    // its member `packs/<directory>/control.json`, which every pack carries (checked above).
    let zip_prerequisites = match zip_root.as_ref() {
        Some(read) => declared_prerequisites(&read.registry, |directory| {
            archive
                .read(&format!(
                    "{PACKS_DIRECTORY}/{directory}/{PACK_CONTROL_FILE}"
                ))
                .map(Some)
        })?,
        None => BTreeMap::new(),
    };
    let scheduling = ScheduleChanges::between(
        installed_side(&game, &game_root),
        classified_side(
            &game,
            zip_root.as_ref(),
            bundle.maintenance(),
            bytes_of(STANDARD_PACK_SCHEDULE_FILE),
            &zip_prerequisites,
            &zip,
        ),
        &items,
    );
    Ok(Placement {
        id,
        document,
        game,
        game_root,
        zip,
        zip_sha256,
        items,
        scheduling,
    })
}

/// Workflow #463 S3-2: the longest reference `--authorization` takes, in bytes.
const MAX_AUTHORIZATION_BYTES: usize = 1024;
/// Workflow #463 S3-2: the two parameters as a refusal names them.
const AUTHORIZATION_FLAG: &str = "--authorization";
const ENABLES_FLAG: &str = "--enables";
/// Workflow #463 S3-2: the inputs of a `pack_place` journal that record the reference of the
/// authorization the placement acts under and the packages it enables. A journal an earlier build
/// began has neither: not recorded, never an empty authorization.
const AUTHORIZATION_INPUT: &str = "authorization";
const ENABLED_INPUT: &str = "enabled";

/// Workflow #463 S3-2: what a placement that changes something names ([`authorize`]): the
/// reference of the authorization it acts under, as the caller gave it, and the packages it
/// enables, the plan's `enters`, sorted, which the caller named one by one.
#[derive(Debug)]
pub(crate) struct Authorized {
    reference: String,
    enabled: Vec<String>,
}

impl Authorized {
    /// Records both in a `pack_place` journal's `inputs`: [`AUTHORIZATION_INPUT`] and
    /// [`ENABLED_INPUT`] (the list empty when nothing enters).
    fn record(&self, inputs: &mut Value) {
        inputs[AUTHORIZATION_INPUT] = json!(self.reference);
        inputs[ENABLED_INPUT] = json!(self.enabled);
    }
}

/// Workflow #463 S3-2: the authorization a placement whose plan `placement` changes something
/// names, from the caller's `authorization` (`--authorization`) and `enables` (`--enables`,
/// repeated), judged in this order, after the plan and before anything is held or written (the
/// caller asks it once, before it chooses the placement with a Runtime or without one):
/// - no reference, or a blank one: `place_authorization_missing`; one longer than
///   [`MAX_AUTHORIZATION_BYTES`] bytes or holding a control character: `actingctl_usage_invalid`
///   (`unusable`, `--authorization`); a value of another type `wrong_type`. The reference is kept
///   as given and never judged: the tool records an authorization and grants none;
/// - an `--enables` value that is no list of strings: `wrong_type`;
/// - the plan answers no `enters` (`None`: the plan could not read the zip's side, so what the
///   scheduler uses after the placement is not known): the packages the placement would enable
///   cannot be named, `place_enables_unknown`, the plan's `schedule_changes` beside it (its
///   `unread` says why). The plan alone decides this; nothing here reads the zip again;
/// - `--enables`, sorted, not exactly the plan's `enters`: `place_enables_mismatch`, the answer's
///   `expected` (`enters`) and `given`, each sorted; a name given twice is one too many, and no
///   `--enables` is the empty list. `--enables` is the caller's statement that it knows what it
///   enables; `enters` alone is no authorization.
///
/// Each refusal names the plan (`plan_id`) and the game.
pub(crate) fn authorize(
    placement: &Placement,
    authorization: Option<&Value>,
    enables: Option<&Value>,
) -> Result<Authorized, Exit> {
    let refused = |refusal: InstallRefusal| {
        super::refusal(PLACE, refusal)
            .plan_id(placement.id.clone())
            .game(placement.game.clone())
    };
    let failed = |outcome: Outcome| cli_line::failure(&outcome, None);
    let wrong = |flag: &str| {
        failed(cli_line::usage_invalid(
            Some(flag),
            ArgumentProblem::WrongType,
        ))
    };
    let reference = match authorization {
        Some(Value::String(text)) if !text.trim().is_empty() => text,
        None | Some(Value::String(_)) => {
            return Err(failed(refused(InstallRefusal::PlaceAuthorizationMissing)));
        }
        Some(_) => return Err(wrong(AUTHORIZATION_FLAG)),
    };
    if reference.len() > MAX_AUTHORIZATION_BYTES || reference.chars().any(char::is_control) {
        return Err(failed(super::unusable(AUTHORIZATION_FLAG)));
    }
    let mut given = match enables {
        None => Vec::new(),
        Some(Value::Array(names)) => names
            .iter()
            .map(|name| name.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| wrong(ENABLES_FLAG))?,
        Some(_) => return Err(wrong(ENABLES_FLAG)),
    };
    let Some(enters) = &placement.scheduling.enters else {
        let mut members = Map::new();
        members.insert("schedule_changes".to_owned(), placement.scheduling.value());
        return Err(cli_line::receipt(
            members,
            &refused(InstallRefusal::PlaceEnablesUnknown),
            true,
        ));
    };
    given.sort();
    let mut expected = enters.clone();
    expected.sort();
    if given != expected {
        let mut members = Map::new();
        members.insert("expected".to_owned(), json!(expected));
        members.insert("given".to_owned(), json!(given));
        return Err(cli_line::receipt(
            members,
            &refused(InstallRefusal::PlaceEnablesMismatch),
            true,
        ));
    }
    Ok(Authorized {
        reference: reference.clone(),
        enabled: given,
    })
}

/// Workflow #463 S3-15a (register §1.451; `contracts/install-cli.md`, "What the placements
/// enabled"): one placement that enabled packages, as its journal records it: the reference of the
/// authorization it named (as given), the initiator that began it, when it finished, and its
/// operation id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Enabling {
    pub(crate) reference: String,
    pub(crate) initiator: Option<actingcommand_lab_ops::initiator::Initiator>,
    pub(crate) at_unix_ms: u64,
    pub(crate) operation_id: String,
}

/// Workflow #463 S3-15a: what [`enabling`] read of a root's journals for one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EnablingRead {
    /// How many journals were read, of any kind.
    pub(crate) read: usize,
    /// The ids of the operations whose journal could not be read, oldest first.
    pub(crate) unread: Vec<String>,
    /// Per package id, the newest placement of the game that enabled it ([`placed_enabling`]).
    pub(crate) by_package: BTreeMap<String, Enabling>,
}

/// Workflow #463 S3-15a: every journal of the root `paths`, oldest first, each read by the
/// journal's own reader (`Operation::load`, as `op status` reads one): per package id, the newest
/// placement of `game` that enabled it ([`placed_enabling`]). A journal that cannot be read is
/// named in `unread` and hides none of the others; the operations folder that cannot be listed is
/// the listing's failure.
pub(crate) fn enabling(
    host: &dyn Host,
    paths: &Paths,
    game: &str,
) -> Result<EnablingRead, Outcome> {
    let mut read = EnablingRead::default();
    for operation_id in super::journal::operation_ids(paths)? {
        let Ok(operation) = Operation::load(host, paths, &operation_id, InstallLocation::Status)
        else {
            read.unread.push(operation_id);
            continue;
        };
        read.read += 1;
        if let Some((enabled, by)) = placed_enabling(operation.journal(), game) {
            for package_id in enabled {
                read.by_package.insert(package_id, by.clone());
            }
        }
    }
    Ok(read)
}

/// Workflow #463 S3-15a: the packages a journal says a placement of `game` enabled, and that
/// placement, when it counts: a `pack_place` operation of the game (its input `game`) that
/// finished (`finished_at_unix_ms`) with every `pack_item` step `done`, was not undone (no `undo`
/// record, begun or ended) and not rolled back (no `rollback` record), and whose inputs name the
/// reference (`authorization`) and the packages (`enabled`, Workflow #463 S3-2). A placement that
/// ended before it placed its items (its instances not idle in time) has its items `planned`; one
/// whose check after the placement failed placed them and counts. A journal an earlier build began
/// names neither input and enables nothing here; the tool never infers an authorization.
fn placed_enabling(
    journal: &super::journal::Journal,
    game: &str,
) -> Option<(Vec<String>, Enabling)> {
    if journal.kind != OperationKind::PackPlace
        || journal.inputs.get("game").and_then(Value::as_str) != Some(game)
        || journal.undo.is_some()
        || journal.rollback.is_some()
    {
        return None;
    }
    let at_unix_ms = journal.finished_at_unix_ms?;
    if !journal
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::PackItem)
        .all(|step| step.state == StepState::Done)
    {
        return None;
    }
    let reference = journal
        .inputs
        .get(AUTHORIZATION_INPUT)?
        .as_str()?
        .to_owned();
    let enabled = journal
        .inputs
        .get(ENABLED_INPUT)?
        .as_array()?
        .iter()
        .map(|package_id| package_id.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    Some((
        enabled,
        Enabling {
            reference,
            initiator: journal.initiator,
            at_unix_ms,
            operation_id: journal.operation_id.clone(),
        },
    ))
}

/// The post-placement check's intent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckIntent {
    place: bool,
    game: String,
    game_root: String,
    schedule_changes: bool,
    catalog_before: Option<String>,
}

/// Whether a `post_check` step's intent is the placement's.
pub(crate) fn is_place_check(intent: &Value) -> bool {
    intent.get("place").and_then(Value::as_bool) == Some(true)
}

/// The steps of a placement: the hold of the instances `held` (`pause_intent`), each item that
/// changes, the checks after the placement and the release of the hold.
pub(crate) fn steps(
    placement: &Placement,
    pause_intent: Value,
    reason: &actingcommand_contract::SchedulingPauseReason,
    catalog_before: Option<String>,
    ms: u64,
) -> Vec<PlannedStep> {
    let mut steps: Vec<PlannedStep> = vec![(StepKind::Pause, "runtime".to_owned(), pause_intent)];
    steps.extend(item_steps(placement, true, ms));
    steps.push(check_planned(placement, catalog_before));
    steps.push((
        StepKind::ReleaseHold,
        "runtime".to_owned(),
        super::hold::ReleaseIntent::value(reason, false),
    ));
    steps
}

/// Workflow #453 S6: the steps of a placement while no Runtime runs: each item that changes and
/// the checks after the placement; no hold, so no `pause` and no `release_hold`, and no item
/// waits for idle instances.
fn cold_steps(placement: &Placement, ms: u64) -> Vec<PlannedStep> {
    let mut steps = item_steps(placement, false, ms);
    steps.push(check_planned(placement, None));
    steps
}

/// One `pack_item` step per item that changes, in the plan's order; with `wait_first` the first
/// waits until the held instances are idle.
fn item_steps(placement: &Placement, wait_first: bool, ms: u64) -> Vec<PlannedStep> {
    placement
        .changes()
        .enumerate()
        .map(|(index, item)| {
            let dst = PathBuf::from(&item.dst);
            let placed = item.state != ItemState::Retire;
            let mut intent = item.clone();
            intent.zip = placed.then(|| files::plain(&placement.zip));
            intent.part =
                placed.then(|| files::plain(&files::with_suffix(&dst, &format!(".new-{ms}.part"))));
            intent.old = (item.state != ItemState::New)
                .then(|| files::plain(&files::with_suffix(&dst, &format!(".old-{ms}"))));
            intent.first = wait_first && index == 0;
            (
                StepKind::PackItem,
                item.dst.clone(),
                serde_json::to_value(&intent).unwrap_or(Value::Null),
            )
        })
        .collect()
}

/// The `post_check` step of a placement; its intent records `catalog_before`, the catalog read
/// before the hold (none while no Runtime runs).
fn check_planned(placement: &Placement, catalog_before: Option<String>) -> PlannedStep {
    (
        StepKind::PostCheck,
        "runtime".to_owned(),
        serde_json::to_value(CheckIntent {
            place: true,
            game: placement.game.clone(),
            game_root: files::plain(&placement.game_root),
            schedule_changes: placement.schedule_changes(),
            catalog_before,
        })
        .unwrap_or(Value::Null),
    )
}

/// What a placement records before its first step.
pub(crate) struct Begun<'a> {
    pub(crate) placement: &'a Placement,
    pub(crate) hold: &'a super::deploy::HoldStart,
    pub(crate) catalog_before: Option<String>,
    pub(crate) initiator: Option<actingcommand_lab_ops::initiator::Initiator>,
    /// Workflow #453 S5: the instances the running Runtime binds to the bundle's game, as the
    /// status read before the hold showed them (paused or not), journalled as the input
    /// [`BOUND_INPUT`].
    pub(crate) bound: &'a [String],
    /// Workflow #463 S3-2: the authorization the placement names, journalled as the inputs
    /// [`AUTHORIZATION_INPUT`] and [`ENABLED_INPUT`].
    pub(crate) authorized: &'a Authorized,
}

/// Workflow #453 S5: the input of a `pack_place` journal that lists the instances bound to the
/// bundle's game when the operation began. A journal an earlier build began has none.
const BOUND_INPUT: &str = "bound";

/// Workflow #453 S5: the instances the operation's input [`BOUND_INPUT`] lists, in its order;
/// `None` for a journal without the input (an operation an earlier build began).
fn bound_of(operation: &Operation<'_>) -> Option<Vec<String>> {
    operation
        .journal()
        .inputs
        .get(BOUND_INPUT)
        .and_then(Value::as_array)
        .map(|bound| {
            bound
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

/// Opens the placement's operation (`pack_place`): S0 and the hold's reads journalled, the guards
/// recorded, the deferred record in the pause step's evidence.
pub(crate) fn open<'h>(
    host: &'h dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    begun: &Begun<'_>,
) -> Result<Operation<'h>, Outcome> {
    let placement = begun.placement;
    let hold = &begun.hold.hold;
    let pause_intent = super::hold::pause_intent(
        hold,
        &begun.hold.held,
        loaded.settings.stop_drain_timeout_ms,
    );
    let mut inputs = json!({
        "commit": loaded.state.live.as_ref().map(|live| live.commit.clone()),
        "game": placement.game,
        "zip": files::plain(&placement.zip),
        "zip_sha256": placement.zip_sha256,
        "hold": hold.reason,
        "known_pauses": hold.known,
        "instances": begun.hold.held,
        "config_sha256": loaded.config_sha256,
    });
    inputs[BOUND_INPUT] = json!(begun.bound);
    begun.authorized.record(&mut inputs);
    let opening = Opening {
        kind: OperationKind::PackPlace,
        initiator: begun.initiator,
        one_way: false,
        inputs,
        plan_id: Some(placement.id.clone()),
        plan: Some(placement.document.clone()),
        acknowledged: Vec::new(),
        s0: Some(super::hold::s0_of(&begun.hold.seen, &begun.hold.config)),
        previous: Previous {
            live: loaded.state.live.as_ref().map(|live| live.commit.clone()),
            state: None,
        },
    };
    let catalog_before = begun.catalog_before.clone();
    let mut operation = Operation::open(host, paths, opening, |ms| {
        steps(
            placement,
            pause_intent.clone(),
            &hold.reason,
            catalog_before.clone(),
            ms,
        )
    })?;
    operation
        .record_guards(super::guards::values(&begun.hold.rows), &[])
        .map_err(|cause| operation.interrupted(cause))?;
    operation
        .progress(1, json!({"deferred": begun.hold.deferred}))
        .map_err(|cause| operation.interrupted(cause))?;
    Ok(operation)
}

/// Workflow #453 S6: the input of a `pack_place` journal begun while no Runtime ran (`true`).
const COLD_INPUT: &str = "cold";

/// Workflow #453 S6: opens the placement's operation (`pack_place`) while no Runtime runs, the
/// caller having applied the stopped rule under the writer lock: the same plan and plan id, the
/// inputs of a placement without its hold (no `hold`, `known_pauses` or `instances`),
/// [`COLD_INPUT`] and (fix 1) [`BOUND_INPUT`], the instances the configuration binds to the
/// bundle's game ([`configured_bound`]), (Workflow #463 S3-2) the authorization `authorized` as
/// with a Runtime, no S0, no guards, and the steps [`cold_steps`].
pub(crate) fn open_cold<'h>(
    host: &'h dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    placement: &Placement,
    authorized: &Authorized,
    initiator: Option<actingcommand_lab_ops::initiator::Initiator>,
) -> Result<Operation<'h>, Outcome> {
    let mut inputs = json!({
        "commit": loaded.state.live.as_ref().map(|live| live.commit.clone()),
        "game": placement.game,
        "zip": files::plain(&placement.zip),
        "zip_sha256": placement.zip_sha256,
        "config_sha256": loaded.config_sha256,
    });
    inputs[COLD_INPUT] = Value::Bool(true);
    inputs[BOUND_INPUT] = json!(configured_bound(&loaded.config, &placement.game));
    authorized.record(&mut inputs);
    let opening = Opening {
        kind: OperationKind::PackPlace,
        initiator,
        one_way: false,
        inputs,
        plan_id: Some(placement.id.clone()),
        plan: Some(placement.document.clone()),
        acknowledged: Vec::new(),
        s0: None,
        previous: Previous {
            live: loaded.state.live.as_ref().map(|live| live.commit.clone()),
            state: None,
        },
    };
    Operation::open(host, paths, opening, |ms| cold_steps(placement, ms))
}

/// Workflow #453 S6 fix 1: the instances the configuration `config` binds to `game`, in its
/// order: the `instance_id` of each row of `policy.facts.instances` whose `game_id` is the game.
/// Those rows are the games in use that check-config previews the composition for and the
/// Runtime's scheduler workbench reads; none without a `policy`. Fix 2: the cold done answer's
/// `next` reads it too (`crate::rescue`).
pub(crate) fn configured_bound(config: &Value, game: &str) -> Vec<String> {
    config
        .pointer("/policy/facts/instances")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| row.get("game_id").and_then(Value::as_str) == Some(game))
                .filter_map(|row| row.get("instance_id").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Workflow #453 S6: whether the operation was begun while no Runtime ran (its input
/// [`COLD_INPUT`]). Fix 1: its `undo` and its `resume` read it too, to apply the stopped rule
/// again under the writer lock.
pub(crate) fn is_cold(operation: &Operation<'_>) -> bool {
    operation
        .journal()
        .inputs
        .get(COLD_INPUT)
        .and_then(Value::as_bool)
        == Some(true)
}

/// The instances the operation's hold took (its pause step's intent).
fn held_of(
    operation: &Operation<'_>,
) -> (
    Option<actingcommand_contract::SchedulingPauseReason>,
    Vec<String>,
) {
    operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Pause)
        .and_then(|step| super::hold::PauseIntent::of(&step.intent))
        .map_or((None, Vec::new()), |intent| {
            (Some(intent.reason), intent.instances)
        })
}

/// PLACE-OWN-PAUSE: what [`QUIET_MS`] adds to the longest a person's run waits in the queue: the
/// Runtime counts that wait from once the two records of the run's queueing are written, so on a
/// slow ledger the run is in the queue somewhat longer.
const QUIET_MARGIN_MS: u64 = 15_000;
/// PLACE-OWN-PAUSE fix round 1: how long, in milliseconds, the queue of an instance must be quiet
/// under the placement's own pause before a wait of the placement no longer minds it
/// ([`super::hold::QuietQueues`]): the longest a person's run waits in the queue, the contract's
/// `DIRECT_TASK_RUN_CLAIM_WAIT_MS`, and [`QUIET_MARGIN_MS`]. No configuration key moves it.
const QUIET_MS: u64 = actingcommand_contract::DIRECT_TASK_RUN_CLAIM_WAIT_MS + QUIET_MARGIN_MS;

/// Waits until the held instances hold no lease and nothing is queued, within
/// `install.hot.idle_wait_ms`; `Some` with the refusal `instances_not_idle` when they are not.
/// Workflow #434 LAB-3 fix 1: nothing changed on disk yet, so the operation hands its own pauses
/// back at once and says so (`super::deploy::hand_back_own`). PLACE-OWN-PAUSE: an instance whose
/// queue waits behind the placement's own pause is idle too, once it has been quiet for
/// [`QUIET_MS`] ([`super::hold::QuietQueues`]): a request the pause does not hold back (a person's
/// run, which read its package before it queued) has been granted or refused by then.
fn wait_idle(
    operation: &Operation<'_>,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<Option<StepEnd>, Outcome> {
    let host = operation.host();
    let (reason, held) = held_of(operation);
    let owned = match &reason {
        Some(reason) => {
            super::deploy::owned_hold(host, operation.paths(), reason, Some(operation.journal()))?
                .unwrap_or_default()
        }
        None => super::hold::OwnedHold::default(),
    };
    let mut quiet = super::hold::QuietQueues::new(QUIET_MS);
    let since = host.now_unix_ms();
    loop {
        let seen = host
            .runtime()
            .status(&loaded.state_root)?
            .ok_or_else(|| super::refusal(PLACE, InstallRefusal::RuntimeNotRunning))?;
        let now = host.now_unix_ms();
        let busy = seen
            .instances
            .iter()
            .filter(|instance| held.contains(&instance.alias))
            .filter(|instance| match &reason {
                Some(reason) => quiet.holds_up(instance, reason, &owned, now),
                None => instance.lease_active || instance.queued_requests > 0,
            })
            .map(|instance| instance.alias.clone())
            .collect::<Vec<_>>();
        if busy.is_empty() {
            return Ok(None);
        }
        if now.saturating_sub(since) >= loaded.settings.hot_idle_wait_ms {
            return Ok(Some(StepEnd::Ends(
                super::refusal(PLACE, InstallRefusal::InstancesNotIdle).aliases(busy),
                super::deploy::hand_back_own(operation, loaded, notes, false)?,
            )));
        }
        host.pause_ms(POLL_MS);
    }
}

/// C3 (the coordinator's ruling of 12-08 on the Lab's gaps): the member of the evidence of a
/// placement's step `release_hold` that names the instances its release still owes
/// ([`OwedEvidence`]'s `unreleased`); present only while the step is owed (`started`, the operation
/// unfinished).
const UNRELEASED: &str = "unreleased";

/// C3: the evidence of a placement's step `release_hold` that its wait left owed
/// ([`release_waiting`]): the hold's reason, what it handed back as the release records it
/// (`resumed`, `held_again`, `left`), the instances owed (`unreleased`, [`UNRELEASED`]), the wait
/// (`wait_ms`, `install.hot.idle_wait_ms`) and how long this run waited, and the last refusal or
/// status read that failed (`last_failure`, as a warning; `null` when no resume was refused).
#[derive(Serialize)]
struct OwedEvidence<'a> {
    reason: &'a actingcommand_contract::SchedulingPauseReason,
    resumed: &'a [String],
    held_again: &'a [super::hold::HeldAgain],
    left: &'a [String],
    unreleased: &'a [String],
    wait_ms: u64,
    waited_ms: u64,
    last_failure: Option<Value>,
}

/// C3: what an earlier run of a placement's step `release_hold` that left it owed had handed back,
/// as its evidence records it ([`release_waiting`]); nothing for a step that recorded none.
fn earlier_release(evidence: Option<&Value>) -> super::hold::OwnRelease {
    let Some(evidence) = evidence.filter(|evidence| evidence.get(UNRELEASED).is_some()) else {
        return super::hold::OwnRelease::default();
    };
    let names = |member: &str| {
        evidence
            .get(member)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let held_again = evidence
        .get("held_again")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(super::hold::HeldAgain {
                alias: row.get("alias")?.as_str()?.to_owned(),
                reason: actingcommand_contract::SchedulingPauseReason::new(
                    row.get("reason")?.as_str()?,
                )
                .ok()?,
                revision: row.get("revision")?.as_u64()?,
            })
        })
        .collect();
    super::hold::OwnRelease {
        resumed: names("resumed"),
        left: names("left"),
        global: false,
        held_again,
        ..super::hold::OwnRelease::default()
    }
}

/// C3 (the coordinator's ruling of 12-08 on the Lab's gaps, C3a to C3c;
/// `contracts/install-cli.md`, "A placement's release owed"): the release of a placement's own hold
/// `reason`, its step `release_hold` (`n`), once its items are placed and checked. Each instance
/// the hold's pause steps paused (`owned`) is handed back one at a time
/// ([`super::hold::release_own_pass`]), the status read again every [`POLL_MS`] while one is owed:
/// an instance whose status shows a lease or a queued request is not asked until it shows neither
/// (PLACE-OWN-PAUSE: or its queue has been quiet under that very hold for [`QUIET_MS`], as before
/// the first item, [`wait_idle`]), and one whose resume the Runtime
/// refuses (a run holds the instance and the reconnect's turn in its queue did not come within the
/// Runtime's own wait, `lease_queue_expired`) is asked again, all within
/// `install.hot.idle_wait_ms` of this run of the step (C3b: the hot placement's idle
/// wait; the Runtime's own wait of a resume is not the placement's to set). What an earlier run of
/// the step handed back counts as handed back. With no Runtime answering the release refuses as
/// before (`runtime_not_running`, the inner `Err`): the pauses persist and the hold is kept. When
/// the wait passes with an instance owed (C3c), the step's evidence records what was handed back
/// and the instances owed ([`UNRELEASED`]), and the step fails (the outer `Err`) with
/// `instances_not_idle` (`hold_reason`, and `aliases` and `count` the instances owed; the last
/// refusal, or the status read that failed, its cause): the step stays `started` and the operation
/// unfinished (`install_operation_interrupted`), so that `op status` shows the step owed and
/// `op resume` runs it again. A Runtime that answers never makes it `runtime_not_running` (C3a).
pub(crate) fn release_waiting(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    reason: &actingcommand_contract::SchedulingPauseReason,
    owned: &super::hold::OwnedHold,
) -> Result<Result<super::hold::OwnRelease, Outcome>, Outcome> {
    let host = operation.host();
    let runtime = host.runtime();
    let command = operation.journal().kind.location();
    let mut released = earlier_release(operation.journal().steps[n - 1].evidence.as_ref());
    // Owed until a status read says otherwise: what the hold paused and no run handed back.
    let handed = released
        .resumed
        .iter()
        .chain(released.held_again.iter().map(|again| &again.alias))
        .collect::<BTreeSet<_>>();
    let mut owed = owned
        .paused
        .iter()
        .filter(|alias| !handed.contains(alias))
        .cloned()
        .collect::<Vec<_>>();
    let mut last = None;
    let mut quiet = super::hold::QuietQueues::new(QUIET_MS);
    let since = host.now_unix_ms();
    let waited = loop {
        let read = match runtime.status(&loaded.state_root) {
            Ok(None) => {
                return Ok(Err(super::refusal(
                    command,
                    InstallRefusal::RuntimeNotRunning,
                )));
            }
            Ok(Some(seen)) => {
                let pass = super::hold::release_own_pass(
                    runtime,
                    &loaded.state_root,
                    reason,
                    owned,
                    &seen,
                    &mut quiet,
                    host.now_unix_ms(),
                )?;
                released.resumed.extend(pass.released.resumed);
                released.held_again.extend(pass.released.held_again);
                for alias in pass.released.left {
                    if !released.left.contains(&alias) {
                        released.left.push(alias);
                    }
                }
                owed = pass.busy;
                for (alias, refusal) in pass.refused {
                    owed.push(alias);
                    last = Some(refusal);
                }
                owed.sort();
                true
            }
            Err(failure) => {
                last = Some(failure);
                false
            }
        };
        if read && owed.is_empty() {
            return Ok(Ok(released));
        }
        let waited = host.now_unix_ms().saturating_sub(since);
        if waited >= loaded.settings.hot_idle_wait_ms {
            break waited;
        }
        host.pause_ms(POLL_MS);
    };
    operation.progress(
        n,
        super::hold::record_value(OwedEvidence {
            reason,
            resumed: &released.resumed,
            held_again: &released.held_again,
            left: &released.left,
            unreleased: &owed,
            wait_ms: loaded.settings.hot_idle_wait_ms,
            waited_ms: waited,
            last_failure: last.as_ref().map(crate::cli_line::warning),
        }),
    )?;
    let refusal = super::refusal(command, InstallRefusal::InstancesNotIdle)
        .hold_reason(reason.as_str().to_owned())
        .count(owed.len())
        .aliases(owed);
    Err(match last {
        Some(last) => refusal.joined(CauseRelation::CausedBy, last),
        None => refusal,
    })
}

/// C3: of the operation `operation_id` whose release of its hold is owed (its journal unfinished,
/// its step `release_hold` started with [`UNRELEASED`] in its evidence: [`release_waiting`]), what
/// the step `place` of the rescue module's answer says: `game`, `placed` (each item's evidence),
/// `checks` (the checks after the placement, which passed) and `release` (what the step recorded);
/// and the answer's members: `hold` (its reason, `kept` true, that record as its `release`) and
/// `next` naming `op resume` of the operation. `None` for any other operation and for a journal
/// that cannot be read.
pub(crate) fn owed(
    host: &dyn Host,
    paths: &Paths,
    operation_id: &str,
) -> Option<(Value, Map<String, Value>)> {
    let operation = Operation::load(host, paths, operation_id, PLACE).ok()?;
    let journal = operation.journal();
    if journal.finished() || journal.kind != OperationKind::PackPlace {
        return None;
    }
    let release = journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ReleaseHold && step.state == StepState::Started)?
        .evidence
        .clone()
        .filter(|evidence| evidence.get(UNRELEASED).is_some())?;
    let (reason, _) = held_of(&operation);
    let reason = reason?;
    let mut members = Map::new();
    members.insert(
        "hold".to_owned(),
        super::hold::HoldReport {
            reason: &reason,
            kept: true,
            release: Some(&release),
        }
        .value(),
    );
    members.insert(
        "next".to_owned(),
        json!({"resume": ["op", "resume", operation_id]}),
    );
    let mut result = placed_and_checked(journal);
    result.insert("release".to_owned(), release);
    Some((Value::Object(result), members))
}

/// C3 fix round 1 (the coordinator's ruling on the review of C3, S3): of the operation
/// `operation_id`, a placement that ended at its step `release_hold` (the step `started`, the
/// operation ended: the release refused, `runtime_not_running` when no Runtime answered during its
/// wait) after every item was placed and its checks passed, what the step `place` of the rescue
/// module's answer says: `game`, `placed` and `checks` ([`placed_and_checked`]), so that the answer
/// does not read as if nothing was placed. `None` for any other operation, for one that ended
/// before its release (nothing placed, or its checks failed) and for a journal that cannot be read.
pub(crate) fn placed_before_release(
    host: &dyn Host,
    paths: &Paths,
    operation_id: &str,
) -> Option<Value> {
    let operation = Operation::load(host, paths, operation_id, PLACE).ok()?;
    let journal = operation.journal();
    if !journal.finished() || journal.kind != OperationKind::PackPlace {
        return None;
    }
    let release_started = journal
        .steps
        .iter()
        .any(|step| step.kind == StepKind::ReleaseHold && step.state == StepState::Started);
    let placed_and_checked_all = journal
        .steps
        .iter()
        .filter(|step| matches!(step.kind, StepKind::PackItem | StepKind::PostCheck))
        .all(|step| step.state == StepState::Done);
    (release_started && placed_and_checked_all).then(|| Value::Object(placed_and_checked(journal)))
}

/// C3: the members of the step `place` of the rescue module's answer that a placement's journal
/// gives once its items are placed and checked: `game` (its input), `placed` (each `done` item's
/// evidence) and `checks` (the evidence of its `done` checks after the placement, which passed).
fn placed_and_checked(journal: &super::journal::Journal) -> Map<String, Value> {
    let done = |kind: StepKind| {
        journal
            .steps
            .iter()
            .filter(|step| step.kind == kind && step.state == StepState::Done)
            .filter_map(|step| step.evidence.clone())
            .collect::<Vec<_>>()
    };
    let mut members = Map::new();
    members.insert(
        "game".to_owned(),
        journal.inputs.get("game").cloned().unwrap_or(Value::Null),
    );
    members.insert("placed".to_owned(), json!(done(StepKind::PackItem)));
    members.insert(
        "checks".to_owned(),
        done(StepKind::PostCheck)
            .into_iter()
            .next()
            .unwrap_or(Value::Null),
    );
    members
}

/// Writes `bytes` to `path` (its parent created), flushed to disk.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), Outcome> {
    if let Some(parent) = path.parent() {
        files::create_dir_all(parent)?;
    }
    let mut file =
        File::create(path).map_err(|error| files::os_failure(path, &error, IoOp::Create))?;
    file.write_all(bytes)
        .map_err(|error| files::os_failure(path, &error, IoOp::Write))?;
    file.sync_all()
        .map_err(|error| files::os_failure(path, &error, IoOp::Sync))
}

/// Writes the item's new content from the zip to `part`.
fn write_part(item: &Item, part: &Path) -> Result<(), Outcome> {
    let zip = item.zip.as_deref().map(PathBuf::from).unwrap_or_default();
    let mut archive = Archive::open(&zip)?;
    for (relative, member) in &item.members {
        let bytes = archive.read_of(item.kind, member)?;
        let target = if relative.is_empty() {
            part.to_path_buf()
        } else {
            files::join_relative(part, relative)
        };
        write_file(&target, &bytes)?;
    }
    Ok(())
}

/// One `pack_item` step: the item placed (or set aside), each half done only when it is missing,
/// so a step interrupted anywhere is finished; the first item waits for idle instances first.
pub(crate) fn item_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let item: Item = operation.intent(n)?;
    let command = operation.journal().kind.location();
    if item.first
        && operation.journal().steps[n - 1].state == StepState::Planned
        && let Some(end) = wait_idle(operation, loaded, notes)?
    {
        return Ok(end);
    }
    operation.start(n)?;
    let dst = PathBuf::from(&item.dst);
    let old = item.old.as_deref().map(PathBuf::from);
    match item.state {
        ItemState::Retire => {
            if dst.exists()
                && let Some(old) = &old
                && !old.exists()
            {
                files::rename(&dst, old)?;
            }
        }
        ItemState::New | ItemState::Replace => {
            if disk_digest(item.kind, &dst)? != item.digest {
                let part = item.part.as_deref().map(PathBuf::from).unwrap_or_default();
                if part.exists() && disk_digest(item.kind, &part)? != item.digest {
                    // A part an earlier attempt left half-written: kept aside, written again.
                    super::undo::set_aside(&part, "abandoned", operation.host().now_unix_ms())?;
                }
                if !part.exists() {
                    write_part(&item, &part)?;
                }
                let host = operation.host();
                let operation_id = operation.id().to_owned();
                super::update::swap(command, &dst, &part, old.clone(), || {
                    host.between_renames(&operation_id, n)
                })?;
                if disk_digest(item.kind, &dst)? != item.digest {
                    return Err(super::refusal(command, InstallRefusal::PackInvalid).path(&dst));
                }
            }
        }
        ItemState::Unchanged => {}
    }
    Ok(StepEnd::Done(Some(json!({
        "item": item.item,
        "kind": item.kind,
        "state": item.state,
        "dst": item.dst,
        "kept": old.filter(|old| old.exists()).map(|old| files::plain(&old)),
    }))))
}

/// One row of the checks after a placement.
fn row(id: &str, result: &str, values: Value) -> Value {
    json!({"id": id, "result": result, "values": values})
}

/// The checks after the placement (see the module's description): every check a row; a failed
/// one ends the command `post_check_failed` with the hold kept.
pub(crate) fn check_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let intent: CheckIntent = operation.intent(n)?;
    let command = operation.journal().kind.location();
    // Workflow #453 S5: no instance bound to the game when the operation began (its input
    // [`BOUND_INPUT`] empty). The workbench reads only the games of configured instances, so no
    // new composition comes; a journal without the input keeps the rule below.
    let unbound = operation
        .journal()
        .inputs
        .get(BOUND_INPUT)
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty);
    operation.start(n)?;
    let host = operation.host();
    let paths = operation.paths().clone();
    let mut rows = Vec::new();
    // 1. The plan of the same bundle again: every item as the placement left it.
    let items = operation
        .journal()
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::PackItem)
        .filter_map(|step| serde_json::from_value::<Item>(step.intent.clone()).ok())
        .collect::<Vec<_>>();
    let mut differ = Vec::new();
    for item in &items {
        let dst = PathBuf::from(&item.dst);
        let holds = match item.state {
            ItemState::Retire => !dst.exists(),
            _ => disk_digest(item.kind, &dst)? == item.digest,
        };
        if !holds {
            differ.push(item.item.clone());
        }
    }
    rows.push(row(
        "rerun",
        if differ.is_empty() { "pass" } else { "fail" },
        json!({"items": items.len(), "differ": differ}),
    ));
    // 2. The Tools' `standard-pack check` of the game root.
    rows.push(standard_pack_check_row(
        host,
        &paths,
        loaded,
        &intent.game_root,
        command,
        notes,
    ));
    // 3. Workflow #453 S6: an operation begun while no Runtime ran checks the live configuration
    // with the live build's check-config ([`check_config_row`]: its result, and its notes that
    // name the game) and leaves the composition itself not evaluated. Workflow #453 S5b: one begun
    // with a Runtime, whose game's `schedule.json` changed while instances were bound to the game,
    // runs that check-config too, for the rules digest its preview gives the placed root alone (fix
    // round 1: its result is no row of these checks), and checks the Runtime's generation against
    // it ([`composed_row`]); any other checks the composition as before ([`composition_row`]).
    let cold = is_cold(operation);
    let bound = bound_of(operation);
    let composition = if cold {
        let bound = bound.unwrap_or_default();
        let checked = live_check_config(host, &paths, loaded);
        rows.push(check_config_row(&checked, command, &intent.game, &bound));
        row(
            "composition",
            "not_evaluated",
            json!({"runtime": "stopped"}),
        )
    } else if intent.schedule_changes && bound.is_some_and(|bound| !bound.is_empty()) {
        let checked = live_check_config(host, &paths, loaded);
        composed_row(host, &paths, loaded, &intent, command, &checked)
    } else {
        composition_row(host, &paths, loaded, &intent, unbound)
    };
    rows.push(composition);
    let failed = rows
        .iter()
        .filter(|row| row["result"] == "fail")
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let evidence = json!({"game": intent.game, "checks": rows, "failed": failed});
    if failed.is_empty() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    // Workflow #453 S6 fix 1 (as Workflow #454 closes the post-start checks): the step is closed
    // with what it read, the evidence a passed check records, in the write that ends the
    // operation, with a Runtime and without one.
    operation.close_with_end(n, evidence.clone());
    let (reason, _) = held_of(operation);
    let mut members = hold_kept(&paths, reason.as_ref(), false);
    members.insert("checks".to_owned(), evidence);
    // Workflow #453 S6: no hold to keep; the items stay placed, and `next` names their `undo`.
    // The coordinator's ruling of 12-08 on the Lab's gaps, second slice, fix round 1: with a hold
    // kept, `next` names that `undo` too, beside its `release_hold`: released alone, the instances
    // would go on over the game root that failed its checks.
    let undo = json!([
        "install",
        "undo",
        "--root",
        paths.plain,
        "--operation",
        operation.id()
    ]);
    match members.get_mut("next") {
        Some(Value::Object(next)) => {
            next.insert("undo".to_owned(), undo);
        }
        _ => {
            members.insert("next".to_owned(), json!({ "undo": undo }));
        }
    }
    Ok(StepEnd::Ends(
        super::refusal(command, InstallRefusal::PostCheckFailed)
            .count(failed.len())
            .game(intent.game),
        members,
    ))
}

/// The row `standard_pack_check` of the checks after a placement and (C2) of `place --check`: the
/// Tools' `actinglab.exe --json standard-pack check --root <game_root>`, within
/// `install.child.check_config_timeout_ms`, passing on its exit code 0 alone and failing with its
/// exit code and answer, or with the child's failure; without the program in the root's `tools\`,
/// `not_evaluated` with its path and the caveat `pack_full_check_skipped` in `notes`.
fn standard_pack_check_row(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    game_root: &str,
    command: InstallLocation,
    notes: &mut Vec<Outcome>,
) -> Value {
    let lab = paths.root.join("tools").join(LAB_PROGRAM);
    if !lab.is_file() {
        notes.push(super::caveat(command, InstallCaveat::PackFullCheckSkipped).path(&lab));
        return row(
            "standard_pack_check",
            "not_evaluated",
            json!({"path": files::plain(&lab)}),
        );
    }
    let ran = programs::run(
        host,
        &lab,
        &["--json", "standard-pack", "check", "--root", game_root],
        Deadline::check_config(&loaded.settings),
    );
    match ran {
        Ok(ran) if ran.exit_code == Some(0) => {
            row("standard_pack_check", "pass", json!({"exit": 0}))
        }
        Ok(ran) => row(
            "standard_pack_check",
            "fail",
            json!({
                "exit": ran.exit_code,
                "answer": serde_json::from_slice::<Value>(files::without_bom(&ran.stdout))
                    .unwrap_or(Value::Null),
            }),
        ),
        Err(failure) => row(
            "standard_pack_check",
            "fail",
            json!({"failure": crate::cli_line::warning(
                &failure.onto(super::refusal(command, InstallRefusal::PackInvalid))
            )}),
        ),
    }
}

/// C2 (the coordinator's ruling of 12-08 on the Lab's gaps, second slice): what `place --check`
/// found of a bundle whose plan changes nothing, its rows as [`check_in_place`] gives them.
pub(crate) struct InPlace {
    /// `{game, checks, failed}`, as a `post_check` step records it.
    pub(crate) evidence: Value,
    /// How many rows failed.
    pub(crate) failed: usize,
    /// The caveats the rows noted (`pack_full_check_skipped`; fix round 1: `check_not_evaluated`
    /// when a row is `not_evaluated`).
    pub(crate) notes: Vec<Outcome>,
}

/// C2: the checks after a placement of the bundle of `placement`, a plan the caller found to change
/// nothing, run over the game root as it is, with no journal, no hold and no write: `rerun`, which
/// the plan itself answers (every item unchanged, `differ` empty); `standard_pack_check`
/// ([`standard_pack_check_row`]); then, with a Runtime `running`, `composition` by
/// [`composed_row`], the catalog its latest evaluation runs under read now as `catalog_before` (a
/// read that fails leaves the row `not_evaluated` with the failure), the schedule taken as
/// unchanged, so no `schedule_changed_rules_unchanged`; without one, as a placement while the
/// Runtime is stopped checks: `check_config` ([`check_config_row`], the instances the configuration
/// binds to the game as `bound`) and `composition` `not_evaluated`. Fix round 1: rows
/// `not_evaluated` are also the caveat `check_not_evaluated` (`game`, `count`, `names` the rows).
pub(crate) fn check_in_place(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    placement: &Placement,
    running: bool,
) -> InPlace {
    let mut notes = Vec::new();
    let game_root = files::plain(&placement.game_root);
    let mut rows = vec![row(
        "rerun",
        "pass",
        json!({"items": placement.items.len(), "differ": []}),
    )];
    rows.push(standard_pack_check_row(
        host, paths, loaded, &game_root, PLACE, &mut notes,
    ));
    if running {
        rows.push(match host.runtime().catalog_hash(&loaded.state_root) {
            Ok(catalog_before) => {
                let intent = CheckIntent {
                    place: true,
                    game: placement.game.clone(),
                    game_root,
                    schedule_changes: false,
                    catalog_before,
                };
                let checked = live_check_config(host, paths, loaded);
                composed_row(host, paths, loaded, &intent, PLACE, &checked)
            }
            Err(failure) => row(
                "composition",
                "not_evaluated",
                json!({"failure": crate::cli_line::warning(&failure)}),
            ),
        });
    } else {
        let bound = configured_bound(&loaded.config, &placement.game);
        let checked = live_check_config(host, paths, loaded);
        rows.push(check_config_row(&checked, PLACE, &placement.game, &bound));
        rows.push(row(
            "composition",
            "not_evaluated",
            json!({"runtime": "stopped"}),
        ));
    }
    let ids_of = |result: &str| {
        rows.iter()
            .filter(|row| row["result"] == result)
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let failed = ids_of("fail");
    // C2 fix round 1: rows that prove nothing are said at the top, so a reader of the top alone
    // does not take them for passed.
    let unevaluated = ids_of("not_evaluated");
    if !unevaluated.is_empty() {
        notes.push(
            super::caveat(PLACE, InstallCaveat::CheckNotEvaluated)
                .game(placement.game.clone())
                .count(unevaluated.len())
                .names(unevaluated),
        );
    }
    let count = failed.len();
    InPlace {
        evidence: json!({"game": placement.game, "checks": rows, "failed": failed}),
        failed: count,
        notes,
    }
}

/// The row `composition` of the checks after a placement while a Runtime runs: the catalog of the
/// latest evaluation changed, within the workbench's check interval and the hot idle wait, when
/// the game's rules changed and (Workflow #453 S5) an instance was bound to the game (`unbound`
/// false); with none bound, the catalog read once and expected unchanged. Workflow #453 S5b: with
/// instances bound the row is [`composed_row`]; the wait for a catalog other than the one read
/// before the hold is left to a journal without `bound` (an operation an earlier build began).
fn composition_row(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    intent: &CheckIntent,
    unbound: bool,
) -> Value {
    let interval = check_interval_ms(paths, loaded);
    let runtime = host.runtime();
    let since = host.now_unix_ms();
    loop {
        let read = runtime.catalog_hash(&loaded.state_root);
        let now = match &read {
            Ok(hash) => hash.clone(),
            Err(failure) => {
                break row(
                    "composition",
                    "not_evaluated",
                    json!({"failure": crate::cli_line::warning(failure)}),
                );
            }
        };
        if !intent.schedule_changes {
            break row(
                "composition",
                "pass",
                json!({"catalog_hash": now, "catalog_before": intent.catalog_before, "expected": "unchanged"}),
            );
        }
        if unbound {
            break row(
                "composition",
                "pass",
                json!({"catalog_hash": now, "catalog_before": intent.catalog_before, "expected": "unchanged", "bound": []}),
            );
        }
        if now != intent.catalog_before {
            break row(
                "composition",
                "pass",
                json!({"catalog_hash": now, "catalog_before": intent.catalog_before, "expected": "new"}),
            );
        }
        let waited = host.now_unix_ms().saturating_sub(since);
        if waited >= interval.saturating_add(loaded.settings.hot_idle_wait_ms) {
            break row(
                "composition",
                "fail",
                json!({"catalog_hash": now, "waited_ms": waited, "expected": "new"}),
            );
        }
        host.pause_ms(POLL_MS);
    }
}

/// The scheduler workbench's least time between two checks: the configuration's
/// `standard_packs.check_interval_ms`, else the live build's default, else none.
fn check_interval_ms(paths: &Paths, loaded: &Loaded) -> u64 {
    actingcommand_runtime_config::member(&loaded.config, CHECK_INTERVAL_KEY)
        .and_then(Value::as_u64)
        .or_else(|| {
            actingcommand_runtime_config::member(
                &super::plan::defaults_of(&paths.root),
                CHECK_INTERVAL_KEY,
            )
            .and_then(Value::as_u64)
        })
        .unwrap_or(0)
}

/// Workflow #453 S5b: where check-config's report holds the rules digest of the composition it
/// previews (`standard_pack_schedule.rules_digest`, the runtime host's
/// `StandardPackSchedulePreview::rules_digest`).
const PREVIEW_RULES_DIGEST: &str = "/standard_pack_schedule/rules_digest";
/// Workflow #453 S5b: the member of the row `composition` that says the game's `schedule.json`
/// changed and the composition did not: the placed root composes the rules of the generation the
/// Runtime had before the hold.
const SCHEDULE_ONLY_MEMBER: &str = "schedule_changed_rules_unchanged";

/// Workflow #453 S5b: the rules digest of the Runtime's generation `catalog_hash` below
/// `state_root`, read from its composition record; `None` for a hash that names no generation
/// directory (not `sha256:` and 64 lowercase hex digits), a generation without a record (one the
/// workbench did not compose) or a record of another schema, which the workbench takes as none.
/// A record that exists and cannot be read or parsed is the failure. Fix round 1: the layout is the
/// one the runtime host's catalog store keeps, by the contract crate's constants (each generation
/// a directory of [`CATALOG_GENERATIONS_DIRECTORY`] below [`CATALOG_STORE_PATH`], named by the hex
/// digits of its catalog hash, published once and never written again; register RL1B-3), so a
/// change of the layout moves both sides; a record not found there gives none, never a digest of
/// another generation.
fn composition_digest(state_root: &Path, catalog_hash: &str) -> Result<Option<String>, Outcome> {
    let Some(hex) = catalog_hash
        .strip_prefix("sha256:")
        .filter(|hex| files::is_sha256_hex(hex))
    else {
        return Ok(None);
    };
    let path = CATALOG_STORE_PATH
        .iter()
        .fold(state_root.to_path_buf(), |path, part| path.join(part))
        .join(CATALOG_GENERATIONS_DIRECTORY)
        .join(hex)
        .join(STANDARD_PACK_COMPOSITION_RECORD_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let record: Value = files::read_json(&path)?;
    if record["schema_version"] != STANDARD_PACK_COMPOSITION_RECORD_SCHEMA {
        return Ok(None);
    }
    Ok(record["rules_digest"].as_str().map(str::to_owned))
}

/// Workflow #453 S5b (register §1.474; `contracts/install-cli.md`, "The composition after a
/// placement"): the row `composition` of the checks after a placement with a Runtime whose game's
/// `schedule.json` changed while instances were bound to the game. The expected rules digest is
/// the one the live build's check-config `checked` gives for the installation as placed (its
/// preview, [`PREVIEW_RULES_DIGEST`]: the same composer over the same inputs as the workbench's,
/// but the catalog version, which the digest does not cover); the Runtime's is the digest of the
/// generation its latest evaluation ran under ([`composition_digest`] of the catalog it answers).
/// `expected` is `unchanged` when the placed root composes the rules of the generation read
/// before the hold ([`SCHEDULE_ONLY_MEMBER`]), else `new`; the row passes once the Runtime's
/// digest is the expected one, read again every 500 ms within the workbench's check interval and
/// the hot idle wait, and fails when that wait ends first with the three digests (before the hold,
/// expected, read). Fix round 1: check-config is run for that digest alone, its result no row of
/// these checks; a check-config that gives no digest leaves the expected composition unknown
/// ([`undigested_row`]). C2 (the coordinator's ruling of 12-08 on the Lab's gaps, second slice):
/// `schedule_changed_rules_unchanged` only when the game's `schedule.json` changed
/// (`intent.schedule_changes`, always so for a placement's row), never for `place --check`.
fn composed_row(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    intent: &CheckIntent,
    command: InstallLocation,
    checked: &Result<programs::Checked, programs::Failure>,
) -> Value {
    let state_root = &loaded.state_root;
    let expected = checked
        .as_ref()
        .ok()
        .filter(|checked| checked.passed())
        .and_then(|checked| checked.report.pointer(PREVIEW_RULES_DIGEST))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let Some(expected) = expected else {
        return undigested_row(intent, command, checked);
    };
    let before = match intent
        .catalog_before
        .as_deref()
        .map(|hash| composition_digest(state_root, hash))
        .transpose()
    {
        Ok(before) => before.flatten(),
        Err(failure) => {
            return row(
                "composition",
                "not_evaluated",
                json!({"failure": crate::cli_line::warning(&failure)}),
            );
        }
    };
    let unchanged = before.as_deref() == Some(expected.as_str());
    let word = if unchanged { "unchanged" } else { "new" };
    let limit = check_interval_ms(paths, loaded).saturating_add(loaded.settings.hot_idle_wait_ms);
    let runtime = host.runtime();
    let since = host.now_unix_ms();
    loop {
        let now = match runtime.catalog_hash(state_root) {
            Ok(hash) => hash,
            Err(failure) => {
                break row(
                    "composition",
                    "not_evaluated",
                    json!({"failure": crate::cli_line::warning(&failure)}),
                );
            }
        };
        let active = match now
            .as_deref()
            .map(|hash| composition_digest(state_root, hash))
            .transpose()
        {
            Ok(active) => active.flatten(),
            Err(failure) => {
                break row(
                    "composition",
                    "not_evaluated",
                    json!({"failure": crate::cli_line::warning(&failure)}),
                );
            }
        };
        if active.as_deref() == Some(expected.as_str()) {
            let mut values = json!({
                "catalog_hash": now,
                "catalog_before": intent.catalog_before,
                "expected": word,
                "rules_digest": expected,
            });
            if unchanged && intent.schedule_changes {
                values[SCHEDULE_ONLY_MEMBER] = Value::Bool(true);
            }
            break row("composition", "pass", values);
        }
        let waited = host.now_unix_ms().saturating_sub(since);
        if waited >= limit {
            break row(
                "composition",
                "fail",
                json!({
                    "catalog_hash": now,
                    "waited_ms": waited,
                    "expected": word,
                    "rules_digest_before": before,
                    "rules_digest_expected": expected,
                    "rules_digest": active,
                }),
            );
        }
        host.pause_ms(POLL_MS);
    }
}

/// Workflow #453 S5b fix round 1 (the coordinator's ruling 2): the row `composition` of
/// [`composed_row`] when the live build's check-config `checked` gives no expected digest. It
/// fails only when the placed game is the cause: check-config's outcome names the game (its value
/// `game`), or the composition's problems in its report do, each by its value `game`
/// (`standard_pack_schedule.problems`, judged by [`GameReport`] as the row `check_config` judges
/// them: those naming the game; one naming no game, the composition refused as a whole, which
/// composes the placed game too; a collision recorded on another game, which cannot tell whether
/// the placed bundle caused it); those problems in the members [`GameReport::record_composition`]
/// writes. Anything else is `not_evaluated`, not a failed row, as a catalog that cannot be read is:
/// another game's `schedule.json` refused (the preview then composes nothing, while the workbench
/// falls back for that game alone and goes on), a check-config refused for a reason that names
/// another game or none, one that did not answer, a configuration without `policy`. Either with
/// `catalog_before`, `expected` `unknown`, `rules_digest_expected` `null` and the cause:
/// check-config's outcome code (`check_config`) and the preview's problems as they are
/// (`problems`, `null` without a preview), or, unanswered, its `failure`.
fn undigested_row(
    intent: &CheckIntent,
    command: InstallLocation,
    checked: &Result<programs::Checked, programs::Failure>,
) -> Value {
    let mut values = json!({
        "catalog_before": intent.catalog_before,
        "expected": "unknown",
        "rules_digest_expected": null,
    });
    let names_game = match checked {
        Ok(checked) => {
            values["check_config"] = json!(checked.received.code().as_str());
            values["problems"] = checked
                .report
                .pointer("/standard_pack_schedule/problems")
                .cloned()
                .unwrap_or(Value::Null);
            let refused_for_game = checked.received.value("game").and_then(Value::as_str)
                == Some(intent.game.as_str());
            let whole = GameReport::of(&checked.report, &intent.game);
            let composition_of_game = whole.composition_fails();
            if composition_of_game {
                whole.record_composition(&mut values);
            }
            refused_for_game || composition_of_game
        }
        Err(failure) => {
            values["failure"] = crate::cli_line::warning(&failure.clone().onto(super::refusal(
                command,
                InstallRefusal::CheckConfigUnanswered,
            )));
            false
        }
    };
    row(
        "composition",
        if names_game { "fail" } else { "not_evaluated" },
        values,
    )
}

/// Workflow #453 S6: the row `check_config` of the checks after a placement begun while no
/// Runtime ran: the live build's check-config of the live configuration with `--install-root
/// <root>`, as `config replace` checks a file (`super::config_swap::candidate`). A configuration
/// it refuses fails with its answer; one it does not answer fails with
/// `check_config_unanswered`. Fix 1: check-config answers `check_config_passed` with a problem of
/// a game's root or of its composition as a note, so the row also fails when a note names the
/// placed `game` (its value `game`), those notes in `game_notes`; and with no instance bound to
/// the game (`bound` empty) check-config did not preview its composition, which the row says as
/// `composition` `not_previewed` beside check-config's result for the rest of the configuration.
/// Fix 2: the outcome keeps at most [`actingcommand_contract::outcome::CAUSES_MAX_LINKS`] links
/// within its byte bound and check-config joins the composition's problems last, so they are cut
/// first; the row judges the game from the report, which nothing cuts ([`GameReport`]). An outcome
/// whose links were cut (`causes_total`) says so (`notes` `cut`, `causes_total`), and fails the
/// row when the report cannot rule out the one note of the game it does not carry (`game_tables`
/// `not_judged`). Workflow #453 S5b fix round 1: a row of the checks without a Runtime alone; with
/// a Runtime the same run ([`live_check_config`]) serves the row `composition` alone, which fails
/// on what check-config says of the placed game's composition only when it gives no digest
/// ([`undigested_row`]).
fn check_config_row(
    checked: &Result<programs::Checked, programs::Failure>,
    command: InstallLocation,
    game: &str,
    bound: &[String],
) -> Value {
    match checked {
        Ok(checked) => {
            let game_notes = checked
                .received
                .causes()
                .iter()
                .filter(|link| *link.relation() == CauseRelation::Note)
                .map(|link| link.outcome())
                .filter(|note| note.value("game").and_then(Value::as_str) == Some(game))
                .map(crate::cli_line::warning)
                .collect::<Vec<_>>();
            // Fix 2: the game as the report, whole, says it; and an outcome whose links were cut
            // may lack the one note of the game the report does not carry, which only an entry
            // that lists a table rules out.
            let whole = GameReport::of(&checked.report, game);
            let cut = checked.received.causes_total();
            let tables_not_judged = cut.is_some() && !whole.tables_listed;
            let passed =
                checked.passed() && game_notes.is_empty() && whole.passes() && !tables_not_judged;
            let mut values = json!({
                "install_root": checked.install_root,
                "answer": crate::cli_line::warning(&checked.received),
                "packs": checked.summary.packs,
                "game_notes": game_notes,
                "bound": bound,
            });
            if bound.is_empty() {
                values["composition"] = json!("not_previewed");
            }
            whole.record(&mut values);
            if let Some(total) = cut {
                values["notes"] = json!("cut");
                values["causes_total"] = json!(total);
            }
            if tables_not_judged {
                values["game_tables"] = json!("not_judged");
            }
            row("check_config", if passed { "pass" } else { "fail" }, values)
        }
        Err(failure) => row(
            "check_config",
            "fail",
            json!({"failure": crate::cli_line::warning(
                &failure
                    .clone()
                    .onto(super::refusal(command, InstallRefusal::CheckConfigUnanswered))
            )}),
        ),
    }
}

/// Workflow #453 S6: the live build's check-config of the live configuration with
/// `--install-root <root>`, as `config replace` checks a file (`super::config_swap::candidate`),
/// within `install.child.check_config_timeout_ms`. Workflow #453 S5b: run once per check after a
/// placement, for the row `check_config` without a Runtime and, fix round 1, for the expected
/// digest of the row `composition` alone with one.
fn live_check_config(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
) -> Result<programs::Checked, programs::Failure> {
    programs::check_config(
        host,
        &paths.root.join(manifest::Half::Runtime.dir()),
        &paths.config(),
        Some(&paths.root),
        Deadline::check_config(&loaded.settings),
    )
}

/// Workflow #453 S6 fix 2: the problem a collision across the games in use records (two composed
/// rules, pools, profiles or events with one id, or two games' rules naming one package), on the
/// game whose name sorts later; a file's own repeated id records the same token.
const COLLISION: StandardPackProblem = StandardPackProblem::RuleIdConflict;

/// Workflow #453 S6 fix 2: what check-config's report says of the placed game. The report is
/// printed beside the outcome and no bound of the outcome applies to it
/// ([`programs::Checked::report`]), so its members are whole: the game's entry of
/// `standard_packs.games` (every game root below `standard_packs.root`, read whatever binds it)
/// and the composition's problems (`standard_pack_schedule.problems`, the games of
/// `policy.facts.instances` only).
struct GameReport {
    /// The game's entry when it records a problem: its root's `problem`, or a table's `problem`
    /// or `expired_columns` (each a note of check-config naming the game).
    root: Option<Value>,
    /// Whether the entry lists a table, so that check-config listed the game's `tables/`: a
    /// `tables/` it cannot list is the one problem of the game the report does not carry (a note
    /// only, the entry's `tables` then empty).
    tables_listed: bool,
    /// The composition's problems that name the game.
    named: Vec<Value>,
    /// The composition's problems that name no game: the composition refused as a whole, which
    /// fails every placement.
    refused: Vec<Value>,
    /// Each [`COLLISION`] the composition records on another game: it names the game it is
    /// recorded on and not the other one, so whether the placed bundle caused it cannot be told.
    collisions: Vec<Value>,
}

impl GameReport {
    /// What `report` (check-config's `report`, `null` without one) says of `game`.
    fn of(report: &Value, game: &str) -> Self {
        let entry = report
            .pointer("/standard_packs/games")
            .and_then(Value::as_array)
            .and_then(|games| games.iter().find(|entry| entry["game"] == game));
        let tables = entry
            .and_then(|entry| entry["tables"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let troubled = entry.is_some_and(|entry| !entry["problem"].is_null())
            || tables.iter().any(|table| {
                !table["problem"].is_null()
                    || table["expired_columns"]
                        .as_array()
                        .is_some_and(|columns| !columns.is_empty())
            });
        let mut found = Self {
            root: entry.filter(|_| troubled).cloned(),
            tables_listed: !tables.is_empty(),
            named: Vec::new(),
            refused: Vec::new(),
            collisions: Vec::new(),
        };
        let problems = report
            .pointer("/standard_pack_schedule/problems")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for problem in problems {
            let kind = problem
                .pointer("/values/standard_pack_problem")
                .and_then(Value::as_str);
            match problem.pointer("/values/game").and_then(Value::as_str) {
                Some(on) if on == game => found.named.push(problem.clone()),
                None => found.refused.push(problem.clone()),
                Some(_) if kind == Some(COLLISION.as_str()) => {
                    found.collisions.push(problem.clone());
                }
                Some(_) => {}
            }
        }
        found
    }

    /// Whether nothing here fails the row.
    fn passes(&self) -> bool {
        self.root.is_none() && !self.composition_fails()
    }

    /// Workflow #453 S5b fix round 1: whether the composition's problems fail the row: one names
    /// the game, one names no game, or a collision is recorded on another game.
    fn composition_fails(&self) -> bool {
        !self.named.is_empty() || !self.refused.is_empty() || !self.collisions.is_empty()
    }

    /// Its members in the row's `values`, each only when it holds something: `game_root`, and
    /// those of [`Self::record_composition`].
    fn record(mut self, values: &mut Value) {
        if let Some(root) = self.root.take() {
            values["game_root"] = root;
        }
        self.record_composition(values);
    }

    /// The members of the composition's problems in a row's `values`, each only when it holds
    /// something: `composition_problems`, `composition_refused`, and `collisions` with
    /// `collision_cause` `not_told`.
    fn record_composition(self, values: &mut Value) {
        if !self.named.is_empty() {
            values["composition_problems"] = Value::Array(self.named);
        }
        if !self.refused.is_empty() {
            values["composition_refused"] = Value::Array(self.refused);
        }
        if !self.collisions.is_empty() {
            values["collisions"] = Value::Array(self.collisions);
            values["collision_cause"] = json!("not_told");
        }
    }
}

/// `undo` of one `pack_item` step: the placed item set aside as `.rolledback-<ms2>` and the kept
/// one put back; a root file, the notices directory or the loading templates directory set aside
/// put back; a part left behind set aside as `.abandoned-<ms2>`. The paths it set aside.
pub(crate) fn reverse_item(
    _operation: &Operation<'_>,
    step: &Step,
    ms2: u64,
) -> Result<Vec<String>, Outcome> {
    let item: Item =
        serde_json::from_value(step.intent.clone()).map_err(|error| files::json_failure(&error))?;
    let dst = PathBuf::from(&item.dst);
    let old = item.old.as_deref().map(PathBuf::from);
    let mut evidence = Vec::new();
    match item.state {
        ItemState::Retire => {
            if let Some(old) = &old
                && old.exists()
                && !dst.exists()
            {
                files::rename(old, &dst)?;
            }
        }
        ItemState::New | ItemState::Replace => {
            if dst.exists() && disk_digest(item.kind, &dst)? == item.digest {
                evidence.extend(super::undo::set_aside(&dst, "rolledback", ms2)?);
            }
            if let Some(old) = &old
                && old.exists()
                && !dst.exists()
            {
                files::rename(old, &dst)?;
            }
            if let Some(part) = &item.part {
                evidence.extend(super::undo::set_aside(Path::new(part), "abandoned", ms2)?);
            }
        }
        ItemState::Unchanged => {}
    }
    Ok(evidence)
}

/// Workflow #463 S3-18: the name `unread` gives the side of the game root as the undo of a
/// placement leaves it ([`ScheduleChanges::of_undo`]).
const UNDONE_SIDE: &str = "undone";

/// Workflow #463 S3-18: what the undo of a `pack_place` operation changes of its game's
/// scheduling ([`undone`]): the plan's `schedule_changes` from the game root as it is to the game
/// root as the undo leaves it. Fix round 1: computed only before the undo's first step; once its
/// undo record is written, the two lists that record holds.
pub(crate) struct UndoneScheduling {
    /// The placement's game, as its `post_check` step records it; `None` when its journal holds
    /// none that this build reads.
    game: Option<String>,
    lists: UndoneLists,
}

/// Workflow #463 S3-18 fix round 1: where the lists of an [`UndoneScheduling`] come from.
enum UndoneLists {
    /// Computed before the undo's first step ([`computed`]).
    Computed(ScheduleChanges),
    /// The undo record's (`journal::UndoRecord::schedule_changes`): an undo run again after it
    /// stopped, its plan form, and `op resume` of an undo that ended its steps, when the game root
    /// is half undone or undone and only the record holds what was computed before the first step.
    Recorded(UndoSchedule),
}

impl UndoneScheduling {
    /// The answer's member `schedule_changes`: computed, in the plan's form
    /// ([`ScheduleChanges::value`]): `packages`, `enters`, `leaves` and `content_only` (none of
    /// the three lists when the game root as the undo leaves it cannot be read), and `unread`
    /// (`installed`, [`UNDONE_SIDE`]); from the record, the record's `{enters, leaves}`, as
    /// `op status` shows it.
    pub(crate) fn value(&self) -> Value {
        match &self.lists {
            UndoneLists::Computed(changes) => changes.value(),
            UndoneLists::Recorded(recorded) => {
                json!({"enters": recorded.enters, "leaves": recorded.leaves})
            }
        }
    }

    /// The undo's record of it ([`UndoSchedule`]): `enters` and `leaves`, both `None` when they
    /// are not known.
    pub(crate) fn record(&self) -> UndoSchedule {
        match &self.lists {
            UndoneLists::Computed(changes) => UndoSchedule {
                enters: changes.enters.clone(),
                leaves: changes.enters.as_ref().map(|_| changes.leaves.clone()),
            },
            UndoneLists::Recorded(recorded) => recorded.clone(),
        }
    }

    /// Its warnings, each `install_caveat_noted` of `install_undo` with the game: when packages
    /// enter, `undo_enters_scheduling` naming them (`names`, sorted); when no list is known,
    /// `undo_scheduling_unknown`, caused by the failure of the game root as the undo leaves it when
    /// it was computed here (a record keeps no failure); none otherwise.
    pub(crate) fn notes(&self) -> Vec<Outcome> {
        let caveat = |word: InstallCaveat| {
            let note = super::caveat(InstallLocation::Undo, word);
            match &self.game {
                Some(game) => note.game(game.clone()),
                None => note,
            }
        };
        let (enters, failure) = match &self.lists {
            UndoneLists::Computed(changes) => (
                changes.enters.as_ref(),
                changes
                    .unread
                    .iter()
                    .find(|(side, _)| *side == UNDONE_SIDE)
                    .map(|(_, failure)| failure),
            ),
            UndoneLists::Recorded(recorded) => (recorded.enters.as_ref(), None),
        };
        match enters {
            Some(enters) if enters.is_empty() => Vec::new(),
            Some(enters) => {
                vec![caveat(InstallCaveat::UndoEntersScheduling).names(enters.iter().cloned())]
            }
            None => {
                let note = caveat(InstallCaveat::UndoSchedulingUnknown);
                vec![match failure {
                    Some(failure) => note.caused_by(failure.clone()),
                    None => note,
                }]
            }
        }
    }
}

/// Workflow #463 S3-18: the `pack_item` steps of a placement as its undo reverses them
/// ([`undone_items`]), read on disk before the undo moves anything.
struct Undone {
    /// Each place the undo changes, with what it leaves there: `None` nothing (the placed item set
    /// aside, no kept one to put back), else the path whose content comes back there (the kept
    /// `.old-<ms>`).
    sources: Vec<(PathBuf, Option<PathBuf>)>,
    /// Those items with the state of what the undo does to each: `retire` (set aside, nothing put
    /// back), `replace` (the kept one put back over the placed one) or `new` (the kept one put
    /// back where nothing is), for the content of each pack ([`ScheduleChanges::between`]).
    items: Vec<Item>,
}

/// Workflow #463 S3-18: what the undo leaves at the place of `item`, a `pack_item` step's intent,
/// by the rules [`reverse_item`] reverses it by, read before anything is moved: `None` when it
/// leaves the place as it is; `Some(None)` when it leaves nothing there; `Some(Some(old))` when
/// the kept item `old` comes back there.
fn undone_source(item: &Item) -> Result<Option<Option<PathBuf>>, Outcome> {
    let dst = PathBuf::from(&item.dst);
    let old = item
        .old
        .as_deref()
        .map(PathBuf::from)
        .filter(|old| old.exists());
    Ok(match item.state {
        // Put back only where nothing is.
        ItemState::Retire => old.filter(|_| !dst.exists()).map(Some),
        // The placed item set aside (only while it holds the placed content), then the kept one
        // put back where nothing is.
        ItemState::New | ItemState::Replace => {
            let placed = dst.exists() && disk_digest(item.kind, &dst)? == item.digest;
            match old {
                Some(old) if placed || !dst.exists() => Some(Some(old)),
                None if placed => Some(None),
                _ => None,
            }
        }
        ItemState::Unchanged => None,
    })
}

/// Workflow #463 S3-18: the `pack_item` steps of `operation` the undo reverses (fix round 1: the
/// steps `install undo` reverses, [`super::undo::reversed_steps`]), each read by
/// [`undone_source`]: the places it changes and the items with what it does to each ([`Undone`]).
/// A step's intent that cannot be read, or a place whose content cannot be read, is the failure.
fn undone_items(operation: &Operation<'_>) -> Result<Undone, Outcome> {
    let mut reversed = Undone {
        sources: Vec::new(),
        items: Vec::new(),
    };
    for step in super::undo::reversed_steps(&operation.journal().steps) {
        if step.kind != StepKind::PackItem {
            continue;
        }
        let item: Item = serde_json::from_value(step.intent.clone())
            .map_err(|error| files::json_failure(&error))?;
        let Some(source) = undone_source(&item)? else {
            continue;
        };
        let dst = PathBuf::from(&item.dst);
        let state = match (&source, dst.exists()) {
            (None, _) => ItemState::Retire,
            (Some(_), true) => ItemState::Replace,
            (Some(_), false) => ItemState::New,
        };
        reversed.sources.push((dst, source));
        reversed.items.push(Item { state, ..item });
    }
    Ok(reversed)
}

/// Workflow #463 S3-18: the file at `path` as the undo leaves it ([`Undone::sources`]): what comes
/// back at a place the undo changes (below it, for a folder), nothing where it leaves nothing, and
/// any other file as it is; each read as [`read_root_file`] reads a file of the game root.
fn read_undone(
    path: &Path,
    sources: &[(PathBuf, Option<PathBuf>)],
) -> Result<Option<Vec<u8>>, Outcome> {
    for (dst, source) in sources {
        let Ok(below) = path.strip_prefix(dst) else {
            continue;
        };
        return match source {
            None => Ok(None),
            Some(source) if below.as_os_str().is_empty() => read_root_file(source),
            Some(source) => read_root_file(&source.join(below)),
        };
    }
    read_root_file(path)
}

/// Workflow #463 S3-18: the game and its game root the `post_check` step of the placement
/// `operation` records ([`CheckIntent`]); a journal without one, or with one this build cannot
/// read, is the failure.
fn placed_game(operation: &Operation<'_>) -> Result<(String, PathBuf), Outcome> {
    let path = operation.paths().journal(operation.id());
    let step = operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::PostCheck && is_place_check(&step.intent))
        .ok_or_else(|| super::journal::state_invalid(InstallLocation::Undo, path.clone(), None))?;
    let intent: CheckIntent = serde_json::from_value(step.intent.clone())
        .map_err(|error| files::json_failure(&error).path(&path))?;
    Ok((intent.game, PathBuf::from(intent.game_root)))
}

/// Workflow #463 S3-18 fix round 1: what the undo of the `pack_place` operation `operation`
/// changes of its game's scheduling. Before its undo record is written (the undo's first run, and
/// the plan form before it), computed ([`computed`]); once it is (an undo run again after it
/// stopped, its plan form, `op resume` of an undo that ended its steps), the lists the record holds
/// and nothing computed again: the game root is then half undone, and the side before the undo is
/// no longer the one the record was computed from. `None` for a record without them (an undo an
/// earlier build began): nothing is answered of it.
pub(crate) fn undone(operation: &Operation<'_>) -> Option<UndoneScheduling> {
    match &operation.journal().undo {
        None => Some(computed(operation)),
        Some(record) => {
            let recorded = record.schedule_changes.clone()?;
            Some(UndoneScheduling {
                game: placed_game(operation).ok().map(|(game, _)| game),
                lists: UndoneLists::Recorded(recorded),
            })
        }
    }
}

/// Workflow #463 S3-18: what the undo of the `pack_place` operation `operation` changes of its
/// game's scheduling, before it moves anything, by the plan's own [`ScheduleChanges::between`]:
/// from the game root as it is ([`installed_side`]) to the game root as the undo leaves it, the
/// same reading of the same files ([`side_read_by`]) where each place the undo changes reads what
/// it leaves there ([`undone_items`], [`read_undone`]), with the content of each pack the undo
/// changes ([`Undone::items`]). Read only, and it refuses nothing: a game root that cannot be read
/// on either side is `unread` as in the plan, and with the side after the undo unread no list is
/// known; a journal whose game root cannot be read leaves both sides unread.
fn computed(operation: &Operation<'_>) -> UndoneScheduling {
    let (game, game_root) = match placed_game(operation) {
        Ok(placed) => placed,
        Err(failure) => {
            return UndoneScheduling {
                game: None,
                lists: UndoneLists::Computed(
                    ScheduleChanges::between(
                        Side::unreadable(failure.clone()),
                        Side::unreadable(failure),
                        &[],
                    )
                    .of_undo(),
                ),
            };
        }
    };
    let before = installed_side(&game, &game_root);
    let changes = match undone_items(operation) {
        Ok(reversed) => {
            let after = side_read_by(&game, &game_root, |path: &Path| {
                read_undone(path, &reversed.sources)
            });
            ScheduleChanges::between(before, after, &reversed.items)
        }
        Err(failure) => ScheduleChanges::between(before, Side::unreadable(failure), &[]),
    };
    UndoneScheduling {
        game: Some(game),
        lists: UndoneLists::Computed(changes.of_undo()),
    }
}
