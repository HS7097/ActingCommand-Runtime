// SPDX-License-Identifier: AGPL-3.0-only

//! Deterministic resource compiler and package validation for the optional Lab toolchain.
//!
//! This crate has no live device, scheduler, Runtime, or Lab state authority.

#![forbid(unsafe_code)]
#![allow(clippy::result_large_err)]

// Workflow #464 P1 (register §1.377): `actinglab standard-pack adopt`.
mod adopt;
mod api;
mod authoring;
// Workflow #455 GOALS-PACK-1: a resource repository's `goals.json` held to the game root a written
// bundle makes, for `resource verify`'s and `standard-pack build`'s `bundle` step.
mod bundle_goals;
mod business_catalog;
mod table_bindings;
pub use table_bindings::{
    PolicyTablesRefusal, TableCoverageGap, check_policy_tables, declared_policy_tables,
};
mod codes;
mod declaration_exclusions;
// Workflow #336 PKG-S5 (exec key 66): package bundle writes bundle v4 by `package_id`.
#[cfg(test)]
mod gate_336_pkgs5;
// Workflow #373 NAV-T (exec key 80): the standard-pack cross-check of package bundle and
// standard-pack check, the root files laid beside bundle.json and the reserved package ids;
// Workflow #411 B35: the warning of a pack that declares a shared interrupt page itself.
#[cfg(test)]
mod gate_373_navt;
// Workflow #411 A25 (exec key 113): standard-pack check admits every registry package, with or
// without the navigation root files.
#[cfg(test)]
mod gate_411_a25;
// Workflow #411 B15 R1 (exec key 102): the remedy report of package bundle and standard-pack
// check.
#[cfg(test)]
mod gate_411_b15b;
// Workflow #411 slice E1 (train 0.12.9; A40, A41): `package bundle` and `standard-pack check` say
// why they refuse: a pack table that holds no pack, and the file of a package that does not parse.
#[cfg(test)]
mod gate_411_e1;
// Workflow #411 A32 (slice E3, T3): only the recognition pack a server declares counts.
#[cfg(test)]
mod gate_411_e3;
// Test plan v2.2 E-1 G10 (exec key 33): package bundle and the business catalog.
#[cfg(test)]
mod gate_e1;
// Test plan v2.2 E-4 G4b (exec key 12): the bundle's offline maintenance verdict and the
// Runtime's admission.
#[cfg(test)]
mod gate_e4;

// Workflow #412 Lab B-3 S0, T0-4 (contract key K42): resource restore and a declared operation.
#[cfg(test)]
mod gate_412_b3_s0_restore;

// #386 CF-4: standard-pack check reads a fact reference only under its `requires` entry.
#[cfg(test)]
mod gate_386_cf4;

// #386 CF-5: standard-pack check reads a pool's fact capacity and a projection's fact comparand
// only under their `requires` entry.
#[cfg(test)]
mod gate_386_cf5;

// SS-2b (register §1.225): standard-pack check counts the judged rules' values and warns once per
// rule that declares none.
#[cfg(test)]
mod gate_ss2b;

// SS-2c (register §1.227): standard-pack check counts the rules declared maintenance apart, warns
// of a rule in the other tier than its declaration says, and refuses a declaration of another
// shape.
#[cfg(test)]
mod gate_ss2c;

// #428 SCHED-C1a (register §1.299): standard-pack check counts the rules that write a fixed value
// and says who wrote each fixed value and each valuation block.
#[cfg(test)]
mod gate_sched_c1a;

// #428 COV-1 (register §1.299): standard-pack check counts a rule that declares no value and only
// rides with its chain as a follower, not undeclared, and lists it with the rule it rides with.
#[cfg(test)]
mod gate_cov1;

// #428 SCHED-C1f1 (register §1.303 SC1F-7): standard-pack check lists the consumptions read from
// a fact, each with its key and fallback, and counts such a rule's entry as a declared quantity.
#[cfg(test)]
mod gate_sched_c1f1;

// Workflow #428 CFL-2: standard-pack check names a target whose chain differs from its shared
// read, with and without `pages.json`.
#[cfg(test)]
mod gate_428_cfl2;

// SS-5: standard-pack check refuses a probe on a key the rule's own package does not mark.
#[cfg(test)]
mod gate_ss5;

// Workflow #407 LOAD-1 (register §1.257): a game's loading.json, the packs' loading copies,
// package loading --write and --check, package bundle --loading and standard-pack check.
#[cfg(test)]
mod gate_load1;

// Workflow #444 NOTICES-3 (register §1.336): package bundle --notices and standard-pack check of a
// game root's notices directory.
#[cfg(test)]
mod gate_444_notices3;

// Workflow #453 S8 (register §1.355): standard-pack check answers the models a game root's packs
// need.
#[cfg(test)]
mod gate_453_s8;

// Workflow #455 G-R1 (register §1.356): standard-pack check and package bundle --goals of a game
// root's goal declaration `goals.json`.
#[cfg(test)]
mod gate_455_gr1;

// Workflow #455 G-R2s fix round 3 (register §1.369): the goal check and the composer's input the
// tools read, over real packages, follow every chain link and the remedies' capabilities.
#[cfg(test)]
mod gate_455_gr2s;

// Workflow #464 P3 (register §1.375): the readiness of every pack of a game root, item by item.
#[cfg(test)]
mod gate_464_p3;

// Workflow #464 P1 (register §1.377): standard-pack adopt on a made-up resource repository.
#[cfg(test)]
mod gate_464_p1;

// Workflow #463 V1 (register §1.378): standard-pack check's root check of the variables a game
// root's packages declare.
#[cfg(test)]
mod gate_463_v1;

// Workflow #463 S3-6 (register §1.413): the readiness names a hold's reason and lists each pack's
// own warnings.
#[cfg(test)]
mod gate_463_s36;

// Workflow #463 S3-10 (register §1.417): the plan of a trial, its refusals, and the trial record's
// writer and reader.
#[cfg(test)]
mod gate_463_s310;

// Workflow #463 S3-11 (register §1.418): the run's own refusals, the record of its end, and the
// writer's failure paths.
#[cfg(test)]
mod gate_463_s311;

// Workflow #463 S3-12 (register §1.445): adoption names its offline review, shows the trial of
// its content and warns before enabling.
#[cfg(test)]
mod gate_463_s312;

// Workflow #463 S3-14 (register §1.446): where each pack of a game root stands.
#[cfg(test)]
mod gate_463_s314;

// Workflow #477 PC-1 (register §1.438): standard-pack check of a game root's `pack-catalog.json`,
// the writer `standard-pack catalog`, and the composition that never reads the file.
#[cfg(test)]
mod gate_477_pc1;

// Workflow #477 PC-2 (register §1.462): `standard-pack catalog --refresh` brings a named entry's
// business part up to date from its rules, and `--displays` writes a named entry's display.
#[cfg(test)]
mod gate_477_pc2;

// Workflow #477 CV-1 (register §1.507): version 2 of `pack-catalog.json`, its business part in
// full, written by `standard-pack catalog --schema-version 2`, `--refresh` and `--values` and
// read by `standard-pack check`.
#[cfg(test)]
mod gate_477_cv1;

// Workflow #477 CV-2 (register §1.508): a root whose `schedule.json` names `catalog_business` is
// checked and composed with its rules' business part from `pack-catalog.json`, and
// `standard-pack catalog --cut` switches a root only when both compositions are the same.
#[cfg(test)]
mod gate_477_cv2;

// Workflow #477 CV-2b (register §1.515): `standard-pack adopt` on a switched root writes the
// adopted rule's business part into `pack-catalog.json`, the same bytes adopting before the
// cut-over and cutting over give.
#[cfg(test)]
mod gate_477_cv2b;

// #503 FIXV (register §1.550): the value of a version 2 `pack-catalog.json` takes the signed
// range a rule's fixed value takes, written back by `--refresh` and `--values` and composed from a
// switched root as the file that writes it.
#[cfg(test)]
mod gate_503_fixv;

// Workflow #477 LR-1 (register §1.513): the root check holds a variable a press count reads to a
// cap's range.
#[cfg(test)]
mod gate_477_lr1;

// Workflow #463 S2b-1 (register §1.477): adoption answers each stage's time and checks the
// package root once.
#[cfg(test)]
mod gate_463_s2b1;

// #503 SPC-1 (register §1.567): standard-pack check fails on a rule, held or not, whose outcome a
// member names by a key the rule's package does not declare.
#[cfg(test)]
mod gate_503_spc1;

// Workflow #506 S4 (register §1.572): standard-pack check warns of a rule, held or not, whose
// package presses a dialog's maximum and that does not opt in to its dispatch's values.
#[cfg(test)]
mod gate_506_s4;

// Workflow #482 K1-C: standard-pack check, package bundle --schedule and adopt refuse a rule's
// feedback_stop that names a key its package's mapping declares uncertain.
#[cfg(test)]
mod gate_482_k1c;

// STOP-LINT: standard-pack check, package bundle --schedule and adopt warn of a rule bounded by
// nothing of its own that does not stop on an end of its package on which a run did nothing.
#[cfg(test)]
mod gate_end_not_stopped;

// TIME-LINT and PROFILE-LINT: standard-pack check and package bundle --schedule warn of a clock of
// a rule's trigger that fixes a time no reset gives, and of a server without an activity profile.
#[cfg(test)]
mod gate_time_lint;

// Workflow #479 APP-SYS: package bundle and standard-pack check hold a server's
// `system_application_ids` to the one check of the member.
#[cfg(test)]
mod gate_479_app_sys;

// Realtime S1: package bundle --realtime and standard-pack check hold a game root's
// `realtime.json` to the packages it names, refuse or warn of each problem and warn of a slow
// recognition.
#[cfg(test)]
mod gate_realtime_s1;

// Workflow #522 C2a: package bundle --display-calibration and standard-pack check hold a game
// root's `display-calibration.json` to its page list and feature packages and refuse or warn of
// each problem at its pointer.
#[cfg(test)]
mod gate_522_c2a;

// Workflow #522: the anchors' cross-check over the packages of a game root.
#[cfg(test)]
mod gate_522_anchor_crosscheck;

// Workflow #522 BOOK-B6: standard-pack check and package bundle --schedule list the bookings the
// packages declare and warn of a booked key nothing reads and of a rule's amount that is not the
// one its package books.
#[cfg(test)]
mod gate_522_book_b6;

// package bundle and standard-pack check tell of each page whose required targets a popup that
// darkens the screen does not fail, and refuse nothing.
#[cfg(test)]
mod gate_brightness_hint;

// package bundle and standard-pack check hold the member `unknown_screen` of a game root's
// `interrupts.json` to its words once normalized and to every feature package's targets.
#[cfg(test)]
mod gate_unknown_screen_s1;

// D1 (the coordinator's ruling of 12-08 on the Lab's gaps): standard-pack check refuses a root
// whose packages' variables break the root check.
#[cfg(test)]
mod gate_variable_block;

mod maa_task_graph;
// Workflow #444 NOTICES-3: a notices directory on disk, held to the contract crate's rules.
mod notices_directory;
mod package_directory;
// Workflow #407 LOAD-1: `package loading`, and the check `package bundle` and `standard-pack
// check` run with it.
mod package_loading;
mod package_publish;
mod package_validate;
// Workflow #463 V3: `package variables`, what one package's control declaration declares.
mod package_variables;
// #463 PRIV-1: a root's `privacy-zones.json`, and the comparison of a package's read regions.
mod privacy_zones;
mod resource_convert;
mod resource_restore;
mod standard_pack_anchors;
// Workflow #522 BOOK-B6: the bookings of a game root's packages in `package bundle --schedule` and
// `standard-pack check`.
mod standard_pack_bookings;
// The hint of a page that is recognised below a popup that darkens the screen, in `package bundle`
// and `standard-pack check`.
mod standard_pack_brightness;
// Workflow #477 PC-1: `standard-pack catalog`, the writer of a game root's `pack-catalog.json`.
mod standard_pack_catalog;
mod standard_pack_check;
// Workflow #522 C2a: `display-calibration.json` in `package bundle --display-calibration` and
// `standard-pack check`.
mod standard_pack_display_calibration;
// Workflow #455 G-R1: `goals.json` in `package bundle --goals` and `standard-pack check`.
mod standard_pack_goals;
// Realtime S1: `realtime.json` in `package bundle --realtime` and `standard-pack check`.
mod standard_pack_realtime;
// ROUT-L RL-1a: `schedule.json` in `package bundle`, `standard-pack check` and `compose`.
mod standard_pack_schedule;
// Workflow #464 P3: `standard-pack ready`, the one function that judges a pack's readiness.
mod standard_pack_ready;
// Workflow #463 S3-10: `standard-pack trial`, its plan, its refusals and its record.
mod standard_pack_trial;
// Workflow #463 S3-14: `standard-pack status`, where each pack of a game root stands.
mod standard_pack_status;
// The member `unknown_screen` of `interrupts.json` in `package bundle` and `standard-pack check`:
// its words once normalized and the targets it names in every feature package; and what the Lab's
// offline trial of a saved frame reads of a game root (`unknown-screen probe`).
mod standard_pack_unknown_screen;
// Workflow #526 standby: the Lab's row `standby`, the registered standby packages of a game root,
// each judged by the kernel's one judgement.
mod standby_packages;

pub use adopt::{
    AdoptClass, AdoptCoverage, AdoptDecision, AdoptSource, AdoptWorktree, DerivedDrift,
    DerivedFrom, DerivedMember, GivenMember, NotJudgedBecause, PACK_DECISION_SCHEMA,
    RecordingReview, RootEntryChange, StandardPackAdoptRequest, StandardPackAdoptResponse,
    ValueNotJudged, ValueWait, standard_pack_adopt,
};
// Workflow #463 AC-1: what adoption asks of the Lab (the one judgement of a recording, #463 S3-17,
// and the one runner of a regression case), and the cases it answers; fix round 1: the cases run
// as a set, listed by `resource regression`'s rule, and the judgement's refusal told apart.
pub use adopt::{
    AdoptCaseAt, AdoptCaseRun, AdoptCaseVerdict, AdoptCases, AdoptCasesRun, AdoptLab,
    CaseNotProven, ReadyNotRead, ReadyRefused, RecordingReady,
};
// Workflow #463 AD-1: the warnings an adoption counts, those that name another package.
pub use adopt::OtherPackagesWarnings;
// Workflow #463 S2b-1: an adoption's stages and their times.
pub use adopt::{AdoptStage, AdoptStageTime, AdoptTimings};
pub use api::*;
pub use authoring::*;
pub use bundle_goals::{
    BundleGoalFile, BundleGoals, BundleGoalsRequest, BundleGoalsVerdict, check_bundle_goals,
};
pub use business_catalog::*;
// Workflow #463 AC-1: the word of the cases an adoption took.
pub use codes::AdoptCasesState;
pub use codes::ResourceToolingCode;
// Workflow #464 P3: the readiness items, problems and unjudged words; fix round 1: a pack's four
// answers and its supporting parts.
pub use codes::{
    ReadinessItem, ReadinessProblem, ReadinessRole, ReadinessState, ReadinessUnjudged,
};
pub use declaration_exclusions::{
    DECLARATION_EXCLUSIONS_FILE, DECLARATION_EXCLUSIONS_SCHEMA, DeclarationExclusions,
};
pub use maa_task_graph::{
    MaaFact, MaaFactOrigin, MaaFactSource, MaaFactValue, MaaTaskFacts, MaaTaskGraph,
    MaaTaskGraphStats, compile_maa_task_graph,
};
pub use package_directory::package_bundle;
pub use package_loading::package_loading;
// Workflow #407 LOAD-2: `actinglab resource validate` of `loading.json` and a pack's copy.
pub use package_loading::{check_loading_root_file, check_pack_loading_copy};
pub use package_publish::{
    PackagePublicationCommit, PackagePublicationTransaction, PublishedPackageReader,
    open_published_package,
};
pub use package_validate::validate_package;
pub use package_variables::package_variables;
// #463 PRIV-1: the sensitive-zone declaration's reader, the comparison and their words.
pub use codes::{PrivacyRectKind, PrivacyUnseenKind, PrivacyZoneKind};
pub use privacy_zones::{
    PRIVACY_ZONES_FILE, PRIVACY_ZONES_SCHEMA, PrivacyBase, PrivacyCase, PrivacyComparison,
    PrivacyDeclaration, PrivacyExemption, PrivacyExtent, PrivacyFinding, PrivacyPlace,
    PrivacyUnseen, PrivacyZone, PublicPrivacyZones, compare_privacy_zones,
};
pub use resource_convert::{
    Bundle, OperationParser, ParseOutputs, ResolvedResourceRoot, canonical_game, canonical_locale,
    canonical_server, resolve_resource_root, validate_maa_semantic_declarations,
};
pub use resource_restore::*;
pub use standard_pack_catalog::{cut_standard_pack_catalog, write_standard_pack_catalog};
pub use standard_pack_check::check_standard_pack_root;
pub use standard_pack_display_calibration::read_probe_calibration;
pub use standard_pack_ready::{
    InstallationRead, ItemState, PackReadiness, ReadinessAnswer, ReadinessBasis, ReadinessBinding,
    ReadinessHold, ReadinessInstallation, ReadinessModel, ReadinessSuspension,
    StandardPackReadiness, StandardPackReadyRequest, judge_standard_pack_readiness,
};
pub use standard_pack_schedule::{
    StandardPackComposeRequest, StandardPackComposeResponse, compose_standard_packs,
};
// Workflow #463 S3-10: the trial's plan and refusals, and the record's writer and reader; fix
// round 2: the one test of an installed root along a path, `installed_root_containing`; fix round
// 3: the record's own plan type and the writer's answer.
pub use codes::{TrialRecordProblem, TrialStatePlace};
// Workflow #463 S3-11: the run's offline parts: its own refusals and the record of its end; the
// word of a collected run that is not the trial's; fix round 2: the record of a run, whatever its
// content.
pub use codes::TrialCollectProblem;
// Workflow #463 S3-8, S3-9 fix round 1: what the answer of a trial's run knows of a run the
// Runtime confirmed nothing of.
pub use codes::TrialRunUnconfirmed;
// Workflow #463 S3-12: the latest trial of an adopted content, as adopt's review answers it; the
// train of S3-12 and S3-14: the one summary of a content's trials, which adoption and the status
// row answer alike (`TrialSummary`, `TrialReference`, `TrialNotRead`, `trial_summary`).
pub use codes::TrialState;
pub use standard_pack_trial::{
    CONTENT_PREFIX_DIGITS, MAX_AUTHORIZATION_BYTES, PACK_TRIAL_SCHEMA, PackTrialRecord,
    StandardPackTrialAnswer, StandardPackTrialRequest, TRIALS_DIRECTORY, TrialDeclaredEnd,
    TrialEndKind, TrialIrreversible, TrialIrreversibleBasis, TrialNotRead, TrialPlan,
    TrialPrerequisite, TrialRecordPlan, TrialReference, TrialRunEnd, TrialRunRequirement,
    TrialSummary, TrialValueSource, TrialVariable, WrittenTrialRecord, check_trial_run,
    check_trial_state_dir, installed_root_containing, latest_trial_record,
    plan_standard_pack_trial, trial_record_of_run, trial_record_path, trial_records, trial_summary,
    write_trial_record,
};
// Workflow #463 S3-14: the one read of where each pack of a game root stands, and its words.
pub use codes::{AuthorizationUnrecorded, EnabledState, PackAuthorization, StageState};
pub use standard_pack_status::{
    CheckoutContent, EnabledStateCounts, MissingItem, PackEnabled, PackFormed, PackStatus,
    StageStateCounts, StandardPackStatus, StandardPackStatusRequest, standard_pack_status,
};
// Workflow #463 S3-15a: what `--installation` hands the status (the placement journals, the
// suspension report and the composed bindings), what it answers of them, its word for pairs not
// read and its two refusals.
pub use codes::PairsUnread;
pub use standard_pack_status::{
    EnabledAuthorization, InstallationJournals, InstallationPairs, InstallationReading, PackPairs,
    PairStatus, PairSuspended, PlacementAuthorization, StatusInstallation,
    standard_pack_status_with, status_installation_unbuilt, status_root_not_installed,
};
// Workflow #463 S3-15a fix round 1: the composed bindings with the warnings of their reading.
pub use standard_pack_status::ComposedBindings;
// What the Lab's offline trial of a saved frame reads of a game root's `unknown_screen`.
pub use standard_pack_unknown_screen::{
    UnknownScreenFeatures, UnknownScreenRoot, read_unknown_screen_root,
};
// Workflow #526 standby: the listing of a game root's registered standby packages, and the words it
// refuses one by, the kernel's.
pub use actingcommand_execution_kernel::StandbyProblem;
pub use standby_packages::{StandbyPackages, standby_packages};
