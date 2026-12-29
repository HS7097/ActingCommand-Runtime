// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #288 A2b, Workflow #336 PKG-S5 (option 丙): `package bundle` lays out the standard
//! package's resource section: one directory per task pack, named by the `package_id` its control
//! declares (`packs/<package_id>`), and its bundle index v4. Each pack is read through the
//! loader's own snapshot, copied, and its copy admitted in full by its path; no digest of a pack
//! is computed. Workflow #373 NAV-T (M-373 v1.1 §3.1, §3.9): the standard-pack root files given
//! (`pages.json`, `interrupts.json`, `navigation.json`) are checked with the game root the
//! bundle makes, its packages cross-checked for the parts the files name them for
//! (`standard_pack_check`), and laid beside `bundle.json` byte for byte. ROUT-L RL-1a: so is
//! `schedule.json` (`--schedule`), checked by the Runtime's composer (`standard_pack_schedule`)
//! and, as `standard-pack check` checks it after the composition, a store update rule's cooldown,
//! a probe's key and (#503 SPC-1 fix round 1) the outcome keys its rules name; Workflow #522
//! BOOK-B6: with it the answer lists the bookings the packs declare and warns of them
//! (`standard_pack_bookings`).
//! Workflow #392 DA-4: and `display-layout.json` (`--display-layout`), checked by the root reader.
//! Workflow #407 LOAD-1: with `--loading`, every pack's loading copy is checked as `package
//! loading --check` checks it before anything is written, and `loading.json` with the templates it
//! declares is laid beside `bundle.json` (`loading/`), for audit only; without it, a pack that
//! carries a loading copy is refused (`package_loading`). Workflow #444 NOTICES-3: with
//! `--notices <directory>`, the directory is held to the contract crate's notices rules before
//! anything is written (`notices_directory`), and its files are laid byte for byte into
//! `notices/` beside `bundle.json`, last; it is not listed in `bundle.json`, and no
//! `interfaces.json` is written either way. Workflow #455 G-R1: with `--goals`, `goals.json` is
//! read after the composition and its references held to the bundle's root (`standard_pack_goals`,
//! no table: the bundle holds none); a refused file refuses the bundle, and an accepted one is laid
//! beside `bundle.json` byte for byte with the other root files. Workflow #455 RR1: so is
//! `--goal-tables`, `goal-tables.json`, by the same check. Realtime S1: and `--realtime`,
//! `realtime.json`, held to the packages it names (`standard_pack_realtime`). Workflow #522 C2a:
//! and `--display-calibration`, `display-calibration.json`, held to the bundle's page list and
//! feature packages (`standard_pack_display_calibration`). Since 0.12.185 the member
//! `unknown_screen` of `--interrupts` is held to the bundle's feature packages too
//! (`standard_pack_unknown_screen`).

use crate::codes::ResourceToolingCode;
use crate::notices_directory::{NoticesDirectory, bundle_source};
use crate::package_loading::{LoadingRoot, check_loading, named_packs, stale_copies};
use crate::standard_pack_bookings::{
    declared_bookings, differing_booking_amounts, unread_booking_keys,
};
use crate::standard_pack_check::{
    RootFileInputs, RuleOutcomes, cross_check_admitted, probe_keys_marked, rule_ends_not_stopped,
    rule_outcome_undeclared, rule_stop_uncertain, schedule_time_warnings, store_update_cooldowns,
    uncertain_rule_stops, undeclared_rule_outcomes,
};
use crate::standard_pack_display_calibration::display_calibration_findings;
use crate::standard_pack_goals::{GoalFiles, goal_issues, refuse_goals, root_irreversibility};
use crate::standard_pack_realtime::realtime_findings;
use crate::standard_pack_schedule::{ScheduleReport, report_schedule, switched_catalog};
use crate::standard_pack_unknown_screen::unknown_screen_findings;
use crate::{PackageBundleRequest, PackageBundleResponse, StandardPackBooking};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    BundleIndex, BundleIndexVersion, BundleMaintenance, BundlePack, LabError, LabErrorClass,
    LabResult, MaintenanceUse, STANDARD_PACK_LOADING_DIRECTORY, STANDARD_PACK_LOADING_FILE,
    STANDARD_PACK_NOTICES_DIRECTORY, SYSTEM_APPLICATION_IDS_MEMBER, check_system_application_ids,
    package_id_names_one_path_segment, reserved_package_id,
};
use actingcommand_execution_kernel::{NavigationPackageDescriptor, TaskPackageDescriptor};
use actingcommand_execution_kernel::{PreparedContainedTask, validate_bundle_maintenance};
use actingcommand_pack_containment::{Containment, ContainmentError, InstanceId};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const APPLICATIONS_SCHEMA: &str = "actingcommand.applications.v1";
/// The standard package's pack directory (`packs/<package_id>`), where a bundle lays out the
/// packs of `--packs-root`.
const PACKS_DIRECTORY: &str = "packs";
/// The read and the admission of one pack directory share one deadline.
pub(crate) const PACK_DEADLINE: Duration = Duration::from_secs(60);

/// Workflow #411 E3: the deadline a gate test hands an admission by path. A gate file reads no
/// clock (test plan v2.2 §2.1 guard 3); this deadline only bounds the admission, which never takes
/// this long, so it decides nothing (the CD-27 D2 (a) form).
#[cfg(test)]
pub(crate) fn admission_deadline() -> Instant {
    Instant::now() + PACK_DEADLINE
}

/// The identity a pack's control declaration states, read from its admitted bundle.
struct PackIdentity {
    game: String,
    package_id: String,
    server: String,
    entry_task_id: String,
}

/// Writes `<out>.part` and renames it to `out` only once every pack was copied under its
/// `package_id`, admitted and indexed; a failure leaves `<out>.part` in place and says so.
pub fn package_bundle(request: PackageBundleRequest) -> LabResult<PackageBundleResponse> {
    package_bundle_with(request, RuleOutcomes::Judged)
}

/// [`package_bundle`]; #503 SPC-1 fix round 1 (register §1.567): with `outcomes`
/// [`RuleOutcomes::Deferred`] (`standard-pack adopt`, whose check tree's root check judges them
/// with the adopted rule's own keys first), `--schedule`'s rule outcomes are not judged here.
pub(crate) fn package_bundle_with(
    request: PackageBundleRequest,
    outcomes: RuleOutcomes,
) -> LabResult<PackageBundleResponse> {
    let out = absolute(&request.out)?;
    let name = out
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| LabError::usage(format!("--out {} names no directory", out.display())))?;
    let staging = out.with_file_name(format!("{name}.part"));
    for path in [&out, &staging] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(bundle_error(
                ResourceToolingCode::PackageBundleOutExists,
                format!(
                    "{} already exists; package bundle only writes a new directory",
                    path.display()
                ),
            ));
        }
    }
    let applications_bytes = fs::read(&request.applications).map_err(|error| {
        bundle_error(
            ResourceToolingCode::PackageBundleApplicationsInvalid,
            format!("{}: {error}", request.applications.display()),
        )
    })?;
    let applications = Applications::parse(&applications_bytes)?;
    let root_files = RootFileInputs::read(&request.root_files)?;
    let directories = pack_directories(&absolute(&request.packs_root)?)?;
    // Workflow #407 LOAD-1: every pack's loading copy, before anything is written.
    let loading = match root_files.loading() {
        Some(root_file) => Some(check_loading(root_file, &applications.game, &directories)?),
        None => {
            stale_copies(&applications.game, &named_packs(&directories))?;
            None
        }
    };
    // Workflow #444 NOTICES-3: the notices directory, held to its rules with the packs the bundle
    // will list, before anything is written.
    let notices = request
        .root_files
        .notices
        .as_deref()
        .map(|directory| bundle_source(directory, &applications.game, &named_packs(&directories)))
        .transpose()?;
    fs::create_dir(&staging).map_err(|error| write_error(&staging, error))?;
    write_bundle(
        &staging,
        &applications,
        &applications_bytes,
        &directories,
        request,
        &root_files,
        outcomes,
    )
    .and_then(|written| {
        let WrittenBundle {
            index,
            warnings,
            schedule,
            resource_bookings,
        } = written;
        if let Some(loading) = &loading {
            lay_loading(&staging, loading)?;
        }
        if let Some(notices) = &notices {
            lay_notices(&staging, notices)?;
        }
        fs::rename(&staging, &out).map_err(|error| write_error(&out, error))?;
        // #428 COV-1: the chain followers, none without `--schedule`.
        let benefit_followers = schedule
            .as_ref()
            .map(|report| report.benefit_followers.clone())
            .unwrap_or_default();
        // #428 SCHED-C1f1: the consumptions read from a fact, absent without `--schedule`.
        let consumption_facts = schedule
            .as_ref()
            .map(|report| report.consumption_facts.clone());
        Ok(PackageBundleResponse {
            status: "written".to_string(),
            out: out.display().to_string(),
            index,
            warnings,
            benefit_coverage: schedule.as_ref().map(|report| report.benefit_coverage),
            benefit_provenance: schedule.map(|report| report.benefit_provenance),
            benefit_followers,
            consumption_facts,
            resource_bookings,
        })
    })
    .map_err(|mut error| {
        error.message = format!(
            "{}; the incomplete output remains at {}",
            error.message,
            staging.display()
        );
        error
    })
}

/// What [`write_bundle`] wrote and found.
struct WrittenBundle {
    index: BundleIndex,
    warnings: Vec<Outcome>,
    /// `--schedule`'s report, its warnings moved into the bundle's; `None` without the file.
    schedule: Option<ScheduleReport>,
    /// Workflow #522 BOOK-B6: with `--schedule`, the bookings the packs declare; empty without it.
    resource_bookings: Vec<StandardPackBooking>,
}

/// The bundle of `request` (its `source` and `maintenance` here; the rest was read by
/// [`package_bundle_with`]) written into `staging`; `outcomes` says whether `--schedule`'s rule
/// outcomes are judged here (#503 SPC-1 fix round 1).
fn write_bundle(
    staging: &Path,
    applications: &Applications,
    applications_bytes: &[u8],
    directories: &[PathBuf],
    request: PackageBundleRequest,
    root_files: &RootFileInputs,
    outcomes: RuleOutcomes,
) -> LabResult<WrittenBundle> {
    let PackageBundleRequest {
        source,
        maintenance,
        ..
    } = request;
    // `--schedule`'s report, its warnings moved into the bundle's: SS-2b's coverage and
    // SCHED-C1a's provenance.
    let mut schedule_report = None;
    // Workflow #522 BOOK-B6: with `--schedule`, the bookings the packs declare.
    let mut resource_bookings = Vec::new();
    let packs_dir = staging.join("packs");
    fs::create_dir(&packs_dir).map_err(|error| write_error(&packs_dir, error))?;
    let mut containment = Containment::for_metadata_validation();
    let mut packs = Vec::new();
    let mut descriptors = Vec::new();
    // Workflow #373 NAV-T: with root files every pack is admitted for real, once, for both the
    // maintenance check and the cross-check.
    let describe = maintenance.is_some() || !root_files.is_empty();
    let mut admitted = BTreeMap::<String, NavigationPackageDescriptor>::new();
    let mut named = BTreeMap::<String, PathBuf>::new();
    for directory in directories {
        let entries = containment
            .snapshot_content_directory(directory, Instant::now() + PACK_DEADLINE)
            .map_err(|error| pack_error(directory, error))?;
        // Only the control declaration and the resource tree enter the standard package.
        let files = entries
            .into_iter()
            .filter(|(path, _)| path == "control.json" || path.starts_with("resources/"))
            .collect::<BTreeMap<_, _>>();
        // The pack's directory is named by the `package_id` its control declares (bundle v4).
        let package_id = declared_package_id(directory, &files)?;
        if let Some(first) = named.insert(package_id.clone(), directory.clone()) {
            return Err(bundle_error(
                ResourceToolingCode::PackageBundleIndexInvalid,
                format!(
                    "{} and {} both declare package_id {package_id:?}; a bundle holds one pack per \
                     package_id",
                    first.display(),
                    directory.display()
                ),
            ));
        }
        let target = packs_dir.join(&package_id);
        fs::create_dir(&target).map_err(|error| write_error(&target, error))?;
        for (path, bytes) in &files {
            let file = path
                .split('/')
                .fold(target.clone(), |parent, part| parent.join(part));
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).map_err(|error| write_error(parent, error))?;
            }
            write_new(&file, bytes)?;
        }
        // The copy is read again and admitted in full by its path.
        let identity = if describe {
            let package = PreparedContainedTask::describe_navigation_path(
                "package-bundle",
                &target,
                Instant::now() + PACK_DEADLINE,
            )
            .map_err(|error| LabError::package_invalid(format!("{}: {error}", target.display())))?;
            let descriptor = package.descriptor().clone();
            let identity = PackIdentity {
                game: descriptor.game().to_owned(),
                package_id: descriptor.package_id().to_owned(),
                server: descriptor.server().to_owned(),
                entry_task_id: descriptor.entry_task_id().to_owned(),
            };
            admitted.insert(package_id.clone(), package);
            descriptors.push(descriptor);
            identity
        } else {
            admit(&mut containment, &target, Instant::now() + PACK_DEADLINE)?
        };
        if identity.package_id != package_id {
            return Err(bundle_error(
                ResourceToolingCode::PackageBundleIndexInvalid,
                format!(
                    "{}: the admitted pack names package_id {:?}, not {package_id:?}",
                    directory.display(),
                    identity.package_id
                ),
            ));
        }
        if identity.game != applications.game || !applications.servers.contains(&identity.server) {
            return Err(bundle_error(
                ResourceToolingCode::PackageBundlePackMismatch,
                format!(
                    "{}: pack {} declares game {:?} and server {:?}; the applications table has game {:?} and servers {:?}",
                    directory.display(),
                    identity.package_id,
                    identity.game,
                    identity.server,
                    applications.game,
                    applications.servers
                ),
            ));
        }
        packs.push(BundlePack {
            path: format!("packs/{}", identity.package_id),
            package_id: identity.package_id,
            server: identity.server,
            entry_task_id: identity.entry_task_id,
            file_count: files.len() as u64,
            byte_count: total_bytes(files.values()),
        });
    }
    packs.sort_by(|left, right| left.package_id.cmp(&right.package_id));
    for (server, package_id) in &applications.defaults {
        if !packs
            .iter()
            .any(|pack| &pack.package_id == package_id && &pack.server == server)
        {
            return Err(bundle_error(
                ResourceToolingCode::PackageBundleDefaultPackageMissing,
                format!(
                    "servers.{server}.default_package_id {package_id:?} names no pack of server {server:?}"
                ),
            ));
        }
    }
    let mut warnings = maintenance
        .as_deref()
        .map(|maintenance| undeclared_recognition_packs(maintenance, &descriptors))
        .unwrap_or_default();
    let qualify = maintenance.is_some();
    let index = BundleIndex {
        schema_version: BundleIndexVersion::V4,
        game: applications.game.clone(),
        source,
        packs,
        maintenance,
        tables: None,
    };
    if qualify {
        validate_bundle_maintenance(&index, &descriptors).map_err(|error| {
            bundle_error(
                ResourceToolingCode::PackageBundleMaintenanceInvalid,
                error.to_string(),
            )
        })?;
    }
    index.validate().map_err(|error| {
        bundle_error(
            ResourceToolingCode::PackageBundleIndexInvalid,
            error.to_string(),
        )
    })?;
    let mut encoded = serde_json::to_vec_pretty(&index).map_err(|error| {
        bundle_error(
            ResourceToolingCode::PackageBundleIndexInvalid,
            error.to_string(),
        )
    })?;
    encoded.push(b'\n');
    let bundle_path = staging.join("bundle.json");
    if !root_files.is_empty() {
        // Workflow #373 NAV-T: the game root this bundle makes, checked as every reader checks
        // it, and its packages cross-checked for their parts; the report joins the warnings.
        let root = root_files.root(&applications.game, &bundle_path, &encoded)?;
        let (found, admitted) = cross_check_admitted(
            &applications.game,
            &root,
            &|directory: &str| packs_dir.join(directory),
            admitted,
        )?;
        warnings.extend(found);
        // The owner's direction of 12-25: the member `unknown_screen` of `--interrupts`, held to
        // its words once normalized and to every feature package's targets, as `standard-pack
        // check` holds it.
        if let Some(interrupts) = root_files.interrupts() {
            let found =
                unknown_screen_findings(&root, &|directory: &str| packs_dir.join(directory))?;
            refuse_goals(&applications.game, &interrupts.path, &found.issues)?;
        }
        // ROUT-L RL-1a: `--schedule`, composed with this root as the Runtime composes it; SS-2b:
        // with the judged rules' coverage and one warning per judged rule that declares no value;
        // SCHED-C1a: and who wrote their fixed values and the pools' valuation blocks.
        if let Some(schedule) = root_files.schedule() {
            // Workflow #455 G-R2s: with every package of the root read as the goal check reads
            // it, so the composition marks what the Runtime's would.
            let irreversible =
                root_irreversibility(&root, &|directory: &str| packs_dir.join(directory));
            let mut report = report_schedule(
                &applications.game,
                &root,
                index.maintenance(),
                &schedule.bytes,
                &schedule.path,
                &irreversible.packages,
            )?;
            // G-R2s fix round 1: an unreadable package's warning carries the reader's refusal.
            warnings.extend(
                irreversible.with_causes(&applications.game, std::mem::take(&mut report.warnings)),
            );
            schedule_report = Some(report);
            // UPD-1 fix round 1 (review L6): a store update rule needs a cooldown.
            store_update_cooldowns(
                &applications.game,
                &root,
                &schedule.bytes,
                &schedule.path,
                &|directory: &str| packs_dir.join(directory),
            )?;
            // SS-5: a probe names a key its rule's own package reads.
            probe_keys_marked(
                &applications.game,
                &root,
                &schedule.bytes,
                &schedule.path,
                &|directory: &str| packs_dir.join(directory),
            )?;
            // #503 SPC-1 fix round 1 (register §1.567): every outcome key a member names of a
            // rule's outcome, held or not, is one the rule's package declares, by the check's own
            // step; deferred, the caller's root check judges them.
            if outcomes == RuleOutcomes::Judged {
                let undeclared = undeclared_rule_outcomes(
                    &applications.game,
                    &root,
                    &schedule.bytes,
                    &schedule.path,
                    &|directory: &str| packs_dir.join(directory),
                )?;
                if let Some(first) = undeclared.first() {
                    return Err(rule_outcome_undeclared(
                        &applications.game,
                        &schedule.path,
                        first,
                    ));
                }
                // Workflow #482 K1-C: and no rule's `feedback_stop` names an uncertain end.
                let uncertain = uncertain_rule_stops(
                    &applications.game,
                    &root,
                    &schedule.bytes,
                    &schedule.path,
                    &|directory: &str| packs_dir.join(directory),
                )?;
                if let Some(first) = uncertain.first() {
                    return Err(rule_stop_uncertain(
                        &applications.game,
                        &schedule.path,
                        &first.reference.file_pointer(),
                        first,
                    ));
                }
                // STOP-LINT: and one warning per end on which a run did nothing that a rule,
                // bounded by nothing of its own, does not stop on; nothing is refused (deferred,
                // the caller's root check warns of them).
                warnings.extend(rule_ends_not_stopped(
                    &applications.game,
                    &root,
                    &schedule.bytes,
                    &schedule.path,
                    &|directory: &str| packs_dir.join(directory),
                )?);
                // TIME-LINT and PROFILE-LINT: and each clock of a rule's trigger that fixes a time
                // no reset of the file gives, and each server of the rules without an activity
                // profile; warnings only (deferred, the caller's root check warns of them).
                warnings.extend(schedule_time_warnings(
                    &applications.game,
                    &root,
                    &schedule.bytes,
                    &schedule.path,
                )?);
                // Workflow #522 BOOK-B6: and each booked key nothing reads, and each rule's amount
                // that is not the one its pack books; warnings only (deferred, the caller's root
                // check warns of them).
                warnings.extend(unread_booking_keys(
                    &applications.game,
                    &root,
                    index.maintenance(),
                    &admitted,
                )?);
                warnings.extend(differing_booking_amounts(
                    &applications.game,
                    &root,
                    &schedule.bytes,
                    &schedule.path,
                    &admitted,
                )?);
            }
            resource_bookings = declared_bookings(
                &root,
                &admitted,
                (outcomes == RuleOutcomes::Judged).then_some(&mut warnings),
            )?;
        }
        // Workflow #455 G-R1 (register §1.356): `--goals`, after the composition; a refused file
        // refuses the bundle as a refused root file does. Workflow #463 V1: no entry takes a
        // table any more, and a placement is held to the variables the bundle's packs declare.
        // Workflow #455 RR1 (register §1.535): `--goal-tables` with it, by the same check; a
        // refused `goals.json` refuses the bundle first, then a refused `goal-tables.json`.
        if root_files.goals().is_some() || root_files.goal_tables().is_some() {
            // Workflow #477 CV-2: a `--schedule` that names `catalog_business` is held with the
            // `pack-catalog.json` beside it, as its composition above was.
            let catalog = match root_files.schedule() {
                Some(schedule) => switched_catalog(&schedule.bytes, &schedule.path)?,
                None => None,
            };
            let issues = goal_issues(
                &applications.game,
                &root,
                root_files
                    .schedule()
                    .map(|schedule| (schedule.bytes.as_slice(), schedule.path.as_path())),
                catalog.as_deref(),
                GoalFiles {
                    goals: root_files.goals().map(|goals| goals.bytes.as_slice()),
                    tables: root_files
                        .goal_tables()
                        .map(|tables| tables.bytes.as_slice()),
                },
                &|directory: &str| packs_dir.join(directory),
            )?;
            if let Some(goals) = root_files.goals() {
                refuse_goals(&applications.game, &goals.path, &issues.goals)?;
            }
            if let Some(tables) = root_files.goal_tables() {
                refuse_goals(&applications.game, &tables.path, &issues.tables)?;
            }
        }
        // Realtime S1 (the coordinator's rulings of 12-20): `--realtime`, held to the packages it
        // names; a refused file refuses the bundle as a refused `goals.json` does, and an accepted
        // one adds one warning per entry whose package recognises slowly.
        if let Some(realtime) = root_files.realtime() {
            let found = realtime_findings(
                &applications.game,
                &root,
                &realtime.bytes,
                &|directory: &str| packs_dir.join(directory),
            )?;
            refuse_goals(&applications.game, &realtime.path, &found.issues)?;
            warnings.extend(found.warnings);
        }
        // Workflow #522 C2a: `--display-calibration`, held to the bundle's page list and feature
        // packages; a refused file refuses the bundle as a refused `goals.json` does. Since 0.12.198
        // an accepted one adds one hint per page whose marks lie too near their anchors.
        if let Some(calibration) = root_files.display_calibration() {
            let found = display_calibration_findings(
                &applications.game,
                &root,
                &calibration.bytes,
                &|directory: &str| packs_dir.join(directory),
            )?;
            refuse_goals(&applications.game, &calibration.path, &found.issues)?;
            warnings.extend(found.hints);
        }
    }
    write_new(&staging.join("applications.json"), applications_bytes)?;
    write_new(&bundle_path, &encoded)?;
    for (name, file) in root_files.files() {
        write_new(&staging.join(name), &file.bytes)?;
    }
    Ok(WrittenBundle {
        index,
        warnings,
        schedule: schedule_report,
        resource_bookings,
    })
}

/// Workflow #407 LOAD-1: `loading.json` and every template it declares, byte for byte, beside
/// `bundle.json` (`loading/<file>.png`), after the other root files.
fn lay_loading(staging: &Path, loading: &LoadingRoot) -> LabResult<()> {
    write_new(&staging.join(STANDARD_PACK_LOADING_FILE), &loading.bytes)?;
    let directory = staging.join(STANDARD_PACK_LOADING_DIRECTORY);
    fs::create_dir(&directory).map_err(|error| write_error(&directory, error))?;
    for (template, bytes) in &loading.templates {
        let file = template
            .split('/')
            .fold(staging.to_owned(), |parent, part| parent.join(part));
        write_new(&file, bytes)?;
    }
    Ok(())
}

/// Workflow #444 NOTICES-3: every file of the checked notices directory, byte for byte, as
/// `notices/<path>` beside `bundle.json`, its name as the source spells it, after the other root
/// files.
fn lay_notices(staging: &Path, notices: &NoticesDirectory) -> LabResult<()> {
    let directory = staging.join(STANDARD_PACK_NOTICES_DIRECTORY);
    fs::create_dir(&directory).map_err(|error| write_error(&directory, error))?;
    for (path, bytes) in notices.files() {
        let file = path
            .split('/')
            .fold(directory.clone(), |parent, segment| parent.join(segment));
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|error| write_error(parent, error))?;
        }
        write_new(&file, bytes)?;
    }
    Ok(())
}

/// The `package_id` a pack source's `control.json` declares, which names the pack's directory
/// (`packs/<package_id>`): one path segment, and never a name the game root reserves (its
/// `tables` directory, Workflow #357 M-357a §2.1; Workflow #373 NAV-T, M-373 §3.1: a root file's
/// `<kind>.json`, `<name>.part`, `<name>.old-<unix_ms>`). The full admission of the copy checks
/// the rest.
fn declared_package_id(directory: &Path, files: &BTreeMap<String, Vec<u8>>) -> LabResult<String> {
    let package_id = files
        .get("control.json")
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .and_then(|control| control.get("package_id")?.as_str().map(str::to_owned))
        .ok_or_else(|| {
            LabError::package_invalid(format!(
                "{}: control.json declares no string package_id",
                directory.display()
            ))
        })?;
    if !package_id_names_one_path_segment(&package_id) || reserved_package_id(&package_id) {
        return Err(bundle_error(
            ResourceToolingCode::PackageBundleIndexInvalid,
            format!(
                "{}: package_id {package_id:?} cannot name its directory packs/<package_id> (one \
                 path segment, not a name the game root reserves: tables, <kind>.json, \
                 <name>.part, <name>.old-<unix_ms>)",
                directory.display()
            ),
        ));
    }
    Ok(package_id)
}

/// Workflow #384 D2-S2 (D2 model §3.2): a pack that only navigates and reads (it qualifies as a
/// recognition maintenance package: marks, no designated operation, no stability termination,
/// not recognize-only) belongs to the standard package's one recognition maintenance package;
/// each such pack the declarations do not name for `recognition` is one
/// `recognition_pack_undeclared`, a warning while the resource repositories declare theirs.
/// Workflow #411 A32: a server (variant) declares at most one, and only the one it declares
/// counts: the other qualifying packs of a server that declares one raise nothing, and each
/// qualifying pack of a server that declares none still does.
pub(crate) fn undeclared_recognition_packs(
    maintenance: &[BundleMaintenance],
    descriptors: &[TaskPackageDescriptor],
) -> Vec<Outcome> {
    let declared = recognition_entries(maintenance)
        .map(|entry| entry.package_id.as_str())
        .collect::<BTreeSet<_>>();
    let declaring_servers = recognition_entries(maintenance)
        .map(|entry| entry.server.as_str())
        .collect::<BTreeSet<_>>();
    descriptors
        .iter()
        .filter(|descriptor| {
            descriptor.recognition_problem().is_none()
                && !declared.contains(descriptor.package_id())
                && !declaring_servers.contains(descriptor.server())
        })
        .map(|descriptor| {
            Outcome::new(ResourceToolingCode::RecognitionPackUndeclared)
                .package_id(descriptor.package_id())
        })
        .collect()
}

/// The entries of a bundle's `maintenance` declarations that name a server's recognition maintenance
/// package (at most one per server, which the index's own check holds), in their order: what every
/// check here reads that package from (Workflow #522 BOOK-B6: [`undeclared_recognition_packs`] and
/// the check of the booked keys).
pub(crate) fn recognition_entries(
    maintenance: &[BundleMaintenance],
) -> impl Iterator<Item = &BundleMaintenance> {
    maintenance
        .iter()
        .filter(|entry| entry.uses.contains(&MaintenanceUse::Recognition))
}

/// The parts of the applications table the bundle relies on; the table's full check is
/// `resource validate`. Workflow #479 APP-SYS: a server's `system_application_ids` is held to the
/// contract crate's one check of the member here too (`package_bundle_applications_invalid`
/// naming its place), and the table is laid byte for byte as before.
struct Applications {
    game: String,
    servers: BTreeSet<String>,
    /// `servers.<server>.default_package_id`, where declared.
    defaults: BTreeMap<String, String>,
}

impl Applications {
    fn parse(bytes: &[u8]) -> LabResult<Self> {
        let invalid = |reason: String| {
            bundle_error(
                ResourceToolingCode::PackageBundleApplicationsInvalid,
                format!("applications table: {reason}"),
            )
        };
        let value: Value =
            serde_json::from_slice(bytes).map_err(|error| invalid(format!("not JSON: {error}")))?;
        if value.get("schema_version").and_then(Value::as_str) != Some(APPLICATIONS_SCHEMA) {
            return Err(invalid(format!(
                "schema_version must be {APPLICATIONS_SCHEMA}"
            )));
        }
        let game = value
            .get("game")
            .and_then(Value::as_str)
            .filter(|game| !game.is_empty())
            .ok_or_else(|| invalid("game must be a non-empty string".to_string()))?;
        let servers = value
            .get("servers")
            .and_then(Value::as_object)
            .filter(|servers| !servers.is_empty())
            .ok_or_else(|| invalid("servers must be a non-empty object".to_string()))?;
        let mut defaults = BTreeMap::new();
        for (server, entry) in servers {
            let entry = entry
                .as_object()
                .ok_or_else(|| invalid(format!("servers.{server} must be an object")))?;
            match entry.get("default_package_id") {
                None => {}
                Some(Value::String(package_id)) => {
                    defaults.insert(server.clone(), package_id.clone());
                }
                Some(_) => {
                    return Err(invalid(format!(
                        "servers.{server}.default_package_id must be a string"
                    )));
                }
            }
            // Workflow #479 APP-SYS: the server's application per device system, held to the
            // contract crate's one check of the member, its place named.
            if let Some(rows) = entry.get(SYSTEM_APPLICATION_IDS_MEMBER) {
                check_system_application_ids(server, rows)
                    .map_err(|issue| invalid(issue.to_string()))?;
            }
        }
        Ok(Self {
            game: game.to_string(),
            servers: servers.keys().cloned().collect(),
            defaults,
        })
    }
}

/// Every entry of `packs_root` is one pack source directory, in name order (Workflow #407
/// LOAD-1: `package loading --packs-root` reads it the same way).
pub(crate) fn pack_directories(packs_root: &Path) -> LabResult<Vec<PathBuf>> {
    let invalid =
        |message: String| bundle_error(ResourceToolingCode::PackageBundlePacksRootInvalid, message);
    let mut directories = Vec::new();
    for entry in fs::read_dir(packs_root)
        .map_err(|error| invalid(format!("{}: {error}", packs_root.display())))?
    {
        let path = entry
            .map_err(|error| invalid(format!("{}: {error}", packs_root.display())))?
            .path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        if !metadata.is_dir() {
            return Err(invalid(format!(
                "{} is not a pack directory",
                path.display()
            )));
        }
        directories.push(path);
    }
    if directories.is_empty() {
        // Workflow #411 A40: the pack table of the bundle to be made is `packs/`.
        return Err(packs_empty(
            "--packs-root holds no pack directory",
            PACKS_DIRECTORY,
            None,
        ));
    }
    directories.sort();
    Ok(directories)
}

/// Workflow #411 A40: `package_bundle_packs_empty`, the pack table holds no pack, with where it
/// looked relative to the standard package: `path` (`packs`, the bundle's pack directory, whose
/// entries `package bundle` reads from `--packs-root`; or `bundle.json`) and, inside
/// `bundle.json`, `json_pointer`. No absolute local path is reported.
pub(crate) fn packs_empty(message: &str, path: &str, json_pointer: Option<&str>) -> LabError {
    let code = ResourceToolingCode::PackageBundlePacksEmpty;
    let outcome = Outcome::new(code).path(path);
    let outcome = match json_pointer {
        Some(pointer) => outcome.json_pointer(pointer),
        None => outcome,
    };
    LabError::new(LabErrorClass::UsageValidation, code.as_str(), message, &[])
        .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// Admits `locator` in full by its path and reads the identity its control states.
fn admit(
    containment: &mut Containment,
    locator: &Path,
    deadline: Instant,
) -> LabResult<PackIdentity> {
    let instance =
        InstanceId::new("package-directory").map_err(|error| pack_error(locator, error))?;
    let bundle = containment
        .load_path(&instance, locator, false, deadline)
        .map_err(|error| pack_error(locator, error))?;
    let control = bundle.control().ok_or_else(|| {
        LabError::package_invalid(format!(
            "{}: the pack has no control.json",
            locator.display()
        ))
    })?;
    let text = |key: &str| {
        control
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                LabError::package_invalid(format!(
                    "{}: control.json has no string {key}",
                    locator.display()
                ))
            })
    };
    Ok(PackIdentity {
        game: text("game")?,
        package_id: text("package_id")?,
        server: text("server")?,
        entry_task_id: text("entry_task_id")?,
    })
}

fn absolute(path: &Path) -> LabResult<PathBuf> {
    std::path::absolute(path)
        .map_err(|error| LabError::usage(format!("{}: {error}", path.display())))
}

fn total_bytes<'a>(files: impl Iterator<Item = &'a Vec<u8>>) -> u64 {
    files.map(|bytes| bytes.len() as u64).sum()
}

fn write_new(path: &Path, bytes: &[u8]) -> LabResult<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| write_error(path, error))
}

/// The loader's refusal of one pack directory (Workflow #444 NOTICES-3: and of a link in a notices
/// directory, `notices_directory`).
pub(crate) fn pack_error(locator: &Path, error: ContainmentError) -> LabError {
    LabError::package_invalid(format!("{}: {error}", locator.display()))
}

fn write_error(path: &Path, error: std::io::Error) -> LabError {
    bundle_error(
        ResourceToolingCode::PackageBundleWriteFailed,
        format!("{}: {error}", path.display()),
    )
}

fn bundle_error(code: ResourceToolingCode, message: String) -> LabError {
    LabError::new(LabErrorClass::UsageValidation, code.as_str(), message, &[])
}
