// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #373 NAV-T (M-373 v1.1 §3.9 second row, §11.1; wave-18 ruling 1): the standard-pack
//! cross-check. `package bundle` runs it on the game root it lays out, and `actinglab
//! standard-pack check --root` on an installed game root, `<standard_packs.root>/<game>/`.
//!
//! The root files are read by the contract crate's one structure check
//! ([`read_standard_pack_root`]), which the Runtime's root reader runs too; a refused file is
//! `standard_pack_root_invalid`. Then every package of the registry (`bundle.json`) is admitted
//! for real, once, by its directory ([`PreparedContainedTask::describe_navigation_path`], the
//! admission of `describe_path`), with or without the navigation files `pages.json`,
//! `interrupts.json` and `navigation.json` (Workflow #411 A25): the root is `checked` only once
//! every package was admitted. A package the root files name is admitted first, for its part (a
//! refusal, a missing directory too, is its `admission_failed`); every other package of the
//! registry after them (a refusal, a missing directory too, is `package_invalid` naming its
//! directory). Without `pages.json` no file names a package. Each package the root files name is
//! checked for its part as the Runtime checks it when a run first uses it. Each feature package
//! of `pages.json` is a `recognize_only` package of the game and its bundle server whose pages
//! are exactly the listed pages (its admission checks the REC-M static budget of its page set).
//! Each edge's package is eligible as a layer, its entry holds the edge's `from`, it ends on the
//! edge's `to`, and its entry is no application entry. Each recovery chain, handler and
//! `then.run` package is eligible and declares no prerequisite package of its own, and each
//! handler's entry holds its interrupt page. A package that does not fit is
//! `package_bundle_navigation_package_invalid` with the `navigation_role` and
//! `navigation_problem` of the Runtime's `contained_task_navigation_package_invalid`.
//!
//! Eligibility is the Runtime's (`TaskPackageDescriptor::prerequisite_incompatibility_with`):
//! the package's own qualification for a layer (an `on_empty` select step makes it
//! `role_ineligible`, as since Workflow #308 SEL-L4b), and its game, server and resolution. With
//! no run to compare with, a package's server is its bundle server, and its resolution is
//! compared with the resolution of that server's feature package, which every run of the server
//! that navigates or handles a shared interrupt page uses.
//!
//! Then the report "entry page not in the list" (M-373 §4.4, §10.1 NAV-4): one
//! `package_bundle_entry_page_unlisted` warning per package whose entry pages, as the Runtime's
//! entry gate reads them when its game has navigation data, are not all listed in `pages.json`.
//! Workflow #411 B35: then, with `interrupts.json`, one `package_bundle_interrupt_page_shadowed`
//! warning per package and shared interrupt page it declares itself (a page a package declares is
//! its own, so that interrupt does not act for its runs); a feature package and the page's
//! handlers declare it by their part and are not reported. STORE-FG-1 (design-store-fg §8.1):
//! then, with or without `pages.json`, one `package_bundle_store_tap_unlocated` warning per
//! package and declared store operation (`control.json` `store_update`) whose click taps a fixed
//! place (`point`, `rect`, `specific_rect`) instead of a target located on the frame. A
//! `store_update` package is never a layer (`TaskPackageDescriptor::prerequisite_incompatibility_with`
//! answers `store_update`), so as an edge, recovery chain, handler or `then.run` package it is
//! `role_ineligible`.
//!
//! Workflow #392 DA-4 (model 392 v1.2 §4.1): `display-layout.json` (`package bundle
//! --display-layout`, or a game root that holds it) is a root file the one structure check reads
//! like the others; it names no package, so the cross-check has nothing more to check of it.
//!
//! ROUT-L RL-1a (contracts/standard-pack-schedule.md): with `schedule.json` (`package bundle
//! --schedule`, or a game root that holds it), the file is composed by the Runtime's composer with
//! one bound instance per server ([`crate::standard_pack_schedule`]); a refusal is
//! `standard_pack_root_invalid` naming it, and each unclassified package is one
//! `standard_pack_package_unclassified` warning, after the remedy report. UPD-1 fix round 1
//! (review L6): then a rule that runs a store update package (`store_update`) with a `cooldown_ms`
//! of 0 is refused the same way, `schedule_invalid` at its `cooldown_ms`. SS-5: then a rule's
//! `fact` predicate with `on_unknown` whose `fact_key` no reading mark of the rule's own package
//! writes is refused the same way, `schedule_invalid` at its `on_unknown`. #503 SPC-1 (register
//! §1.567): then a held rule's `trigger` or `feedback_stop` that does not read as a predicate is
//! refused the same way at the member (fix round 1), and a member that names an outcome key of a
//! rule, held or not, that the rule's package does not declare refuses the root,
//! `standard_pack_rule_outcome_undeclared`. Workflow #482 K1-C: then a rule's `feedback_stop` that
//! names a key its package's mapping declares `uncertain` refuses the root,
//! `standard_pack_rule_stop_uncertain`. STOP-LINT: then each end on which a run did nothing of a
//! rule's package that the rule, bounded by nothing of its own, does not stop on is one
//! `standard_pack_rule_end_not_stopped` warning (`rule_ends_not_stopped`); nothing is refused.
//! TIME-LINT and PROFILE-LINT: then each clock of a rule's trigger that fixes a time no reset event
//! of the file gives is one `standard_pack_rule_clock_fixed` warning, and each server of the rules
//! without an activity profile one `standard_pack_activity_profile_missing`
//! (`schedule_time_warnings`); nothing is refused.
//!
//! Workflow #522 BOOK-B6 (the coordinator's rulings of 12-20; contracts/resource-readings.md,
//! "Bookings"): then, with or without `schedule.json`, the bookings the packages declare are held to
//! the marks that read their keys and, with the file, to the amounts its rules write
//! (`standard_pack_bookings`): one `standard_pack_booking_key_unread` per package and key, one
//! `standard_pack_booking_amount_differs` per rule, side and pool, then one
//! `standard_pack_booking_turns_uncounted` per uncountable booking. Nothing is refused, and the answer
//! lists every booking (`resource_bookings`). A root whose packages book nothing answers as before.
//!
//! Workflow #522: with or without `pages.json`, after the preprocessing warnings,
//! `anchor_divergences` reports each conflicting display anchor across the packages of a
//! shared page. A differing word or a missing one is a warning, never a refusal.
//!
//! Last, with or without `pages.json`, the remedy report (Workflow #411 B15, contracts/remedies.md
//! section 10): every package of the root is read by the Runtime's metadata reader, and one
//! `package_bundle_remedy_invalid` warning reports each capability a remedy names that no package
//! of the root provides (`capability_unprovided`), each package on a cycle of remedies and
//! provided capabilities (`cycle`) and each provider of a capability whose providers declare
//! different parameters (`parameters_mismatch`). Nothing is refused. Since 0.12.200, after it, one
//! `package_bundle_page_brightness_unchecked` hint per package and page whose required targets a
//! popup that darkens the screen does not fail (`standard_pack_brightness`).
//!
//! Workflow #407 LOAD-1: then, `actinglab standard-pack check` of a game root that holds
//! `loading.json` checks every package's loading copy as `package loading --check` checks it
//! (`package_loading`), the templates read from the root's `loading/`, and lists the file in
//! `root_files`; of a root without it, a package that carries a loading copy is refused
//! (`loading_pack_stale`). No Runtime reader reads either file.
//!
//! Workflow #444 NOTICES-3 (register §1.336): right after the root files, a game root's directory
//! `notices` is held to the contract crate's notices rules (`notices_directory`) when no package
//! of the registry is named like it in any ASCII case (such a folder is that pack's), and the
//! answer gains `notices` `{files, bytes}`; a root without it answers as before. Nothing beside it
//! (`notices.old-<ms>`, `notices.rolledback-<ms>`, a `.part`) is looked at.
//!
//! Workflow #453 S8 (register §1.355): last, the answer's `models`, the models the root's packages
//! need, read from the packages the cross-check admitted (each package's recognition pack, its OCR
//! and NN targets' `model_ref` and `model_sha256`; `required_models`). `package bundle` runs the
//! same cross-check and answers no models.
//!
//! Workflow #455 G-R1 (register §1.356; contracts/standard-pack-goals.md): a game root that holds
//! `goals.json` lists it in `root_files`, and after the composition the file is read and its
//! references held to the root (`standard_pack_goals`). Each problem of a refused file is one
//! `standard_pack_root_invalid` warning, in file order, after the other warnings: the root is
//! checked as without the file, and the answer is otherwise what it is without it. Workflow #455
//! RR1 (register §1.535; contracts/standard-pack-goal-tables.md): so is `goal-tables.json`, listed
//! after `goals.json` in `root_files`, checked with it and warned of after it; a root without it
//! answers as before. Realtime S1 (the coordinator's rulings of 12-20): so is `realtime.json`,
//! listed after `goal-tables.json`, held to the packages it names (`standard_pack_realtime`) and
//! warned of after the goal files, with one warning per entry whose package recognises slowly;
//! a root without it answers as before. Workflow #522 C2a (the coordinator's rulings of 12-20 on
//! the first-run calibration): so is `display-calibration.json`, listed after `realtime.json`,
//! held to the root's page list and its feature packages (`standard_pack_display_calibration`)
//! and warned of after `realtime.json`; a root without it answers as before.
//!
//! The owner's direction of 12-25 (since 0.12.185): right after the cross-check, the member
//! `unknown_screen` of `interrupts.json` is held to its words once normalized and to the targets it
//! names in every feature package (`standard_pack_unknown_screen`); a problem refuses the root
//! (`standard_pack_root_invalid`, the first as the refusal's outcome, every one in the message), as
//! the rest of that file's problems do. The coordinator's rulings of 12-26 on the unknown screen,
//! item 30 (since 0.12.187): then one `standard_pack_unknown_screen_time_short` warning per startup,
//! return-home or recovery chain package whose `timeout_ms` is shorter than one press may take on an
//! iOS handset; and (items 37 and 52, since 0.12.188) one `standard_pack_unknown_screen_moving_short`
//! per feature package by which the member's `max_ms` is too short, on such a handset, to read a screen
//! that does not stand still. `package bundle` gives neither. A root without the member answers as
//! before.
//!
//! Workflow #463 V1 (register §1.378; contracts/package-variables.md): before the goal
//! declaration, the root check of the variables the packages' control declarations declare: each
//! problem (`variable_conflict`, `variable_out_of_limits`, `variable_cap_range`) is one
//! `standard_pack_root_invalid` naming the package's `control.json`, and the answer's
//! `variable_provenance` lists each variable that applies by its default's origin. A root whose
//! packages declare no variable answers as before. D1 (the coordinator's ruling of 12-08 on the
//! Lab's gaps): the problems refuse the root (`standard_pack_root_invalid`, the first as the
//! refusal's outcome, every one in `details.issues`, the developer message naming each); until
//! 0.12.144 each was a warning and the root was checked. A root without a problem answers as
//! before. Workflow #455 G-SLx (register §1.501): until
//! 0.12.77 (since V1 fix round 1) also `variable_irreversible_by_root`, and under `not_applying`
//! each variable of a package that counted as irreversible by the whole root; neither since.
//!
//! Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): last, the game root's package
//! declaration `pack-catalog.json`, read by the contract crate's reader against the registry and
//! the pools `schedule.json` declares. A root without it is a note, not a defect (the answer's
//! `catalog`, `standard_pack_catalog_absent`); a file unreadable or wrong in its business part
//! refuses the root (`standard_pack_root_invalid` with its first error, so that whatever refuses
//! a root the check refuses refuses it); a display defect is one
//! `standard_pack_catalog_display_invalid` warning; every difference between an entry's business
//! part and the rules of its package in `schedule.json` one `standard_pack_catalog_schedule_differs`
//! warning; the packages without an entry are counted and listed in `catalog`
//! (`standard_pack_catalog_coverage`). A root that still holds `ui.json` gets one
//! `standard_pack_ui_retired` warning: no program reads that file any more. The file is listed in
//! `root_files` before `loading.json`.
//!
//! Workflow #479 APP-SYS (contracts/resource-declarations.md, "The applications table"): right
//! after `bundle.json`, the root's `applications.json`, when it holds one, is held to the contract
//! crate's one check of each server's `system_application_ids` (`check_root_applications`); a
//! member that breaks its rules refuses the root (`standard_pack_root_invalid`, `malformed`, its
//! JSON pointer). The file is not listed in `root_files`, and a table without the member changes
//! nothing of the answer.

use crate::codes::ResourceToolingCode;
use crate::notices_directory::game_root_notices;
use crate::package_directory::{PACK_DEADLINE, packs_empty};
use crate::package_loading::{check_loading, refused, stale_copies};
use crate::standard_pack_anchors::anchor_divergences;
use crate::standard_pack_bookings::{
    declared_bookings, differing_booking_amounts, unread_booking_keys,
};
use crate::standard_pack_brightness::brightness_unchecked_pages;
use crate::standard_pack_display_calibration::{
    display_calibration_findings, read_display_calibration_file,
};
use crate::standard_pack_goals::{
    GoalFiles, goal_issues, goal_warnings, read_goal_tables_file, read_goals_file, refuse_goals,
    root_irreversibility, variable_report,
};
use crate::standard_pack_realtime::{read_realtime_file, realtime_findings};
use crate::standard_pack_schedule::{report_schedule, switched_catalog};
use crate::standard_pack_unknown_screen::{
    moving_short_warnings, time_short_warnings, unknown_screen_findings,
};
use crate::{
    DEFAULT_MAX_BUFFERED_PAYLOAD_BYTES, StandardPackCatalogReport, StandardPackCheckRequest,
    StandardPackCheckResponse, StandardPackModel, StandardPackRootFiles,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Detail, Outcome, RemedyProblem};
use actingcommand_contract::{
    BundleIndex, CatalogScheduleFacts, InterruptThen, LabError, LabErrorClass, LabResult,
    NavigationProblem, NavigationRole, ProvidedCapability, RuntimeErrorCode,
    STANDARD_PACK_APPLICATIONS_FILE, STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE, STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    STANDARD_PACK_GOAL_TABLES_FILE, STANDARD_PACK_GOALS_FILE, STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_LOADING_FILE, STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE,
    STANDARD_PACK_REALTIME_FILE, STANDARD_PACK_RETIRED_UI_FILE, STANDARD_PACK_SCHEDULE_FILE,
    SYSTEM_APPLICATION_IDS_MEMBER, StandardPackProblem, StandardPackRoot, StandardPackRootBytes,
    StandardPackRootIssue, catalog_display_outcome, check_system_application_ids,
    parse_standard_pack_catalog_with, parse_standard_pack_schedule, read_standard_pack_root,
    retired_ui_outcome, standard_pack_catalog_differences,
};
use actingcommand_execution_kernel::{
    ContainedTaskError, NavigationPackageDescriptor, PreparedContainedTask, RemedyDeclarations,
};
use actingcommand_policy::{
    CATALOG_BUSINESS_SUBSYSTEM, CompiledCatalog, StandardPackUncertainStop,
    StandardPackUndeclaredOutcome, standard_pack_ends_not_stopped, standard_pack_fact_probes,
    standard_pack_fixed_clocks, standard_pack_maximum_not_opted_in,
    standard_pack_servers_without_profile, standard_pack_uncertain_stops,
    standard_pack_undeclared_outcomes, standard_pack_unread_held_predicate,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The execution mode of a feature package (M-373 §3.4).
pub(crate) const RECOGNIZE_ONLY: &str = "recognize_only";
/// The instance label the cross-check admits packages under.
pub(crate) const CHECK_LABEL: &str = "standard-pack-check";
/// The pack table of `bundle.json` (Workflow #411 A40).
const PACKS_POINTER: &str = "/packs";
/// D1 (the coordinator's ruling of 12-08 on the Lab's gaps): the developer message of the refusal
/// of the root check of variables, before the problems it names.
const VARIABLES_REFUSED: &str = "variables of the game root's packages do not apply";

/// One root file's bytes and the path they were read from.
pub(crate) struct RootFile {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
}

/// The root files `package bundle` was given, read before anything is written.
pub(crate) struct RootFileInputs {
    pages: Option<RootFile>,
    interrupts: Option<RootFile>,
    navigation: Option<RootFile>,
    /// ROUT-L RL-1a: `schedule.json`, checked by the composer and laid beside `bundle.json`.
    schedule: Option<RootFile>,
    /// Workflow #392 DA-4: `display-layout.json`, checked by the root reader and laid beside
    /// `bundle.json`.
    display_layout: Option<RootFile>,
    /// Workflow #407 LOAD-1: `loading.json`, which no root reader reads: `package_loading` reads
    /// and checks it with its templates, and every pack's copy against it.
    loading: Option<PathBuf>,
    /// Workflow #455 G-R1: `goals.json`, which no root reader reads: checked after the composition
    /// (`standard_pack_goals`) and laid beside `bundle.json`.
    goals: Option<RootFile>,
    /// Workflow #455 RR1: `goal-tables.json`, checked with `goals.json` and laid beside it.
    goal_tables: Option<RootFile>,
    /// Realtime S1: `realtime.json`, which no root reader reads: checked against the packages it
    /// names (`standard_pack_realtime`) and laid beside `bundle.json`.
    realtime: Option<RootFile>,
    /// Workflow #522 C2a: `display-calibration.json`, which no root reader reads: checked against
    /// the root's page list and feature packages (`standard_pack_display_calibration`) and laid
    /// beside `bundle.json`.
    display_calibration: Option<RootFile>,
}

impl RootFileInputs {
    /// Reads each given file in full; a file that cannot be read is a usage error naming it.
    pub(crate) fn read(files: &StandardPackRootFiles) -> LabResult<Self> {
        fn read(path: Option<&PathBuf>) -> LabResult<Option<RootFile>> {
            let Some(path) = path else {
                return Ok(None);
            };
            match read_bounded(path)? {
                Some(bytes) => Ok(Some(RootFile {
                    path: path.clone(),
                    bytes,
                })),
                None => Err(LabError::usage(format!(
                    "{}: no such root file",
                    path.display()
                ))),
            }
        }
        Ok(Self {
            pages: read(files.pages.as_ref())?,
            interrupts: read(files.interrupts.as_ref())?,
            navigation: read(files.navigation.as_ref())?,
            schedule: read(files.schedule.as_ref())?,
            display_layout: read(files.display_layout.as_ref())?,
            loading: files.loading.clone(),
            goals: read(files.goals.as_ref())?,
            goal_tables: read(files.goal_tables.as_ref())?,
            realtime: read(files.realtime.as_ref())?,
            display_calibration: read(files.display_calibration.as_ref())?,
        })
    }

    /// Workflow #407 LOAD-1: the `loading.json` given, if any. It is no root file of the root
    /// reader, so [`Self::is_empty`] and [`Self::files`] leave it out.
    pub(crate) fn loading(&self) -> Option<&Path> {
        self.loading.as_deref()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pages.is_none()
            && self.interrupts.is_none()
            && self.navigation.is_none()
            && self.schedule.is_none()
            && self.display_layout.is_none()
            && self.goals.is_none()
            && self.goal_tables.is_none()
            && self.realtime.is_none()
            && self.display_calibration.is_none()
    }

    /// The `interrupts.json` given, if any.
    pub(crate) fn interrupts(&self) -> Option<&RootFile> {
        self.interrupts.as_ref()
    }

    /// ROUT-L RL-1a: the `schedule.json` given, if any.
    pub(crate) fn schedule(&self) -> Option<&RootFile> {
        self.schedule.as_ref()
    }

    /// Workflow #455 G-R1: the `goals.json` given, if any.
    pub(crate) fn goals(&self) -> Option<&RootFile> {
        self.goals.as_ref()
    }

    /// Workflow #455 RR1: the `goal-tables.json` given, if any.
    pub(crate) fn goal_tables(&self) -> Option<&RootFile> {
        self.goal_tables.as_ref()
    }

    /// Realtime S1: the `realtime.json` given, if any.
    pub(crate) fn realtime(&self) -> Option<&RootFile> {
        self.realtime.as_ref()
    }

    /// Workflow #522 C2a: the `display-calibration.json` given, if any.
    pub(crate) fn display_calibration(&self) -> Option<&RootFile> {
        self.display_calibration.as_ref()
    }

    /// Each given file under its root file name, in the order a game root lists them.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&'static str, &RootFile)> {
        [
            (STANDARD_PACK_PAGES_FILE, &self.pages),
            (STANDARD_PACK_INTERRUPTS_FILE, &self.interrupts),
            (STANDARD_PACK_NAVIGATION_FILE, &self.navigation),
            (STANDARD_PACK_SCHEDULE_FILE, &self.schedule),
            (STANDARD_PACK_DISPLAY_LAYOUT_FILE, &self.display_layout),
            // Workflow #455 G-R1.
            (STANDARD_PACK_GOALS_FILE, &self.goals),
            // Workflow #455 RR1.
            (STANDARD_PACK_GOAL_TABLES_FILE, &self.goal_tables),
            // Realtime S1.
            (STANDARD_PACK_REALTIME_FILE, &self.realtime),
            // Workflow #522 C2a.
            (
                STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
                &self.display_calibration,
            ),
        ]
        .into_iter()
        .filter_map(|(name, file)| file.as_ref().map(|file| (name, file)))
    }

    /// The game root `bundle` (the written bundle index at `bundle_path`) and these files make,
    /// read by the one structure check of every reader.
    pub(crate) fn root(
        &self,
        game: &str,
        bundle_path: &Path,
        bundle: &[u8],
    ) -> LabResult<StandardPackRoot> {
        let path_of = |name: &str| {
            self.files()
                .find(|(file, _)| *file == name)
                .map_or_else(|| bundle_path.to_owned(), |(_, file)| file.path.clone())
        };
        read_standard_pack_root(
            StandardPackRootBytes {
                bundle: Some(bundle),
                pages: self.pages.as_ref().map(|file| file.bytes.as_slice()),
                interrupts: self.interrupts.as_ref().map(|file| file.bytes.as_slice()),
                navigation: self.navigation.as_ref().map(|file| file.bytes.as_slice()),
                // Workflow #357 DB-1: the bundle is given, so the tables never decide here.
                tables: false,
                display_layout: self
                    .display_layout
                    .as_ref()
                    .map(|file| file.bytes.as_slice()),
            },
            game,
        )
        .map_err(|issue| root_invalid(game, &path_of(issue.file), &issue))?
        .ok_or_else(|| LabError::usage("the standard-pack root holds no bundle.json"))
    }
}

#[cfg(test)]
thread_local! {
    /// Workflow #463 S2b-1 (a test seam, in test builds only): how many root checks
    /// ([`check_standard_pack_root_with_catalog`], which every root check runs) this thread ran.
    static ROOT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Workflow #463 S2b-1 (a test seam): how many root checks this thread ran so far.
#[cfg(test)]
pub(crate) fn root_checks_run() -> usize {
    ROOT_CHECKS.with(std::cell::Cell::get)
}

/// `actinglab standard-pack check --root <game root>` (module doc): the game is the root's
/// directory name, its packages are the directories its `bundle.json` lists. Reads only.
pub fn check_standard_pack_root(
    request: StandardPackCheckRequest,
) -> LabResult<StandardPackCheckResponse> {
    check_standard_pack_root_with_catalog(request, RuleOutcomes::Judged)
        .map(|(response, _, _)| response)
}

/// #503 SPC-1 (register §1.567): what a root check does with the rules whose outcome a member
/// names by a key the rule's package does not declare ([`undeclared_rule_outcomes`]). Workflow
/// #482 K1-C: and with the rules whose `feedback_stop` names an uncertain end
/// ([`uncertain_rule_stops`]), after them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleOutcomes {
    /// It refuses the root at the first ([`rule_outcome_undeclared`], then
    /// [`rule_stop_uncertain`]): `standard-pack check` and every reader of its answer.
    Judged,
    /// It hands them all to its caller with its answer ([`DeferredRuleOutcomes`]):
    /// `standard-pack adopt`, which judges the adopted rule's by the same comparisons first, and
    /// then refuses at the first of the rest.
    Deferred,
}

/// What a root check with [`RuleOutcomes::Deferred`] hands back of the rules of `schedule.json`
/// instead of refusing them; both empty without the file.
#[derive(Debug, Default)]
pub(crate) struct DeferredRuleOutcomes {
    /// #503 SPC-1: every rule outcome a member names by a key the rule's package does not declare.
    pub(crate) undeclared: Vec<StandardPackUndeclaredOutcome>,
    /// Workflow #482 K1-C: every place a rule's `feedback_stop` names an uncertain end.
    pub(crate) uncertain_stops: Vec<StandardPackUncertainStop>,
}

/// [`check_standard_pack_root`], and the catalog its composition of `schedule.json` compiled
/// (`None` for a root without the file). Workflow #464 P1 fix round 2: `standard-pack adopt`
/// reads the adopted rule in it as the Runtime reads it. #503 SPC-1: with `outcomes`
/// [`RuleOutcomes::Deferred`], and every rule outcome its packages do not declare (Workflow #482
/// K1-C: and every stop on an uncertain end).
pub(crate) fn check_standard_pack_root_with_catalog(
    request: StandardPackCheckRequest,
    outcomes: RuleOutcomes,
) -> LabResult<(
    StandardPackCheckResponse,
    Option<CompiledCatalog>,
    DeferredRuleOutcomes,
)> {
    #[cfg(test)]
    ROOT_CHECKS.with(|count| count.set(count.get() + 1));
    let root = std::path::absolute(&request.root)
        .map_err(|error| LabError::usage(format!("{}: {error}", request.root.display())))?;
    let metadata = fs::metadata(&root).map_err(|error| unreadable(&root, &error))?;
    if !metadata.is_dir() {
        return Err(LabError::usage(format!(
            "--root {} is no directory",
            root.display()
        )));
    }
    let game = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            LabError::usage(format!("--root {} names no game directory", root.display()))
        })?
        .to_owned();
    let mut present = Vec::new();
    let mut files = BTreeMap::new();
    for name in [
        STANDARD_PACK_BUNDLE_FILE,
        STANDARD_PACK_PAGES_FILE,
        STANDARD_PACK_INTERRUPTS_FILE,
        STANDARD_PACK_NAVIGATION_FILE,
        // ROUT-L RL-1a: read beside the others, and checked by the composer after them.
        STANDARD_PACK_SCHEDULE_FILE,
        // Workflow #392 DA-4: checked by the one structure check with the others.
        STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    ] {
        if let Some(bytes) = read_bounded(&root.join(name))? {
            present.push(name);
            files.insert(name, bytes);
        }
    }
    // Workflow #455 G-R1: read beside the others through its own bound, and checked after the
    // composition.
    let goals = read_goals_file(&root.join(STANDARD_PACK_GOALS_FILE))?;
    if goals.is_some() {
        present.push(STANDARD_PACK_GOALS_FILE);
    }
    // Workflow #455 RR1: and the table of rules for raising beside it, through its own bound.
    let goal_tables = read_goal_tables_file(&root.join(STANDARD_PACK_GOAL_TABLES_FILE))?;
    if goal_tables.is_some() {
        present.push(STANDARD_PACK_GOAL_TABLES_FILE);
    }
    // Realtime S1: the realtime declaration beside them, through its own bound, checked after
    // the goal files.
    let realtime = read_realtime_file(&root.join(STANDARD_PACK_REALTIME_FILE))?;
    if realtime.is_some() {
        present.push(STANDARD_PACK_REALTIME_FILE);
    }
    // Workflow #522 C2a: the calibration declaration beside them, through its own bound, checked
    // after the realtime declaration.
    let calibration =
        read_display_calibration_file(&root.join(STANDARD_PACK_DISPLAY_CALIBRATION_FILE))?;
    if calibration.is_some() {
        present.push(STANDARD_PACK_DISPLAY_CALIBRATION_FILE);
    }
    let bytes = |name: &str| files.get(name).map(Vec::as_slice);
    let checked = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: bytes(STANDARD_PACK_BUNDLE_FILE),
            pages: bytes(STANDARD_PACK_PAGES_FILE),
            interrupts: bytes(STANDARD_PACK_INTERRUPTS_FILE),
            navigation: bytes(STANDARD_PACK_NAVIGATION_FILE),
            // Workflow #357 DB-1: a root without bundle.json is refused below either way.
            tables: false,
            display_layout: bytes(STANDARD_PACK_DISPLAY_LAYOUT_FILE),
        },
        &game,
    )
    .map_err(|issue| {
        // Workflow #411 A40: a bundle index refused for its empty pack table says so.
        if lists_no_pack(&issue, bytes(STANDARD_PACK_BUNDLE_FILE)) {
            packs_empty(
                "bundle.json lists no pack",
                STANDARD_PACK_BUNDLE_FILE,
                Some(PACKS_POINTER),
            )
        } else {
            root_invalid(&game, &root.join(issue.file), &issue)
        }
    })?;
    // A directory that holds none of the root files is no game root: its bundle is missing.
    let checked = checked.ok_or_else(|| {
        let issue = StandardPackRootIssue {
            file: STANDARD_PACK_BUNDLE_FILE,
            problem: StandardPackProblem::BundleMissing,
            pointer: String::new(),
        };
        root_invalid(&game, &root.join(STANDARD_PACK_BUNDLE_FILE), &issue)
    })?;
    // Workflow #479 APP-SYS: the applications table's `system_application_ids`.
    check_root_applications(&root, &game)?;
    // Workflow #444 NOTICES-3: the notices directory, unless a package is named like it.
    let notices = game_root_notices(&root, &game, checked.registry.package_ids())?;
    // Workflow #407 LOAD-1: with `loading.json`, every package's loading copy is the one it
    // makes, as `package loading --check` checks it; without it, no package carries one. LOAD-2:
    // before the cross-check admits the packages, whose loader compiles a copy, so a stale copy is
    // named as stale.
    let packages = checked
        .registry
        .package_ids()
        .filter_map(|package_id| {
            let entry = checked.registry.get(package_id)?;
            Some((package_id.to_owned(), root.join(&entry.directory)))
        })
        .collect::<Vec<_>>();
    let loading = root.join(STANDARD_PACK_LOADING_FILE);
    if fs::symlink_metadata(&loading).is_ok() {
        let directories = packages
            .iter()
            .map(|(_, directory)| directory.clone())
            .collect::<Vec<_>>();
        check_loading(&loading, &game, &directories)?;
    } else {
        stale_copies(&game, &packages)?;
    }
    let (mut warnings, admitted) = cross_check_admitted(
        &game,
        &checked,
        &|directory: &str| root.join(directory),
        BTreeMap::new(),
    )?;
    // The member `unknown_screen` of `interrupts.json`: its words once normalized and the targets
    // it names in every feature package. A problem refuses the root.
    let unknown_screen =
        unknown_screen_findings(&checked, &|directory: &str| root.join(directory))?;
    refuse_goals(
        &game,
        &root.join(STANDARD_PACK_INTERRUPTS_FILE),
        &unknown_screen.issues,
    )?;
    // The coordinator's rulings of 12-26 on the unknown screen, item 30: and one warning per package
    // that leads to the home page and is too short for one press on an iOS handset.
    warnings.extend(time_short_warnings(
        &game,
        &checked,
        &unknown_screen,
        &admitted,
    )?);
    // Items 37 and 52: and one per feature package by which `max_ms` is too short, on such a handset, to
    // read a screen that does not stand still.
    warnings.extend(moving_short_warnings(&game, &unknown_screen));
    // Workflow #453 S8: the models the root's packs need, read from the packages the cross-check
    // admitted; nothing is admitted again.
    let models = required_models(&checked, &admitted)?;
    // ROUT-L RL-1a: the schedule rules, composed as the Runtime composes them; SS-2b: with the
    // judged rules' coverage and one warning per judged rule that declares no value; SCHED-C1a:
    // and who wrote their fixed values and the pools' valuation blocks.
    let mut benefit_coverage = None;
    let mut benefit_provenance = None;
    // #428 COV-1: and the chain followers, each with the rule it rides with.
    let mut benefit_followers = Vec::new();
    // #428 SCHED-C1f1: and the consumptions read from a fact, each with its key and fallback.
    let mut consumption_facts = None;
    // Workflow #464 P1 fix round 2: and the catalog the composition compiled.
    let mut compiled = None;
    // #503 SPC-1: and, deferred, the rule outcomes the packages do not declare (Workflow #482
    // K1-C: and the stops on an uncertain end).
    let mut deferred = DeferredRuleOutcomes::default();
    let maintenance = bytes(STANDARD_PACK_BUNDLE_FILE)
        .and_then(|bundle| serde_json::from_slice::<BundleIndex>(bundle).ok())
        .map(|index| index.maintenance().to_vec())
        .unwrap_or_default();
    if let Some(schedule) = bytes(STANDARD_PACK_SCHEDULE_FILE) {
        // Workflow #455 G-R2s: with every package of the root read as the goal check reads it,
        // so the composition marks what the Runtime's would.
        let irreversible = root_irreversibility(&checked, &|directory: &str| root.join(directory));
        let report = report_schedule(
            &game,
            &checked,
            &maintenance,
            schedule,
            &root.join(STANDARD_PACK_SCHEDULE_FILE),
            &irreversible.packages,
        )?;
        // G-R2s fix round 1: an unreadable package's warning carries the reader's refusal.
        warnings.extend(irreversible.with_causes(&game, report.warnings));
        benefit_coverage = Some(report.benefit_coverage);
        benefit_provenance = Some(report.benefit_provenance);
        benefit_followers = report.benefit_followers;
        consumption_facts = Some(report.consumption_facts);
        compiled = Some(report.compiled);
        // UPD-1 fix round 1 (review L6): a store update rule needs a cooldown.
        store_update_cooldowns(
            &game,
            &checked,
            schedule,
            &root.join(STANDARD_PACK_SCHEDULE_FILE),
            &|directory: &str| root.join(directory),
        )?;
        // SS-5: a probe names a key its rule's own package reads.
        probe_keys_marked(
            &game,
            &checked,
            schedule,
            &root.join(STANDARD_PACK_SCHEDULE_FILE),
            &|directory: &str| root.join(directory),
        )?;
        // #503 SPC-1: every outcome key a member names of a rule's outcome, held or not, is one
        // the rule's package declares.
        let schedule_path = root.join(STANDARD_PACK_SCHEDULE_FILE);
        deferred.undeclared = undeclared_rule_outcomes(
            &game,
            &checked,
            schedule,
            &schedule_path,
            &|directory: &str| root.join(directory),
        )?;
        if outcomes == RuleOutcomes::Judged
            && let Some(first) = deferred.undeclared.first()
        {
            return Err(rule_outcome_undeclared(&game, &schedule_path, first));
        }
        // Workflow #482 K1-C: and no rule's `feedback_stop` names an uncertain end of a rule.
        deferred.uncertain_stops = uncertain_rule_stops(
            &game,
            &checked,
            schedule,
            &schedule_path,
            &|directory: &str| root.join(directory),
        )?;
        if outcomes == RuleOutcomes::Judged
            && let Some(first) = deferred.uncertain_stops.first()
        {
            return Err(rule_stop_uncertain(
                &game,
                &schedule_path,
                &first.reference.file_pointer(),
                first,
            ));
        }
        // Workflow #506 S4 (register §1.572): a rule, held or not, whose package presses a
        // dialog's maximum and that does not opt in to its dispatch's values never runs under the
        // scheduler; one warning per rule, the package may be meant for direct runs.
        warnings.extend(maximum_rules_not_opted_in(
            &game,
            &checked,
            schedule,
            &schedule_path,
            &|directory: &str| root.join(directory),
        )?);
        // STOP-LINT: and a rule, held or not, that nothing of its own bounds and that does not
        // stop on an end of its package on which a run did nothing; one warning per rule and end.
        warnings.extend(rule_ends_not_stopped(
            &game,
            &checked,
            schedule,
            &schedule_path,
            &|directory: &str| root.join(directory),
        )?);
        // TIME-LINT: and each clock of a rule's trigger, held or not, that fixes a time no reset
        // of the file gives; PROFILE-LINT: and each server of its rules without an activity
        // profile. Warnings only.
        warnings.extend(schedule_time_warnings(
            &game,
            &checked,
            schedule,
            &schedule_path,
        )?);
    }
    // Workflow #522 BOOK-B6: the bookings the packages declare, listed, and one warning per booked
    // key that nothing reads; with `schedule.json`, one per rule's amount that is not the one its
    // package books. Warnings only.
    warnings.extend(unread_booking_keys(
        &game,
        &checked,
        &maintenance,
        &admitted,
    )?);
    if let Some(schedule) = bytes(STANDARD_PACK_SCHEDULE_FILE) {
        warnings.extend(differing_booking_amounts(
            &game,
            &checked,
            schedule,
            &root.join(STANDARD_PACK_SCHEDULE_FILE),
            &admitted,
        )?);
    }
    let resource_bookings = declared_bookings(&checked, &admitted, Some(&mut warnings))?;
    // Workflow #463 V1 (register §1.378): the root check of the variables the packages declare,
    // before the goal declaration that places them. Each problem is one
    // `standard_pack_root_invalid` naming the package's `control.json`, and no variable of that
    // name applies. D1 (the coordinator's ruling of 12-08 on the Lab's gaps): they refuse the root,
    // the first as the refusal's outcome and every one in `details.issues`; until 0.12.144 each
    // was a warning and the root was checked.
    let (variable_problems, variable_provenance) =
        variable_report(&game, &checked, goals.as_deref(), &|directory: &str| {
            root.join(directory)
        })?;
    if !variable_problems.is_empty() {
        return Err(refused(VARIABLES_REFUSED, &variable_problems));
    }
    // Workflow #455 G-R1 (register §1.356): the goal declaration, after the composition. Each
    // problem of a refused file is one `standard_pack_root_invalid` warning, in file order; the
    // root stays as valid as it is without the file. Workflow #455 RR1 (register §1.535): and the
    // table of rules for raising, checked with it, its warnings after the declaration's.
    if goals.is_some() || goal_tables.is_some() {
        let schedule_path = root.join(STANDARD_PACK_SCHEDULE_FILE);
        // Workflow #477 CV-2: a file that names `catalog_business` is held with its rules'
        // business part, the root's `pack-catalog.json`'s.
        let catalog = match bytes(STANDARD_PACK_SCHEDULE_FILE) {
            Some(schedule) => switched_catalog(schedule, &schedule_path)?,
            None => None,
        };
        let issues = goal_issues(
            &game,
            &checked,
            bytes(STANDARD_PACK_SCHEDULE_FILE).map(|schedule| (schedule, schedule_path.as_path())),
            catalog.as_deref(),
            GoalFiles {
                goals: goals.as_deref(),
                tables: goal_tables.as_deref(),
            },
            &|directory: &str| root.join(directory),
        )?;
        warnings.extend(goal_warnings(
            &game,
            &root.join(STANDARD_PACK_GOALS_FILE),
            &issues.goals,
        ));
        warnings.extend(goal_warnings(
            &game,
            &root.join(STANDARD_PACK_GOAL_TABLES_FILE),
            &issues.tables,
        ));
    }
    // Realtime S1: the realtime declaration, held to the packages it names. Each problem of a
    // refused file is one `standard_pack_root_invalid` warning, in file order, and the root stays
    // as valid as it is without the file; an accepted file adds one warning per entry whose
    // package recognises slowly.
    if let Some(bytes) = realtime.as_deref() {
        let found = realtime_findings(&game, &checked, bytes, &|directory: &str| {
            root.join(directory)
        })?;
        warnings.extend(goal_warnings(
            &game,
            &root.join(STANDARD_PACK_REALTIME_FILE),
            &found.issues,
        ));
        warnings.extend(found.warnings);
    }
    // Workflow #522 C2a: the calibration declaration, held to the root's page list and feature
    // packages. Each problem of a refused file is one `standard_pack_root_invalid` warning, in file
    // order, and the root stays as valid as it is without the file; since 0.12.198 an accepted file
    // adds one hint per page whose marks lie too near their anchors.
    if let Some(bytes) = calibration.as_deref() {
        let found = display_calibration_findings(&game, &checked, bytes, &|directory: &str| {
            root.join(directory)
        })?;
        warnings.extend(goal_warnings(
            &game,
            &root.join(STANDARD_PACK_DISPLAY_CALIBRATION_FILE),
            &found.issues,
        ));
        warnings.extend(found.hints);
    }
    // Workflow #477 PC-1 (register §1.438): the package declaration, last; a wrong business part
    // refuses the root.
    let catalog = catalog_report(
        &game,
        &root,
        &checked,
        bytes(STANDARD_PACK_SCHEDULE_FILE),
        &mut present,
        &mut warnings,
    )?;
    if fs::symlink_metadata(&loading).is_ok() {
        present.push(STANDARD_PACK_LOADING_FILE);
    }
    let response = StandardPackCheckResponse {
        status: "checked".to_owned(),
        root: root.display().to_string(),
        game,
        root_files: present,
        pack_count: checked.registry.len(),
        warnings,
        benefit_coverage,
        benefit_provenance,
        benefit_followers,
        consumption_facts,
        notices,
        models,
        variable_provenance,
        resource_bookings,
        catalog,
    };
    Ok((response, compiled, deferred))
}

/// Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md, "What the tools say"): the
/// game root `root` of `game`'s `pack-catalog.json`, read against its registry (`checked`) and the
/// pools its `schedule.json` (`schedule`, its bytes, already composed) declares. Without the file:
/// the note `standard_pack_catalog_absent`. With it: the file among `present`; refused, when it is
/// unreadable or wrong in its business part, as `standard_pack_root_invalid` with its first error;
/// otherwise each display defect (`standard_pack_catalog_display_invalid`) and each difference from
/// the rules (`standard_pack_catalog_schedule_differs`) in `warnings`, and the note
/// `standard_pack_catalog_coverage` with the packages it lists no entry for. Then, when the root
/// still holds `ui.json`, `standard_pack_ui_retired` in `warnings`.
fn catalog_report(
    game: &str,
    root: &Path,
    checked: &StandardPackRoot,
    schedule: Option<&[u8]>,
    present: &mut Vec<&'static str>,
    warnings: &mut Vec<Outcome>,
) -> LabResult<StandardPackCatalogReport> {
    let path = root.join(STANDARD_PACK_CATALOG_FILE);
    let report = match read_bounded(&path)? {
        None => StandardPackCatalogReport::absent(game, &path),
        Some(bytes) => {
            present.push(STANDARD_PACK_CATALOG_FILE);
            let schedule = schedule
                .map(parse_standard_pack_schedule)
                .transpose()
                .map_err(|issue| {
                    root_invalid(game, &root.join(STANDARD_PACK_SCHEDULE_FILE), &issue)
                })?;
            // Workflow #477 CV-1: held to the pools, and of version 2 to the rules and the
            // valuations, of `schedule.json`.
            let facts = CatalogScheduleFacts::of(schedule.as_ref());
            let catalog = match parse_standard_pack_catalog_with(
                &bytes,
                game,
                &checked.registry,
                Some(&facts),
            ) {
                Ok(catalog) => catalog,
                Err(issues) => return Err(catalog_refused(game, root, issues)),
            };
            for issue in catalog.display_issues() {
                warnings.push(catalog_display_outcome(game, &path, issue));
            }
            // Workflow #477 CV-2: a root whose rules take their business part from the file has
            // no second copy of it to differ from.
            let switched = schedule.as_ref().is_some_and(|schedule| {
                schedule
                    .requires
                    .iter()
                    .any(|name| name == CATALOG_BUSINESS_SUBSYSTEM)
            });
            if !switched {
                for difference in standard_pack_catalog_differences(&catalog, schedule.as_ref()) {
                    warnings.push(difference.outcome(game));
                }
            }
            let unlisted = catalog.unlisted(&checked.registry);
            StandardPackCatalogReport {
                note: Outcome::new(SharedCode::StandardPackCatalogCoverage)
                    .game(game)
                    .path(&path)
                    .count(unlisted.len()),
                unlisted: Some(unlisted),
            }
        }
    };
    let retired = root.join(STANDARD_PACK_RETIRED_UI_FILE);
    if fs::symlink_metadata(&retired).is_ok() {
        warnings.push(retired_ui_outcome(game, &retired));
    }
    Ok(report)
}

/// Workflow #477 PC-1: the `pack-catalog.json` of the game root `root` that the reader, or the
/// writer's merge, refuses (`issues`, its errors in the reader's order): `standard_pack_root_invalid`
/// with the first, at the file of `root` it names (fix round 1: the writer's merge names
/// `schedule.json` for a rule's pool that file does not declare).
pub(crate) fn catalog_refused(
    game: &str,
    root: &Path,
    issues: Vec<StandardPackRootIssue>,
) -> LabError {
    match issues.into_iter().next() {
        Some(first) => root_invalid(game, &root.join(first.file), &first),
        // The reader refuses with at least one error; a refusal without one is the whole file's.
        None => root_invalid(
            game,
            &root.join(STANDARD_PACK_CATALOG_FILE),
            &StandardPackRootIssue {
                file: STANDARD_PACK_CATALOG_FILE,
                problem: StandardPackProblem::Malformed,
                pointer: String::new(),
            },
        ),
    }
}

/// Workflow #453 S8: the packages a cross-check admitted, by package id.
pub(crate) type Admitted = BTreeMap<String, NavigationPackageDescriptor>;

/// The cross-check of one game root (module doc): the report's warnings, or the first package
/// that does not fit its part. `pack_directory` is where a registry entry's directory lies;
/// `admitted` holds the packages the caller already admitted by their path. Workflow #411 B15:
/// the remedy report follows, with or without `pages.json`, and since 0.12.200 the hints of the
/// pages that check no brightness. Workflow #453 S8: and the packages it
/// admitted by package id (every package of the registry, each once, with those the caller gave),
/// which [`required_models`] and (Workflow #522 BOOK-B6) the check of the bookings read.
pub(crate) fn cross_check_admitted(
    game: &str,
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
    admitted: Admitted,
) -> LabResult<(Vec<Outcome>, Admitted)> {
    let (mut warnings, admitted) = navigation_check(game, root, pack_directory, admitted)?;
    warnings.extend(anchor_divergences(root, pack_directory, &admitted)?);
    warnings.extend(remedy_report(root, pack_directory)?);
    warnings.extend(brightness_unchecked_pages(root, pack_directory, &admitted)?);
    Ok((warnings, admitted))
}

/// Workflow #453 S8 (register §1.355): the models the packages of `root` need, the union of the
/// models each package's recognition pack names (its OCR and NN targets,
/// [`NavigationPackageDescriptor::recognition_models`]), read from `admitted`, the packages the
/// cross-check admitted: each model once with every package that names it, in byte order of
/// `model_ref`, then of `model_sha256`, its `packages` in byte order of `package_id`. Every
/// package of the registry is admitted before this runs; one that is not is `package_invalid`.
fn required_models(
    root: &StandardPackRoot,
    admitted: &Admitted,
) -> LabResult<Vec<StandardPackModel>> {
    let mut models = BTreeMap::<(String, String), BTreeSet<String>>::new();
    for package_id in root.registry.package_ids() {
        let package = admitted
            .get(package_id)
            .ok_or_else(|| LabError::package_invalid(format!("{package_id} was not admitted")))?;
        for (model_ref, model_sha256) in package.recognition_models() {
            models
                .entry((model_ref.clone(), model_sha256.clone()))
                .or_default()
                .insert(package_id.to_owned());
        }
    }
    Ok(models
        .into_iter()
        .map(|((model_ref, model_sha256), packages)| StandardPackModel {
            model_ref,
            model_sha256,
            packages: packages.into_iter().collect(),
        })
        .collect())
}

/// The cross-check of the parts `pages.json`, `navigation.json` and `interrupts.json` name and
/// the report "entry page not in the list". Workflow #411 A25: with or without these files, every
/// package of the registry is admitted, once; without `pages.json` (which the other two need)
/// that is all, and nothing is reported. Workflow #453 S8: with the packages it admitted.
fn navigation_check(
    game: &str,
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
    admitted: Admitted,
) -> LabResult<(Vec<Outcome>, Admitted)> {
    let mut packages = Packages {
        game,
        root,
        pack_directory,
        admitted,
        resolutions: BTreeMap::new(),
    };
    let Some(pages) = &root.pages else {
        for package_id in root.registry.package_ids() {
            packages.admit_listed(package_id)?;
        }
        // STORE-FG-1: the store-tap report needs no root file.
        let mut warnings = unlocated_store_taps(root, &mut packages)?;
        // Workflow #428 CFL-2: with or without `pages.json`.
        warnings.extend(preprocess_divergences(root, &mut packages)?);
        return Ok((warnings, packages.admitted));
    };
    let listed = pages
        .pages
        .iter()
        .map(|page| page.id.as_str())
        .collect::<BTreeSet<_>>();
    for package_id in &pages.features {
        let role = NavigationRole::Features;
        let (package, server) = packages.admit(package_id, role)?;
        let descriptor = package.descriptor();
        let problem = if descriptor.execution_mode() != RECOGNIZE_ONLY {
            Some(NavigationProblem::RoleIneligible)
        } else if descriptor.game() != game || descriptor.server() != server {
            Some(NavigationProblem::IdentityMismatch)
        } else if package
            .page_ids()
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            != listed
        {
            Some(NavigationProblem::PageSetMismatch)
        } else {
            None
        };
        refuse(package_id, role, problem)?;
        packages.resolutions.insert(server, descriptor.resolution());
    }
    if let Some(navigation) = &root.navigation {
        for edge in &navigation.edges {
            let role = NavigationRole::Edge;
            let (package, server) = packages.admit(&edge.package_id, role)?;
            let problem = packages
                .layer_problem(&package, &server, false)
                .or_else(|| {
                    if package.has_application_entry() {
                        Some(NavigationProblem::ApplicationEntry)
                    } else if !(package.entry_holds_page(&edge.from)
                        || package.linear_entry_page() == Some(edge.from.as_str()))
                    {
                        Some(NavigationProblem::EntryMismatch)
                    } else if !package.terminal_holds_page(&edge.to) {
                        Some(NavigationProblem::TerminalMismatch)
                    } else {
                        None
                    }
                });
            refuse(&edge.package_id, role, problem)?;
        }
        for package_id in &navigation.recovery_chain {
            let role = NavigationRole::Chain;
            let (package, server) = packages.admit(package_id, role)?;
            refuse(
                package_id,
                role,
                packages.layer_problem(&package, &server, true),
            )?;
        }
    }
    if let Some(interrupts) = &root.interrupts {
        for interrupt in &interrupts.interrupts {
            for package_id in &interrupt.handlers {
                let role = NavigationRole::Handler;
                let (package, server) = packages.admit(package_id, role)?;
                let problem = packages.layer_problem(&package, &server, true).or_else(|| {
                    (!package.entry_holds_page(&interrupt.page))
                        .then_some(NavigationProblem::EntryMismatch)
                });
                refuse(package_id, role, problem)?;
            }
            if let InterruptThen::Run(run) = &interrupt.then {
                for package_id in run {
                    let role = NavigationRole::ThenRun;
                    let (package, server) = packages.admit(package_id, role)?;
                    refuse(
                        package_id,
                        role,
                        packages.layer_problem(&package, &server, true),
                    )?;
                }
            }
        }
    }
    let mut warnings = Vec::new();
    for package_id in root.registry.package_ids() {
        let package = packages.admit_listed(package_id)?;
        let Some(entry) = package.navigation_entry_pages() else {
            continue;
        };
        let unlisted = entry
            .iter()
            .filter(|page| !listed.contains(page.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        if !unlisted.is_empty() {
            warnings.push(
                Outcome::new(ResourceToolingCode::PackageBundleEntryPageUnlisted)
                    .package_id(package_id)
                    .page_ids(unlisted),
            );
        }
    }
    warnings.extend(shadowed_interrupt_pages(
        root,
        &pages.features,
        &mut packages,
    )?);
    warnings.extend(unlocated_store_taps(root, &mut packages)?);
    // Workflow #428 CFL-2.
    warnings.extend(preprocess_divergences(root, &mut packages)?);
    Ok((warnings, packages.admitted))
}

/// STORE-FG-1 (design-store-fg §8.1; contracts/package-reference.md, the cross-check): a store's
/// buttons move between devices, so a store step taps a text target located on the frame. One
/// `package_bundle_store_tap_unlocated` warning per package of the registry and declared store
/// operation whose click taps a fixed place (`point`, `rect`, `specific_rect`), in registry order
/// and then declaration order, with or without the navigation files; nothing is refused.
fn unlocated_store_taps(
    root: &StandardPackRoot,
    packages: &mut Packages<'_>,
) -> LabResult<Vec<Outcome>> {
    let mut warnings = Vec::new();
    for package_id in root.registry.package_ids() {
        let package = packages.admit_listed(package_id)?;
        for operation_id in package.store_fixed_taps() {
            warnings.push(
                Outcome::new(ResourceToolingCode::PackageBundleStoreTapUnlocated)
                    .package_id(package_id)
                    .pack_operation_id(operation_id.as_str()),
            );
        }
    }
    Ok(warnings)
}

/// Workflow #428 CFL-2 (design CF v2 §5.6, the resource side's request): a slot's or feature's OCR
/// target whose chain differs from the chain of the layout's shared read it would otherwise take
/// its text from reads on its own, which the author rarely means (colors in another order make
/// another chain). One `package_bundle_preprocess_divergent` warning per package of the registry,
/// target and shared read (`package_id`, `target_id`, and `json_pointer`, the shared read in the
/// package's recognition pack), in registry order and then the pack's order; nothing is refused.
fn preprocess_divergences(
    root: &StandardPackRoot,
    packages: &mut Packages<'_>,
) -> LabResult<Vec<Outcome>> {
    let mut warnings = Vec::new();
    for package_id in root.registry.package_ids() {
        let package = packages.admit_listed(package_id)?;
        for (target_id, shared_read) in package.preprocess_divergences() {
            warnings.push(
                Outcome::new(ResourceToolingCode::PackageBundlePreprocessDivergent)
                    .package_id(package_id)
                    .target_id(target_id.as_str())
                    .json_pointer(shared_read.clone()),
            );
        }
    }
    Ok(warnings)
}

/// Workflow #411 B35 (contracts/package-reference.md, the cross-check): a page a package declares
/// is its own, and a shared interrupt page of the same id does not act for its runs (the
/// Runtime's `RunInterrupts::candidates`; contracts/README.md, "Shared interrupt pages"), so a
/// shared interrupt page added to `interrupts.json` silently does nothing for such a package. One
/// `package_bundle_interrupt_page_shadowed` warning per package of the registry and shared
/// interrupt page it declares, in registry order and then `interrupts.json` order; nothing is
/// refused. A feature package of `pages.json` (its pages are the list's) and a handler of the
/// page (its entry holds the page) declare it by their part and are not reported; UPD-1 (design
/// §7): so does a store update package (`store_update`) for a page whose entry names a `result`
/// (the page it starts from, which the shared interrupt must not take from its own run).
fn shadowed_interrupt_pages(
    root: &StandardPackRoot,
    features: &[String],
    packages: &mut Packages<'_>,
) -> LabResult<Vec<Outcome>> {
    let Some(interrupts) = &root.interrupts else {
        return Ok(Vec::new());
    };
    let mut warnings = Vec::new();
    for package_id in root.registry.package_ids() {
        if features.iter().any(|feature| feature == package_id) {
            continue;
        }
        let package = packages.admit_listed(package_id)?;
        for interrupt in &interrupts.interrupts {
            let handles = interrupt
                .handlers
                .iter()
                .any(|handler| handler == package_id);
            let store_entry = interrupt.result.is_some() && package.declares_store_update();
            if !handles && !store_entry && package.page_ids().contains(&interrupt.page) {
                warnings.push(
                    Outcome::new(ResourceToolingCode::PackageBundleInterruptPageShadowed)
                        .package_id(package_id)
                        .page_id(interrupt.page.as_str()),
                );
            }
        }
    }
    Ok(warnings)
}

/// Workflow #411 B15 (contracts/remedies.md section 10; contracts/package-reference.md, item 5 of
/// the cross-check): each package of the root's registry, in registry order, read by the
/// Runtime's metadata reader ([`PreparedContainedTask::read_remedy_declarations`]), then the
/// findings of [`remedy_findings`]. A package the reader refuses names its directory.
fn remedy_report(
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<Outcome>> {
    let mut packages = Vec::new();
    for package_id in root.registry.package_ids() {
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let path = pack_directory(&entry.directory);
        let declarations = PreparedContainedTask::read_remedy_declarations(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", path.display())))?;
        packages.push((package_id, declarations));
    }
    Ok(remedy_findings(&packages))
}

/// The remedy findings across the packages of one game root, each one
/// `package_bundle_remedy_invalid` (a warning; nothing is refused, the Runtime stops such a
/// remedy for a person at run time). The names are compared for equality only:
/// - `capability_unprovided`: a capability a remedy names that no package of the root provides,
///   one entry per remedy and capability, with the remedy's `need` and `outcome_key`;
/// - `cycle`: a package whose remedy names a capability a package provides from which the first
///   package is reached again through the packages' remedies and provided capabilities, one entry
///   per package on a cycle, with the first such remedy and capability;
/// - `parameters_mismatch`: a capability whose providers do not all declare the same parameters
///   (each parameter by its name, with its set of options and its default), one entry per provider
///   of it.
fn remedy_findings(packages: &[(&str, RemedyDeclarations)]) -> Vec<Outcome> {
    let code = ResourceToolingCode::PackageBundleRemedyInvalid;
    let mut providers = BTreeMap::<&str, Vec<(usize, &ProvidedCapability)>>::new();
    for (index, (_, declarations)) in packages.iter().enumerate() {
        for provided in &declarations.provides {
            providers
                .entry(provided.capability())
                .or_default()
                .push((index, provided));
        }
    }
    // Each remedy capability of a package, in declaration order, with the packages that provide
    // it (never the package itself, which admission refuses).
    let remedies = packages
        .iter()
        .enumerate()
        .map(|(index, (_, declarations))| {
            declarations
                .remedies
                .iter()
                .flat_map(|(outcome_key, remedy)| {
                    remedy
                        .capabilities()
                        .iter()
                        .map(move |capability| (outcome_key.as_str(), remedy, capability.as_str()))
                })
                .map(|(outcome_key, remedy, capability)| {
                    let served_by = providers
                        .get(capability)
                        .into_iter()
                        .flatten()
                        .map(|(provider, _)| *provider)
                        .filter(|provider| *provider != index)
                        .collect::<Vec<_>>();
                    (outcome_key, remedy, capability, served_by)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut warnings = Vec::new();
    for ((package_id, _), remedies) in packages.iter().zip(&remedies) {
        for (outcome_key, remedy, capability, _) in remedies {
            if !providers.contains_key(capability) {
                warnings.push(
                    Outcome::new(code)
                        .package_id(*package_id)
                        .remedy_problem(RemedyProblem::CapabilityUnprovided)
                        .need(remedy.need())
                        .capability(*capability)
                        .outcome_key(*outcome_key),
                );
            }
        }
    }
    // The packages each package reaches through one or more remedy-to-provider steps.
    let reached = (0..packages.len())
        .map(|start| {
            let mut reached = BTreeSet::new();
            let mut pending = vec![start];
            while let Some(package) = pending.pop() {
                for (_, _, _, served_by) in &remedies[package] {
                    for provider in served_by {
                        if reached.insert(*provider) {
                            pending.push(*provider);
                        }
                    }
                }
            }
            reached
        })
        .collect::<Vec<_>>();
    for (index, ((package_id, _), remedies)) in packages.iter().zip(&remedies).enumerate() {
        let on_cycle = remedies.iter().find(|(_, _, _, served_by)| {
            served_by
                .iter()
                .any(|provider| reached[*provider].contains(&index))
        });
        if let Some((outcome_key, remedy, capability, _)) = on_cycle {
            warnings.push(
                Outcome::new(code)
                    .package_id(*package_id)
                    .remedy_problem(RemedyProblem::Cycle)
                    .need(remedy.need())
                    .capability(*capability)
                    .outcome_key(*outcome_key),
            );
        }
    }
    for (capability, provided) in &providers {
        let first = declared_parameters(provided[0].1);
        if provided
            .iter()
            .any(|(_, other)| declared_parameters(other) != first)
        {
            for (provider, _) in provided {
                warnings.push(
                    Outcome::new(code)
                        .package_id(packages[*provider].0)
                        .remedy_problem(RemedyProblem::ParametersMismatch)
                        .capability(*capability),
                );
            }
        }
    }
    warnings
}

/// The parameters a provided capability declares, as the providers of one capability must agree
/// on them: each by its name, with its set of options and its default.
fn declared_parameters(provided: &ProvidedCapability) -> BTreeMap<&str, (BTreeSet<&str>, &str)> {
    provided
        .parameters()
        .iter()
        .map(|parameter| {
            (
                parameter.name(),
                (
                    parameter
                        .options()
                        .iter()
                        .map(String::as_str)
                        .collect::<BTreeSet<_>>(),
                    parameter.default_option(),
                ),
            )
        })
        .collect()
}

/// UPD-1 fix round 1 (review L6; contracts/standard-pack-schedule.md, "The store update rule"):
/// a rule that runs a store update package (`control.json` `store_update`, read by the Runtime's
/// metadata reader) looks again only after its `cooldown_ms` when the store has no new version
/// yet; with 0 it would run the store and the game in turn without a pause. So such a rule of
/// `schedule` (the bytes of `schedule.json` at `path`, already composed by `report_schedule`) whose
/// `cooldown_ms` is 0 is `standard_pack_root_invalid`, `schedule_invalid` at
/// `/rules/<index>/cooldown_ms`. A rule without the member never gets here: the composer refuses
/// it, `cooldown_ms` being a required V2 task member. Other rules are not judged.
pub(crate) fn store_update_cooldowns(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<()> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let mut store_update = BTreeMap::<&str, bool>::new();
    for (index, rule) in schedule.rules.iter().enumerate() {
        if rule
            .body
            .get("cooldown_ms")
            .and_then(serde_json::Value::as_u64)
            != Some(0)
        {
            continue;
        }
        let declares = match store_update.get(rule.package_id.as_str()) {
            Some(declares) => *declares,
            None => {
                let entry = root.registry.get(rule.package_id.as_str()).ok_or_else(|| {
                    LabError::package_invalid(format!(
                        "{} is no package of the bundle",
                        rule.package_id
                    ))
                })?;
                let package = pack_directory(&entry.directory);
                let declares = PreparedContainedTask::read_remedy_declarations(
                    CHECK_LABEL,
                    &package,
                    Instant::now() + PACK_DEADLINE,
                )
                .map_err(|error| {
                    LabError::package_invalid(format!("{}: {error}", package.display()))
                })?
                .store_update;
                store_update.insert(rule.package_id.as_str(), declares);
                declares
            }
        };
        if declares {
            return Err(root_invalid(
                game,
                path,
                &StandardPackRootIssue {
                    file: STANDARD_PACK_SCHEDULE_FILE,
                    problem: StandardPackProblem::ScheduleInvalid,
                    pointer: format!("/rules/{index}/cooldown_ms"),
                },
            ));
        }
    }
    Ok(())
}

/// SS-5 (register §1.223; contracts/standard-pack-schedule.md, "Self-read fact probes"): a rule's
/// `fact` predicate with `on_unknown` admits the rule's task while the fact is unknown, so that
/// the run of the rule's own package reads it. So its `fact_key` must be one the reading marks of
/// that package write (`resource_readings`, read by the Runtime's metadata reader without
/// preparing the package). A key only another package reads, or one no package reads, is
/// `standard_pack_root_invalid`, `schedule_invalid` at the member's pointer
/// (`/rules/<index>/…/on_unknown`) of `schedule` (the bytes of `schedule.json` at `path`, already
/// composed by `report_schedule`). Each package is read once, and only for a rule that writes one.
pub(crate) fn probe_keys_marked(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<()> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let mut marks = BTreeMap::<String, BTreeSet<String>>::new();
    for probe in standard_pack_fact_probes(&schedule) {
        if !marks.contains_key(&probe.package_id) {
            let entry = root
                .registry
                .get(probe.package_id.as_str())
                .ok_or_else(|| {
                    LabError::package_invalid(format!(
                        "{} is no package of the bundle",
                        probe.package_id
                    ))
                })?;
            let package = pack_directory(&entry.directory);
            let read = PreparedContainedTask::read_reading_marks(
                CHECK_LABEL,
                &package,
                Instant::now() + PACK_DEADLINE,
            )
            .map_err(|error| {
                LabError::package_invalid(format!("{}: {error}", package.display()))
            })?;
            marks.insert(
                probe.package_id.clone(),
                read.fact_keys.into_iter().collect(),
            );
        }
        let marked = probe.fact_key.as_ref().is_some_and(|key| {
            marks
                .get(&probe.package_id)
                .is_some_and(|keys| keys.contains(key))
        });
        if !marked {
            return Err(root_invalid(
                game,
                path,
                &StandardPackRootIssue {
                    file: STANDARD_PACK_SCHEDULE_FILE,
                    problem: StandardPackProblem::ScheduleInvalid,
                    pointer: probe.pointer,
                },
            ));
        }
    }
    Ok(())
}

/// #503 SPC-1 (register §1.567; contracts/standard-pack-schedule.md, "Outcome keys a rule
/// names"): every outcome key a member of `schedule` (the bytes of `schedule.json` at `path`,
/// already composed by `report_schedule`) names of the outcome of one of its rules, held or not,
/// is one the rule's package declares, by the policy crate's one comparison
/// (`standard_pack_undeclared_outcomes`), each package's declaration read by the Runtime's
/// metadata reader (`read_remedy_declarations`, its `outcome_keys`), once, and only for a rule
/// whose outcome something names: every one that is not, in the comparison's order. The root
/// check refuses at the first ([`rule_outcome_undeclared`], [`RuleOutcomes`]); so does `package
/// bundle --schedule`. Fix round 1 (ruling 6): first, a held rule's `trigger` or `feedback_stop`
/// that does not read as the compiler reads a predicate (`standard_pack_unread_held_predicate`),
/// which no compiler meets and whose keys the collector cannot see, is
/// `standard_pack_root_invalid`, `schedule_invalid` at the member, whatever `RuleOutcomes` says.
pub(crate) fn undeclared_rule_outcomes(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<StandardPackUndeclaredOutcome>> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    if let Some(pointer) = standard_pack_unread_held_predicate(&schedule) {
        return Err(root_invalid(
            game,
            path,
            &StandardPackRootIssue {
                file: STANDARD_PACK_SCHEDULE_FILE,
                problem: StandardPackProblem::ScheduleInvalid,
                pointer,
            },
        ));
    }
    standard_pack_undeclared_outcomes(&schedule, |package_id| {
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let package = pack_directory(&entry.directory);
        PreparedContainedTask::read_remedy_declarations(
            CHECK_LABEL,
            &package,
            Instant::now() + PACK_DEADLINE,
        )
        .map(|read| Some(read.outcome_keys.into_iter().collect()))
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", package.display())))
    })
}

/// Workflow #482 K1-C (contracts/standard-pack-schedule.md, "Outcome keys a rule names"): every
/// place a rule's `feedback_stop` in `schedule` (the bytes of `schedule.json` at `path`, already
/// composed by `report_schedule` and judged by [`undeclared_rule_outcomes`]), held or not, names an
/// uncertain end of one of its rules, by the policy crate's one comparison
/// (`standard_pack_uncertain_stops`), each package's uncertain keys read by the Runtime's metadata
/// reader (`read_remedy_declarations`, its `uncertain_outcome_keys`), once, and only for a rule
/// whose outcome a `feedback_stop` names: every one, in the comparison's order. The root check
/// refuses at the first ([`rule_stop_uncertain`], [`RuleOutcomes`]); so does `package bundle
/// --schedule`.
pub(crate) fn uncertain_rule_stops(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<StandardPackUncertainStop>> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    standard_pack_uncertain_stops(&schedule, |package_id| {
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let package = pack_directory(&entry.directory);
        PreparedContainedTask::read_remedy_declarations(
            CHECK_LABEL,
            &package,
            Instant::now() + PACK_DEADLINE,
        )
        .map(|read| Some(read.uncertain_outcome_keys.into_iter().collect()))
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", package.display())))
    })
}

/// Workflow #506 S4 (register §1.572; contracts/standard-pack-schedule.md, "A maximum press and
/// the opt-in"): one `standard_pack_rule_maximum_not_opted_in` warning per rule of `schedule` (the
/// bytes of `schedule.json` at `path`, already composed by `report_schedule`), held or not, in
/// file order, that does not opt in to the schedule values of its dispatch while its package
/// presses a dialog's maximum, by the policy crate's one comparison
/// (`standard_pack_maximum_not_opted_in`), each package's step read by the Runtime's metadata
/// reader (`read_remedy_declarations`, its `maximum_press`, which the remedy report has already
/// read for every package of the registry), once, and only for a rule that does not opt in:
/// `game`, `path`, `json_pointer` the rule, `task_id`, `package_id` and `pack_operation_id` the
/// step. A warning: nothing is refused.
pub(crate) fn maximum_rules_not_opted_in(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<Outcome>> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let found = standard_pack_maximum_not_opted_in(&schedule, |package_id| {
        // A rule of a package the registry does not list is the composer's to refuse.
        let Some(entry) = root.registry.get(package_id) else {
            return Ok(None);
        };
        let package = pack_directory(&entry.directory);
        PreparedContainedTask::read_remedy_declarations(
            CHECK_LABEL,
            &package,
            Instant::now() + PACK_DEADLINE,
        )
        .map(|read| read.maximum_press)
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", package.display())))
    })?;
    Ok(found
        .iter()
        .map(|rule| {
            Outcome::new(SharedCode::StandardPackRuleMaximumNotOptedIn)
                .game(game)
                .path(path)
                .json_pointer(rule.file_pointer())
                .task_id(rule.task_id.as_str())
                .package_id(rule.package_id.as_str())
                .pack_operation_id(rule.pack_operation_id.as_str())
        })
        .collect())
}

/// STOP-LINT (contracts/standard-pack-schedule.md, "A rule that runs again after nothing was
/// done"): one `standard_pack_rule_end_not_stopped` warning per rule of `schedule` (the bytes of
/// `schedule.json` at `path`, already composed by `report_schedule`), held or not, in file order,
/// and per end of its package on which a run did nothing that the rule, bounded by nothing of its
/// own, neither stops on nor names in its trigger, by the policy crate's one comparison
/// (`standard_pack_ends_not_stopped`), each package's ends read by the Runtime's metadata reader
/// (`read_remedy_declarations`, its `no_effect_end_keys`), once, and only for a rule the
/// comparison judges: `game`, `path`, `json_pointer` the rule's `feedback_stop`, `task_id`,
/// `package_id` and `outcome_key`. A warning: nothing is refused, and the rules of a package the
/// reader cannot read are not judged here.
pub(crate) fn rule_ends_not_stopped(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<Outcome>> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let found = standard_pack_ends_not_stopped(&schedule, |package_id| {
        // A rule of a package the registry does not list is the composer's to refuse.
        let Some(entry) = root.registry.get(package_id) else {
            return Ok::<_, Infallible>(None);
        };
        let package = pack_directory(&entry.directory);
        Ok(PreparedContainedTask::read_remedy_declarations(
            CHECK_LABEL,
            &package,
            Instant::now() + PACK_DEADLINE,
        )
        .ok()
        .map(|read| read.no_effect_end_keys))
    })
    .unwrap_or_else(|never| match never {});
    Ok(found
        .iter()
        .map(|end| {
            Outcome::new(SharedCode::StandardPackRuleEndNotStopped)
                .game(game)
                .path(path)
                .json_pointer(end.file_pointer())
                .task_id(end.task_id.as_str())
                .package_id(end.package_id.as_str())
                .outcome_key(end.outcome_key.as_str())
        })
        .collect())
}

/// TIME-LINT and PROFILE-LINT (contracts/standard-pack-schedule.md, "A time a rule's trigger
/// fixes", "A server without an activity profile"): the warnings of `schedule` (the bytes of
/// `schedule.json` at `path`, already composed by `report_schedule`) against the game root `root`,
/// by the policy crate's two functions: one `standard_pack_rule_clock_fixed` per clock of a rule's
/// trigger, held or not, that fixes a time no reset event of the file gives
/// (`standard_pack_fixed_clocks`; `json_pointer` the clock's `schedule`, `task_id` the rule), then
/// one `standard_pack_activity_profile_missing` per server of the registry some rules belong to for
/// which the file declares no activity profile (`standard_pack_servers_without_profile`;
/// `json_pointer` `/activity`, `server`, `count` its rules), each with `game` and `path`. Warnings:
/// nothing is refused, and neither names a package.
pub(crate) fn schedule_time_warnings(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
) -> LabResult<Vec<Outcome>> {
    let schedule =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let clocks = standard_pack_fixed_clocks(&schedule)
        .into_iter()
        .map(|clock| {
            Outcome::new(SharedCode::StandardPackRuleClockFixed)
                .game(game)
                .path(path)
                .json_pointer(clock.pointer)
                .task_id(clock.task_id)
        });
    let servers = standard_pack_servers_without_profile(&schedule, &root.registry)
        .into_iter()
        .map(|missing| {
            Outcome::new(SharedCode::StandardPackActivityProfileMissing)
                .game(game)
                .path(path)
                .json_pointer(missing.file_pointer())
                .server(missing.server)
                .count(missing.rules)
        });
    Ok(clocks.chain(servers).collect())
}

/// #503 SPC-1: `standard_pack_rule_outcome_undeclared` of `undeclared`, a member of the
/// `schedule.json` at `path` of `game` that names an outcome key of a rule its package does not
/// declare: its pointer, the rule, its package and the key; a usage error (exit status 2).
pub(crate) fn rule_outcome_undeclared(
    game: &str,
    path: &Path,
    undeclared: &StandardPackUndeclaredOutcome,
) -> LabError {
    let code = SharedCode::StandardPackRuleOutcomeUndeclared;
    let reference = &undeclared.reference;
    let pointer = reference.file_pointer();
    let outcome = Outcome::new(code)
        .game(game)
        .path(path)
        .json_pointer(pointer.clone())
        .task_id(reference.task_id.as_str())
        .package_id(undeclared.package_id.as_str())
        .outcome_key(reference.outcome_key.as_str());
    LabError::new(
        LabErrorClass::UsageValidation,
        code.as_str(),
        format!(
            "{}: {} {} names at {pointer} the outcome key {:?} of the rule {}, which its package \
             {} does not declare in its entry task's scheduling_outcome: every dispatch of the \
             rule would be refused; declare the outcome in the package or take the key out of \
             the member",
            path.display(),
            reference.member.list(),
            reference.holder_id,
            reference.outcome_key,
            reference.task_id,
            undeclared.package_id
        ),
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// Workflow #482 K1-C: `standard_pack_rule_stop_uncertain` of `found`, a rule's `feedback_stop`
/// that names an uncertain end of a rule of `game`, written in the file at `path` at `pointer`
/// (the `schedule.json` and the key's member, or, for `standard-pack adopt`'s own rule, the
/// decision's member that gave it): the rule whose end it names, its package and the key; a usage
/// error (exit status 2).
pub(crate) fn rule_stop_uncertain(
    game: &str,
    path: &Path,
    pointer: &str,
    found: &StandardPackUncertainStop,
) -> LabError {
    let code = SharedCode::StandardPackRuleStopUncertain;
    let reference = &found.reference;
    let outcome = Outcome::new(code)
        .game(game)
        .path(path)
        .json_pointer(pointer.to_owned())
        .task_id(reference.task_id.as_str())
        .package_id(found.package_id.as_str())
        .outcome_key(reference.outcome_key.as_str());
    LabError::new(
        LabErrorClass::UsageValidation,
        code.as_str(),
        format!(
            "{}: the rule {}'s feedback_stop names at {pointer} the outcome key {:?} of the rule \
             {}, which its package {} declares uncertain (a select step passed over names out of \
             its dictionary and found none it wants): the rule would stop for the day on a run \
             that does not know whether a wanted one was there; take the key out of the \
             feedback_stop",
            path.display(),
            reference.holder_id,
            reference.outcome_key,
            reference.task_id,
            found.package_id
        ),
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// The packages of one game root, each admitted once by its path.
struct Packages<'a> {
    game: &'a str,
    root: &'a StandardPackRoot,
    pack_directory: &'a dyn Fn(&str) -> PathBuf,
    admitted: BTreeMap<String, NavigationPackageDescriptor>,
    /// Each server's feature package resolution.
    resolutions: BTreeMap<String, (u32, u32)>,
}

impl Packages<'_> {
    /// The package `package_id` names for `role`, admitted (a refusal of its admission is its
    /// `admission_failed`), and its bundle server.
    fn admit(
        &mut self,
        package_id: &str,
        role: NavigationRole,
    ) -> LabResult<(NavigationPackageDescriptor, String)> {
        let entry = self.root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let server = entry.server.clone();
        if let Some(package) = self.admitted.get(package_id) {
            return Ok((package.clone(), server));
        }
        let path = (self.pack_directory)(&entry.directory);
        let package = PreparedContainedTask::describe_navigation_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| {
            navigation_package_invalid(
                package_id,
                role,
                NavigationProblem::AdmissionFailed,
                Some(error.outcome()),
            )
        })?;
        self.admitted.insert(package_id.to_owned(), package.clone());
        Ok((package, server))
    }

    /// A package of the registry, admitted unless it already was (a refusal names its
    /// directory).
    fn admit_listed(&mut self, package_id: &str) -> LabResult<NavigationPackageDescriptor> {
        if let Some(package) = self.admitted.get(package_id) {
            return Ok(package.clone());
        }
        let entry = self.root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let path = (self.pack_directory)(&entry.directory);
        let package = PreparedContainedTask::describe_navigation_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| package_refused(&entry.directory, &path, &error))?;
        self.admitted.insert(package_id.to_owned(), package.clone());
        Ok(package)
    }

    /// Why `package` of `server` is no layer of a run of that server, as the Runtime judges a
    /// layer (`own_prerequisite_refused` for a recovery chain, handler or `then.run` package,
    /// which declares no prerequisite package of its own).
    fn layer_problem(
        &self,
        package: &NavigationPackageDescriptor,
        server: &str,
        own_prerequisite_refused: bool,
    ) -> Option<NavigationProblem> {
        let descriptor = package.descriptor();
        let own = descriptor.resolution();
        let resolution = self.resolutions.get(server).copied().unwrap_or(own);
        match descriptor.prerequisite_incompatibility_with(
            self.game,
            server,
            resolution,
            own_prerequisite_refused,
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

fn refuse(
    package_id: &str,
    role: NavigationRole,
    problem: Option<NavigationProblem>,
) -> LabResult<()> {
    match problem {
        Some(problem) => Err(navigation_package_invalid(package_id, role, problem, None)),
        None => Ok(()),
    }
}

/// `package_bundle_navigation_package_invalid`: the package cannot be the `role` package.
pub(crate) fn navigation_package_invalid(
    package_id: &str,
    role: NavigationRole,
    problem: NavigationProblem,
    cause: Option<Outcome>,
) -> LabError {
    let code = ResourceToolingCode::PackageBundleNavigationPackageInvalid;
    let outcome = Outcome::new(code)
        .package_id(package_id)
        .navigation_role(role)
        .navigation_problem(problem);
    let outcome = match cause {
        Some(cause) => outcome.caused_by(cause),
        None => outcome,
    };
    LabError::new(
        LabErrorClass::UsageValidation,
        code.as_str(),
        format!("{package_id} cannot be the {role} package: {problem}"),
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// `package_invalid` for a package of the registry whose admission refused it (Workflow #411
/// A25: the developer message names its directory `path`). Workflow #411 A41: its outcome names
/// the directory below the game root (`path`), caused by the admission's own outcome, which
/// names the refused file inside the package and the parser's position where it gives them.
fn package_refused(directory: &str, path: &Path, error: &ContainedTaskError) -> LabError {
    let outcome = Outcome::new(RuntimeErrorCode::PackageInvalid)
        .path(directory)
        .caused_by(error.outcome());
    LabError::package_invalid(format!("{}: {error}", path.display()))
        .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// Workflow #411 A40: whether `issue` is the bundle index refusing `bundle`, the bytes of
/// `bundle.json`, because its pack table holds no pack (the rest of the refusal is unchanged).
fn lists_no_pack(issue: &StandardPackRootIssue, bundle: Option<&[u8]>) -> bool {
    issue.file == STANDARD_PACK_BUNDLE_FILE
        && issue.problem == StandardPackProblem::BundleInvalid
        && bundle
            .and_then(|bytes| serde_json::from_slice::<BundleIndex>(bytes).ok())
            .is_some_and(|index| index.packs.is_empty())
}

/// The outcome `standard_pack_root_invalid` of `issue` in the root file at `path`: its game, its
/// path, its problem and its pointer.
pub(crate) fn root_issue_outcome(
    game: &str,
    path: &Path,
    issue: &StandardPackRootIssue,
) -> Outcome {
    Outcome::new(SharedCode::StandardPackRootInvalid)
        .game(game)
        .path(path)
        .standard_pack_problem(issue.problem)
        .json_pointer(issue.pointer.clone())
}

/// Workflow #479 APP-SYS (`contracts/resource-declarations.md`, "The applications table"): the
/// game root's `applications.json`, when it holds one, held to the contract crate's one check of
/// the member `system_application_ids` of each server's entry (`check_system_application_ids`), as
/// `package bundle` and `resource validate` hold it: the first issue refuses the root
/// (`standard_pack_root_invalid`, `malformed`, at the issue's JSON pointer), and so does a file that
/// does not read as JSON (at the pointer of the document). The rest of the table (its game, its
/// servers, their `application_id`) is not this check's, so a table without the member asks
/// nothing more, and a root without the file answers as before.
pub(crate) fn check_root_applications(root: &Path, game: &str) -> LabResult<()> {
    let path = root.join(STANDARD_PACK_APPLICATIONS_FILE);
    let Some(bytes) = read_bounded(&path)? else {
        return Ok(());
    };
    let refused = |pointer: String| {
        root_invalid(
            game,
            &path,
            &StandardPackRootIssue {
                file: STANDARD_PACK_APPLICATIONS_FILE,
                problem: StandardPackProblem::Malformed,
                pointer,
            },
        )
    };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let table =
        serde_json::from_slice::<serde_json::Value>(bytes).map_err(|_| refused(String::new()))?;
    let Some(servers) = table.get("servers").and_then(serde_json::Value::as_object) else {
        return Ok(());
    };
    for (server, entry) in servers {
        if let Some(rows) = entry.get(SYSTEM_APPLICATION_IDS_MEMBER) {
            check_system_application_ids(server, rows)
                .map_err(|issue| refused(issue.json_pointer()))?;
        }
    }
    Ok(())
}

/// `standard_pack_root_invalid`: the root file at `path` breaks its shape, a limit or a
/// reference.
pub(crate) fn root_invalid(game: &str, path: &Path, issue: &StandardPackRootIssue) -> LabError {
    let code = SharedCode::StandardPackRootInvalid;
    let outcome = root_issue_outcome(game, path, issue);
    LabError::new(
        LabErrorClass::UsageValidation,
        code.as_str(),
        format!("{}: {issue}", path.display()),
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

fn unreadable(path: &Path, error: &io::Error) -> LabError {
    LabError::usage(format!("{}: {error}", path.display()))
}

/// A root file's bytes, `None` when it does not exist. A file that cannot be read, or that
/// exceeds the package input byte limit, is a usage error naming it.
pub(crate) fn read_bounded(path: &Path) -> LabResult<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(path, &error)),
    };
    let limit = DEFAULT_MAX_BUFFERED_PAYLOAD_BYTES as u64;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(path, &error))?;
    if bytes.len() as u64 > limit {
        return Err(LabError::usage(format!(
            "{}: the root file exceeds the package input byte limit",
            path.display()
        )));
    }
    Ok(Some(bytes))
}
