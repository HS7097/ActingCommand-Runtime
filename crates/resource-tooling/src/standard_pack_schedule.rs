// SPDX-License-Identifier: AGPL-3.0-only

//! ROUT-L RL-1a (frozen model v1.0 §3.1, §3.2, §6.1 row RL-1a; contracts/standard-pack-schedule.md):
//! the Tools side of a game root's `schedule.json` (`actingcommand.schedule.v1`). Every reader
//! composes through the one function the Runtime runs, `compose_standard_pack_rules` of the policy
//! crate, so the Tools accept exactly what the Runtime accepts.
//!
//! - [`report_schedule`]: `package bundle --schedule` and `actinglab standard-pack check` compose
//!   the file with one bound instance per server of the root's registry (an alias of the check's
//!   own, `standard-pack-check.<server>`), so every rule, pool, profile and event is placed and
//!   compiled as the Runtime places it for one instance of each server. `requires` is reported, not
//!   checked: no Runtime manifest is at hand, and the Runtime that loads the rules checks it. A
//!   refusal is `standard_pack_root_invalid` naming `schedule.json`, its `standard_pack_problem` and
//!   JSON pointer; each unclassified package is one `standard_pack_package_unclassified` warning.
//!   SS-2b (register §1.225): each judged rule that declares no value is one
//!   `standard_pack_benefit_undeclared` warning, and the game's judged rules are counted as
//!   complete, pending and undeclared. SS-2c (register §1.227): the rules that declare
//!   themselves maintenance are not judged and are counted apart, and with exactly two priority
//!   values a rule in the other tier than its declaration says is one
//!   `standard_pack_priority_tier_mismatch` warning.
//! - [`compose_standard_packs`]: `actinglab standard-pack compose --root <standard_packs.root>
//!   --instance <alias>=<game>/<server>... --out <new directory>` composes the game roots of the
//!   bound games for those bindings and writes the four V2 documents (`tasks.json`, `pools.json`,
//!   `activity.json`, `timeline.json`, as compiled) and `manifest.json` (`procedure_ref` → game,
//!   package and directory) into `<out>.part`, renamed to `<out>` once all are written. It reads
//!   only the game roots and writes only that new directory.
//!
//! Workflow #477 CV-2 (register §1.508): a `schedule.json` that names `catalog_business` in
//! `requires` is composed with the `pack-catalog.json` beside it, its game root's
//! ([`switched_catalog`]), from which the composer takes its rules' business part; a refusal in
//! that file names it. Any other file is composed as before and its catalog is not read.

use crate::standard_pack_check::{read_bounded, root_invalid};
use crate::standard_pack_goals::{RootIrreversibility, root_irreversibility};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Detail, IoOp, Outcome};
use actingcommand_contract::{
    BundleIndex, BundleMaintenance, IrreversiblePackages, LabError, LabErrorClass, LabResult,
    STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE, STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    STANDARD_PACK_INTERRUPTS_FILE, STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE,
    STANDARD_PACK_SCHEDULE_FILE, StandardPackRoot, StandardPackRootBytes, StandardPackRootIssue,
    read_standard_pack_root, validate_instance_alias,
};
use actingcommand_policy::{
    BenefitCoverage, BenefitFollower, BenefitProvenance, CompiledCatalog, ComposedGame,
    ComposedProcedure, ConsumptionFactRule, StandardPackBinding, StandardPackComposeFailure,
    StandardPackComposeInput, StandardPackComposition, StandardPackGameFiles,
    compose_standard_pack_rules, standard_pack_schedule_takes_catalog,
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The alias prefix of the instances the check binds, one per server.
const CHECK_ALIAS_PREFIX: &str = "standard-pack-check.";
/// The catalog version of a composition the Tools make; only the Runtime's ledger numbers them.
const TOOLS_CATALOG_VERSION: u64 = 1;
/// The files `standard-pack compose` writes, besides `manifest.json`.
const COMPOSED_FILES: [&str; 4] = ["tasks.json", "pools.json", "activity.json", "timeline.json"];
/// The composition's manifest.
const MANIFEST_FILE: &str = "manifest.json";

/// `actinglab standard-pack compose`: the `standard_packs.root` that holds the game roots, the
/// bound instances, and the new output directory.
#[derive(Debug, Clone)]
pub struct StandardPackComposeRequest {
    pub root: PathBuf,
    /// Each bound instance: (alias, game, server).
    pub instances: Vec<(String, String, String)>,
    pub out: PathBuf,
}

/// The composition `standard-pack compose` wrote.
#[derive(Debug, Clone, Serialize)]
pub struct StandardPackComposeResponse {
    pub status: String,
    pub out: String,
    pub catalog_hash: String,
    /// `sha256:<hex>` over the composed elements and the manifest (model §3.2 step 5).
    pub rules_digest: String,
    pub tasks: usize,
    pub pools: usize,
    pub profiles: usize,
    pub events: usize,
    /// Every bound game, by game id, with its rules and its classification.
    pub games: Vec<ComposedGame>,
    pub manifest: Vec<ComposedProcedure>,
    /// One `standard_pack_package_unclassified` per unclassified package of a bound game.
    pub warnings: Vec<Outcome>,
}

/// The composition's own warnings (unclassified packages, SS-2's priority tiers) for `schedule`,
/// or the refusal, as [`report_schedule`] composes it, without SS-2b's report: what the gate
/// tests of #386 CF-4 and CF-5 read.
#[cfg(test)]
pub(crate) fn check_schedule(
    game: &str,
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
    schedule: &[u8],
    path: &Path,
    irreversible: &IrreversiblePackages,
) -> LabResult<Vec<Outcome>> {
    compose_check(game, root, maintenance, schedule, path, irreversible)
        .map(|composition| composition.warnings())
}

/// Workflow #455 G-R2s, for the gate tests whose roots hold no package files: the composer's input
/// of a root every package of which reads and provides nothing, so nothing is marked.
#[cfg(test)]
pub(crate) fn readable_root(root: &StandardPackRoot) -> IrreversiblePackages {
    IrreversiblePackages::new(
        root.registry
            .package_ids()
            .map(|package_id| {
                (
                    package_id.to_owned(),
                    Some(actingcommand_contract::DeclaredCapabilities {
                        provides: BTreeMap::new(),
                        remedies: std::collections::BTreeSet::new(),
                        variables: Some(Vec::new()),
                        prerequisite: None,
                    }),
                )
            })
            .collect(),
    )
}

/// What `package bundle --schedule` and `actinglab standard-pack check` report of a game's
/// `schedule.json`: the composition's warnings followed by, SS-2b (register §1.225), one
/// `standard_pack_benefit_undeclared` per judged rule that declares no value, then, SS-2c
/// (register §1.227), one `standard_pack_priority_tier_mismatch` per rule whose declaration
/// disagrees with its tier, then, SS-4 (register §1.231), one
/// `standard_pack_escalation_threshold_high` per rule without a daily bound whose escalation
/// threshold is above 10, then, SCHED-C1c (register §1.299), one
/// `standard_pack_line_trigger_redundant` per judged rule and valued pool with lines whose old
/// capacity threshold the capped spending order repeats, and the game's judged rules' coverage
/// (complete, pending, undeclared; SS-2c: and the rules declared maintenance); SCHED-C1a (register
/// §1.299): and who wrote the game's fixed values and valuation blocks; #428 COV-1 (register
/// §1.299): and the game's chain followers, each with the rule it rides with, in file order;
/// #428 SCHED-C1f1 (register §1.303 SC1F-7): and the game's consumptions read from a fact, each
/// with its key and fallback, in file order. Workflow #455 G-R2s (register §1.369): composed with
/// `irreversible`, the root's packages as `root_irreversibility` read them; a package that could
/// not be read is one `standard_pack_package_unreadable` among the composition's warnings.
/// Workflow #464 P1 fix round 2: and the catalog the composition compiled, which `standard-pack
/// adopt` reads as the Runtime does (the outcome keys each task's readers name, a manual request).
pub(crate) struct ScheduleReport {
    pub(crate) warnings: Vec<Outcome>,
    pub(crate) benefit_coverage: BenefitCoverage,
    pub(crate) benefit_provenance: BenefitProvenance,
    pub(crate) benefit_followers: Vec<BenefitFollower>,
    pub(crate) consumption_facts: Vec<ConsumptionFactRule>,
    pub(crate) compiled: CompiledCatalog,
}

/// Checks `schedule` (the bytes of the game root's `schedule.json` at `path`) against the game
/// root `root` of `game` and the bundle's `maintenance` entries (module doc): its
/// [`ScheduleReport`], or the refusal.
pub(crate) fn report_schedule(
    game: &str,
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
    schedule: &[u8],
    path: &Path,
    irreversible: &IrreversiblePackages,
) -> LabResult<ScheduleReport> {
    let composition = compose_check(game, root, maintenance, schedule, path, irreversible)?;
    let mut warnings = composition.warnings();
    warnings.extend(composition.benefit_warnings());
    // SS-2c (register §1.227): the hint of a rule whose declaration disagrees with its tier.
    warnings.extend(composition.tier_warnings());
    // SS-4 (register §1.231): the hint of a rule without a daily bound whose failures escalate
    // only after more than ten.
    warnings.extend(composition.escalation_warnings());
    // SCHED-C1c (register §1.299): the hint of a rule whose old capacity threshold the capped
    // spending order of its valued pool repeats.
    warnings.extend(composition.redundant_trigger_warnings());
    let benefit_coverage = composition
        .benefit_coverage()
        .into_iter()
        .find(|(game_id, _)| game_id == game)
        .map(|(_, coverage)| coverage)
        .unwrap_or_default();
    // SCHED-C1a: the game's provenance, as the composer reports it.
    let benefit_provenance = composition
        .benefit_provenance()
        .iter()
        .find(|(game_id, _)| game_id == game)
        .map(|(_, provenance)| provenance.clone())
        .unwrap_or_default();
    // #428 COV-1: the game's chain followers, as the composer reports them.
    let benefit_followers = composition
        .benefit_followers()
        .iter()
        .find(|(game_id, _)| game_id == game)
        .map(|(_, followers)| followers.clone())
        .unwrap_or_default();
    // #428 SCHED-C1f1: the game's consumptions read from a fact, as the composer reports them.
    let consumption_facts = composition
        .consumption_facts()
        .iter()
        .find(|(game_id, _)| game_id == game)
        .map(|(_, rules)| rules.clone())
        .unwrap_or_default();
    Ok(ScheduleReport {
        warnings,
        benefit_coverage,
        benefit_provenance,
        benefit_followers,
        consumption_facts,
        compiled: composition.compiled().clone(),
    })
}

/// The composition [`report_schedule`] reads: one bound instance per server of the registry.
/// Workflow #477 CV-2: with the `pack-catalog.json` beside `path` for a file that names
/// `catalog_business` ([`switched_catalog`]).
fn compose_check(
    game: &str,
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
    schedule: &[u8],
    path: &Path,
    irreversible: &IrreversiblePackages,
) -> LabResult<StandardPackComposition> {
    let catalog = switched_catalog(schedule, path)?;
    compose_per_server(
        game,
        root,
        maintenance,
        schedule,
        irreversible,
        None,
        catalog.as_deref(),
    )
    .map_err(|failure| refused(&failure, game, &|_| path.to_owned()))
}

/// Workflow #477 CV-2 (register §1.508): the bytes of the `pack-catalog.json` beside the
/// `schedule.json` at `path` (`schedule`, its bytes), its game root's, which a file that names
/// `catalog_business` in `requires` takes its rules' business part from; `None` for any other
/// file, whose catalog is not read here, and when the root holds none (the composer's
/// `catalog_missing`). A catalog that cannot be read is a usage error naming it, as a root file's.
pub(crate) fn switched_catalog(schedule: &[u8], path: &Path) -> LabResult<Option<Vec<u8>>> {
    if !standard_pack_schedule_takes_catalog(schedule) {
        return Ok(None);
    }
    read_bounded(&path.with_file_name(STANDARD_PACK_CATALOG_FILE))
}

/// Workflow #477 CV-2: the file `issue` lies in, of the game root whose `schedule.json` is at
/// `schedule`: that path for an issue of `schedule.json`, else the root file of the issue beside
/// it (`pack-catalog.json`).
pub(crate) fn issue_path(schedule: &Path, issue: &StandardPackRootIssue) -> PathBuf {
    if issue.file == STANDARD_PACK_SCHEDULE_FILE {
        schedule.to_owned()
    } else {
        schedule.with_file_name(issue.file)
    }
}

/// The composition of `schedule` with one bound instance per server of the registry of `root`
/// (the alias `standard-pack-check.<server>`), as [`report_schedule`] reads it, or the composer's
/// refusal as it is. Workflow #464 P3 (`crate::standard_pack_ready`): `subsystems`, when given, are
/// the subsystems a live build's configuration manifest names, which `requires` must name, as the
/// Runtime that loads the rules checks them; `None` (the tools) reports `requires` unchecked.
/// Workflow #455 G-R2s: composed with `irreversible`, the root's packages as
/// `root_irreversibility` read them. Workflow #477 CV-2: and with `catalog`, the root's
/// `pack-catalog.json`, which a file that names `catalog_business` takes its business part from.
pub(crate) fn compose_per_server(
    game: &str,
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
    schedule: &[u8],
    irreversible: &IrreversiblePackages,
    subsystems: Option<&BTreeSet<String>>,
    catalog: Option<&[u8]>,
) -> Result<StandardPackComposition, StandardPackComposeFailure> {
    let servers = root
        .registry
        .listed()
        .into_iter()
        .map(|(_, server)| server)
        .collect::<BTreeSet<_>>();
    let instances = servers
        .into_iter()
        .map(|server| {
            (
                format!("{CHECK_ALIAS_PREFIX}{server}"),
                StandardPackBinding {
                    game_id: game.to_owned(),
                    server_id: server,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let games = BTreeMap::from([(
        game.to_owned(),
        StandardPackGameFiles {
            schedule,
            root,
            maintenance,
            irreversible,
            catalog,
        },
    )]);
    compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &instances,
        games: &games,
        subsystems,
        catalog_version: TOOLS_CATALOG_VERSION,
    })
}

/// `actinglab standard-pack compose` (module doc).
pub fn compose_standard_packs(
    request: StandardPackComposeRequest,
) -> LabResult<StandardPackComposeResponse> {
    let root = absolute(&request.root)?;
    if !fs::metadata(&root).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(LabError::usage(format!(
            "--root {} is no directory",
            root.display()
        )));
    }
    if request.instances.is_empty() {
        return Err(LabError::usage("standard-pack compose needs --instance"));
    }
    let mut instances = BTreeMap::new();
    for (alias, game, server) in &request.instances {
        if validate_instance_alias(alias).is_err() || alias.chars().any(char::is_whitespace) {
            return Err(LabError::usage(format!(
                "--instance {alias:?}: an alias is 1 to 256 bytes without a control character or \
                 whitespace"
            )));
        }
        if game.is_empty() || server.is_empty() {
            return Err(LabError::usage(format!(
                "--instance {alias}: <alias>=<game>/<server> names a game and a server"
            )));
        }
        let binding = StandardPackBinding {
            game_id: game.clone(),
            server_id: server.clone(),
        };
        if instances.insert(alias.clone(), binding).is_some() {
            return Err(LabError::usage(format!(
                "--instance {alias} is given twice"
            )));
        }
    }
    let out = absolute(&request.out)?;
    let name = out
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| LabError::usage(format!("--out {} names no directory", out.display())))?;
    let staging = out.with_file_name(format!("{name}.part"));
    for path in [&out, &staging] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(LabError::usage(format!(
                "{} already exists; standard-pack compose only writes a new directory",
                path.display()
            )));
        }
    }

    let bound = instances
        .values()
        .map(|binding| binding.game_id.clone())
        .collect::<BTreeSet<_>>();
    let mut roots = Vec::new();
    for game in &bound {
        roots.push(read_game_root(&root, game)?);
    }
    let games = roots
        .iter()
        .filter_map(|read| {
            read.schedule.as_ref().map(|schedule| {
                (
                    read.game.clone(),
                    StandardPackGameFiles {
                        schedule: schedule.as_slice(),
                        root: &read.root,
                        maintenance: read.maintenance.as_slice(),
                        irreversible: &read.irreversible.packages,
                        catalog: read.catalog.as_deref(),
                    },
                )
            })
        })
        .collect::<BTreeMap<_, _>>();
    let first_game = bound.first().cloned().unwrap_or_default();
    let composition = compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &instances,
        games: &games,
        subsystems: None,
        catalog_version: TOOLS_CATALOG_VERSION,
    })
    .map_err(|failure| {
        refused(&failure, &first_game, &|game| {
            root.join(game).join(STANDARD_PACK_SCHEDULE_FILE)
        })
    })?;

    fs::create_dir(&staging).map_err(|error| write_failed(&staging, &error, IoOp::CreateDir))?;
    write_composition(&staging, &composition)
        .and_then(|()| {
            fs::rename(&staging, &out).map_err(|error| write_failed(&out, &error, IoOp::Rename))
        })
        .map_err(|mut error| {
            error.message = format!(
                "{}; the incomplete output remains at {}",
                error.message,
                staging.display()
            );
            error
        })?;
    let catalog = composition.compiled().catalog();
    // G-R2s fix round 1: an unreadable package's warning carries the reader's refusal.
    let warnings = roots.iter().fold(composition.warnings(), |warnings, read| {
        read.irreversible.with_causes(&read.game, warnings)
    });
    Ok(StandardPackComposeResponse {
        status: "composed".to_owned(),
        out: out.display().to_string(),
        catalog_hash: composition.compiled().catalog_hash().to_owned(),
        rules_digest: composition.rules_digest().to_owned(),
        tasks: catalog.tasks.tasks.len(),
        pools: catalog.pools.pools.len(),
        profiles: catalog.activity.profiles.len(),
        events: catalog.timeline.events.len(),
        games: composition.games().to_vec(),
        manifest: composition.manifest().to_vec(),
        warnings,
    })
}

/// One bound game's root as the composer reads it.
struct GameRoot {
    game: String,
    root: StandardPackRoot,
    maintenance: Vec<BundleMaintenance>,
    /// `schedule.json`'s bytes; `None` when the root holds none (the game has no rules).
    schedule: Option<Vec<u8>>,
    /// Workflow #455 G-R2s: the root's packages, each read below the game root by the reader the
    /// goal check uses (`root_irreversibility`), with the reader's refusal of each it refused.
    irreversible: RootIrreversibility,
    /// Workflow #477 CV-2: `pack-catalog.json`'s bytes, read for a `schedule.json` that names
    /// `catalog_business` ([`switched_catalog`]); `None` otherwise.
    catalog: Option<Vec<u8>>,
}

/// Reads `<root>/<game>/`: its root files by the one structure check of every reader, the
/// bundle's maintenance entries, and `schedule.json` when it holds one. A bound game without a
/// game root, or a root without `bundle.json`, is refused.
fn read_game_root(root: &Path, game: &str) -> LabResult<GameRoot> {
    let directory = root.join(game);
    if !fs::metadata(&directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(LabError::usage(format!(
            "--instance names the game {game}, but {} is no game root",
            directory.display()
        )));
    }
    let mut files = BTreeMap::new();
    for name in [
        STANDARD_PACK_BUNDLE_FILE,
        STANDARD_PACK_PAGES_FILE,
        STANDARD_PACK_INTERRUPTS_FILE,
        STANDARD_PACK_NAVIGATION_FILE,
        // Workflow #392 DA-4: checked as every reader checks it.
        STANDARD_PACK_DISPLAY_LAYOUT_FILE,
    ] {
        if let Some(bytes) = read_bounded(&directory.join(name))? {
            files.insert(name, bytes);
        }
    }
    let bytes = |name: &str| files.get(name).map(Vec::as_slice);
    let checked = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: bytes(STANDARD_PACK_BUNDLE_FILE),
            pages: bytes(STANDARD_PACK_PAGES_FILE),
            interrupts: bytes(STANDARD_PACK_INTERRUPTS_FILE),
            navigation: bytes(STANDARD_PACK_NAVIGATION_FILE),
            tables: false,
            display_layout: bytes(STANDARD_PACK_DISPLAY_LAYOUT_FILE),
        },
        game,
    )
    .map_err(|issue| root_invalid(game, &directory.join(issue.file), &issue))?
    .ok_or_else(|| {
        LabError::usage(format!(
            "{} holds no {STANDARD_PACK_BUNDLE_FILE}",
            directory.display()
        ))
    })?;
    let maintenance = bytes(STANDARD_PACK_BUNDLE_FILE)
        .and_then(|bundle| serde_json::from_slice::<BundleIndex>(bundle).ok())
        .map(|index| index.maintenance().to_vec())
        .unwrap_or_default();
    let irreversible = root_irreversibility(&checked, &|package: &str| directory.join(package));
    let schedule_path = directory.join(STANDARD_PACK_SCHEDULE_FILE);
    let schedule = read_bounded(&schedule_path)?;
    let catalog = match &schedule {
        Some(bytes) => switched_catalog(bytes, &schedule_path)?,
        None => None,
    };
    Ok(GameRoot {
        game: game.to_owned(),
        root: checked,
        maintenance,
        schedule,
        irreversible,
        catalog,
    })
}

/// Writes the four composed documents and the manifest into `directory`.
fn write_composition(directory: &Path, composition: &StandardPackComposition) -> LabResult<()> {
    let sources = composition.sources();
    for (name, source) in COMPOSED_FILES.into_iter().zip([
        &sources.tasks,
        &sources.pools,
        &sources.activity,
        &sources.timeline,
    ]) {
        write_new(&directory.join(name), &source.bytes)?;
    }
    let mut manifest = serde_json::to_vec_pretty(&json!({
        "rules_digest": composition.rules_digest(),
        "procedures": composition.manifest(),
    }))
    .map_err(|error| LabError::usage(format!("the manifest does not serialize: {error}")))?;
    manifest.push(b'\n');
    write_new(&directory.join(MANIFEST_FILE), &manifest)
}

/// `standard_pack_root_invalid` for the first refusal of `failure`, at the `schedule.json` of its
/// game (`path_of`; `fallback_game` for a refusal of the composition as a whole); Workflow #477
/// CV-2: at the `pack-catalog.json` beside it for a refusal in that file. The developer message
/// lists every refusal.
fn refused(
    failure: &StandardPackComposeFailure,
    fallback_game: &str,
    path_of: &dyn Fn(&str) -> PathBuf,
) -> LabError {
    let Some(first) = failure.issues().first() else {
        return LabError::usage(format!("{failure} (no issue named)"));
    };
    let game = first.game_id.as_deref().unwrap_or(fallback_game);
    let path = issue_path(&path_of(game), &first.issue);
    let mut error = root_invalid(game, &path, &first.issue);
    error.message = format!("{}; {failure}", error.message);
    error
}

fn absolute(path: &Path) -> LabResult<PathBuf> {
    std::path::absolute(path)
        .map_err(|error| LabError::usage(format!("{}: {error}", path.display())))
}

fn write_new(path: &Path, bytes: &[u8]) -> LabResult<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| write_failed(path, &error, IoOp::Write))
}

/// `foreign_os_error` for a failed write of the output.
fn write_failed(path: &Path, error: &std::io::Error, op: IoOp) -> LabError {
    let outcome = Outcome::from_io_error(error, op).path(path);
    LabError::new(
        LabErrorClass::UsageValidation,
        ContractCode::ForeignOsError.as_str(),
        format!("{}: {error}", path.display()),
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}
