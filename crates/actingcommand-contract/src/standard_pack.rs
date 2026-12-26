// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #373 NAV-6 (model M-373 v1.1 §3): the data files at the root of an installed
//! standard package, `<standard_packs.root>/<game>/`, beside its package directories. This
//! module holds the game-neutral structure checks every reader shares (the Runtime's root
//! reader, `actinglab resource validate`, and since Workflow #373 NAV-T `package bundle` and
//! `actinglab standard-pack check` through [`read_standard_pack_root`]), so no reader accepts
//! what another refuses (§3.9).
//!
//! - `bundle.json` (owned by M-PKG; bundle v4 since Workflow #336 PKG-S5): read here only for
//!   its package id → location table and (Workflow #373 NAV-3a, §4.3) its return-home package
//!   per server, the registry. A package's directory is the game root plus its `packs[].path`
//!   without the `packs/` prefix (§3.1), that is its `package_id`.
//! - `pages.json` (`actingcommand.pages.v1`, §3.3): the game's page ids and the feature
//!   packages that recognise them.
//! - `interrupts.json` (`actingcommand.interrupts.v1`, §3.6): which listed pages are shared
//!   interrupt pages, their handler packages, where the run goes after one, and how often a
//!   run may handle each; and, since 0.12.185, the optional member `unknown_screen`
//!   ([`crate::standard_pack_unknown_screen`]).
//! - `navigation.json` (`actingcommand.navigation.v1`, §3.5; Workflow #373 NAV-5): the edges
//!   between listed pages, each run by a package, and the recovery chain a run steps through
//!   when its page is not recognised.
//! - `display-layout.json` (`actingcommand.display-layout.v1`; Workflow #392 DA-4, model 392
//!   v1.2 §4.1): the game's display declaration, read by [`crate::standard_pack_display`].
//!
//! The Runtime names no page and no game here: ids are compared as opaque strings.

use crate::standard_pack_display::{StandardPackDisplayLayout, parse_standard_pack_display_layout};
use crate::standard_pack_unknown_screen::{
    StandardPackUnknownScreen, check_standard_pack_unknown_screen,
};
use crate::{BundleIndex, MaintenanceUse};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The registry's source: the game root's bundle index (M-PKG).
pub const STANDARD_PACK_BUNDLE_FILE: &str = "bundle.json";
/// The game's page list (§3.3).
pub const STANDARD_PACK_PAGES_FILE: &str = "pages.json";
/// The game's shared interrupt pages (§3.6).
pub const STANDARD_PACK_INTERRUPTS_FILE: &str = "interrupts.json";
/// Workflow #373 NAV-5: the game's edges and recovery chain (§3.5).
pub const STANDARD_PACK_NAVIGATION_FILE: &str = "navigation.json";
/// Realtime S1: the game's realtime battles and how each is paused ([`crate::standard_pack_realtime`]);
/// no root reader of the Runtime opens it.
pub const STANDARD_PACK_REALTIME_FILE: &str = "realtime.json";
/// Workflow #522 C2a: what the first-run calibration of a wide display measures against
/// ([`crate::standard_pack_display_calibration`]); no root reader of the Runtime opens it.
pub const STANDARD_PACK_DISPLAY_CALIBRATION_FILE: &str = "display-calibration.json";
/// The prefix of a bundle pack's `path`; the package directory is the rest (§3.1).
pub const STANDARD_PACK_PATH_PREFIX: &str = "packs/";

/// The most pages one `pages.json` lists (§3.10).
pub const MAX_STANDARD_PACK_PAGES: usize = 256;
/// The longest page id (§3.3).
pub const MAX_STANDARD_PACK_PAGE_ID_BYTES: usize = 64;
/// The most feature packages one `pages.json` names (§3.3).
pub const MAX_STANDARD_PACK_FEATURES: usize = 8;
/// The most entries one `interrupts.json` holds (§3.10).
pub const MAX_STANDARD_PACK_INTERRUPTS: usize = 32;
/// The most packages one interrupt's `handlers` or `then.run` names (§3.6).
pub const MAX_INTERRUPT_PACKAGES: usize = 8;
/// The most times one run may handle one interrupt page (`max_per_run`, 1..=8, §3.10).
pub const MAX_INTERRUPT_HANDLINGS_PER_PAGE: u8 = 8;
/// The most interrupt handlings of one run, all pages together (§3.10).
pub const MAX_INTERRUPT_HANDLINGS_PER_RUN: u32 = 16;
/// Workflow #373 NAV-5: the most edges one `navigation.json` holds (§3.10).
pub const MAX_STANDARD_PACK_EDGES: usize = 1024;
/// Workflow #373 NAV-5: the most packages one recovery chain names (§3.10).
pub const MAX_RECOVERY_CHAIN: usize = 8;
/// Workflow #373 NAV-5: the most locates (full matches) of one entry gate (§3.10, §5.5).
pub const MAX_NAVIGATION_LOCATES: u32 = 16;
/// Workflow #373 NAV-5: the most hops (edges run) of one entry gate (§3.10, §5.5).
pub const MAX_NAVIGATION_HOPS: u32 = 16;
/// Workflow #373 NAV-5: the most matched pages a navigation record lists; the rest are counted
/// only (§8.3).
pub const MAX_NAVIGATION_RECORDED_PAGES: usize = 8;

crate::outcome_vocabulary! {
    /// What is wrong with a standard-pack root file (vocabulary `standard_pack_problem`,
    /// Workflow #373 NAV-6) or, since Workflow #357 DB-1, a table file of the root's `tables/`
    /// (M-357a v1.1 §6.2), or, since Workflow #407 LOAD-1, a pack's loading copy, or, since
    /// Workflow #444 NOTICES-1, a bundle's notices directory ([`crate::standard_pack_notices`]),
    /// or, since Workflow #451 LOAD-P, a bundle zip's loading templates directory. Since Workflow
    /// #455 G-R1 the root file `goals.json` has the fourteen `goal_*` words of its own (the
    /// fourteenth, `goal_out_of_limits`, since its fix round 1), and a bundle zip that carries it
    /// `goal_undeclared`. Workflow #463 V1 (since 0.12.61; [`crate::package_variables`]): the
    /// file's fifteenth, `goal_variable_unknown`, and the root check's three words of a package's
    /// declared variables, `variable_conflict`, `variable_out_of_limits` and `variable_cap_range`;
    /// its fix round 1, the root check's fourth, `variable_irreversible_by_root`, and a bundle zip
    /// whose packs declare variables `variable_undeclared`; its fix round 3, the file's sixteenth,
    /// `goal_version_retired`, of a version 1 file, the file being version 2 since. Workflow #455
    /// G-SLx (since 0.12.78): `goal_governs_irreversible` and `variable_irreversible_by_root` are
    /// given no more and stay registered. Realtime S1 (since 0.12.181): the root file
    /// `realtime.json` has the nine `realtime_*` words of its own and a bundle zip that carries it
    /// `realtime_undeclared`. Workflow #522 C2a (since 0.12.183): the root file
    /// `display-calibration.json` has the eight `display_calibration_*` words of its own and
    /// `pages_missing`, and a bundle zip that carries it `display_calibration_undeclared`. Since
    /// 0.12.185 the member `unknown_screen` of `interrupts.json` has the eleven `unknown_screen_*`
    /// words.
    pub enum StandardPackProblem: "standard_pack_problem" {
        /// The file is not JSON of the file's shape and version (for a table: not canonical
        /// JSON either, that is with a floating point number, an unsafe integer or a duplicate
        /// key).
        Malformed => "malformed",
        /// The file's `game` is not the game directory it sits in.
        GameMismatch => "game_mismatch",
        /// `bundle.json` breaks the bundle index rules (M-PKG).
        BundleInvalid => "bundle_invalid",
        /// The game root holds `interrupts.json`, `navigation.json`, `pages.json`, (Workflow
        /// #392 DA-4) `display-layout.json`, (Workflow #357 DB-1) a `tables/` directory or, for
        /// the readers of `pack-catalog.json` (Workflow #477 PC-1), `pack-catalog.json` but no
        /// `bundle.json`.
        BundleMissing => "bundle_missing",
        /// The game root holds `interrupts.json` or `navigation.json` but no `pages.json`;
        /// Workflow #522 C2a: or `display-calibration.json`, whose pages are pages of
        /// `pages.json`.
        PagesMissing => "pages_missing",
        /// A page id is not 1-64 bytes of `[a-z][a-z0-9_]*`.
        PageIdInvalid => "page_id_invalid",
        /// A page id is listed twice.
        PageDuplicate => "page_duplicate",
        /// `pages` holds no page, or more than 256; (Workflow #407 LOAD-1) in `loading.json` or a
        /// pack's loading copy, more than 16.
        PagesCount => "pages_count",
        /// `features` names no package, or more than 8.
        FeaturesCount => "features_count",
        /// A named package is not a package of the game root's bundle.
        PackageNotListed => "package_not_listed",
        /// Two packages of one list belong to the same server.
        ServerDuplicate => "server_duplicate",
        /// ROUT-L RL-1a: `schedule.json` is not of its shape and version, or breaks one of its
        /// own rules (a scope, an instance override, an unknown server).
        ScheduleInvalid => "schedule_invalid",
        /// ROUT-L RL-1a: `schedule.json` requires a subsystem the Runtime does not name.
        ScheduleRequiresMissing => "schedule_requires_missing",
        /// ROUT-L RL-1a: a rule or a `held` entry names a package the registry does not hold.
        RulePackageUnregistered => "rule_package_unregistered",
        /// ROUT-L RL-1a: two rules, pools, profiles or events share an id, in one file or across
        /// the games in use, or two games' rules name one package id.
        RuleIdConflict => "rule_id_conflict",
        /// `interrupts` holds more than 32 entries.
        InterruptsCount => "interrupts_count",
        /// An interrupt's `page` is not a page of `pages.json`.
        InterruptPageUnlisted => "interrupt_page_unlisted",
        /// Two interrupts name the same page.
        InterruptDuplicate => "interrupt_duplicate",
        /// An interrupt's `handlers` or `then.run` names no package, or more than 8. Workflow #463
        /// INT-1 (since 0.12.73): an empty `handlers` is this word only where `then` is not
        /// `end_run`.
        PackagesCount => "packages_count",
        /// An interrupt's `max_per_run` is outside 1..=8.
        MaxPerRunInvalid => "max_per_run_invalid",
        /// UPD-1 (0.12.30): an interrupt declares `result` but its `then` is not `end_run`.
        InterruptResultInvalid => "interrupt_result_invalid",
        /// Workflow #463 INT-1 (since 0.12.73): an interrupt that names no handler declares
        /// `limit_cause`, which says what a page met once more than `max_per_run` says, while such
        /// a page ends the run the first time it is met.
        InterruptLimitCauseInvalid => "interrupt_limit_cause_invalid",
        /// Workflow #373 NAV-5: `edges` holds more than 1024 edges.
        EdgesCount => "edges_count",
        /// Workflow #373 NAV-5: an edge's `from` or `to` is no page id: `any`, a draft's
        /// `@origin` or another word that is not 1-64 bytes of `[a-z][a-z0-9_]*`.
        EdgePageInvalid => "edge_page_invalid",
        /// Workflow #373 NAV-5: an edge's `from` or `to` is not a page of `pages.json`.
        EdgePageUnlisted => "edge_page_unlisted",
        /// Workflow #373 NAV-5: an edge's `from` and `to` are the same page.
        EdgeSelfLoop => "edge_self_loop",
        /// Workflow #373 NAV-5: two edges have the same `from`, `to` and `package_id`.
        EdgeDuplicate => "edge_duplicate",
        /// Workflow #373 NAV-5: `recovery_chain` names no package, or more than 8.
        RecoveryChainCount => "recovery_chain_count",
        /// Workflow #373 NAV-5: `recovery_chain` names a package twice.
        RecoveryChainDuplicate => "recovery_chain_duplicate",
        /// Workflow #357 DB-1: a table's `table_id` is not its file name without `.json`, or the
        /// file name is no table id.
        TableIdMismatch => "table_id_mismatch",
        /// Workflow #357 DB-1: a table's columns break a rule: their count, a name, a repeated
        /// name, a type's declaration (`min`/`max`, `allowed`), a second `key` column, or
        /// `valid_until_unix_s` on a column that is not nullable.
        TableColumnInvalid => "table_column_invalid",
        /// Workflow #357 DB-1: a table's `row_key` is empty or longer than 8, repeats a column,
        /// does not start with the `key` column, or names an undeclared or nullable column.
        TableRowKeyInvalid => "table_row_key_invalid",
        /// Workflow #357 DB-1: a table has no row, a row is not as long as `columns`, or a cell
        /// is not of its column's type.
        TableRowInvalid => "table_row_invalid",
        /// Workflow #357 DB-1: a table cell is outside its column's `[min, max]` or `allowed`,
        /// or is `null` in a column that is not nullable.
        TableValueOutOfRange => "table_value_out_of_range",
        /// Workflow #357 DB-1: two rows of a table have the same row key.
        TableRowDuplicate => "table_row_duplicate",
        /// Workflow #357 DB-1: a table holds more than 8192 rows or 2 MiB, or is a game root's
        /// 65th table or later by file name.
        TableTooLarge => "table_too_large",
        /// Workflow #392 DA-4: `display-layout.json` breaks one of its rules: its
        /// `correction.radius_px` is above 64 (model 392 v1.2 §4.1).
        DisplayLayoutInvalid => "display_layout_invalid",
        /// Workflow #477 PC-1 (since 0.12.68; [`crate::standard_pack_catalog`]): `pack-catalog.json`
        /// is larger than 1 MiB, or one of its lists, texts, locales, words or pool ids is outside
        /// its limit (an error in the business part and the file as a whole, a warning in the
        /// display part). It replaced R-11's `ui_out_of_limits` with the file it was of.
        CatalogOutOfLimits => "catalog_out_of_limits",
        /// PC-1: `pack-catalog.json` lists a `package_id` twice or a pool twice on one side of an
        /// entry (errors), or a group id, a risk word of one package or an aspect ratio twice
        /// (warnings).
        CatalogDuplicate => "catalog_duplicate",
        /// PC-1: a pool of a package's `consumes` or `produces` is not a pool the game root's
        /// `schedule.json` declares (an error).
        CatalogPoolUndeclared => "catalog_pool_undeclared",
        /// PC-1: a package's `group` is not an id of the file's `groups` (a warning).
        CatalogGroupUnknown => "catalog_group_unknown",
        /// PC-1: a group without `title`, or a package that writes a display member without
        /// `title` or `summary` (a warning).
        CatalogTextMissing => "catalog_text_missing",
        /// Workflow #477 PC-2 fix round 1 (since 0.12.71): a group of the display file
        /// `standard-pack catalog --displays` reads has the id of a group of the catalog with
        /// another title (an error: the line adds a group and never renames one).
        CatalogGroupTitleDiffers => "catalog_group_title_differs",
        /// Workflow #477 CV-1 (since 0.12.79): a business part of a version 2 `pack-catalog.json`
        /// (or an item of the values file `standard-pack catalog --values` reads) writes a fixed
        /// value beside the realization mark, which the compiler refuses beside a rule's (an
        /// error). #503 FIXV (since 0.12.101): not beside a production of a pool whose valuation
        /// `schedule.json` declares or leaves pending, which a value stands beside.
        CatalogValueConflict => "catalog_value_conflict",
        /// CV-1: a per-rule business part of a version 2 `pack-catalog.json` (or an item of the
        /// values file) names a `rule_id` that is no rule of `schedule.json` running the entry's
        /// package (an error of the reader; the writer leaves such a part out and warns).
        CatalogRuleUnknown => "catalog_rule_unknown",
        /// CV-1: an item of the values file names a business part the catalog does not write: an
        /// entry's own part where the entry writes none, or a rule's part where the entry writes
        /// neither it nor an own part (an error).
        CatalogPartAbsent => "catalog_part_absent",
        /// Workflow #477 CV-2 (since 0.12.80): a rule of a `schedule.json` whose `requires` names
        /// `catalog_business` writes a member of its business part (`consumes`, `produces`,
        /// `limited`, `realization`, `fixed_value_origin`, `fixed_value_milli`), which belongs to
        /// its package's entry of `pack-catalog.json` (an error, at the member).
        CatalogBusinessMember => "catalog_business_member",
        /// CV-2: a game root whose `schedule.json` names `catalog_business` in `requires` holds no
        /// `pack-catalog.json` (an error of that file, the whole document).
        CatalogMissing => "catalog_missing",
        /// CV-2: a game root whose `schedule.json` names `catalog_business` in `requires` holds a
        /// `pack-catalog.json` of version 1, which carries no business part a rule can take (an
        /// error, at its `schema_version`).
        CatalogVersion1 => "catalog_version_1",
        /// Workflow #407 LOAD-1 (since 0.12.37): a target of `loading.json` or of a pack's loading
        /// copy has an id that is not `loading/<name>` or that the file declares twice, or a
        /// template target's `template` is not `loading/<file>.png`.
        LoadingTargetInvalid => "loading_target_invalid",
        /// LOAD-1: a loading page's `required` holds no template target, or a page names a target
        /// the file does not declare.
        LoadingPageInvalid => "loading_page_invalid",
        /// LOAD-1: `max_ms` is outside 1..=1800000.
        LoadingMaxInvalid => "loading_max_invalid",
        /// LOAD-1: a template `loading.json` declares is missing, cannot be read, is no PNG or is
        /// of one colour throughout.
        LoadingTemplateInvalid => "loading_template_invalid",
        /// LOAD-1: a pack that takes loading pages declares another `coordinate_space` than
        /// `loading.json`.
        LoadingCoordinateMismatch => "loading_coordinate_mismatch",
        /// LOAD-1: a pack that takes a loading page declares a page of the same id itself.
        LoadingPageCollision => "loading_page_collision",
        /// LOAD-1: a pack that takes a loading target declares a target of the same id itself.
        LoadingTargetCollision => "loading_target_collision",
        /// LOAD-1: a pack's loading copy (`resources/loading.json`, `resources/loading/`) is not
        /// the one `loading.json` makes for it, or the pack carries one with no `loading.json`.
        LoadingPackStale => "loading_pack_stale",
        /// Workflow #444 NOTICES-1 (since 0.12.58): a bundle's notices directory holds more than
        /// 64 files.
        NoticeCount => "notice_count",
        /// NOTICES-1: a file of the notices directory is empty or larger than 2 MiB.
        NoticeBytes => "notice_bytes",
        /// NOTICES-1: the files of the notices directory hold more than 8 MiB together.
        NoticeTotalBytes => "notice_total_bytes",
        /// NOTICES-1: a path lies more than two segments below the notices directory.
        NoticeDepth => "notice_depth",
        /// NOTICES-1: a path of the notices directory breaks the name rules (a segment's length,
        /// alphabet or first byte, a device name or a trailing dot, a file name's suffix), two of
        /// its paths are equal in any ASCII case, a file's path is another path's directory, two
        /// of its directories' names are equal in any ASCII case and not byte for byte
        /// (NOTICES-2), or the bundle that carries it lists a pack named `notices` in any ASCII
        /// case.
        NoticeName => "notice_name",
        /// NOTICES-1: a file of the notices directory is not strict UTF-8, or holds a control
        /// character other than TAB, LF, FF and CR.
        NoticeNotText => "notice_not_text",
        /// NOTICES-1: a bundle carries the notices directory and declares a `package` maximum
        /// below 10. Registered with the other six; NOTICES-2 is its first user.
        NoticeUndeclared => "notice_undeclared",
        /// Workflow #451 LOAD-P (since 0.12.59): a bundle zip that carries the loading templates
        /// directory `loading/` lists a pack named `loading` in any ASCII case; placed, the two
        /// would share one folder of the game root.
        LoadingPackName => "loading_pack_name",
        /// Workflow #455 G-R1 (since 0.12.60; [`crate::standard_pack_goals`]): an entry of
        /// `goals.json` has a name an earlier entry has.
        GoalNameDuplicate => "goal_name_duplicate",
        /// G-R1: an entry's `type` is none of the types of version 1 (Workflow #463 V1: the five
        /// of version 2, the four types it replaced included).
        GoalTypeUnknown => "goal_type_unknown",
        /// G-R1: an entry's `block` is not the block its type is shown with; Workflow #463 V1: or
        /// a `variable` placement's is not the placed variable's.
        GoalBlockMismatch => "goal_block_mismatch",
        /// G-R1: a `resource` entry's pool is not a pool of the composed schedule.
        GoalPoolUnknown => "goal_pool_unknown",
        /// G-R1: a `resource` entry's pool has no `valuation` with `scale` and `gap` and (#455
        /// B3-P), as a pool without a valuation, no `target_defaults` with both numbers, nor (#455
        /// SL2) `spend_line`, on which the goal is the pool's line.
        GoalPoolUnvalued => "goal_pool_unvalued",
        /// G-R1: a governed package is not a package of `bundle.json`; Workflow #463 V1: the
        /// package a governed rule runs, or one that declares a placed variable, is not.
        GoalPackageUnknown => "goal_package_unknown",
        /// G-R1, until 0.12.77: a governed package, or (fix round 1) the package a governed rule
        /// runs, provided a capability that a package of the game root marks `irreversible: true`
        /// in its control declaration's `provides[]`; Workflow #463 V1: or a placed variable was
        /// such a package's. Workflow #455 G-SLx (since 0.12.78, register §1.501): a goal entry
        /// governs such a package as any other, and nothing gives this word; it stays registered
        /// for what earlier releases printed.
        GoalGovernsIrreversible => "goal_governs_irreversible",
        /// G-R1: a `tier` entry's rule is not a rule of `schedule.json`.
        GoalRuleUnknown => "goal_rule_unknown",
        /// G-R1: a `tier` entry's rule writes no `fixed_value_milli`.
        GoalTierWithoutFixedValue => "goal_tier_without_fixed_value",
        /// G-R1: what an entry declares as its values cannot hold one (a range, a step, a count,
        /// an option written twice, a tier's scale, a table of more than 1024 keys).
        GoalRangeInvalid => "goal_range_invalid",
        /// G-R1: an entry's `default` is not a value of its declaration.
        GoalDefaultInvalid => "goal_default_invalid",
        /// G-R1: an `ordered` entry's table is no table of the game root, or a key under its
        /// `names` no key of that table. Workflow #463 V1 replaced the `ordered` entry, and
        /// nothing gave this word until Workflow #455 RR1 (since 0.12.92): a `records` entry's
        /// table is no table of the root's accepted `goal-tables.json`, at its `table`.
        GoalTableUnknown => "goal_table_unknown",
        /// G-R1: a `resource` entry's `rate` has its ceiling below its floor.
        GoalRateInvalid => "goal_rate_invalid",
        /// G-R1 fix round 1: `goals.json` is larger than 1 MiB, or one of its lists, maps, names,
        /// option values, ids, keys, locales or texts is outside its limit.
        GoalOutOfLimits => "goal_out_of_limits",
        /// G-R1 fix round 1: a bundle zip carries `goals.json` and declares a `package` maximum
        /// below 12 (Workflow #463 V1 fix round 3, since 0.12.61: below 14, the revision of
        /// version 2). Refused by the installer's `place` at `interfaces.json`, as
        /// `notice_undeclared` is.
        GoalUndeclared => "goal_undeclared",
        /// Workflow #463 V1 (since 0.12.61): a `variable` entry of `goals.json` places a name no
        /// package of the game root declares as a variable, at its `name`.
        GoalVariableUnknown => "goal_variable_unknown",
        /// Workflow #463 V1 fix round 3 (since 0.12.61): `goals.json` is version 1, which this
        /// build reads no more (it reads version 2), at its `schema_version`; the file is read no
        /// further. A version this build does not know yet is `malformed` there. Workflow #455
        /// RR1 (since 0.12.92): or version 2; the build reads version 3.
        GoalVersionRetired => "goal_version_retired",
        /// Workflow #463 V1: a variable two packages of the root declare with declarations that
        /// are not byte-identical (at each declaration), or whose name an entry of `goals.json`
        /// uses for anything but its placement (at each declaration's `name`); no variable of
        /// that name applies.
        VariableConflict => "variable_conflict",
        /// Workflow #463 V1: a variable name after the root's 96th, in registry order and then
        /// declaration order (at each declaration's `name`); it does not apply.
        VariableOutOfLimits => "variable_out_of_limits",
        /// Workflow #463 V1: an `integer` variable a package reads as the cap of a designated
        /// effect (`max_repeats` `{fact_key: "session.dispatch.parameter.<name>"}`) declares a
        /// `max` above 1000 (at that package's declaration's `max`); fix round 1: or a `min`
        /// below 0 (at its `min`), or a variable of another type is read as a cap (at its `type`:
        /// a cap is read from an `integer` variable only); it does not apply.
        VariableCapRange => "variable_cap_range",
        /// Workflow #463 V1 fix round 1, until 0.12.77: a variable a package declared that
        /// counted as able to do something irreversible by the whole game root, at the
        /// declaration; no variable of that name applied. Workflow #455 G-SLx (since 0.12.78,
        /// register §1.501): such a variable applies as any other, and nothing gives this word;
        /// it stays registered for what earlier releases printed.
        VariableIrreversibleByRoot => "variable_irreversible_by_root",
        /// Workflow #463 V1 fix round 1: a bundle zip whose packs declare `variables` declares a
        /// `package` interface maximum below 14. Refused by the installer's `place` at
        /// `interfaces.json`, as `goal_undeclared` is.
        VariableUndeclared => "variable_undeclared",
        /// Workflow #455 TK-1 (since 0.12.89): a `variable` entry of `goals.json` places a
        /// variable only a rule gives (`given_by: "rule"` in its declaration), which is no
        /// person's to set, at the entry's `name`.
        GoalVariableRuleGiven => "goal_variable_rule_given",
        /// Workflow #455 RR1 (since 0.12.92; [`crate::standard_pack_goal_tables`]):
        /// `goal-tables.json` is larger than 4 MiB, or one of its lists, maps, names, positions or
        /// counts is outside its limit (a count of 0 too), at what exceeds.
        TableOutOfLimits => "table_out_of_limits",
        /// RR1: a table of `goal-tables.json`, or a column of a table, has a name an earlier one
        /// of its list has, at the later `name`.
        TableNameDuplicate => "table_name_duplicate",
        /// RR1: a recipe, a step or a key's `own` names an item `goal-tables.json` does not
        /// declare, at the name.
        TableItemUnknown => "table_item_unknown",
        /// RR1: a step names a role (`@<role>`) that a key which takes the step does not declare
        /// in its `own`, at the step's member.
        TableRoleUnknown => "table_role_unknown",
        /// RR1: a key's `class` is no class of its table, at the `class`.
        TableClassUnknown => "table_class_unknown",
        /// RR1: a column's `read`, a sub's reading columns, a class, a key or a prerequisite name
        /// a column (a reading column of the table's progress lists, a column of the table, or a
        /// sub of a column) the table does not declare, at the name.
        TableColumnUnknown => "table_column_unknown",
        /// RR1: a ladder of fewer than two positions, with a position written twice or not of its
        /// column's width, or with a count of steps other than one fewer than its positions; a
        /// class's ladder of a column that is not `per: "class"`; a key's override of a ladder
        /// its class does not have or of a step that ladder does not have; at the member.
        TableLadderInvalid => "table_ladder_invalid",
        /// RR1: an item reaches itself through the recipes (what it is made from and what making
        /// it costs), at each such item's `recipe`.
        TableRecipeCycle => "table_recipe_cycle",
        /// RR1: a column reaches itself through its prerequisites, at each such column's
        /// `requires`.
        TableRequiresCycle => "table_requires_cycle",
        /// RR1: a prerequisite the table cannot hold: it names a column of `per: "sub"` (at its
        /// `column`), or its position (`at_least`) or its `from` is no position of the ladder it
        /// speaks of, for a class or a key that has steps in the requiring column (at it).
        TableRequiresInvalid => "table_requires_invalid",
        /// RR1: an item with a recipe names no pool (its holding is what taking it apart
        /// subtracts), at the item.
        TableRecipeWithoutPool => "table_recipe_without_pool",
        /// RR1: a progress list's `fact_key` is no key of a list reading (under
        /// `inventory.list.`, a valid fact key), at it.
        TableListKeyInvalid => "table_list_key_invalid",
        /// RR1 fix round 1: a progress list's `fact_key` is the `fact_key` of an earlier list of
        /// its table, at the later's `fact_key`.
        TableListKeyDuplicate => "table_list_key_duplicate",
        /// RR1: a reading column listed twice among a table's progress lists, or twice in one
        /// `read` or sub, at the later; fix round 1: or a progress list's `key_column` listed
        /// among its own `columns`, at it there.
        TableReadingColumnDuplicate => "table_reading_column_duplicate",
        /// RR1: an item's pool is no pool of the composed `schedule.json`, at its `pool`.
        TablePoolUnknown => "table_pool_unknown",
        /// RR1: the pool of an item without a recipe (the one a need lands on) gives a goal no
        /// step and importance, as `goal_pool_unvalued` judges a pool, at its `pool`; #455 SL2: a
        /// pool that writes `spend_line` gives none either, though a `resource` entry governs it.
        TablePoolUnvalued => "table_pool_unvalued",
        /// RR1 fix round 1: an item names a pool an earlier item of `goal-tables.json` names (a
        /// holding has one name in the file), at the later item's `pool`.
        TablePoolDuplicate => "table_pool_duplicate",
        /// RR1: a bundle zip carries `goal-tables.json` and declares a `package` maximum below
        /// 28. Refused by the installer's `place` at `interfaces.json`, as `goal_undeclared` is.
        GoalTablesUndeclared => "goal_tables_undeclared",
        /// Realtime S1 (since 0.12.181; [`crate::standard_pack_realtime`]): `realtime.json` is
        /// larger than 256 KiB, or one of its lists, numbers, ids or servers is outside its bound,
        /// at what exceeds.
        RealtimeOutOfLimits => "realtime_out_of_limits",
        /// Realtime S1: a server of `realtime.json`, a set id within its server, or a page within
        /// one list, written a second time, at the later.
        RealtimeDuplicate => "realtime_duplicate",
        /// Realtime S1: a page of `realtime.json` in both lists of one set, or in a list of an
        /// earlier set of the same server, at the later.
        RealtimeRoleConflict => "realtime_role_conflict",
        /// Realtime S1: the package a server of `realtime.json` names is listed by `bundle.json`
        /// under another server, or its control declaration names another game or server, at the
        /// entry's `package_id`.
        RealtimeIdentityMismatch => "realtime_identity_mismatch",
        /// Realtime S1: the package a server of `realtime.json` names is not `recognize_only`, at
        /// the entry's `package_id`.
        RealtimePackageIneligible => "realtime_package_ineligible",
        /// Realtime S1: a page of a set of `realtime.json` is no page of the server's package, at
        /// the page.
        RealtimePageUnknown => "realtime_page_unknown",
        /// Realtime S1: a click of `realtime.json` follows a target that is no recognition target
        /// of the server's package, at its `target_id`.
        RealtimeTargetUnknown => "realtime_target_unknown",
        /// Realtime S1: a click of `realtime.json` follows a target of the server's package that
        /// gives no box to press (a click-only, composite or value test target), at its
        /// `target_id`.
        RealtimeTargetBoxless => "realtime_target_boxless",
        /// Realtime S1: a click's box of `realtime.json` does not fit the base of the server's
        /// package: a `rect` box that does not lie within it (at the click), an `offset` box wider
        /// or higher than it or moved by its width or height or more (at its `offset`).
        RealtimeClickOutside => "realtime_click_outside",
        /// Realtime S1: a bundle zip carries `realtime.json` and declares a `package` maximum below
        /// 53. Refused by the installer's `place` at `interfaces.json`, as `goal_undeclared` is.
        RealtimeUndeclared => "realtime_undeclared",
        /// Workflow #522 C2a (since 0.12.183; [`crate::standard_pack_display_calibration`]):
        /// `display-calibration.json` is larger than 64 KiB, or its pages, a page's marks, a page
        /// or a mark is outside its bound, at what exceeds.
        DisplayCalibrationOutOfLimits => "display_calibration_out_of_limits",
        /// Workflow #522 C2a: a page of `display-calibration.json`, or a mark within one page,
        /// written a second time, at the later.
        DisplayCalibrationDuplicate => "display_calibration_duplicate",
        /// Workflow #522 C2a: a page of `display-calibration.json` is no page of `pages.json`, at
        /// the page.
        DisplayCalibrationPageUnknown => "display_calibration_page_unknown",
        /// Workflow #522 C2a: a mark of `display-calibration.json` is no recognition target of a
        /// feature package of `pages.json`, at the mark.
        DisplayCalibrationMarkUnknown => "display_calibration_mark_unknown",
        /// Workflow #522 C2a: a mark of `display-calibration.json` names a target of a feature
        /// package that is no template target, at the mark.
        DisplayCalibrationMarkNotTemplate => "display_calibration_mark_not_template",
        /// Workflow #522 C2a: a mark's template is searched at other factors than 1000 alone (its
        /// target declares `scales`), at the mark.
        DisplayCalibrationMarkScaled => "display_calibration_mark_scaled",
        /// Workflow #522 C2a: a mark's template is searched within no rectangle of the base (over
        /// the whole frame, or relative to another target), at the mark.
        DisplayCalibrationMarkUnboxed => "display_calibration_mark_unboxed",
        /// Workflow #522 C2a: a mark's rectangle does not tell where its template lies in the base
        /// on both axes, and its target declares no `display_anchor`, at the mark.
        DisplayCalibrationMarkUnplaced => "display_calibration_mark_unplaced",
        /// Workflow #522 C2a: a bundle zip carries `display-calibration.json` and declares a
        /// `package` maximum below 56. Refused by the installer's `place` at `interfaces.json`, as
        /// `goal_undeclared` is.
        DisplayCalibrationUndeclared => "display_calibration_undeclared",
        /// Since 0.12.185 ([`crate::standard_pack_unknown_screen`]): a list, a word, a target id, a
        /// position's id or a number of the member `unknown_screen` of `interrupts.json` is outside
        /// its bound, at what exceeds.
        UnknownScreenOutOfLimits => "unknown_screen_out_of_limits",
        /// A word of `unknown_screen`'s `close_words` or `choice_words` is written a second time in
        /// its list, as written (every reader) or once normalized (the tools), at the later.
        UnknownScreenWordDuplicate => "unknown_screen_word_duplicate",
        /// A word of `unknown_screen` is in both of its lists, as written (every reader) or once
        /// normalized (the tools), at the choice word.
        UnknownScreenWordConflict => "unknown_screen_word_conflict",
        /// A word of `unknown_screen` normalizes to nothing (blank, or with a control character), so
        /// no text on a screen could equal it, at the word (the tools).
        UnknownScreenWordBlank => "unknown_screen_word_blank",
        /// A word of `unknown_screen` is, once normalized, two or more of its words of either list in
        /// a row and nothing else: a text that equals it is read as that many buttons in one box, so
        /// no button of it would ever be pressed, at the word (the tools).
        UnknownScreenWordJoined => "unknown_screen_word_joined",
        /// Two of `unknown_screen`'s `positions` have the same `id`, at the later's `id`.
        UnknownScreenPositionDuplicate => "unknown_screen_position_duplicate",
        /// The box of one of `unknown_screen`'s `positions` has no size or does not lie within the
        /// base (every reader), or within the base of a feature package of `pages.json` (the
        /// tools), at the position.
        UnknownScreenPositionOutside => "unknown_screen_position_outside",
        /// A feature package of `pages.json` has no recognition target of the id
        /// `unknown_screen`'s `text_target` or one of its `icon_targets` names, at the id (the
        /// tools).
        UnknownScreenTargetUnknown => "unknown_screen_target_unknown",
        /// A feature package's target `unknown_screen`'s `text_target` names is no OCR target, at
        /// the id (the tools).
        UnknownScreenTextNotOcr => "unknown_screen_text_not_ocr",
        /// A feature package's OCR target `unknown_screen`'s `text_target` names does not read the
        /// whole frame (its region is not `full_frame`), at the id (the tools).
        UnknownScreenTextNotFullFrame => "unknown_screen_text_not_full_frame",
        /// A feature package's OCR target `unknown_screen`'s `text_target` names does not read
        /// block by block (it declares no `locate` with `blocks: "detect"`), at the id (the tools).
        UnknownScreenTextNotDetected => "unknown_screen_text_not_detected",
        /// The `line_merge` of a feature package's OCR target `unknown_screen`'s `text_target` names
        /// is a `gap_factor` above 2: two buttons side by side would be read as one box, at the id
        /// (the tools).
        UnknownScreenTextMergeWide => "unknown_screen_text_merge_wide",
        /// The `timeout_ms` of a feature package's OCR target `unknown_screen`'s `text_target` names
        /// is above 10000: a read of the whole screen holds its recognition model until it ends, and
        /// every other read by that model waits, at the id (the tools).
        UnknownScreenTextTimeoutLong => "unknown_screen_text_timeout_long",
        /// A feature package's target one of `unknown_screen`'s `icon_targets` names is no template
        /// target, at the id (the tools).
        UnknownScreenIconNotTemplate => "unknown_screen_icon_not_template",
        /// `unknown_screen`'s `max_ms` is less than one press takes from the start (its `settle_ms`,
        /// the `timeout_ms` of a feature package's target `text_target` names, its `after_press_ms`
        /// and the time a press on an iOS handset keeps for its looks and for reading what is in
        /// front), so a run there would never press, at `max_ms` (the tools).
        UnknownScreenMaxMsShort => "unknown_screen_max_ms_short",
    }
}

crate::outcome_vocabulary! {
    /// Why a prerequisite package is not bound (vocabulary `registry_problem`, Workflow #373
    /// NAV-3a, M-373 §4.3): no `standard_packs.root` is set, the root holds no root of the
    /// dependent package's game, or that game root's `bundle.json` does not list the package.
    pub enum RegistryProblem: "registry_problem" {
        RootUnset => "root_unset",
        GameRootMissing => "game_root_missing",
        NotListed => "not_listed",
    }
}

crate::outcome_vocabulary! {
    /// The part a standard-pack package plays in a run (vocabulary `navigation_role`, Workflow
    /// #373 §9.1): the feature package of `pages.json`, an edge or a recovery chain step of
    /// `navigation.json` (NAV-5), an interrupt's handler or its `then.run` package.
    pub enum NavigationRole: "navigation_role" {
        Features => "features",
        Edge => "edge",
        Chain => "chain",
        Handler => "handler",
        ThenRun => "then_run",
    }
}

crate::outcome_vocabulary! {
    /// Why a standard-pack package cannot play its part in a run (vocabulary
    /// `navigation_problem`, Workflow #373 §9.1).
    pub enum NavigationProblem: "navigation_problem" {
        /// The list names no package of the run's server.
        ServerMissing => "server_missing",
        /// The package could not be admitted; the loader's refusal is the cause.
        AdmissionFailed => "admission_failed",
        /// The package's declarations keep it from the part (its execution mode, stability
        /// termination, post-admission OCR, resource readings or a designated operation).
        RoleIneligible => "role_ineligible",
        /// Its game, server or resolution is not the run's package's.
        IdentityMismatch => "identity_mismatch",
        /// It declares a prerequisite package of its own.
        PrerequisiteDeclared => "prerequisite_declared",
        /// Its entry does not hold the page it is named for.
        EntryMismatch => "entry_mismatch",
        /// The feature package's pages are not exactly the pages of `pages.json`.
        PageSetMismatch => "page_set_mismatch",
        /// Workflow #373 NAV-5: an edge's package does not end on the edge's `to` page.
        TerminalMismatch => "terminal_mismatch",
        /// Workflow #373 NAV-5: an edge's package is an application entry package (its entry is
        /// `any`), which no edge may be.
        ApplicationEntry => "application_entry",
    }
}

crate::outcome_vocabulary! {
    /// Which navigation bound a run reached (vocabulary `navigation_limit`, Workflow #373
    /// NAV-5, M-373 §5.5): the locates or hops of one entry gate, the run's steps, or the
    /// interrupt handlings of the run.
    pub enum NavigationLimit: "navigation_limit" {
        Locates => "locates",
        Hops => "hops",
        Steps => "steps",
        Interrupts => "interrupts",
    }
}

/// One refused root file: the file, what is wrong, and where (a JSON pointer, empty for the
/// whole document).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackRootIssue {
    /// One of [`STANDARD_PACK_BUNDLE_FILE`], [`STANDARD_PACK_PAGES_FILE`],
    /// [`STANDARD_PACK_INTERRUPTS_FILE`], [`STANDARD_PACK_NAVIGATION_FILE`], (Workflow #392
    /// DA-4) [`crate::STANDARD_PACK_DISPLAY_LAYOUT_FILE`], (Workflow #477 PC-1)
    /// [`crate::STANDARD_PACK_CATALOG_FILE`], (Workflow #407 LOAD-1)
    /// [`crate::STANDARD_PACK_LOADING_FILE`] and a pack's [`crate::PACK_LOADING_FILE`], or
    /// (Workflow #455 G-R1) [`crate::STANDARD_PACK_GOALS_FILE`], or (Workflow #455 RR1)
    /// [`crate::STANDARD_PACK_GOAL_TABLES_FILE`], or (Realtime S1)
    /// [`STANDARD_PACK_REALTIME_FILE`], or (Workflow #522 C2a)
    /// [`STANDARD_PACK_DISPLAY_CALIBRATION_FILE`].
    pub file: &'static str,
    pub problem: StandardPackProblem,
    pub pointer: String,
}

impl StandardPackRootIssue {
    pub(crate) fn new(
        file: &'static str,
        problem: StandardPackProblem,
        pointer: impl Into<String>,
    ) -> Self {
        Self {
            file,
            problem,
            pointer: pointer.into(),
        }
    }
}

impl std::fmt::Display for StandardPackRootIssue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}: standard_pack_problem={} json_pointer={}",
            self.file, self.problem, self.pointer
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardPackPagesVersion {
    #[serde(rename = "actingcommand.pages.v1")]
    V1,
}

/// `pages.json` (§3.3): page identities only, and the feature packages that recognise them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackPages {
    pub schema_version: StandardPackPagesVersion,
    pub game: String,
    pub features: Vec<String>,
    pub pages: Vec<StandardPackPage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackPage {
    pub id: String,
    pub kind: StandardPackPageKind,
}

/// For people and tools; no reader treats the two kinds differently (§3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandardPackPageKind {
    Page,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardPackInterruptsVersion {
    #[serde(rename = "actingcommand.interrupts.v1")]
    V1,
}

/// `interrupts.json` (§3.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackInterrupts {
    pub schema_version: StandardPackInterruptsVersion,
    pub game: String,
    pub interrupts: Vec<StandardPackInterrupt>,
    /// Since 0.12.185 (`package` 57): what a run on its way to the home page may do on a screen no
    /// page is recognised on; absent, nothing. No run uses it in this revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_screen: Option<StandardPackUnknownScreen>,
}

/// One shared interrupt page: its handler packages (at most one per server), where the run
/// goes once one handled it, how often one run may handle it and (Workflow #411 B43) what
/// reaching that limit says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackInterrupt {
    pub page: String,
    /// Workflow #463 INT-1 (since 0.12.73): empty only beside `then: end_run`, an entry that
    /// presses nothing and acts for the runs of every server: the first meeting of its page ends
    /// the run.
    pub handlers: Vec<String>,
    pub then: InterruptThen,
    pub max_per_run: u8,
    /// Workflow #411 B43 (since 0.12.28): the cause of a run that meets the page once more
    /// than `max_per_run`; absent it is [`InterruptLimitCause::PackLogic`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_cause: Option<InterruptLimitCause>,
    /// UPD-1 (since 0.12.30): what a run that this page ends (`then: end_run`) says, a word of a
    /// closed vocabulary; only with `then: end_run` (else `interrupt_result_invalid`). Absent,
    /// the run ends with `contained_task_interrupt_escalated` as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<InterruptResult>,
}

/// UPD-1: the named result of a run a shared interrupt page ends (`result`, a closed
/// vocabulary). The data names the page; the Runtime names none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptResult {
    /// The page says the game's client must be updated before it can be played: the run ends
    /// with `contained_task_application_update_required`, and the Runtime records the instance
    /// fact `health.application.update_required` true, which holds the instance's other tasks
    /// until a `store_update` package's run succeeds there.
    ApplicationUpdateRequired,
    /// Workflow #463 INT-1 (since 0.12.73): the page says the environment took the game out of
    /// the task (a session that ended, an account signed in elsewhere, a day that rolled over),
    /// back to a screen from which the next run's entry gate goes on: the run ends with
    /// `contained_task_environment_reset`, which is rerun only.
    EnvironmentReset,
    /// #479 PERSON (since 0.12.116): the page is one only a person can deal with (a sign-in box, a
    /// confirmation the system lays over the game): the run ends with
    /// `contained_task_person_required`, and the Runtime records the instance fact
    /// [`PERSON_REQUIRED_FACT_KEY`] with the page, which holds every task of the instance until a
    /// person's resume of the instance with `person_dealt_with` lets it go (fix round 1).
    PersonRequired,
    /// MAINT-HOLD (since 0.12.153, `package` 44): the page says the game is closed for
    /// maintenance: the run ends with `contained_task_maintenance`, and the Runtime records the
    /// instance fact [`MAINTENANCE_FACT_KEY`] one higher and stops the instance's application;
    /// the instance's tasks wait for a time that grows with the count, and the next run starts the
    /// game cold.
    Maintenance,
}

/// UPD-1: the instance fact the Runtime records for [`InterruptResult::ApplicationUpdateRequired`]
/// (`contracts/instance-fact-store.md`, "Application update facts"). Only the Runtime writes it,
/// and no timeline event of a game root's `schedule.json` may invalidate it: the composer refuses
/// such an event (fix round 5).
pub const APPLICATION_UPDATE_REQUIRED_FACT_KEY: &str = "health.application.update_required";

/// #479 PERSON: the instance fact the Runtime records for [`InterruptResult::PersonRequired`]
/// (`contracts/instance-fact-store.md`, "Person required facts"): the page that waits for a person,
/// or the empty text once a person let the instance go. Only the Runtime writes it, and no timeline
/// event of a game root's `schedule.json` may invalidate it: the composer refuses such an event.
pub const PERSON_REQUIRED_FACT_KEY: &str = "health.application.person_required";

/// MAINT-HOLD: the instance fact the Runtime records for [`InterruptResult::Maintenance`]
/// (`contracts/instance-fact-store.md`, "Maintenance facts"): an integer, how many runs in a row
/// met a maintenance page on the instance (0: none since a run of its tasks succeeded). Only the
/// Runtime writes it, and no timeline event of a game root's `schedule.json` may invalidate it: the
/// composer refuses such an event.
pub const MAINTENANCE_FACT_KEY: &str = "health.application.maintenance";

/// Workflow #411 B43: what an interrupt page met once more than its `max_per_run` says
/// (`limit_cause`). The data names the cause; the Runtime names no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptLimitCause {
    /// The default: the standard pack no longer matches the game; the run ends with
    /// `contained_task_interrupt_limit_reached`, which accumulates toward a pause.
    PackLogic,
    /// The page keeps coming back because of the environment the game runs in (its network or
    /// its servers), not because of the pack; the run ends with
    /// `contained_task_interrupt_environment_limit_reached`, which is rerun only.
    Environment,
}

/// Where the run goes after a handler (§6.2): back to what it awaited, to its end with
/// `contained_task_interrupt_escalated`, or through one more package first (`{"run": [...]}`,
/// at most one per server) and then back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptThen {
    Resume,
    EndRun,
    Run(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardPackNavigationVersion {
    #[serde(rename = "actingcommand.navigation.v1")]
    V1,
}

/// Workflow #373 NAV-5: `navigation.json` (§3.5): the edges between listed pages and the
/// recovery chain, both of packages of any server (a run uses those of its own server).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackNavigation {
    pub schema_version: StandardPackNavigationVersion,
    pub game: String,
    pub edges: Vec<StandardPackEdge>,
    pub recovery_chain: Vec<String>,
}

/// One edge: run `package_id` on the page `from` to reach the page `to` (both ids of
/// `pages.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackEdge {
    pub from: String,
    pub to: String,
    pub package_id: String,
}

/// One package of a game root's bundle, as the registry holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackEntry {
    pub server: String,
    /// The package directory's name below the game root (`packs[].path` without `packs/`, the
    /// pack's `package_id`).
    pub directory: String,
}

/// The registry of one game root (§4.3): package id → package directory, from `bundle.json`,
/// and (Workflow #373 NAV-3a) server → its return-home package, the `maintenance[]` entry whose
/// `uses` holds `return_home` (at most one per server, the bundle index rule). Since 0.12.186 also
/// server → its startup package, the entry whose `uses` holds `startup`, which a run reads to tell
/// whether it is on its way to the home page (`unknown_screen` of `interrupts.json`). Workflow #526
/// standby: and server → its standby packages, the entries whose `uses` holds `standby` (any number
/// per server). Held in memory only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StandardPackRegistry {
    packs: BTreeMap<String, StandardPackEntry>,
    return_home: BTreeMap<String, String>,
    startup: BTreeMap<String, String>,
    standby: BTreeMap<String, BTreeSet<String>>,
}

/// The one bundle index version this build reads (Workflow #336 PKG-S5).
const BUNDLE_VERSION: u8 = 4;

impl StandardPackRegistry {
    /// The registry `bundle.json`'s bytes declare, for the game directory `game`: the bundle
    /// index rules (M-PKG), and its `game` equal to the directory's. Only bundle v4 is read: a
    /// v2 or v3 index is not of this version and is `malformed` (no old version is read, M-PKG
    /// §7).
    pub fn from_bundle_bytes(bytes: &[u8], game: &str) -> Result<Self, StandardPackRootIssue> {
        let file = STANDARD_PACK_BUNDLE_FILE;
        let index: BundleIndex = serde_json::from_slice(bytes)
            .map_err(|_| StandardPackRootIssue::new(file, StandardPackProblem::Malformed, ""))?;
        index.validate().map_err(|_| {
            StandardPackRootIssue::new(file, StandardPackProblem::BundleInvalid, "")
        })?;
        if index.game != game {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::GameMismatch,
                "/game",
            ));
        }
        // Workflow #373 NAV-3a: the bundle index allows one package of a use per server and only a
        // listed one.
        let used = |purpose: MaintenanceUse| -> BTreeMap<String, String> {
            index
                .maintenance()
                .iter()
                .filter(|entry| entry.uses.contains(&purpose))
                .map(|entry| (entry.server.clone(), entry.package_id.clone()))
                .collect()
        };
        let mut standby = BTreeMap::<String, BTreeSet<String>>::new();
        for entry in index.maintenance() {
            if entry.uses.contains(&MaintenanceUse::Standby) {
                standby
                    .entry(entry.server.clone())
                    .or_default()
                    .insert(entry.package_id.clone());
            }
        }
        let mut registry = Self {
            packs: BTreeMap::new(),
            return_home: used(MaintenanceUse::ReturnHome),
            startup: used(MaintenanceUse::Startup),
            standby,
        };
        for (position, pack) in index.packs.iter().enumerate() {
            // The bundle index checked that every path is `packs/<package_id>`.
            let directory = pack
                .path
                .strip_prefix(STANDARD_PACK_PATH_PREFIX)
                .filter(|directory| !directory.is_empty() && !directory.contains('/'))
                .ok_or_else(|| {
                    StandardPackRootIssue::new(
                        file,
                        StandardPackProblem::BundleInvalid,
                        format!("/packs/{position}/path"),
                    )
                })?;
            registry.packs.insert(
                pack.package_id.clone(),
                StandardPackEntry {
                    server: pack.server.clone(),
                    directory: directory.to_owned(),
                },
            );
        }
        Ok(registry)
    }

    pub fn get(&self, package_id: &str) -> Option<&StandardPackEntry> {
        self.packs.get(package_id)
    }

    /// The bundle index version the registry was read from (4, the one version read).
    pub const fn bundle_version(&self) -> u8 {
        BUNDLE_VERSION
    }

    pub fn len(&self) -> usize {
        self.packs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }

    /// Workflow #373 NAV-3a (§4.3): the return-home package of `server`, a package of the
    /// registry.
    pub fn return_home_package(&self, server: &str) -> Option<&str> {
        self.return_home.get(server).map(String::as_str)
    }

    /// Workflow #526 standby: the packages of `server` its bundle registers as standby packages
    /// ([`MaintenanceUse::Standby`]), in byte order, each a package of the registry; empty when it
    /// registers none.
    pub fn standby_packages(&self, server: &str) -> impl Iterator<Item = &str> {
        self.standby
            .get(server)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Workflow #373 NAV-3a: every server's return-home package id, by server.
    pub const fn return_home_packages(&self) -> &BTreeMap<String, String> {
        &self.return_home
    }

    /// The coordinator's rulings of 12-25 on the unknown screen, item 4 (since 0.12.186): the
    /// packages of `server` whose runs lead to the home page by the bundle's own declaration, its
    /// startup package and its return-home package, each a package of the registry.
    pub fn way_home_packages(&self, server: &str) -> BTreeSet<String> {
        [self.startup.get(server), self.return_home.get(server)]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }

    /// The registry's package ids.
    pub fn package_ids(&self) -> impl Iterator<Item = &str> {
        self.packs.keys().map(String::as_str)
    }

    /// Every (package id, server) the registry holds, the set `standard_pack_registered`
    /// compares (§4.3) with the return-home packages.
    pub fn listed(&self) -> BTreeSet<(String, String)> {
        self.packs
            .iter()
            .map(|(package_id, entry)| (package_id.clone(), entry.server.clone()))
            .collect()
    }

    /// Of `packages`, the one whose bundle server is `server`.
    pub fn for_server<'a>(&self, packages: &'a [String], server: &str) -> Option<&'a str> {
        packages
            .iter()
            .find(|package_id| {
                self.packs
                    .get(package_id.as_str())
                    .is_some_and(|entry| entry.server == server)
            })
            .map(String::as_str)
    }
}

/// `pages.json`'s bytes, decoded and checked on their own (§3.3): `game` is the game directory
/// `game` (any valid game identifier when `None`, for a repository root), 1..=8 features,
/// 1..=256 pages whose ids are 1-64 bytes of `[a-z][a-z0-9_]*` and unique.
pub fn parse_standard_pack_pages(
    bytes: &[u8],
    game: Option<&str>,
) -> Result<StandardPackPages, StandardPackRootIssue> {
    let file = STANDARD_PACK_PAGES_FILE;
    let pages: StandardPackPages = serde_json::from_slice(bytes)
        .map_err(|_| StandardPackRootIssue::new(file, StandardPackProblem::Malformed, ""))?;
    check_game(file, &pages.game, game)?;
    if pages.features.is_empty() || pages.features.len() > MAX_STANDARD_PACK_FEATURES {
        return Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::FeaturesCount,
            "/features",
        ));
    }
    if pages.pages.is_empty() || pages.pages.len() > MAX_STANDARD_PACK_PAGES {
        return Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::PagesCount,
            "/pages",
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, page) in pages.pages.iter().enumerate() {
        let pointer = format!("/pages/{index}/id");
        if !standard_pack_page_id(&page.id) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::PageIdInvalid,
                pointer,
            ));
        }
        if !seen.insert(page.id.as_str()) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::PageDuplicate,
                pointer,
            ));
        }
    }
    Ok(pages)
}

/// `interrupts.json`'s bytes, decoded and checked against `pages` (§3.6): `game` as for
/// [`parse_standard_pack_pages`], at most 32 entries, each `page` a page of `pages` and named
/// once, 1..=8 handlers, 1..=8 `then.run` packages, and `max_per_run` within 1..=8. Workflow
/// #411 B43: an optional `limit_cause` that is not `"pack_logic"` or `"environment"` is
/// `malformed`, as every member of another type is. UPD-1: an optional `result` that is not
/// `"application_update_required"` (Workflow #463 INT-1: or `"environment_reset"`; #479 PERSON: or
/// `"person_required"`; MAINT-HOLD: or `"maintenance"`) is `malformed` too, and one on an entry
/// whose `then` is not `end_run` is
/// `interrupt_result_invalid` at `/interrupts/<i>/result`. Workflow #463 INT-1 (since 0.12.73):
/// an entry whose `then` is `end_run` may name no handler (0..=8); with another `then` an empty
/// `handlers` stays `packages_count` at `/interrupts/<i>/handlers`; and `limit_cause` beside an
/// empty `handlers` is `interrupt_limit_cause_invalid` at `/interrupts/<i>/limit_cause`, as
/// `result` beside another `then` is refused: a member that cannot apply. Since 0.12.185: then the
/// optional member `unknown_screen`, held to its own rules ([`check_standard_pack_unknown_screen`]);
/// one with a member missing, unknown or of another type is `malformed`, as the rest of the file is.
pub fn parse_standard_pack_interrupts(
    bytes: &[u8],
    game: Option<&str>,
    pages: &StandardPackPages,
) -> Result<StandardPackInterrupts, StandardPackRootIssue> {
    let file = STANDARD_PACK_INTERRUPTS_FILE;
    let interrupts: StandardPackInterrupts = serde_json::from_slice(bytes)
        .map_err(|_| StandardPackRootIssue::new(file, StandardPackProblem::Malformed, ""))?;
    check_game(file, &interrupts.game, game)?;
    if interrupts.interrupts.len() > MAX_STANDARD_PACK_INTERRUPTS {
        return Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::InterruptsCount,
            "/interrupts",
        ));
    }
    let listed = pages
        .pages
        .iter()
        .map(|page| page.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    for (index, interrupt) in interrupts.interrupts.iter().enumerate() {
        let at = |member: &str| format!("/interrupts/{index}/{member}");
        if !listed.contains(interrupt.page.as_str()) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::InterruptPageUnlisted,
                at("page"),
            ));
        }
        if !seen.insert(interrupt.page.as_str()) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::InterruptDuplicate,
                at("page"),
            ));
        }
        // Workflow #463 INT-1: a page that ends the run need not be acted on first; one that is
        // resumed or run on from would be met again at once.
        let handlers_empty_refused =
            interrupt.handlers.is_empty() && interrupt.then != InterruptThen::EndRun;
        if handlers_empty_refused || interrupt.handlers.len() > MAX_INTERRUPT_PACKAGES {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::PackagesCount,
                at("handlers"),
            ));
        }
        if let InterruptThen::Run(packages) = &interrupt.then
            && (packages.is_empty() || packages.len() > MAX_INTERRUPT_PACKAGES)
        {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::PackagesCount,
                at("then/run"),
            ));
        }
        if interrupt.max_per_run == 0 || interrupt.max_per_run > MAX_INTERRUPT_HANDLINGS_PER_PAGE {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::MaxPerRunInvalid,
                at("max_per_run"),
            ));
        }
        // UPD-1: a named result is what a run the page ends says; only `end_run` ends one.
        if interrupt.result.is_some() && interrupt.then != InterruptThen::EndRun {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::InterruptResultInvalid,
                at("result"),
            ));
        }
        // Workflow #463 INT-1: without a handler the first meeting ends the run, so no meeting is
        // ever one more than `max_per_run`, and `limit_cause` has nothing to say.
        if interrupt.limit_cause.is_some() && interrupt.handlers.is_empty() {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::InterruptLimitCauseInvalid,
                at("limit_cause"),
            ));
        }
    }
    if let Some(declared) = &interrupts.unknown_screen {
        check_standard_pack_unknown_screen(declared)?;
    }
    Ok(interrupts)
}

/// Workflow #373 NAV-5: `navigation.json`'s bytes, decoded and checked against `pages` (§3.5):
/// `game` as for [`parse_standard_pack_pages`], at most 1024 edges whose `from` and `to` are
/// different pages of `pages` (never `any` or a draft's `@origin`), no two with the same `from`,
/// `to` and `package_id`, and a recovery chain of 1..=8 distinct packages.
pub fn parse_standard_pack_navigation(
    bytes: &[u8],
    game: Option<&str>,
    pages: &StandardPackPages,
) -> Result<StandardPackNavigation, StandardPackRootIssue> {
    let file = STANDARD_PACK_NAVIGATION_FILE;
    let navigation: StandardPackNavigation = serde_json::from_slice(bytes)
        .map_err(|_| StandardPackRootIssue::new(file, StandardPackProblem::Malformed, ""))?;
    check_game(file, &navigation.game, game)?;
    if navigation.edges.len() > MAX_STANDARD_PACK_EDGES {
        return Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::EdgesCount,
            "/edges",
        ));
    }
    let listed = pages
        .pages
        .iter()
        .map(|page| page.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    for (index, edge) in navigation.edges.iter().enumerate() {
        for (member, page) in [("from", &edge.from), ("to", &edge.to)] {
            let pointer = format!("/edges/{index}/{member}");
            // `any` is a word of the page id grammar, but no page: an edge starts and ends on
            // one listed page.
            if !standard_pack_page_id(page) || page == "any" {
                return Err(StandardPackRootIssue::new(
                    file,
                    StandardPackProblem::EdgePageInvalid,
                    pointer,
                ));
            }
            if !listed.contains(page.as_str()) {
                return Err(StandardPackRootIssue::new(
                    file,
                    StandardPackProblem::EdgePageUnlisted,
                    pointer,
                ));
            }
        }
        if edge.from == edge.to {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::EdgeSelfLoop,
                format!("/edges/{index}/to"),
            ));
        }
        if !seen.insert((
            edge.from.as_str(),
            edge.to.as_str(),
            edge.package_id.as_str(),
        )) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::EdgeDuplicate,
                format!("/edges/{index}"),
            ));
        }
    }
    if navigation.recovery_chain.is_empty() || navigation.recovery_chain.len() > MAX_RECOVERY_CHAIN
    {
        return Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::RecoveryChainCount,
            "/recovery_chain",
        ));
    }
    let mut chain = BTreeSet::new();
    for (index, package_id) in navigation.recovery_chain.iter().enumerate() {
        if !chain.insert(package_id.as_str()) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::RecoveryChainDuplicate,
                format!("/recovery_chain/{index}"),
            ));
        }
    }
    Ok(navigation)
}

/// Workflow #373 NAV-5 (§3.9, the Runtime reader's row): every edge's package and every
/// recovery chain package is a package of the registry. Both lists may name packages of every
/// server; a run uses those of its own.
pub fn validate_standard_pack_navigation_references(
    registry: &StandardPackRegistry,
    navigation: &StandardPackNavigation,
) -> Result<(), StandardPackRootIssue> {
    let file = STANDARD_PACK_NAVIGATION_FILE;
    let unlisted = |pointer: String| {
        StandardPackRootIssue::new(file, StandardPackProblem::PackageNotListed, pointer)
    };
    for (index, edge) in navigation.edges.iter().enumerate() {
        if registry.get(&edge.package_id).is_none() {
            return Err(unlisted(format!("/edges/{index}/package_id")));
        }
    }
    for (index, package_id) in navigation.recovery_chain.iter().enumerate() {
        if registry.get(package_id).is_none() {
            return Err(unlisted(format!("/recovery_chain/{index}")));
        }
    }
    Ok(())
}

/// The references between the root files (§3.9, the Runtime reader's row): every feature,
/// handler and `then.run` package is a package of the registry, and each list names at most
/// one package per server.
pub fn validate_standard_pack_references(
    registry: &StandardPackRegistry,
    pages: &StandardPackPages,
    interrupts: Option<&StandardPackInterrupts>,
) -> Result<(), StandardPackRootIssue> {
    check_packages(
        registry,
        STANDARD_PACK_PAGES_FILE,
        &pages.features,
        "/features",
    )?;
    for (index, interrupt) in interrupts
        .map_or(&[][..], |interrupts| interrupts.interrupts.as_slice())
        .iter()
        .enumerate()
    {
        check_packages(
            registry,
            STANDARD_PACK_INTERRUPTS_FILE,
            &interrupt.handlers,
            &format!("/interrupts/{index}/handlers"),
        )?;
        if let InterruptThen::Run(packages) = &interrupt.then {
            check_packages(
                registry,
                STANDARD_PACK_INTERRUPTS_FILE,
                packages,
                &format!("/interrupts/{index}/then/run"),
            )?;
        }
    }
    Ok(())
}

/// Workflow #373 NAV-T (§3.9): the bytes of one game root's files, each `None` when the root
/// does not hold it.
#[derive(Debug, Clone, Copy, Default)]
pub struct StandardPackRootBytes<'a> {
    pub bundle: Option<&'a [u8]>,
    pub pages: Option<&'a [u8]>,
    pub interrupts: Option<&'a [u8]>,
    pub navigation: Option<&'a [u8]>,
    /// Workflow #357 DB-1 (M-357a v1.1 §2.1): whether the root holds the `tables/` directory,
    /// which makes a directory a game root as the root files do. The tables themselves are read
    /// on their own ([`crate::read_standard_pack_tables`]).
    pub tables: bool,
    /// Workflow #392 DA-4 (model 392 v1.2 §4.1): `display-layout.json`.
    pub display_layout: Option<&'a [u8]>,
}

/// One game root as every reader reads it (§3.9): its registry and the root files it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackRoot {
    pub registry: StandardPackRegistry,
    pub pages: Option<StandardPackPages>,
    pub interrupts: Option<StandardPackInterrupts>,
    pub navigation: Option<StandardPackNavigation>,
    /// Workflow #392 DA-4: the game's display declaration, when the root holds one.
    pub display_layout: Option<StandardPackDisplayLayout>,
}

/// Workflow #373 NAV-T (§3.9, "one check, three readers"): the structure check of one game root
/// that the Runtime's root reader, check-config, `package bundle` and `actinglab standard-pack
/// check` all run, for the game directory `game`. `None` when the root holds none of the files;
/// `pages.json`, `interrupts.json`, `navigation.json`, (Workflow #392 DA-4)
/// `display-layout.json` or (Workflow #357 DB-1) a `tables/` directory without `bundle.json` is
/// `bundle_missing`, and `interrupts.json` or `navigation.json` without `pages.json` is
/// `pages_missing` (`display-layout.json` needs no `pages.json`). Each file is checked as its own
/// parser checks it, and every package the page list, the interrupts and the navigation data name
/// is a package of the registry.
pub fn read_standard_pack_root(
    files: StandardPackRootBytes<'_>,
    game: &str,
) -> Result<Option<StandardPackRoot>, StandardPackRootIssue> {
    let Some(bundle) = files.bundle else {
        if files.pages.is_none()
            && files.interrupts.is_none()
            && files.navigation.is_none()
            && files.display_layout.is_none()
            && !files.tables
        {
            return Ok(None);
        }
        return Err(StandardPackRootIssue::new(
            STANDARD_PACK_BUNDLE_FILE,
            StandardPackProblem::BundleMissing,
            "",
        ));
    };
    let registry = StandardPackRegistry::from_bundle_bytes(bundle, game)?;
    let pages = files
        .pages
        .map(|bytes| parse_standard_pack_pages(bytes, Some(game)))
        .transpose()?;
    let pages_missing = |file: &'static str| {
        StandardPackRootIssue::new(file, StandardPackProblem::PagesMissing, "")
    };
    let interrupts = match (files.interrupts, &pages) {
        (None, _) => None,
        (Some(_), None) => return Err(pages_missing(STANDARD_PACK_INTERRUPTS_FILE)),
        (Some(bytes), Some(pages)) => {
            Some(parse_standard_pack_interrupts(bytes, Some(game), pages)?)
        }
    };
    let navigation = match (files.navigation, &pages) {
        (None, _) => None,
        (Some(_), None) => return Err(pages_missing(STANDARD_PACK_NAVIGATION_FILE)),
        (Some(bytes), Some(pages)) => {
            Some(parse_standard_pack_navigation(bytes, Some(game), pages)?)
        }
    };
    if let Some(pages) = &pages {
        validate_standard_pack_references(&registry, pages, interrupts.as_ref())?;
    }
    if let Some(navigation) = &navigation {
        validate_standard_pack_navigation_references(&registry, navigation)?;
    }
    // Workflow #392 DA-4: the display declaration names no page and no package.
    let display_layout = files
        .display_layout
        .map(|bytes| parse_standard_pack_display_layout(bytes, Some(game)))
        .transpose()?;
    Ok(Some(StandardPackRoot {
        registry,
        pages,
        interrupts,
        navigation,
        display_layout,
    }))
}

fn check_packages(
    registry: &StandardPackRegistry,
    file: &'static str,
    packages: &[String],
    pointer: &str,
) -> Result<(), StandardPackRootIssue> {
    let mut servers = BTreeSet::new();
    for (index, package_id) in packages.iter().enumerate() {
        let at = format!("{pointer}/{index}");
        let Some(entry) = registry.get(package_id) else {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::PackageNotListed,
                at,
            ));
        };
        if !servers.insert(entry.server.as_str()) {
            return Err(StandardPackRootIssue::new(
                file,
                StandardPackProblem::ServerDuplicate,
                at,
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_game(
    file: &'static str,
    declared: &str,
    directory: Option<&str>,
) -> Result<(), StandardPackRootIssue> {
    let valid = match directory {
        Some(directory) => declared == directory,
        None => crate::package::bundle_identifier(declared),
    };
    if valid {
        Ok(())
    } else {
        Err(StandardPackRootIssue::new(
            file,
            StandardPackProblem::GameMismatch,
            "/game",
        ))
    }
}

/// A game-level page id (§3.3): 1-64 bytes, `^[a-z][a-z0-9_]*$`.
pub fn standard_pack_page_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    id.len() <= MAX_STANDARD_PACK_PAGE_ID_BYTES
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Workflow #464 P3 (register §1.375, its second merge of main): the rule of the installer's
/// `place` at the edge, held here so that `place` and the readiness item I2 call one rule. An
/// installer whose own `package` range is `own` places a bundle whose `interfaces.json` declares
/// the range `declared` when the bundle's maximum lies within the installer's range,
/// `own[0] <= declared[1] <= own[1]` (`place` refuses it `interface_edge` otherwise); then what
/// the bundle carries asks its revision of that maximum ([`BundleRevisionNeed`]).
pub const fn package_edge_holds(own: [u64; 2], declared: [u64; 2]) -> bool {
    own[0] <= declared[1] && declared[1] <= own[1]
}

/// Workflow #464 P3: what a bundle carries that a `package` revision brought, and so asks of the
/// `package` maximum (`package[1]`) its `interfaces.json` declares, by the rule of the installer's
/// `place` at the edge: a bundle zip that carries one and declares less is refused before anything
/// is held or written (`pack_invalid` caused by `standard_pack_root_invalid` with
/// [`Self::problem`] at `interfaces.json`, the pointer empty), checked by `place` in this order;
/// the readiness item I2 judges a game root by the same rule. A select step (`package` 13,
/// Workflow #463 K1) asks nothing here: a bundle with one that declares less is placed, and the
/// Runtime refuses every run of that package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleRevisionNeed {
    /// The notices directory `notices/` (Workflow #444 NOTICES-2): revision 10,
    /// `notice_undeclared`.
    Notices,
    /// `goals.json` (Workflow #455 G-R1; version 2 since Workflow #463 V1 fix round 3; version 3,
    /// the version this build reads, since Workflow #455 RR1): revision 28, `goal_undeclared`.
    Goals,
    /// Workflow #455 RR1: `goal-tables.json`: revision 28, `goal_tables_undeclared`.
    GoalTables,
    /// A pack whose control declaration declares variables (Workflow #463 V1 fix round 1;
    /// [`control_declares_variables`]): revision 14, `variable_undeclared`.
    Variables,
    /// Realtime S1: `realtime.json`: revision 53, `realtime_undeclared`.
    Realtime,
    /// Workflow #522 C2a: `display-calibration.json`: revision 56,
    /// `display_calibration_undeclared`.
    DisplayCalibration,
}

impl BundleRevisionNeed {
    /// The `package` revision that brought what it names: [`crate::NOTICES_PACKAGE_REVISION`],
    /// [`crate::GOALS_PACKAGE_REVISION`], [`crate::GOAL_TABLES_PACKAGE_REVISION`],
    /// [`crate::VARIABLES_PACKAGE_REVISION`], (Realtime S1)
    /// [`crate::REALTIME_PACKAGE_REVISION`] or (Workflow #522 C2a)
    /// [`crate::DISPLAY_CALIBRATION_PACKAGE_REVISION`].
    pub const fn revision(self) -> u64 {
        match self {
            Self::Notices => crate::NOTICES_PACKAGE_REVISION,
            Self::Goals => crate::GOALS_PACKAGE_REVISION,
            Self::GoalTables => crate::GOAL_TABLES_PACKAGE_REVISION,
            Self::Variables => crate::VARIABLES_PACKAGE_REVISION,
            Self::Realtime => crate::REALTIME_PACKAGE_REVISION,
            Self::DisplayCalibration => crate::DISPLAY_CALIBRATION_PACKAGE_REVISION,
        }
    }

    /// The problem of a bundle that carries it and declares less.
    pub const fn problem(self) -> StandardPackProblem {
        match self {
            Self::Notices => StandardPackProblem::NoticeUndeclared,
            Self::Goals => StandardPackProblem::GoalUndeclared,
            Self::GoalTables => StandardPackProblem::GoalTablesUndeclared,
            Self::Variables => StandardPackProblem::VariableUndeclared,
            Self::Realtime => StandardPackProblem::RealtimeUndeclared,
            Self::DisplayCalibration => StandardPackProblem::DisplayCalibrationUndeclared,
        }
    }

    /// Whether a bundle whose `interfaces.json` declares the `package` range `declared` declares
    /// it: its maximum is [`Self::revision`] at least.
    pub const fn declared_by(self, declared: [u64; 2]) -> bool {
        declared[1] >= self.revision()
    }
}

/// Workflow #464 P3 (Workflow #463 V1 fix round 1's reading at the edge): whether a pack's
/// control declaration, its bytes `control` (a UTF-8 byte order mark allowed), declares variables
/// as the installer's `place` reads it: a JSON object with the top-level member `variables`. Only
/// the member's presence is read; what the variables declare, and a control declaration that is no
/// JSON object, are admission's.
pub fn control_declares_variables(control: &[u8]) -> bool {
    let bytes = control.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(control);
    serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .is_some_and(|document| document.get("variables").is_some())
}

#[cfg(test)]
mod tests {
    //! Workflow #373 NAV-6, test row N6-1 (model M-373 v1.1 §3.3, §3.6, §3.9, §3.10): the
    //! root files of a synthetic `neutral` game are read when they keep the rules, and each
    //! violation is refused with its own `standard_pack_problem` at its JSON pointer.

    use super::*;
    use serde_json::{Value, json};

    const GAME: &str = "neutral";

    /// A bundle index v4 of `packs` (package id, server).
    fn bundle(game: &str, packs: &[(&str, &str)]) -> Value {
        json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": game,
            "packs": packs
                .iter()
                .map(|(package_id, server)| json!({
                    "package_id": package_id,
                    "server": server,
                    "entry_task_id": "task",
                    "path": format!("packs/{package_id}"),
                    "file_count": 3,
                    "byte_count": 64
                }))
                .collect::<Vec<_>>()
        })
    }

    fn registry() -> StandardPackRegistry {
        StandardPackRegistry::from_bundle_bytes(
            &bytes(&bundle(
                GAME,
                &[
                    ("neutral.test.features", "test"),
                    ("neutral.test.close_notice", "test"),
                    ("neutral.test.close_notice_other", "other"),
                    ("neutral.test.cleanup", "test"),
                ],
            )),
            GAME,
        )
        .expect("a valid bundle")
    }

    fn pages() -> Value {
        json!({
            "schema_version": "actingcommand.pages.v1",
            "game": GAME,
            "features": ["neutral.test.features"],
            "pages": [
                {"id": "home", "kind": "page"},
                {"id": "notice", "kind": "overlay"},
                {"id": "alert", "kind": "overlay"}
            ]
        })
    }

    fn interrupts() -> Value {
        json!({
            "schema_version": "actingcommand.interrupts.v1",
            "game": GAME,
            "interrupts": [
                {"page": "notice", "handlers": ["neutral.test.close_notice", "neutral.test.close_notice_other"],
                 "then": "resume", "max_per_run": 3},
                {"page": "alert", "handlers": ["neutral.test.close_notice"],
                 "then": {"run": ["neutral.test.cleanup"]}, "max_per_run": 1},
                {"page": "home", "handlers": ["neutral.test.close_notice"],
                 "then": "end_run", "max_per_run": 8}
            ]
        })
    }

    fn bytes(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).expect("fixture JSON")
    }

    fn issue(
        file: &'static str,
        problem: StandardPackProblem,
        pointer: &str,
    ) -> StandardPackRootIssue {
        StandardPackRootIssue {
            file,
            problem,
            pointer: pointer.to_owned(),
        }
    }

    fn read_pages(value: &Value) -> Result<StandardPackPages, StandardPackRootIssue> {
        parse_standard_pack_pages(&bytes(value), Some(GAME))
    }

    fn read_interrupts(value: &Value) -> Result<StandardPackInterrupts, StandardPackRootIssue> {
        let pages = read_pages(&pages()).expect("the page list");
        parse_standard_pack_interrupts(&bytes(value), Some(GAME), &pages)
    }

    fn pages_with(member: &str, value: Value) -> Value {
        let mut pages = pages();
        pages[member] = value;
        pages
    }

    fn interrupt_with(member: &str, value: Value) -> Value {
        let mut interrupts = interrupts();
        interrupts["interrupts"][0][member] = value;
        interrupts
    }

    #[test]
    fn n6_1_valid_root_files_are_read() {
        let registry = registry();
        assert_eq!(registry.len(), 4);
        assert_eq!(registry.bundle_version(), 4);
        let features = registry
            .get("neutral.test.features")
            .expect("a listed pack");
        assert_eq!(features.server, "test");
        assert_eq!(features.directory, "neutral.test.features");
        assert_eq!(
            registry.for_server(
                &[
                    "neutral.test.close_notice_other".to_owned(),
                    "neutral.test.close_notice".to_owned()
                ],
                "test"
            ),
            Some("neutral.test.close_notice")
        );
        let pages = read_pages(&pages()).expect("a valid page list");
        assert_eq!(pages.pages.len(), 3);
        assert_eq!(pages.pages[1].kind, StandardPackPageKind::Overlay);
        let interrupts = read_interrupts(&interrupts()).expect("valid interrupts");
        assert_eq!(
            interrupts
                .interrupts
                .iter()
                .map(|interrupt| interrupt.then.clone())
                .collect::<Vec<_>>(),
            [
                InterruptThen::Resume,
                InterruptThen::Run(vec!["neutral.test.cleanup".to_owned()]),
                InterruptThen::EndRun
            ]
        );
        validate_standard_pack_references(&registry, &pages, Some(&interrupts))
            .expect("every named package is listed, one per server");
        // A repository root's page list names its game itself.
        parse_standard_pack_pages(&bytes(&pages_with("game", json!("neutral"))), None)
            .expect("a page list read without its directory");
    }

    /// Workflow #411 B43: an interrupt may declare `limit_cause`; absent it is none and the
    /// entry serializes as before, `"environment"` and `"pack_logic"` are read, and any other
    /// value or type is `malformed` (the static check the Runtime, `package bundle` and
    /// `standard-pack check` share).
    #[test]
    fn b43_an_interrupt_s_limit_cause_is_read_and_a_wrong_type_is_refused() {
        let absent = read_interrupts(&interrupts()).expect("interrupts without the member");
        assert!(
            absent
                .interrupts
                .iter()
                .all(|interrupt| interrupt.limit_cause.is_none())
        );
        let serialized = serde_json::to_value(&absent.interrupts[0]).expect("an interrupt");
        assert!(
            serialized.get("limit_cause").is_none(),
            "an absent cause serializes as before: {serialized}"
        );
        for (value, expected) in [
            ("environment", InterruptLimitCause::Environment),
            ("pack_logic", InterruptLimitCause::PackLogic),
        ] {
            let read = read_interrupts(&interrupt_with("limit_cause", json!(value)))
                .unwrap_or_else(|issue| panic!("limit_cause {value}: {issue}"));
            assert_eq!(read.interrupts[0].limit_cause, Some(expected), "{value}");
            assert_eq!(read.interrupts[1].limit_cause, None, "{value}");
            assert_eq!(
                serde_json::to_value(&read.interrupts[0]).expect("an interrupt")["limit_cause"],
                json!(value)
            );
        }
        for (case, value) in [
            ("a boolean", json!(true)),
            ("a number", json!(1)),
            ("a list", json!(["environment"])),
            ("an unknown cause", json!("network")),
        ] {
            assert_eq!(
                read_interrupts(&interrupt_with("limit_cause", value)).map(|_| ()),
                Err(issue(
                    STANDARD_PACK_INTERRUPTS_FILE,
                    StandardPackProblem::Malformed,
                    ""
                )),
                "{case}"
            );
        }
    }

    /// UPD-1 A10 (the shared static check of the Runtime, `package bundle` and `standard-pack
    /// check`): an entry may declare `result: "application_update_required"` with
    /// `then: "end_run"`; absent, the entry serializes as before; on an entry whose `then` is
    /// `resume` or `{"run": [...]}` it is `interrupt_result_invalid` at
    /// `/interrupts/<i>/result`; any other value or type is `malformed`.
    #[test]
    fn upd1_a10_an_interrupt_s_result_is_read_only_with_end_run() {
        let absent = read_interrupts(&interrupts()).expect("interrupts without the member");
        assert!(
            absent
                .interrupts
                .iter()
                .all(|interrupt| interrupt.result.is_none())
        );
        let serialized = serde_json::to_value(&absent.interrupts[2]).expect("an interrupt");
        assert!(
            serialized.get("result").is_none(),
            "an absent result serializes as before: {serialized}"
        );
        // The third entry is `end_run`.
        let mut named = interrupts();
        named["interrupts"][2]["result"] = json!("application_update_required");
        let read = read_interrupts(&named).expect("a named result on end_run");
        assert_eq!(
            read.interrupts[2].result,
            Some(InterruptResult::ApplicationUpdateRequired)
        );
        assert_eq!(
            serde_json::to_value(&read.interrupts[2]).expect("an interrupt")["result"],
            json!("application_update_required")
        );
        // The first entry is `resume`, the second `{"run": [...]}`.
        for index in [0_usize, 1] {
            let mut misplaced = interrupts();
            misplaced["interrupts"][index]["result"] = json!("application_update_required");
            assert_eq!(
                read_interrupts(&misplaced).map(|_| ()),
                Err(issue(
                    STANDARD_PACK_INTERRUPTS_FILE,
                    StandardPackProblem::InterruptResultInvalid,
                    &format!("/interrupts/{index}/result")
                )),
                "entry {index}"
            );
        }
        for (case, value) in [
            ("a boolean", json!(true)),
            ("a number", json!(1)),
            ("an unknown result", json!("update_required")),
        ] {
            let mut wrong = interrupts();
            wrong["interrupts"][2]["result"] = value;
            assert_eq!(
                read_interrupts(&wrong).map(|_| ()),
                Err(issue(
                    STANDARD_PACK_INTERRUPTS_FILE,
                    StandardPackProblem::Malformed,
                    ""
                )),
                "{case}"
            );
        }
    }

    /// MAINT-HOLD test 9 (the shared static check of the Runtime, `package bundle` and
    /// `standard-pack check`): an entry may declare `result: "maintenance"` with `then: "end_run"`,
    /// with a handler or none, and it serializes back as written; on an entry whose `then` is
    /// `resume` or `{"run": [...]}` it is `interrupt_result_invalid` at `/interrupts/<i>/result`.
    #[test]
    fn maint_hold_an_interrupt_s_result_maintenance_is_read_only_with_end_run() {
        let mut named = interrupts();
        named["interrupts"][2]["result"] = json!("maintenance");
        let read = read_interrupts(&named).expect("the word on end_run");
        assert_eq!(
            read.interrupts[2].result,
            Some(InterruptResult::Maintenance)
        );
        assert_eq!(
            serde_json::to_value(&read.interrupts[2]).expect("an interrupt")["result"],
            json!("maintenance")
        );
        let mut bare = named.clone();
        bare["interrupts"][2]["handlers"] = json!([]);
        assert_eq!(
            read_interrupts(&bare)
                .expect("the word on end_run with no handler")
                .interrupts[2]
                .result,
            Some(InterruptResult::Maintenance)
        );
        for index in [0_usize, 1] {
            let mut misplaced = interrupts();
            misplaced["interrupts"][index]["result"] = json!("maintenance");
            assert_eq!(
                read_interrupts(&misplaced).map(|_| ()),
                Err(issue(
                    STANDARD_PACK_INTERRUPTS_FILE,
                    StandardPackProblem::InterruptResultInvalid,
                    &format!("/interrupts/{index}/result")
                )),
                "entry {index}"
            );
        }
        assert_eq!(MAINTENANCE_FACT_KEY, "health.application.maintenance");
    }

    #[test]
    fn n6_1_each_root_file_violation_is_its_problem_at_its_pointer() {
        use StandardPackProblem as Problem;
        let bundle_file = STANDARD_PACK_BUNDLE_FILE;
        let read_bundle = |value: &Value| {
            StandardPackRegistry::from_bundle_bytes(&bytes(value), GAME).map(|_| ())
        };
        let mut unknown = bundle(GAME, &[("neutral.test.features", "test")]);
        unknown["extra"] = json!(true);
        for (case, value, expected) in [
            (
                "bundle unknown member",
                unknown,
                issue(bundle_file, Problem::Malformed, ""),
            ),
            (
                "bundle without packs",
                bundle(GAME, &[]),
                issue(bundle_file, Problem::BundleInvalid, ""),
            ),
            (
                "bundle of another game",
                bundle("other", &[("neutral.test.features", "test")]),
                issue(bundle_file, Problem::GameMismatch, "/game"),
            ),
        ] {
            assert_eq!(read_bundle(&value), Err(expected), "{case}");
        }
        assert_eq!(
            StandardPackRegistry::from_bundle_bytes(b"{", GAME).map(|_| ()),
            Err(issue(bundle_file, Problem::Malformed, "")),
            "bundle not JSON"
        );

        let pages_file = STANDARD_PACK_PAGES_FILE;
        let many_pages = (0..=MAX_STANDARD_PACK_PAGES)
            .map(|index| json!({"id": format!("p{index}"), "kind": "page"}))
            .collect::<Vec<_>>();
        let mut unknown = pages();
        unknown["looks_like"] = json!("prose");
        let page = |id: &str| json!([{"id": id, "kind": "page"}]);
        for (case, value, expected) in [
            (
                "pages unknown member",
                unknown,
                issue(pages_file, Problem::Malformed, ""),
            ),
            (
                "pages of another version",
                pages_with("schema_version", json!("actingcommand.pages.v2")),
                issue(pages_file, Problem::Malformed, ""),
            ),
            (
                "pages of another kind",
                pages_with("pages", json!([{"id": "home", "kind": "dialog"}])),
                issue(pages_file, Problem::Malformed, ""),
            ),
            (
                "pages of another game",
                pages_with("game", json!("other")),
                issue(pages_file, Problem::GameMismatch, "/game"),
            ),
            (
                "no feature package",
                pages_with("features", json!([])),
                issue(pages_file, Problem::FeaturesCount, "/features"),
            ),
            (
                "nine feature packages",
                pages_with(
                    "features",
                    json!(
                        (0..=MAX_STANDARD_PACK_FEATURES)
                            .map(|index| format!("neutral.test.features{index}"))
                            .collect::<Vec<_>>()
                    ),
                ),
                issue(pages_file, Problem::FeaturesCount, "/features"),
            ),
            (
                "no page",
                pages_with("pages", json!([])),
                issue(pages_file, Problem::PagesCount, "/pages"),
            ),
            (
                "257 pages",
                pages_with("pages", json!(many_pages)),
                issue(pages_file, Problem::PagesCount, "/pages"),
            ),
            (
                "an upper-case page id",
                pages_with("pages", page("Home")),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "a page id starting with a digit",
                pages_with("pages", page("1home")),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "a page id with a dash",
                pages_with("pages", page("home-x")),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "a game-prefixed page id",
                pages_with("pages", page("neutral/home")),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "an empty page id",
                pages_with("pages", page("")),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "a 65-byte page id",
                pages_with("pages", page(&"a".repeat(65))),
                issue(pages_file, Problem::PageIdInvalid, "/pages/0/id"),
            ),
            (
                "a page listed twice",
                pages_with(
                    "pages",
                    json!([{"id": "home", "kind": "page"}, {"id": "home", "kind": "overlay"}]),
                ),
                issue(pages_file, Problem::PageDuplicate, "/pages/1/id"),
            ),
        ] {
            assert_eq!(read_pages(&value).map(|_| ()), Err(expected), "{case}");
        }

        let interrupts_file = STANDARD_PACK_INTERRUPTS_FILE;
        let mut duplicate = interrupts();
        duplicate["interrupts"][1]["page"] = json!("notice");
        let mut unknown = interrupts();
        unknown["interrupts"][0]["popups"] = json!([]);
        let mut other_game = interrupts();
        other_game["game"] = json!("other");
        let many = pages_with(
            "pages",
            json!(
                (0..=MAX_STANDARD_PACK_INTERRUPTS)
                    .map(|index| json!({"id": format!("p{index}"), "kind": "overlay"}))
                    .collect::<Vec<_>>()
            ),
        );
        let many = read_pages(&many).expect("33 pages");
        let mut too_many = interrupts();
        too_many["interrupts"] = json!(
            (0..=MAX_STANDARD_PACK_INTERRUPTS)
                .map(|index| json!({"page": format!("p{index}"),
                                    "handlers": ["neutral.test.close_notice"],
                                    "then": "resume", "max_per_run": 1}))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            parse_standard_pack_interrupts(&bytes(&too_many), Some(GAME), &many).map(|_| ()),
            Err(issue(
                interrupts_file,
                Problem::InterruptsCount,
                "/interrupts"
            )),
            "33 interrupts"
        );
        for (case, value, expected) in [
            (
                "interrupts unknown member",
                unknown,
                issue(interrupts_file, Problem::Malformed, ""),
            ),
            (
                "an unknown then",
                interrupt_with("then", json!("skip")),
                issue(interrupts_file, Problem::Malformed, ""),
            ),
            (
                "interrupts of another game",
                other_game,
                issue(interrupts_file, Problem::GameMismatch, "/game"),
            ),
            (
                "an unlisted page",
                interrupt_with("page", json!("shop")),
                issue(
                    interrupts_file,
                    Problem::InterruptPageUnlisted,
                    "/interrupts/0/page",
                ),
            ),
            (
                "a page named twice",
                duplicate,
                issue(
                    interrupts_file,
                    Problem::InterruptDuplicate,
                    "/interrupts/1/page",
                ),
            ),
            (
                "no handler",
                interrupt_with("handlers", json!([])),
                issue(
                    interrupts_file,
                    Problem::PackagesCount,
                    "/interrupts/0/handlers",
                ),
            ),
            (
                "nine handlers",
                interrupt_with(
                    "handlers",
                    json!(
                        (0..=MAX_INTERRUPT_PACKAGES)
                            .map(|index| format!("neutral.test.handler{index}"))
                            .collect::<Vec<_>>()
                    ),
                ),
                issue(
                    interrupts_file,
                    Problem::PackagesCount,
                    "/interrupts/0/handlers",
                ),
            ),
            (
                "an empty then.run",
                interrupt_with("then", json!({"run": []})),
                issue(
                    interrupts_file,
                    Problem::PackagesCount,
                    "/interrupts/0/then/run",
                ),
            ),
            (
                "max_per_run 0",
                interrupt_with("max_per_run", json!(0)),
                issue(
                    interrupts_file,
                    Problem::MaxPerRunInvalid,
                    "/interrupts/0/max_per_run",
                ),
            ),
            (
                "max_per_run 9",
                interrupt_with("max_per_run", json!(9)),
                issue(
                    interrupts_file,
                    Problem::MaxPerRunInvalid,
                    "/interrupts/0/max_per_run",
                ),
            ),
        ] {
            assert_eq!(read_interrupts(&value).map(|_| ()), Err(expected), "{case}");
        }

        let registry = registry();
        let pages = read_pages(&pages()).expect("the page list");
        let interrupts = read_interrupts(&interrupts()).expect("the interrupts");
        let references = |pages: &StandardPackPages, interrupts: &StandardPackInterrupts| {
            validate_standard_pack_references(&registry, pages, Some(interrupts))
        };
        let mut unlisted_feature = pages.clone();
        unlisted_feature.features = vec!["neutral.test.missing".to_owned()];
        let mut same_server_features = pages.clone();
        same_server_features.features = vec![
            "neutral.test.features".to_owned(),
            "neutral.test.cleanup".to_owned(),
        ];
        let mut unlisted_handler = interrupts.clone();
        unlisted_handler.interrupts[0].handlers = vec!["neutral.test.missing".to_owned()];
        let mut same_server_handlers = interrupts.clone();
        same_server_handlers.interrupts[0].handlers = vec![
            "neutral.test.close_notice".to_owned(),
            "neutral.test.cleanup".to_owned(),
        ];
        let mut unlisted_run = interrupts.clone();
        unlisted_run.interrupts[1].then =
            InterruptThen::Run(vec!["neutral.test.missing".to_owned()]);
        for (case, result, expected) in [
            (
                "an unlisted feature package",
                references(&unlisted_feature, &interrupts),
                issue(pages_file, Problem::PackageNotListed, "/features/0"),
            ),
            (
                "two feature packages of one server",
                references(&same_server_features, &interrupts),
                issue(pages_file, Problem::ServerDuplicate, "/features/1"),
            ),
            (
                "an unlisted handler",
                references(&pages, &unlisted_handler),
                issue(
                    interrupts_file,
                    Problem::PackageNotListed,
                    "/interrupts/0/handlers/0",
                ),
            ),
            (
                "two handlers of one server",
                references(&pages, &same_server_handlers),
                issue(
                    interrupts_file,
                    Problem::ServerDuplicate,
                    "/interrupts/0/handlers/1",
                ),
            ),
            (
                "an unlisted then.run package",
                references(&pages, &unlisted_run),
                issue(
                    interrupts_file,
                    Problem::PackageNotListed,
                    "/interrupts/1/then/run/0",
                ),
            ),
        ] {
            assert_eq!(result, Err(expected), "{case}");
        }
    }
}

#[cfg(test)]
mod navigation_tests {
    // Workflow #373 NAV-5, test row N5-1 (model M-373 v1.1 §3.5, §3.9, §3.10): `navigation.json`
    // of a synthetic `neutral` game is read when it keeps the rules, and each violation is
    // refused with its own `standard_pack_problem` at its JSON pointer: an edge naming an
    // unknown page, an edge whose `from` is its `to`, a repeated edge, `any` or a draft's
    // `@origin` as a page, a package the bundle does not list, an empty or a nine-step chain.

    use super::*;
    use serde_json::{Value, json};

    const GAME: &str = "neutral";

    fn bytes(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).expect("fixture JSON")
    }

    fn pages() -> StandardPackPages {
        parse_standard_pack_pages(
            &bytes(&json!({
                "schema_version": "actingcommand.pages.v1",
                "game": GAME,
                "features": ["neutral.test.features"],
                "pages": [
                    {"id": "home", "kind": "page"},
                    {"id": "shop", "kind": "page"},
                    {"id": "menu", "kind": "overlay"}
                ]
            })),
            Some(GAME),
        )
        .expect("the page list")
    }

    fn registry() -> StandardPackRegistry {
        let packs = [
            ("neutral.test.features", "test"),
            ("neutral.test.home_to_shop", "test"),
            ("neutral.test.shop_to_home", "test"),
            ("neutral.test.home_to_shop_other", "other"),
            ("neutral.test.return_home", "test"),
            ("neutral.test.restart", "test"),
        ];
        StandardPackRegistry::from_bundle_bytes(
            &bytes(&json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": GAME,
                "packs": packs
                    .iter()
                    .map(|(package_id, server)| json!({
                        "package_id": package_id,
                        "server": server,
                        "entry_task_id": "task",
                        "path": format!("packs/{package_id}"),
                        "file_count": 3,
                        "byte_count": 64
                    }))
                    .collect::<Vec<_>>()
            })),
            GAME,
        )
        .expect("a valid bundle")
    }

    fn navigation() -> Value {
        json!({
            "schema_version": "actingcommand.navigation.v1",
            "game": GAME,
            "edges": [
                {"from": "home", "to": "shop", "package_id": "neutral.test.home_to_shop"},
                {"from": "shop", "to": "home", "package_id": "neutral.test.shop_to_home"},
                {"from": "home", "to": "shop", "package_id": "neutral.test.home_to_shop_other"}
            ],
            "recovery_chain": ["neutral.test.return_home", "neutral.test.restart"]
        })
    }

    fn read(value: &Value) -> Result<StandardPackNavigation, StandardPackRootIssue> {
        parse_standard_pack_navigation(&bytes(value), Some(GAME), &pages())
    }

    fn issue(problem: StandardPackProblem, pointer: &str) -> StandardPackRootIssue {
        StandardPackRootIssue {
            file: STANDARD_PACK_NAVIGATION_FILE,
            problem,
            pointer: pointer.to_owned(),
        }
    }

    fn edge_with(member: &str, value: Value) -> Value {
        let mut navigation = navigation();
        navigation["edges"][0][member] = value;
        navigation
    }

    #[test]
    fn n5_1_a_valid_navigation_file_is_read_with_every_server_s_edges() {
        let navigation = read(&navigation()).expect("a valid navigation file");
        assert_eq!(navigation.edges.len(), 3);
        assert_eq!(
            navigation.edges[0],
            StandardPackEdge {
                from: "home".to_owned(),
                to: "shop".to_owned(),
                package_id: "neutral.test.home_to_shop".to_owned(),
            }
        );
        assert_eq!(
            navigation.recovery_chain,
            ["neutral.test.return_home", "neutral.test.restart"]
        );
        validate_standard_pack_navigation_references(&registry(), &navigation)
            .expect("every named package is listed");
        // No edge at all is a valid graph: only the recovery chain is then used.
        let mut no_edges = self::navigation();
        no_edges["edges"] = json!([]);
        assert!(read(&no_edges).is_ok());
        // A repository root's file names its game itself.
        parse_standard_pack_navigation(&bytes(&self::navigation()), None, &pages())
            .expect("a navigation file read without its directory");
    }

    #[test]
    fn n5_1_each_navigation_violation_is_its_problem_at_its_pointer() {
        use StandardPackProblem as Problem;
        let mut unknown = navigation();
        unknown["edges"][0]["note"] = json!("prose");
        let mut other_version = navigation();
        other_version["schema_version"] = json!("actingcommand.navigation.v2");
        let mut other_game = navigation();
        other_game["game"] = json!("other");
        let mut repeated = navigation();
        repeated["edges"][2]["package_id"] = json!("neutral.test.home_to_shop");
        let mut too_many = navigation();
        too_many["edges"] = json!(
            (0..=MAX_STANDARD_PACK_EDGES)
                .map(|index| json!({"from": "home", "to": "shop",
                                    "package_id": format!("neutral.test.edge{index}")}))
                .collect::<Vec<_>>()
        );
        let mut empty_chain = navigation();
        empty_chain["recovery_chain"] = json!([]);
        let mut long_chain = navigation();
        long_chain["recovery_chain"] = json!(
            (0..=MAX_RECOVERY_CHAIN)
                .map(|index| format!("neutral.test.step{index}"))
                .collect::<Vec<_>>()
        );
        let mut repeated_step = navigation();
        repeated_step["recovery_chain"] =
            json!(["neutral.test.return_home", "neutral.test.return_home"]);
        for (case, value, expected) in [
            ("an unknown member", unknown, issue(Problem::Malformed, "")),
            (
                "another version",
                other_version,
                issue(Problem::Malformed, ""),
            ),
            (
                "another game",
                other_game,
                issue(Problem::GameMismatch, "/game"),
            ),
            ("1025 edges", too_many, issue(Problem::EdgesCount, "/edges")),
            (
                "an unknown from page",
                edge_with("from", json!("stage")),
                issue(Problem::EdgePageUnlisted, "/edges/0/from"),
            ),
            (
                "an unknown to page",
                edge_with("to", json!("stage")),
                issue(Problem::EdgePageUnlisted, "/edges/0/to"),
            ),
            (
                "from any",
                edge_with("from", json!("any")),
                issue(Problem::EdgePageInvalid, "/edges/0/from"),
            ),
            (
                "to any",
                edge_with("to", json!("any")),
                issue(Problem::EdgePageInvalid, "/edges/0/to"),
            ),
            (
                "from a draft origin",
                edge_with("from", json!("@origin")),
                issue(Problem::EdgePageInvalid, "/edges/0/from"),
            ),
            (
                "from is to",
                edge_with("to", json!("home")),
                issue(Problem::EdgeSelfLoop, "/edges/0/to"),
            ),
            (
                "an edge twice",
                repeated,
                issue(Problem::EdgeDuplicate, "/edges/2"),
            ),
            (
                "an empty chain",
                empty_chain,
                issue(Problem::RecoveryChainCount, "/recovery_chain"),
            ),
            (
                "a nine-step chain",
                long_chain,
                issue(Problem::RecoveryChainCount, "/recovery_chain"),
            ),
            (
                "a chain step twice",
                repeated_step,
                issue(Problem::RecoveryChainDuplicate, "/recovery_chain/1"),
            ),
        ] {
            assert_eq!(read(&value).map(|_| ()), Err(expected), "{case}");
        }
        assert_eq!(
            parse_standard_pack_navigation(b"{", Some(GAME), &pages()).map(|_| ()),
            Err(issue(Problem::Malformed, "")),
            "not JSON"
        );

        let registry = registry();
        let navigation = read(&navigation()).expect("the navigation file");
        let mut unlisted_edge = navigation.clone();
        unlisted_edge.edges[1].package_id = "neutral.test.missing".to_owned();
        let mut unlisted_step = navigation.clone();
        unlisted_step.recovery_chain[1] = "neutral.test.missing".to_owned();
        for (case, value, expected) in [
            (
                "an edge package the bundle does not list",
                unlisted_edge,
                issue(Problem::PackageNotListed, "/edges/1/package_id"),
            ),
            (
                "a chain package the bundle does not list",
                unlisted_step,
                issue(Problem::PackageNotListed, "/recovery_chain/1"),
            ),
        ] {
            assert_eq!(
                validate_standard_pack_navigation_references(&registry, &value),
                Err(expected),
                "{case}"
            );
        }
    }
}
