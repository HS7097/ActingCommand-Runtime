// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::{BundleIndex, BundleMaintenance, BundleSource};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

/// The 32 MiB bound for package maintenance input and resource-restoration draft payloads.
pub const DEFAULT_MAX_BUFFERED_PAYLOAD_BYTES: usize = 32 * 1024 * 1024;

/// Workflow #288 A2b `package bundle`: the applications table, the directory holding one
/// source directory per task pack, and the new output directory.
#[derive(Debug, Clone)]
pub struct PackageBundleRequest {
    pub applications: PathBuf,
    pub packs_root: PathBuf,
    pub out: PathBuf,
    pub source: Option<BundleSource>,
    /// Present (including an empty list) writes the bundle's `maintenance` declarations and
    /// requests actual maintenance qualification; absent writes none (bundle v4 either way,
    /// Workflow #336 PKG-S5).
    pub maintenance: Option<Vec<BundleMaintenance>>,
    /// Workflow #373 NAV-T: the standard-pack root files to lay beside `bundle.json`.
    pub root_files: StandardPackRootFiles,
}

/// Workflow #373 NAV-T (M-373 v1.1 §3.1, §3.9): the root files `package bundle` checks and lays
/// beside `bundle.json` byte for byte, each by its source path (`--pages`, `--interrupts`,
/// `--navigation`); none given lays none.
#[derive(Debug, Clone, Default)]
pub struct StandardPackRootFiles {
    pub pages: Option<PathBuf>,
    pub interrupts: Option<PathBuf>,
    pub navigation: Option<PathBuf>,
    /// ROUT-L RL-1a (`--schedule`): the game's schedule rules, `schedule.json`.
    pub schedule: Option<PathBuf>,
    /// Workflow #392 DA-4 (`--display-layout`): the game's display declaration,
    /// `display-layout.json` (model 392 v1.2 §4.1).
    pub display_layout: Option<PathBuf>,
    /// Workflow #407 LOAD-1 (`--loading`): the game's loading pages, `loading.json`, with the
    /// templates of its `loading/` directory beside it. Every pack's loading copy is checked as
    /// `package loading --check` checks it, then the file and its templates are laid beside
    /// `bundle.json`. Without it, a pack that carries a loading copy is refused.
    pub loading: Option<PathBuf>,
    /// Workflow #444 NOTICES-3 (`--notices`): a directory of the package author's notice texts,
    /// no root file: every file below it is held to the contract crate's notices rules before
    /// anything is written, then laid byte for byte into `<out>/notices/`. Without it nothing of
    /// the output changes.
    pub notices: Option<PathBuf>,
    /// Workflow #455 G-R1 (`--goals`): the goal entries the game offers, `goals.json`
    /// (contracts/standard-pack-goals.md): read after the composition and its references held to
    /// the bundle's root, then laid beside `bundle.json` byte for byte; a refused file refuses the
    /// bundle. Without it nothing of the output changes.
    pub goals: Option<PathBuf>,
    /// Workflow #455 RR1 (`--goal-tables`): the game's rules for raising, `goal-tables.json`
    /// (contracts/standard-pack-goal-tables.md), whose tables a `records` entry of `goals.json`
    /// names: read after the composition and its pools held to the bundle's root, then laid
    /// beside `bundle.json` byte for byte; a refused file refuses the bundle. Without it nothing
    /// of the output changes.
    pub goal_tables: Option<PathBuf>,
    /// Realtime S1 (`--realtime`): the game's realtime battles and how each is paused,
    /// `realtime.json` (`contracts/package-reference.md`, "Standard package root"): read after the
    /// cross-check and held to the packages it names, then laid beside `bundle.json` byte for
    /// byte; a refused file refuses the bundle. Without it nothing of the output changes.
    pub realtime: Option<PathBuf>,
    /// Workflow #522 C2a (`--display-calibration`): what the game's first-run calibration of a
    /// wide display measures against, `display-calibration.json`
    /// (`contracts/package-reference.md`, "Standard package root"): read after the cross-check and
    /// held to the bundle's page list and feature packages, then laid beside `bundle.json` byte for
    /// byte; a refused file refuses the bundle. Without it nothing of the output changes.
    pub display_calibration: Option<PathBuf>,
}

/// Workflow #407 LOAD-1: `actinglab package loading --root-file <loading.json> --packs-root
/// <directory> (--write | --check)`.
#[derive(Debug, Clone)]
pub struct PackageLoadingRequest {
    /// The game's `loading.json`; its templates lie in the `loading/` directory beside it.
    pub root_file: PathBuf,
    /// The directory of pack directories, as `package bundle --packs-root`.
    pub packs_root: PathBuf,
    pub mode: PackageLoadingMode,
}

/// What `package loading` does once every check passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageLoadingMode {
    /// `--write`: writes every pack's copy that is not the one the root file makes.
    Write,
    /// `--write` under the global `--dry-run`: names the packs `--write` would write, and writes
    /// nothing.
    Preview,
    /// `--check`: writes nothing, and refuses naming every pack whose copy is stale.
    Check,
}

/// Workflow #407 LOAD-1: the answer of `package loading`.
#[derive(Debug, Clone, Serialize)]
pub struct PackageLoadingResponse {
    /// `written`, `preview` or `checked`.
    pub status: String,
    pub game: String,
    pub root_file: String,
    /// The game's allowance for one confirmation, as the copies carry it.
    pub max_ms: u64,
    /// One entry per pack directory of `--packs-root`, in name order.
    pub packs: Vec<PackLoadingReport>,
}

/// One pack of a `package loading` answer.
#[derive(Debug, Clone, Serialize)]
pub struct PackLoadingReport {
    pub package_id: String,
    pub server: String,
    /// The loading pages its copy holds, in the root file's order; empty when it takes none.
    pub pages: Vec<String>,
    /// Whether the root file's `exclude_packages` names it.
    pub excluded: bool,
    pub state: PackLoadingState,
}

/// Where a pack's loading copy stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackLoadingState {
    /// Its copy is the one the root file makes (none, when it takes no page).
    Current,
    /// `--write` wrote it.
    Written,
    /// Under `--dry-run`: `--write` would write it.
    Stale,
}

/// Workflow #373 NAV-T: `actinglab standard-pack check --root <game root>`, an installed game
/// root `<standard_packs.root>/<game>/`.
#[derive(Debug, Clone)]
pub struct StandardPackCheckRequest {
    pub root: PathBuf,
}

/// Workflow #373 NAV-T: a game root that passed the checks `package bundle` runs.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackCheckResponse {
    pub status: String,
    pub root: String,
    pub game: String,
    /// The root files the game root holds; (Workflow #455 G-R1) `goals.json` among them, after
    /// `display-layout.json`, and (Workflow #407 LOAD-1) `loading.json`, last, when it holds one.
    pub root_files: Vec<&'static str>,
    pub pack_count: usize,
    /// The report "entry page not in the list": one `package_bundle_entry_page_unlisted` per
    /// package whose entry pages `pages.json` does not all list (none without `pages.json`);
    /// then (Workflow #411 B35) one `package_bundle_interrupt_page_shadowed` per package and
    /// shared interrupt page it declares itself (none without `interrupts.json`); then
    /// (STORE-FG-1) one `package_bundle_store_tap_unlocated` per package and store step that taps
    /// a fixed place; then (Workflow #428 CFL-2) one `package_bundle_preprocess_divergent` per
    /// package, OCR target and shared read whose chains differ; then (Workflow #522) one
    /// `package_bundle_anchor_divergent` per package, target or layout and member whose display
    /// anchor differs from the first package's on a common page; then (Workflow #411 B15) one
    /// `package_bundle_remedy_invalid` per remedy finding; then (since 0.12.200) one
    /// `package_bundle_page_brightness_unchecked` hint per package and page with required targets
    /// and none that checks colour or brightness; then (since 0.12.187), with the member
    /// `unknown_screen` of `interrupts.json`, one `standard_pack_unknown_screen_time_short` per
    /// package that leads to the home page and is too short for one press on an iOS handset, and
    /// (since 0.12.188) one `standard_pack_unknown_screen_moving_short` per feature package by which
    /// the member's `max_ms` is too short there to read a screen that does not stand still. With
    /// `schedule.json`, the composition's warnings follow, then (SS-2b) one
    /// `standard_pack_benefit_undeclared` per judged rule that declares no value, then (SS-2c) one
    /// `standard_pack_priority_tier_mismatch` per rule whose maintenance declaration disagrees with
    /// its tier. Workflow #522 BOOK-B6: then, with or without `schedule.json`, one
    /// `standard_pack_booking_key_unread` per package and booked key that no reading mark of the
    /// package or of its server's recognition maintenance package reads, and with `schedule.json`
    /// one `standard_pack_booking_amount_differs` per rule, side and pool whose whole amount is not
    /// the one its package books once per run. Then, with or without the file, one
    /// `standard_pack_booking_turns_uncounted` per booking that cannot count the turns of its run.
    /// Workflow #463 V1: then one
    /// `standard_pack_root_invalid` per problem of the root
    /// check of the packages' variables, naming the package's `control.json`. Workflow #455 G-R1:
    /// then, with `goals.json`, one `standard_pack_root_invalid` per problem of a refused file, in
    /// file order; the root is checked as without the file. Realtime S1: then, with
    /// `realtime.json`, one `standard_pack_root_invalid` per problem of a refused file, in file
    /// order, or for an accepted one a `package_bundle_realtime_consensus` and a
    /// `package_bundle_realtime_model` per entry whose package recognises slowly. Workflow #522
    /// C2a: then, with
    /// `display-calibration.json`, one `standard_pack_root_invalid` per problem of a refused file,
    /// in file order, or (since 0.12.198) for an accepted one a
    /// `package_bundle_calibration_marks_near` per page and feature package whose marks lie too near
    /// their anchors. Workflow #477 PC-1: last, with `pack-catalog.json`, one
    /// `standard_pack_catalog_display_invalid` per display defect and one
    /// `standard_pack_catalog_schedule_differs` per difference between its business part and the
    /// rules of `schedule.json`; then one `standard_pack_ui_retired` when the root still holds
    /// `ui.json`.
    pub warnings: Vec<actingcommand_contract::outcome::Outcome>,
    /// SS-2b (register §1.225): with `schedule.json`, how many of the game's judged rules (their
    /// package is not maintenance-role and, SS-2c, they do not declare themselves maintenance)
    /// have complete values, how many are pending, and how many declare none; SS-2c: and how many
    /// rules declare themselves maintenance; SCHED-C1a: and how many write a fixed value. Absent
    /// without `schedule.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benefit_coverage: Option<actingcommand_policy::BenefitCoverage>,
    /// SCHED-C1a (register §1.299): with `schedule.json`, which judged rules run on a fixed value
    /// and which pools on a declared valuation block, each by who wrote it (`pack` or `model`), in
    /// file order. Absent without `schedule.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benefit_provenance: Option<actingcommand_policy::BenefitProvenance>,
    /// #428 COV-1 (register §1.299): with `schedule.json`, each chain follower
    /// (`benefit_coverage.follower`) with the complete rule it rides with, `{task_id,
    /// rides_with}`, in file order. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub benefit_followers: Vec<actingcommand_policy::BenefitFollower>,
    /// #428 SCHED-C1f1 (register §1.303 SC1F-7): with `schedule.json`, each `consumes` entry
    /// whose amount is read from a fact, `{rule_id, pool_id, fact_key, fallback}`, in file order,
    /// empty when none. Absent without `schedule.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consumption_facts: Option<Vec<actingcommand_policy::ConsumptionFactRule>>,
    /// Workflow #444 NOTICES-3 (register §1.336): with a directory `notices` in the game root that
    /// no pack of `bundle.json` is named like (in any ASCII case; such a folder is the pack's), the
    /// count of its files and the sum of their lengths, once every file kept the notices rules.
    /// Absent otherwise; never a member of `root_files`, and no name or text of a file is echoed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notices: Option<StandardPackNotices>,
    /// Workflow #453 S8 (register §1.355): the models the game root's packs need, the union of
    /// the models their recognition packs' OCR and NN targets name, each model once with every
    /// package that names it; in byte order of `model_ref`, then of `model_sha256`, each model's
    /// `packages` in byte order of `package_id`. Always present, `[]` for a root whose packs name
    /// none. The last member, so every member before it is as before.
    pub models: Vec<StandardPackModel>,
    /// Workflow #463 V1 (register §1.378; contracts/package-variables.md): when a package of the
    /// root declares variables, each variable that applies by who wrote its default, `{pack:
    /// [names], model: [names]}`, in the order the root first declares it. Absent otherwise, after
    /// `models`, so that a root without variables answers byte for byte as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable_provenance: Option<actingcommand_contract::VariableOrigins>,
    /// Workflow #522 BOOK-B6 (contracts/resource-readings.md, "Bookings"): every booking the
    /// packages of the root declare, in the registry's order, then each package's own. Absent when
    /// no package books, so that such a root answers byte for byte as before.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resource_bookings: Vec<StandardPackBooking>,
    /// Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): what the check says of the
    /// root's `pack-catalog.json` beside its warnings, the last member: always present.
    pub catalog: StandardPackCatalogReport,
}

/// Workflow #522 BOOK-B6: one booking a package of a game root declares, as `standard-pack check`
/// and `package bundle --schedule` list it: the package, the entry of its task's
/// `resource_bookings` as written, and what its `per` can count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StandardPackBooking {
    pub package_id: String,
    #[serde(flatten)]
    pub booking: actingcommand_contract::ResourceBookingDeclaration,
    pub turn_counting: BookingTurnCounting,
}

/// Only this declaration's turn count. Booking the key requires every declaration of it to
/// count the turns, as well as the run's actual confirmations and outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BookingTurnCounting {
    Countable,
    PolicyOneTurnOnly,
    Uncountable,
}

/// Workflow #477 PC-1: `standard-pack check`'s note on a game root's `pack-catalog.json`. A root
/// without the file is no defect (its declaration is written over time), nor is a package the
/// file lists no entry for: each is a note, an information outcome, not a warning.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackCatalogReport {
    /// `standard_pack_catalog_absent` (`game`, `path`) for a root without the file;
    /// `standard_pack_catalog_coverage` (`game`, `path`, `count` the packages without an entry)
    /// for one whose file reads.
    pub note: actingcommand_contract::outcome::Outcome,
    /// With the file: the packages of `bundle.json` it lists no entry for, in the registry's
    /// order; absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlisted: Option<Vec<String>>,
}

impl StandardPackCatalogReport {
    /// The note of a game root of `game` without the file `path`.
    pub(crate) fn absent(game: &str, path: &std::path::Path) -> Self {
        Self {
            note: actingcommand_contract::outcome::Outcome::new(
                actingcommand_contract::codes::SharedCode::StandardPackCatalogAbsent,
            )
            .game(game)
            .path(path),
            unlisted: None,
        }
    }
}

/// Workflow #477 PC-1 (contracts/pack-catalog.md, "Who writes it"): `actinglab standard-pack
/// catalog --root <root> [--plan]`; Workflow #477 PC-2: `[--refresh <package_id>]...
/// [--displays <file>]`.
#[derive(Debug, Clone)]
pub struct StandardPackCatalogRequest {
    /// Fix round 1: a resource repository's checkout (`applications.json` and `packs/`, no
    /// `bundle.json`; its game from `applications.json`, its registry made by the build's
    /// `package_bundle`), or a built game root (`bundle.json`, its directory named as its game);
    /// never one inside an installation.
    pub root: PathBuf,
    /// `--plan`: write nothing, answer the document the line would write.
    pub plan: bool,
    /// Workflow #477 PC-2 (register §1.462): `--refresh <package_id>`, repeatable: the packages
    /// whose entry's business part is computed again from their rules, its display and its place
    /// kept; empty: none, and the line is PC-1's.
    pub refresh: Vec<String>,
    /// Workflow #477 PC-2: `--displays <file>`, an absolute path: a display file
    /// (`{schema_version, groups?, packs: [{package_id, title, summary, group?, risk?}]}`, fix
    /// round 1: `actingcommand.pack-catalog-displays.v1`) whose entries replace the named entries'
    /// displays whole, their business part untouched, and whose groups the catalog's `groups` gain
    /// when they do not hold them.
    pub displays: Option<PathBuf>,
    /// Workflow #477 CV-1 (register §1.507): `--values <file>`, an absolute path: a values file
    /// (`{schema_version: actingcommand.pack-catalog-values.v1, packs: [{package_id, rule_id?,
    /// value?, limited?, realization?}]}`) whose items replace the named parts' value and marks
    /// whole, the entry point of the model's export; it needs a catalog of version 2.
    pub values: Option<PathBuf>,
    /// CV-1: `--schema-version 2`: the line writes version 2, converting a file of version 1 (each
    /// entry's business part then its rules'); without it a file keeps its version and a new one is
    /// of version 1.
    pub version_2: bool,
}

/// Workflow #477 PC-1: the answer of `standard-pack catalog`.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackCatalogResponse {
    /// `planned` (`--plan`), `written` or `unchanged` (the file holds the bytes already).
    pub status: String,
    pub root: String,
    pub game: String,
    /// The file written, or that would be.
    pub path: String,
    /// Whether the bytes the writer makes differ from the file's (true when there is none).
    pub changed: bool,
    /// The packages given a new entry, in the registry's order.
    pub added: Vec<String>,
    /// The packages whose entry was there and is kept in its place, in the file's order: as
    /// written, but (PC-2) the business part of one `refreshed` names and the display of one
    /// `display_written` names.
    pub kept: Vec<String>,
    /// The entries of packages `bundle.json` no longer registers, left out.
    pub removed: Vec<String>,
    /// The pools of kept entries `schedule.json` no longer declares, left out.
    pub dropped: Vec<actingcommand_contract::CatalogDropped>,
    /// Every difference between the written entries and the rules of `schedule.json` (the business
    /// part of an entry no `refresh` names is never overwritten); each is also a warning.
    pub differences: Vec<actingcommand_contract::CatalogScheduleDifference>,
    /// The new entries whose display came from the leftover `ui.json`.
    pub display_from_ui: Vec<String>,
    /// Workflow #477 PC-2: with `--refresh`, each package it names, in the order named:
    /// `{package_id, state (replaced, agrees or added), before?, after}`, its entry's business part
    /// before (absent for a package that had no entry) and after. Absent without `--refresh`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refreshed: Option<Vec<actingcommand_contract::CatalogRefreshed>>,
    /// Workflow #477 PC-2: with `--displays`, the packages whose display the file replaced, in its
    /// order. Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_written: Option<Vec<String>>,
    /// Workflow #477 PC-2 fix round 1: with `--displays`, the ids of the groups the file added to
    /// the catalog's `groups`, in its order (empty when it adds none). Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups_added: Option<Vec<String>>,
    /// Workflow #477 CV-1: with `--schema-version 2`, the entries of a version 1 file the line
    /// converted, in its order (empty when the file was of version 2 already or there was none).
    /// Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub converted: Option<Vec<String>>,
    /// CV-1: with `--values`, the parts whose value and marks the file replaced, each
    /// `{package_id, rule_id?}`, in its order. Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values_written: Option<Vec<actingcommand_contract::CatalogPartAddress>>,
    /// With `--plan`: the document the line would write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
    /// One `standard_pack_catalog_display_invalid` per display defect of the written document,
    /// (fix round 1) one `standard_pack_catalog_left_out` per entry of `removed` and per pool of
    /// `dropped`, in the existing file's order, one `standard_pack_catalog_schedule_differs` per
    /// difference, and `standard_pack_ui_retired` when the root still holds `ui.json`.
    pub warnings: Vec<actingcommand_contract::outcome::Outcome>,
}

/// Workflow #477 CV-2 (register §1.508; contracts/pack-catalog.md, "Who writes it"): `actinglab
/// standard-pack catalog --cut --root <root> [--plan]`, the cut-over of a root to its version 2
/// `pack-catalog.json`: its `schedule.json` switched (`catalog_business` in `requires`, the rules'
/// business members taken off) only when the root composes byte for byte the same after as
/// before.
#[derive(Debug, Clone)]
pub struct StandardPackCatalogCutRequest {
    /// As [`StandardPackCatalogRequest::root`]: a resource repository's checkout or a built game
    /// root, never one inside an installation.
    pub root: PathBuf,
    /// `--plan`: write nothing, answer the `schedule.json` the line would write.
    pub plan: bool,
}

/// Workflow #477 CV-2: the answer of `standard-pack catalog --cut`.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackCatalogCutResponse {
    /// `planned` (`--plan`), `written`, or `unchanged`: the root's `schedule.json` names
    /// `catalog_business` already, its cut-over done.
    pub status: String,
    pub root: String,
    pub game: String,
    /// The `schedule.json` switched, or that would be.
    pub path: String,
    /// The rules digest the root composes to before and after the cut (the two are equal); absent
    /// for a root cut over already, which is not composed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules_digest: Option<String>,
    /// The rules switched: every rule of the file, in its order; empty for a root cut over already.
    pub rules: Vec<String>,
    /// With `--plan`: the `schedule.json` the line would write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
}

/// Workflow #453 S8: one model a game root's packs need, as `standard-pack check` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StandardPackModel {
    /// The model's folder name below the vision root's `models\`, as the targets name it.
    pub model_ref: String,
    /// The model's identity the targets name (`contracts/vision-model-folders.md`, "Identity").
    pub model_sha256: String,
    /// Every package of the root whose recognition pack names the model, each once.
    pub packages: Vec<String>,
}

/// Workflow #444 NOTICES-3: what `standard-pack check` counted of a game root's notices
/// directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StandardPackNotices {
    /// How many files the directory holds.
    pub files: usize,
    /// The sum of their lengths in bytes.
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageBundleResponse {
    pub status: String,
    pub out: String,
    pub index: BundleIndex,
    /// Workflow #384 D2-S2: one `recognition_pack_undeclared` per pack that reads like a
    /// recognition maintenance package of a server that declares none (Workflow #411 A32: only
    /// the one a server declares counts); Workflow #373 NAV-T: with
    /// `--pages`, one `package_bundle_entry_page_unlisted` per pack whose entry pages the page
    /// list does not all list; Workflow #411 B35: with `--interrupts`, one
    /// `package_bundle_interrupt_page_shadowed` per pack and shared interrupt page it declares
    /// itself; STORE-FG-1: with any root file, one `package_bundle_store_tap_unlocated` per pack
    /// and store step that taps a fixed place; Workflow #522: with any root file, one
    /// `package_bundle_anchor_divergent` per differing display anchor as in the game root's
    /// check; Workflow #411 B15: with any root file, one
    /// `package_bundle_remedy_invalid` per remedy finding, and since 0.12.200 one
    /// `package_bundle_page_brightness_unchecked` hint per pack and page as in the game root's
    /// check; with `--schedule`, the composition's
    /// warnings, then (SS-2b) one `standard_pack_benefit_undeclared` per judged rule that
    /// declares no value, then (SS-2c) one `standard_pack_priority_tier_mismatch` per rule whose
    /// maintenance declaration disagrees with its tier, then (STOP-LINT) one
    /// `standard_pack_rule_end_not_stopped` per rule, bounded by nothing of its own, and end of its
    /// package on which a run did nothing that it does not stop on, then (TIME-LINT) one
    /// `standard_pack_rule_clock_fixed` per clock of a rule's trigger that fixes a time no reset of
    /// the file gives, then (PROFILE-LINT) one `standard_pack_activity_profile_missing` per server
    /// of the rules without an activity profile, then (Workflow #522 BOOK-B6)
    /// `standard_pack_booking_key_unread`, `standard_pack_booking_amount_differs` and
    /// `standard_pack_booking_turns_uncounted` as the game root's check gives them;
    /// with `--display-calibration`, since 0.12.198, its
    /// `package_bundle_calibration_marks_near` hints. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<actingcommand_contract::outcome::Outcome>,
    /// SS-2b (register §1.225): with `--schedule`, how many of the game's judged rules have
    /// complete values, how many are pending, and how many declare none; SS-2c: and how many
    /// rules declare themselves maintenance; SCHED-C1a: and how many write a fixed value. Absent
    /// without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benefit_coverage: Option<actingcommand_policy::BenefitCoverage>,
    /// SCHED-C1a (register §1.299): with `--schedule`, which judged rules run on a fixed value and
    /// which pools on a declared valuation block, each by who wrote it (`pack` or `model`), in
    /// file order. Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benefit_provenance: Option<actingcommand_policy::BenefitProvenance>,
    /// #428 COV-1 (register §1.299): with `--schedule`, each chain follower
    /// (`benefit_coverage.follower`) with the complete rule it rides with, `{task_id,
    /// rides_with}`, in file order. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub benefit_followers: Vec<actingcommand_policy::BenefitFollower>,
    /// #428 SCHED-C1f1 (register §1.303 SC1F-7): with `--schedule`, each `consumes` entry whose
    /// amount is read from a fact, `{rule_id, pool_id, fact_key, fallback}`, in file order, empty
    /// when none. Absent without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consumption_facts: Option<Vec<actingcommand_policy::ConsumptionFactRule>>,
    /// Workflow #522 BOOK-B6 (contracts/resource-readings.md, "Bookings"): with `--schedule`, every
    /// booking the bundle's packs declare, as `standard-pack check` lists them. Absent without it
    /// and when no pack books.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resource_bookings: Vec<StandardPackBooking>,
}

#[derive(Debug, Clone)]
/// Workflow #336 PKG-S4 (option 丙): the package by its path; no hash.
pub struct PackageValidateRequest {
    pub zip_path: PathBuf,
    pub include_entries: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageValidationResponse {
    pub status: String,
    pub module: String,
    pub manifest_path: String,
    pub task_count: usize,
    pub entry_count: usize,
    pub dangerous_entries: Vec<String>,
    pub recognition_pack_diagnostics: Vec<RecognitionPackDiagnosticsResponse>,
    pub manifest: JsonDocument,
    pub entries: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecognitionPackDiagnosticsResponse {
    pub path: String,
    pub unsupported_target_count: usize,
    pub unsupported_targets: Vec<UnsupportedRecognitionTargetResponse>,
}

/// A template target with recognition semantics this build cannot evaluate (Workflow #378
/// A2-P: typed members replace the English `reason`).
#[derive(Debug, Clone, Serialize)]
pub struct UnsupportedRecognitionTargetResponse {
    pub id: String,
    /// The declared matching method in the pack spelling (`rgb_count`, `hsv_count`), when it
    /// is not `ncc`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<actingcommand_recognition_pack::RecognitionMethod>,
    /// Whether the target declares a mask.
    pub mask: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct JsonDocument(Value);

impl JsonDocument {
    pub(crate) fn new(value: Value) -> Self {
        Self(value)
    }
}
