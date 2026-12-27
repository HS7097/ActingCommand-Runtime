// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #411 B15, slice R4 (`contracts/remedies.md` sections 5 and 7; model-b15 §7, §9, §10,
//! §12, §14): the host's side of the remedies packages declare.
//!
//! - **The table** (§9.1): the bound packages' declarations, read metadata-only through each
//!   catalog task's procedure location, with the cycles over tasks refused edge by edge and the
//!   findings `capability_unbound` and `parameters_mismatch`. A package that cannot be read
//!   contributes nothing and is named; building never fails a start or an activation. Memory only.
//!   Workflow #442 REM-1: the table keeps the digest of the procedure manifest it was built from
//!   (or that there was none) and is built again when the manifest in place differs; each table
//!   taken into effect says in one developer line what it found, and names the catalog tasks
//!   without a package location. Workflow #463 V2: the same scan keeps the bound packages'
//!   variables, with each game's root check run once per table (`VariableTable`), which a
//!   dispatch reads without a composed standard pack (fix round 1: with one, it reads the
//!   scheduler workbench's table, judged over each whole game root). #503 PLACE-R (register
//!   §1.569): it is built again at the next evaluation after a check of the scheduler workbench
//!   that found the files of a game in use's packages changed, the catalogue activated or not.
//!   REMEDY-FILES: the table keeps, taken before it reads them, the list of the files of every
//!   package location it was built from ([`PackageFiles`]: path, length, modification time).
//!   Where a round, a stop or a client update has it looked at once per interval, that list is
//!   compared first, and the packages are read again only when it differs, when a location cannot
//!   be listed or when the table holds a package it could not read. External runners R3: the same
//!   scan keeps the kinds of external runner each package's steps name, which position 5b of the
//!   evaluation reads (`policy_host::external_runner_deferral`).
//! - **The state** (§7.8): the outcome key each settled run of a task that declares a remedy
//!   ended on (read from its terminal's `scheduling_disposition` whether or not the catalog
//!   references it), the `signal:remedy:` planning signals already recorded and the stops no
//!   lift followed. The runs themselves are the policy host's dispatch projection, rebuilt in
//!   ledger order at start; the keys and signals are rebuilt there too. Memory only.
//! - **The signals** (§7.5 to §7.7): the plan's stops, lifts and expiries as `goal_missed`
//!   planning signals, each checked against the planning-signal projection before it is written.
//!
//! Needs, capabilities, parameters and options are opaque tokens compared for equality only.
//! Nothing here pairs a need with a capability or orders capabilities.

use crate::codes::{HostCode, HostLocation, RemedyHostCode, SchedulingRuleHostCode};
use crate::resource_booking::KeyChange;
use crate::{ProcedureBinding, ProcedureManifest, RuntimeHostError};
use actingcommand_contract::outcome::{Code, Outcome, RemedyProblem};
use actingcommand_contract::{
    PolicyPlanningSignalEventData, PolicyPlanningSignalKind, RuntimeErrorCode,
};
use actingcommand_execution_kernel::{
    ContainedTaskCode, PreparedContainedTask, RemedyDeclarations,
};
use actingcommand_policy::{
    CompiledCatalog, InstanceSnapshot, PolicyCode, RemedyChoiceRow, RemedySignal, RemedyStop,
    RemedyTable, RemedyTableCapability, RemedyTableEdge, RemedyTableParameter, RemedyTableProvider,
    RemedyTableRemedy, ScopeSelector, TaskSpec, VariablePackage, VariableTable, VariableTableTask,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use std::{fs, io};

/// The `signal_id` prefix of the remedy planning signals (`signal:remedy:<kind>:<hex>`).
pub(crate) const SIGNAL_PREFIX: &str = "signal:remedy:";
/// The instance label the table reads a package under: its declarations do not depend on one.
const DECLARATIONS_LABEL: &str = "remedy-table";
/// How long the table may read one package's declarations; REMEDY-FILES: and how long one listing
/// of the files of all its package locations may take ([`PackageFiles`]).
const DECLARATIONS_BUDGET: Duration = Duration::from_secs(60);
/// Workflow #442 REM-1: how many catalog tasks without a package location the developer line
/// `actingd remedy_table unbound` names; it counts the rest. A bound of one log line, not a
/// scheduling value.
const UNBOUND_TASKS_NAMED: usize = 10;

/// What the evaluation and the admission check read of the configuration (model §5.2): the
/// switch, the requests per layer and round, the choice rows in effect per instance alias, and
/// the least time between two looks at the table's packages while a round is open or a stop is
/// recorded (`scheduling.suspension.lift_check_min_interval_ms`; [`RemedyState::table_due`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemedyContext {
    pub(crate) enabled: bool,
    pub(crate) max_per_round: u8,
    pub(crate) configuration: BTreeMap<String, Vec<RemedyChoiceRow>>,
    pub(crate) table_interval_ms: u64,
}

/// One finding of the table (model §9.1): a remedy a bound package declares that cannot be used
/// as configured. Its values are those of `policy_remedy_declaration_unusable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemedyFinding {
    pub(crate) problem: RemedyProblem,
    pub(crate) task_id: String,
    pub(crate) outcome_key: String,
    pub(crate) need: String,
    pub(crate) capability: Option<String>,
    pub(crate) instance_id: Option<String>,
    pub(crate) package_id: Option<String>,
}

/// A package location the table could not read: it contributes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnreadablePackage {
    pub(crate) path: String,
    /// The catalog tasks whose procedure locates it.
    pub(crate) tasks: Vec<String>,
    /// The reader's refusal.
    pub(crate) code: ContainedTaskCode,
}

impl UnreadablePackage {
    /// The developer line that names the package (Fail Loud: a package the table could not read
    /// is never silent). The running Runtime writes it when the table in effect gains the
    /// package; check-config writes it for its offline table.
    pub(crate) fn developer_line(&self) -> String {
        format!(
            "actingd remedy_table unreadable code={} tasks={} path={}",
            self.code,
            self.tasks.join(","),
            self.path,
        )
    }
}

/// REMEDY-FILES: the files of one package location: each file's path below it (empty for a
/// location that is itself a file, a container), with its length and modification time.
type FileListing = BTreeMap<PathBuf, (u64, SystemTime)>;

/// REMEDY-FILES: why the files of a package location could not be listed: what the developer line
/// says of the error. The listing's own limit is `TimedOut` without a system error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Unlisted {
    error_kind: io::ErrorKind,
    os_error: Option<i32>,
}

impl From<io::Error> for Unlisted {
    fn from(error: io::Error) -> Self {
        Self {
            error_kind: error.kind(),
            os_error: error.raw_os_error(),
        }
    }
}

impl Unlisted {
    /// The developer line that names `location` (Fail Loud: a location whose files cannot be
    /// listed is never silent), written at a comparison and for a table taken into effect.
    fn developer_line(self, location: &str) -> String {
        format!(
            "actingd remedy_table unlisted error_kind={:?} os_error={} path={location}",
            self.error_kind,
            self.os_error
                .map_or_else(|| "none".to_owned(), |code| code.to_string()),
        )
    }
}

/// REMEDY-FILES: the listing of `location`, unless `deadline` passes first. A directory is walked
/// whole, as the package reader reads it; no file is opened: a directory's own listing gives each
/// file's length and time. While the program that wrote a file still holds it open, that listing
/// may give its length and time from before, so the change is seen once the file is closed. A link
/// is listed as it is and never followed (the reader refuses a package that holds one).
fn list_files(location: &Path, deadline: Instant) -> Result<FileListing, Unlisted> {
    let in_time = || {
        if Instant::now() < deadline {
            Ok(())
        } else {
            Err(io::Error::from(io::ErrorKind::TimedOut))
        }
    };
    in_time()?;
    let metadata = fs::metadata(location)?;
    let mut files = FileListing::new();
    if !metadata.is_dir() {
        files.insert(PathBuf::new(), (metadata.len(), metadata.modified()?));
        return Ok(files);
    }
    let mut pending = vec![PathBuf::new()];
    while let Some(directory) = pending.pop() {
        in_time()?;
        for entry in fs::read_dir(location.join(&directory))? {
            let entry = entry?;
            let path = directory.join(entry.file_name());
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                pending.push(path);
            } else {
                files.insert(path, (metadata.len(), metadata.modified()?));
            }
        }
    }
    Ok(files)
}

/// REMEDY-FILES (`contracts/remedies.md` section 7.1): the files of every package location a table
/// was built from, by location, listed before the build read any of them, so a file that changes
/// while they are read differs at the next comparison. A location that could not be listed keeps
/// why: the table taken into effect says so, and the next comparison lists it again. Memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PackageFiles(BTreeMap<String, Result<FileListing, Unlisted>>);

impl PackageFiles {
    /// The files of `locations` as they are now, all of them listed by `deadline`.
    fn list<'a>(locations: impl Iterator<Item = &'a str>, deadline: Instant) -> Self {
        Self(
            locations
                .map(|location| {
                    let files = list_files(Path::new(location), deadline);
                    (location.to_owned(), files)
                })
                .collect(),
        )
    }

    /// Whether a location's files are not the ones listed here (a file more or less, another
    /// length or modification time), or cannot be listed by `deadline`, which one developer line
    /// says (Fail Loud): either has the table built again. It stops at the first such location.
    fn changed(&self, deadline: Instant) -> bool {
        self.0.iter().any(
            |(location, listed)| match list_files(Path::new(location), deadline) {
                Ok(files) => listed.as_ref() != Ok(&files),
                Err(unlisted) => {
                    println!("{}", unlisted.developer_line(location));
                    true
                }
            },
        )
    }
}

/// REMEDY-FILES, tests only: how many tables were taken into effect, and how many times the
/// interval had the table's packages' files compared.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TableCounts {
    pub(crate) built: u64,
    pub(crate) compared: u64,
}

/// The table of one catalog generation, as built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltTable {
    pub(crate) table: RemedyTable,
    pub(crate) findings: Vec<RemedyFinding>,
    pub(crate) unreadable: Vec<UnreadablePackage>,
    /// UPD-1 (design-upd1 §4.2): the catalog tasks whose bound package declares `store_update`,
    /// read by the same metadata-only scan; a package the scan could not read is not one.
    store_tasks: BTreeSet<String>,
    /// Workflow #429 R-8: the `package_id` the bound package of each catalog task declares, by
    /// task id, read by the same scan; a task whose package the scan could not read has none.
    task_packages: BTreeMap<String, String>,
    /// Workflow #522 BOOK-B4b, the chain's head: the fact keys the bound package of each catalog
    /// task books, each with the way it books it, by task id, read by the same scan, none for one that
    /// books nothing; a task whose package the scan could not read, or whose procedure locates none,
    /// has no entry.
    booked_keys: BTreeMap<String, Vec<KeyChange>>,
    /// External runners R3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position
    /// 5b): the kinds of external runner the steps of the bound package of each catalog task name,
    /// by task id, read by the same scan; only the tasks whose package names one, so one the scan
    /// could not read has no entry.
    external_runners: BTreeMap<String, Vec<String>>,
    /// Workflow #442 REM-1: the digest of the procedure manifest the table was built from
    /// ([`ProcedureManifest::digest`]); `None` when it was built without one.
    manifest_digest: Option<String>,
    /// Workflow #442 REM-1: how many catalog tasks the table read and how many of them had a
    /// package location.
    catalog_tasks: usize,
    located_tasks: usize,
    /// Workflow #442 REM-1: the catalog tasks whose procedure the manifest binds to no package
    /// location (no binding, a binding without one, or no manifest), in catalog order. Such a
    /// task declares no remedy and provides nothing.
    unbound_tasks: Vec<String>,
    catalog_hash: String,
    /// REMEDY-FILES: the files of the package locations it was built from, listed before they were
    /// read; shared, as the goal page takes a copy of the table.
    files: Arc<PackageFiles>,
    /// When it was built, or since then its packages' files were last compared with `files`: the
    /// interval of [`RemedyState::table_due`] runs from here.
    compared_at_unix_ms: u64,
    /// Workflow #463 V2 (`contracts/package-variables.md`, "The run"): the variables the bound
    /// packages declare, read by the same scan, with each game's root check run once for this
    /// table ([`VariableTable::build`]). Memory only; dropped with the table. Fix round 1: what a
    /// dispatch reads without a composed standard pack only; with one, the scheduler workbench's
    /// table, judged over each whole game root, is read instead.
    variables: VariableTable,
    /// #503 PLACE-R (register §1.569): the scheduler workbench's check found the files of a game
    /// in use's packages changed since this table was built
    /// (`RemedyState::note_package_files_changed`), the catalogue activated or not: the next
    /// evaluation builds the table again, and until then no reader takes it for the one the next
    /// evaluation keeps. Memory only.
    files_changed: bool,
    /// Workflow #513 B1-1b: the instances (alias, server, game) the table was built over, and
    /// whether an instance was added while the Runtime runs since it was built
    /// (`RemedyState::note_instances_changed`): the next evaluation builds it again over the
    /// instances the policy inputs name, and until then no reader takes it for the one that
    /// evaluation keeps. Memory only.
    instances: BTreeSet<InstanceIdentity>,
    instances_changed: bool,
}

/// Workflow #513 B1-1b: what a table reads of an instance (`covers`): its alias, server and game.
type InstanceIdentity = [String; 3];

/// The identities of `instances`.
fn instance_identities(instances: &[InstanceSnapshot]) -> BTreeSet<InstanceIdentity> {
    instances
        .iter()
        .map(|instance| {
            [
                instance.instance_id.clone(),
                instance.server_id.clone(),
                instance.game_id.clone(),
            ]
        })
        .collect()
}

impl BuiltTable {
    /// Workflow #463 V2: the variables of the bound packages, judged by game.
    pub(crate) fn variables(&self) -> &VariableTable {
        &self.variables
    }

    /// Workflow #442 REM-1: the catalog tasks without a package location, in catalog order. Read
    /// by the tests only: the product reads the list through the two developer lines below.
    #[cfg(test)]
    pub(crate) fn unbound_tasks(&self) -> &[String] {
        &self.unbound_tasks
    }

    /// Workflow #442 REM-1 (`contracts/remedies.md` section 7.1): the developer line that says
    /// what this build found: the catalog it was built for, the manifest's digest (`none`
    /// without a manifest), the catalog's tasks, those with a package location, those that
    /// declare a remedy, the provider tasks and the tasks without a package location.
    pub(crate) fn summary_line(&self) -> String {
        let remedy_tasks = self
            .table
            .remedies
            .iter()
            .map(|remedy| remedy.task_id.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        format!(
            "actingd remedy_table built catalog_hash={} manifest={} tasks={} located={} remedy_tasks={} providers={} unbound={}",
            self.catalog_hash,
            self.manifest_digest.as_deref().unwrap_or("none"),
            self.catalog_tasks,
            self.located_tasks,
            remedy_tasks,
            self.table.providers.len(),
            self.unbound_tasks.len(),
        )
    }

    /// Workflow #442 REM-1: the developer line that names the tasks without a package location,
    /// the first [`UNBOUND_TASKS_NAMED`] in catalog order and the number of the rest; `None`
    /// when every task has one.
    pub(crate) fn unbound_line(&self) -> Option<String> {
        if self.unbound_tasks.is_empty() {
            return None;
        }
        let named = self
            .unbound_tasks
            .iter()
            .take(UNBOUND_TASKS_NAMED)
            .map(String::as_str)
            .collect::<Vec<_>>();
        Some(format!(
            "actingd remedy_table unbound tasks={} more={}",
            named.join(","),
            self.unbound_tasks.len().saturating_sub(named.len()),
        ))
    }

    /// REMEDY-FILES: the developer lines of the package locations whose files this build could not
    /// list, one each, the line a comparison writes ([`PackageFiles::changed`]).
    pub(crate) fn unlisted_lines(&self) -> Vec<String> {
        self.files
            .0
            .iter()
            .filter_map(|(location, listed)| {
                let unlisted = listed.as_ref().err()?;
                Some(unlisted.developer_line(location))
            })
            .collect()
    }

    /// Workflow #429 R-8: the task package each catalog task runs (its bound package's
    /// `package_id`), by task id: what the pack schedule opens and closes.
    pub(crate) fn task_packages(&self) -> &BTreeMap<String, String> {
        &self.task_packages
    }

    /// Workflow #522 BOOK-B4b, the chain's head: the fact keys the package of each catalog task books,
    /// each with the way it books it, by task id: what a chain's head hands on to the steps after it is
    /// read here at the end of its run.
    pub(crate) fn booked_keys(&self) -> &BTreeMap<String, Vec<KeyChange>> {
        &self.booked_keys
    }

    /// External runners R3: the `package_id` of the package `task_id` runs and the kinds of external
    /// runner its steps name, each once, in operation order; `None` for a package that names none,
    /// and for one the scan could not read.
    pub(crate) fn external_runners(&self, task_id: &str) -> Option<(&str, &[String])> {
        let kinds = self.external_runners.get(task_id)?;
        let package_id = self.task_packages.get(task_id)?;
        Some((package_id.as_str(), kinds.as_slice()))
    }

    /// The hash of the catalog this table was built for.
    pub(crate) fn catalog_hash(&self) -> &str {
        &self.catalog_hash
    }

    /// Workflow #463 V3 fix round 1: the digest of the procedure manifest this table was built
    /// from (`None`: built without one), which the goal page compares with the manifest in place
    /// as the next evaluation's own check of the table does ([`RemedyState::table_due`]).
    pub(crate) fn manifest_digest(&self) -> Option<&str> {
        self.manifest_digest.as_deref()
    }

    /// #503 PLACE-R (register §1.569): whether the workbench's check found the packages' files
    /// changed since this table was built, or (Workflow #513 B1-1b) an instance was added since,
    /// so the next evaluation builds it again ([`RemedyState::table_due`]) and the goal page does
    /// not take it for the table in force.
    pub(crate) fn changed_since_built(&self) -> bool {
        self.files_changed || self.instances_changed
    }

    /// Workflow #513 B1-1b, tests only: the instances (alias, server, game) the table was built
    /// over.
    #[cfg(test)]
    pub(crate) fn instances_for_test(&self) -> &BTreeSet<[String; 3]> {
        &self.instances
    }

    /// UPD-1: the catalog tasks whose bound package declares `store_update`; position 4a lets
    /// only these run on an instance that waits for its client update.
    pub(crate) fn store_tasks(&self) -> BTreeSet<String> {
        self.store_tasks.clone()
    }

    /// Whether a mapping of `task_id`'s package declares a remedy.
    pub(crate) fn declares_remedies(&self, task_id: &str) -> bool {
        self.table
            .remedies
            .iter()
            .any(|remedy| remedy.task_id == task_id)
    }

    /// Whether `task_id`'s mapping of `outcome_key` declares a remedy.
    pub(crate) fn remedy_key(&self, task_id: &str, outcome_key: &str) -> bool {
        self.table
            .remedies
            .iter()
            .any(|remedy| remedy.task_id == task_id && remedy.outcome_key == outcome_key)
    }

    /// The tasks whose runs the journal holds: every task that declares a remedy or provides a
    /// capability.
    pub(crate) fn journal_tasks(&self) -> BTreeSet<&str> {
        self.table
            .remedies
            .iter()
            .map(|remedy| remedy.task_id.as_str())
            .chain(
                self.table
                    .providers
                    .iter()
                    .map(|provider| provider.task_id.as_str()),
            )
            .collect()
    }
}

/// Builds the table of `catalog` (model §9.1): each catalog task's package, located by its
/// procedure binding, is read metadata-only (`read_remedy_declarations`), each location once; a
/// location that cannot be read contributes nothing and is listed. Then the cycles over tasks are
/// refused edge by edge, and the findings are collected over `instances`. Workflow #442 REM-1: a
/// task whose procedure has no package location is listed too, and the table keeps the digest of
/// `manifest` (none without one). REMEDY-FILES: the files of every location are listed first, then
/// read.
pub(crate) fn build_table(
    catalog: &CompiledCatalog,
    manifest: Option<&ProcedureManifest>,
    instances: &[InstanceSnapshot],
    built_at_unix_ms: u64,
) -> BuiltTable {
    let tasks = &catalog.catalog().tasks.tasks;
    let mut locations = BTreeMap::<&str, Vec<&TaskSpec>>::new();
    let mut unbound_tasks = Vec::new();
    for task in tasks {
        match manifest
            .and_then(|manifest| manifest.binding(&task.procedure_ref))
            .and_then(ProcedureBinding::package_path)
        {
            Some(path) => locations.entry(path).or_default().push(task),
            None => unbound_tasks.push(task.id.clone()),
        }
    }
    let files = PackageFiles::list(
        locations.keys().copied(),
        Instant::now() + DECLARATIONS_BUDGET,
    );
    let mut declared = BTreeMap::<&str, RemedyDeclarations>::new();
    let mut unreadable = Vec::new();
    for (path, bound) in &locations {
        match PreparedContainedTask::read_remedy_declarations(
            DECLARATIONS_LABEL,
            Path::new(path),
            Instant::now() + DECLARATIONS_BUDGET,
        ) {
            Ok(declarations) => {
                for task in bound {
                    declared.insert(task.id.as_str(), declarations.clone());
                }
            }
            Err(error) => unreadable.push(UnreadablePackage {
                path: (*path).to_owned(),
                tasks: bound.iter().map(|task| task.id.clone()).collect(),
                code: error.code(),
            }),
        }
    }
    let mut remedies = Vec::new();
    let mut providers = Vec::new();
    let mut packages = BTreeMap::<&str, &str>::new();
    let mut store_tasks = BTreeSet::new();
    let mut booked_keys = BTreeMap::new();
    let mut external_runners = BTreeMap::new();
    for task in tasks {
        let Some(declarations) = declared.get(task.id.as_str()) else {
            continue;
        };
        packages.insert(task.id.as_str(), declarations.package_id.as_str());
        booked_keys.insert(task.id.clone(), declarations.booked_fact_keys.clone());
        if !declarations.external_runners.is_empty() {
            external_runners.insert(task.id.clone(), declarations.external_runners.clone());
        }
        if declarations.store_update {
            store_tasks.insert(task.id.clone());
        }
        for (outcome_key, remedy) in &declarations.remedies {
            remedies.push(RemedyTableRemedy {
                task_id: task.id.clone(),
                outcome_key: outcome_key.clone(),
                need: remedy.need().to_owned(),
                capabilities: remedy.capabilities().to_vec(),
                default: remedy.default_capabilities().to_vec(),
                problem: None,
            });
        }
        if !declarations.provides.is_empty() {
            providers.push(RemedyTableProvider {
                task_id: task.id.clone(),
                provides: declarations
                    .provides
                    .iter()
                    .map(|provided| RemedyTableCapability {
                        capability: provided.capability().to_owned(),
                        irreversible: provided.irreversible(),
                        parameters: provided
                            .parameters()
                            .iter()
                            .map(|parameter| RemedyTableParameter {
                                name: parameter.name().to_owned(),
                                options: parameter.options().to_vec(),
                                default: parameter.default_option().to_owned(),
                            })
                            .collect(),
                    })
                    .collect(),
            });
        }
    }
    let refused_edges = cycle_edges(&remedies, &providers);
    let findings = findings(
        tasks,
        &remedies,
        &providers,
        &refused_edges,
        &packages,
        instances,
    );
    for remedy in &mut remedies {
        if findings.iter().any(|finding| {
            finding.problem == RemedyProblem::CapabilityUnbound
                && finding.task_id == remedy.task_id
                && finding.outcome_key == remedy.outcome_key
        }) {
            remedy.problem = Some(RemedyProblem::CapabilityUnbound);
        }
    }
    let task_packages = packages
        .iter()
        .map(|(task_id, package_id)| ((*task_id).to_owned(), (*package_id).to_owned()))
        .collect();
    let variables = variable_table(tasks, &declared, &unreadable, instances);
    BuiltTable {
        table: RemedyTable {
            remedies,
            providers,
            refused_edges,
        },
        findings,
        unreadable,
        store_tasks,
        task_packages,
        booked_keys,
        external_runners,
        manifest_digest: manifest.map(ProcedureManifest::digest),
        catalog_tasks: tasks.len(),
        located_tasks: tasks.len().saturating_sub(unbound_tasks.len()),
        unbound_tasks,
        catalog_hash: catalog.catalog_hash().to_owned(),
        files: Arc::new(files),
        compared_at_unix_ms: built_at_unix_ms,
        variables,
        files_changed: false,
        instances: instance_identities(instances),
        instances_changed: false,
    }
}

/// Workflow #463 V2 (`contracts/package-variables.md`, "A variable that does not apply"): the
/// variable table of the catalog tasks that have a package location, in catalog order: each with
/// the games of the `instances` its scope covers and what its package declares (`declared`), or
/// as unreadable when the scan could not read its location (`unreadable`). The policy crate runs
/// the root check per game once, here, not per dispatch ([`VariableTable::build`]).
fn variable_table(
    tasks: &[TaskSpec],
    declared: &BTreeMap<&str, RemedyDeclarations>,
    unreadable: &[UnreadablePackage],
    instances: &[InstanceSnapshot],
) -> VariableTable {
    let unread = unreadable
        .iter()
        .flat_map(|package| package.tasks.iter().map(String::as_str))
        .collect::<BTreeSet<_>>();
    let rows = tasks
        .iter()
        .filter_map(|task| {
            let package = match declared.get(task.id.as_str()) {
                Some(declarations) => Some(VariablePackage {
                    package_id: declarations.package_id.clone(),
                    variables: declarations.variables.clone(),
                    cap_fact_keys: declarations.cap_fact_keys.clone(),
                }),
                None if unread.contains(task.id.as_str()) => None,
                None => return None,
            };
            Some(VariableTableTask {
                task_id: task.id.clone(),
                games: instances
                    .iter()
                    .filter(|instance| covers(&task.scope, instance))
                    .map(|instance| instance.game_id.clone())
                    .collect(),
                package,
            })
        })
        .collect::<Vec<_>>();
    VariableTable::build(&rows)
}

/// The edges "blocked task to a provider of its remedies' capabilities" that lie on a cycle over
/// tasks: an edge whose provider reaches its blocked task. Each is refused; the rest stay usable.
fn cycle_edges(
    remedies: &[RemedyTableRemedy],
    providers: &[RemedyTableProvider],
) -> Vec<RemedyTableEdge> {
    let mut edges = BTreeSet::<(&str, &str)>::new();
    for remedy in remedies {
        for capability in &remedy.capabilities {
            for provider in providers {
                if provider.task_id != remedy.task_id
                    && provider
                        .provides
                        .iter()
                        .any(|provided| provided.capability == *capability)
                {
                    edges.insert((remedy.task_id.as_str(), provider.task_id.as_str()));
                }
            }
        }
    }
    edges
        .iter()
        .filter(|(blocked, provider)| reaches(&edges, provider, blocked))
        .map(|(blocked, provider)| RemedyTableEdge {
            blocked_task_id: (*blocked).to_owned(),
            provider_task_id: (*provider).to_owned(),
        })
        .collect()
}

/// Whether `to` is reachable from `from` over `edges`.
fn reaches(edges: &BTreeSet<(&str, &str)>, from: &str, to: &str) -> bool {
    let mut pending = vec![from];
    let mut visited = BTreeSet::new();
    while let Some(task) = pending.pop() {
        if task == to {
            return true;
        }
        if !visited.insert(task) {
            continue;
        }
        pending.extend(
            edges
                .iter()
                .filter(|(blocked, _)| *blocked == task)
                .map(|(_, provider)| *provider),
        );
    }
    false
}

/// The table's findings (model §9.1, `policy_remedy_declaration_unusable`): per remedy, a
/// capability with no provider task on an instance its task covers (`capability_unbound`; with
/// no instance known, none in the catalog), an edge refused as part of a cycle (`cycle`), and
/// providers of one capability on one instance whose parameter declarations differ
/// (`parameters_mismatch`).
fn findings(
    tasks: &[TaskSpec],
    remedies: &[RemedyTableRemedy],
    providers: &[RemedyTableProvider],
    refused_edges: &[RemedyTableEdge],
    packages: &BTreeMap<&str, &str>,
    instances: &[InstanceSnapshot],
) -> Vec<RemedyFinding> {
    let scope_of = |task_id: &str| {
        tasks
            .iter()
            .find(|task| task.id == task_id)
            .map(|task| &task.scope)
    };
    let provided = |provider: &RemedyTableProvider, capability: &str| {
        provider
            .provides
            .iter()
            .find(|provided| provided.capability == capability)
            .map(|provided| {
                provided
                    .parameters
                    .iter()
                    .map(|parameter| {
                        (
                            parameter.name.clone(),
                            parameter.options.iter().cloned().collect::<BTreeSet<_>>(),
                            parameter.default.clone(),
                        )
                    })
                    .collect::<BTreeSet<_>>()
            })
    };
    let mut findings = Vec::new();
    for remedy in remedies {
        let finding = |problem, capability: Option<&str>, instance: Option<&str>| RemedyFinding {
            problem,
            task_id: remedy.task_id.clone(),
            outcome_key: remedy.outcome_key.clone(),
            need: remedy.need.clone(),
            capability: capability.map(str::to_owned),
            instance_id: instance.map(str::to_owned),
            package_id: packages
                .get(remedy.task_id.as_str())
                .map(|package| (*package).to_owned()),
        };
        let covered = instances
            .iter()
            .filter(|instance| {
                scope_of(remedy.task_id.as_str()).is_some_and(|scope| covers(scope, instance))
            })
            .collect::<Vec<_>>();
        for capability in &remedy.capabilities {
            let candidates = providers
                .iter()
                .filter(|provider| provider.task_id != remedy.task_id)
                .filter_map(|provider| {
                    provided(provider, capability.as_str())
                        .map(|declaration| (provider, declaration))
                })
                .collect::<Vec<_>>();
            if instances.is_empty() {
                if candidates.is_empty() {
                    findings.push(finding(
                        RemedyProblem::CapabilityUnbound,
                        Some(capability.as_str()),
                        None,
                    ));
                }
            } else {
                for instance in &covered {
                    let on_instance = candidates
                        .iter()
                        .filter(|(provider, _)| {
                            scope_of(provider.task_id.as_str())
                                .is_some_and(|scope| covers(scope, instance))
                        })
                        .collect::<Vec<_>>();
                    if on_instance.is_empty() {
                        findings.push(finding(
                            RemedyProblem::CapabilityUnbound,
                            Some(capability.as_str()),
                            Some(instance.instance_id.as_str()),
                        ));
                    } else if on_instance
                        .iter()
                        .map(|(_, declaration)| declaration)
                        .collect::<BTreeSet<_>>()
                        .len()
                        > 1
                    {
                        findings.push(finding(
                            RemedyProblem::ParametersMismatch,
                            Some(capability.as_str()),
                            Some(instance.instance_id.as_str()),
                        ));
                    }
                }
            }
            for (provider, _) in &candidates {
                if refused_edges.iter().any(|edge| {
                    edge.blocked_task_id == remedy.task_id
                        && edge.provider_task_id == provider.task_id
                }) {
                    findings.push(finding(
                        RemedyProblem::Cycle,
                        Some(capability.as_str()),
                        None,
                    ));
                    break;
                }
            }
        }
    }
    findings
}

/// Whether a task of `scope` covers `instance`. Workflow #463 V3: the goal page reads the packages
/// the active catalog binds on an instance through it too.
pub(crate) fn covers(scope: &ScopeSelector, instance: &InstanceSnapshot) -> bool {
    match scope {
        ScopeSelector::Instance { instance_id } => *instance_id == instance.instance_id,
        ScopeSelector::Server { server_id } => *server_id == instance.server_id,
        ScopeSelector::Game { game_id } => *game_id == instance.game_id,
    }
}

/// Workflow #411 B15 R7: one configuration list of remedy choice rows check-config compares with
/// the table (model-b15 §5.2): the section's (`scheduling.remedy.choices`, no `instance_id`) or
/// an instance's own (`instance.<instance id>.scheduling.remedy.choices`), by its registry id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemedyChoiceList {
    pub instance_id: Option<String>,
    pub rows: Vec<actingcommand_runtime_config::RemedyChoiceRow>,
}

/// Workflow #411 B15 R7: one check-config note `policy_remedy_declaration_unusable`, and for a
/// configuration row the developer detail that names the row and its list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemedyDeclarationNote {
    pub outcome: Outcome,
    pub detail: Option<String>,
}

/// Workflow #411 B15 R7: what `actingd check-config` reports about declared remedies: its notes,
/// and for each package the offline table could not read, the developer line the running Runtime
/// writes for it (no note: the configuration stays valid).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemedyDeclarationNotes {
    pub notes: Vec<RemedyDeclarationNote>,
    pub unreadable: Vec<String>,
}

/// Workflow #411 B15 R7 (model-b15 §9.1, §13; `contracts/remedies.md` section 10): what
/// `actingd check-config` notes about declared remedies. R4's table is built offline over the
/// catalog of `catalog` and the package locations of `config`'s procedure manifest, for the
/// instances of its policy inputs; each finding (`capability_unbound`, `cycle`,
/// `parameters_mismatch`) is one note naming its task, outcome key, need, capability, instance
/// and package. Then each row of `lists` whose names the bound packages do not declare is one
/// note: an `allow` or `none` row whose need no bound remedy declares, or an `allow` row whose
/// capability that need's remedies do not list (`choice_invalid`); a `parameter` row whose
/// capability no bound provider declares, whose parameter that capability does not declare, or
/// whose value is not one of its options (`parameter_invalid`); a per-instance list's notes name
/// its `instance_id`. A package the table cannot read gives no note but its developer line, as at
/// run time. Nothing is written. A catalog that does not compile gives no note: the check's
/// catalog preview refuses it.
pub fn remedy_declaration_notes(
    config: &crate::RuntimeHostConfig,
    catalog: &actingcommand_policy::CatalogSources,
    lists: &[RemedyChoiceList],
) -> RemedyDeclarationNotes {
    let Ok(compiled) = actingcommand_policy::compile_catalog(catalog) else {
        return RemedyDeclarationNotes {
            notes: Vec::new(),
            unreadable: Vec::new(),
        };
    };
    remedy_declaration_notes_compiled(config, &compiled, lists)
}

/// ROUT-L RL-1c (#411): [`remedy_declaration_notes`] over a catalog already compiled: in composer
/// mode the composition's (`ConfiguredStandardPackSchedule::compiled`), with `config` the
/// configuration that holds the composition's procedure bindings
/// (`ConfiguredStandardPackSchedule::host`).
pub fn remedy_declaration_notes_compiled(
    config: &crate::RuntimeHostConfig,
    compiled: &actingcommand_policy::CompiledCatalog,
    lists: &[RemedyChoiceList],
) -> RemedyDeclarationNotes {
    let instances = config
        .policy_inputs()
        .map_or(&[][..], |inputs| inputs.facts().instances.as_slice());
    let built = build_table(compiled, config.procedure_manifest(), instances, 0);
    let mut notes = built
        .findings
        .iter()
        .map(|finding| {
            let mut outcome = Outcome::new(RemedyHostCode::PolicyRemedyDeclarationUnusable)
                .remedy_problem(finding.problem)
                .task_id(finding.task_id.as_str())
                .outcome_key(finding.outcome_key.as_str())
                .need(finding.need.as_str());
            if let Some(capability) = &finding.capability {
                outcome = outcome.capability(capability.as_str());
            }
            if let Some(instance_id) = &finding.instance_id {
                outcome = outcome.instance_id(instance_id.as_str());
            }
            if let Some(package_id) = &finding.package_id {
                outcome = outcome.package_id(package_id.as_str());
            }
            RemedyDeclarationNote {
                outcome,
                detail: None,
            }
        })
        .collect::<Vec<_>>();
    for list in lists {
        let config_key = list.instance_id.as_deref().map_or_else(
            || actingcommand_runtime_config::scheduling::REMEDY_CHOICES.to_owned(),
            |instance_id| {
                actingcommand_runtime_config::instance_key(
                    instance_id,
                    actingcommand_runtime_config::scheduling::REMEDY_CHOICES,
                )
            },
        );
        for row in &list.rows {
            let Some((outcome, named)) = unusable_row(&built.table, row) else {
                continue;
            };
            let outcome = match &list.instance_id {
                Some(instance_id) => outcome.instance_id(instance_id.as_str()),
                None => outcome,
            };
            notes.push(RemedyDeclarationNote {
                outcome,
                detail: Some(format!("config_key={config_key} {named}")),
            });
        }
    }
    RemedyDeclarationNotes {
        notes,
        unreadable: built
            .unreadable
            .iter()
            .map(UnreadablePackage::developer_line)
            .collect(),
    }
}

/// A configuration row whose names the table does not declare, as its note (without the list's
/// instance) and the row as developer text; `None` for a row the table declares.
fn unusable_row(
    table: &RemedyTable,
    row: &actingcommand_runtime_config::RemedyChoiceRow,
) -> Option<(Outcome, String)> {
    use actingcommand_runtime_config::RemedyChoiceRow as ConfigRow;
    let note = || Outcome::new(RemedyHostCode::PolicyRemedyDeclarationUnusable);
    let declared_need = |need: &str| table.remedies.iter().any(|remedy| remedy.need == need);
    match row {
        ConfigRow::Allow { need, capability } => {
            let named = format!("row=allow need={need} capability={capability}");
            if !declared_need(need) {
                Some((
                    note()
                        .remedy_problem(RemedyProblem::ChoiceInvalid)
                        .need(need.as_str()),
                    named,
                ))
            } else if !table
                .remedies
                .iter()
                .any(|remedy| remedy.need == *need && remedy.capabilities.contains(capability))
            {
                Some((
                    note()
                        .remedy_problem(RemedyProblem::ChoiceInvalid)
                        .need(need.as_str())
                        .capability(capability.as_str()),
                    named,
                ))
            } else {
                None
            }
        }
        ConfigRow::NoRemedy { need } => (!declared_need(need)).then(|| {
            (
                note()
                    .remedy_problem(RemedyProblem::ChoiceInvalid)
                    .need(need.as_str()),
                format!("row=none need={need}"),
            )
        }),
        ConfigRow::Parameter {
            capability,
            parameter,
            value,
        } => {
            let declared = table
                .providers
                .iter()
                .flat_map(|provider| &provider.provides)
                .filter(|provided| provided.capability == *capability)
                .flat_map(|provided| &provided.parameters)
                .any(|declared| declared.name == *parameter && declared.options.contains(value));
            (!declared).then(|| {
                (
                    note()
                        .remedy_problem(RemedyProblem::ParameterInvalid)
                        .capability(capability.as_str()),
                    format!(
                        "row=parameter capability={capability} parameter={parameter} value={value}"
                    ),
                )
            })
        }
    }
}

/// One admitted run of a task that declares a remedy, as the start reads its terminal's key
/// (model §7.8): newest first per pair, until its latest root blocked run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemedyKeyRead {
    pub(crate) decision_id: String,
    pub(crate) task_id: String,
    /// A completed success: its terminal names the key.
    pub(crate) read: bool,
    /// Its chain names a round (a request or a retry): never a root.
    pub(crate) round_run: bool,
}

/// The remedy state of the policy host (model §7.8, §9.1). Memory only.
#[derive(Debug, Default)]
pub(crate) struct RemedyState {
    table: Option<BuiltTable>,
    /// Per decision, the outcome key the run's terminal names (a settled successful run of a
    /// task that declares a remedy).
    keys: BTreeMap<String, String>,
    /// Every `signal:remedy:` signal id recorded.
    seen: BTreeSet<String>,
    /// The recorded stops no lift followed, by their round's `<hex>`.
    stops: BTreeMap<String, RemedyStop>,
    /// Whether the last evaluation's plan held, requested, retried or signalled anything.
    active: bool,
    /// The signals the last evaluation decided, not yet in the projection, for the recorder.
    pending: Vec<PolicyPlanningSignalEventData>,
    /// Workflow #513 B1-1b: the instances the policy inputs name since an instance was added
    /// while the Runtime runs (`None` before any): a table built over others is built again.
    instances_in_effect: Option<BTreeSet<InstanceIdentity>>,
    /// REMEDY-FILES, tests only ([`TableCounts`]).
    #[cfg(test)]
    counts: TableCounts,
    /// REMEDY-FILES, tests only: how long a comparison may take in place of
    /// [`DECLARATIONS_BUDGET`].
    #[cfg(test)]
    comparison_budget: Option<Duration>,
}

impl RemedyState {
    /// REMEDY-FILES, tests only ([`TableCounts`]).
    #[cfg(test)]
    pub(crate) fn table_counts(&self) -> TableCounts {
        self.counts
    }

    /// REMEDY-FILES, tests only: each later comparison may take `budget`, or with `None` what it
    /// may in the product. A build's own listing is not changed.
    #[cfg(test)]
    pub(crate) fn set_comparison_budget(&mut self, budget: Option<Duration>) {
        self.comparison_budget = budget;
    }

    pub(crate) fn table(&self) -> Option<&BuiltTable> {
        self.table.as_ref()
    }

    /// Takes `table` as the table in effect. Workflow #442 REM-1: every table taken writes its
    /// summary line and, when some catalog task has no package location, the line naming them
    /// (Fail Loud: a table built from no manifest, or one that binds none of the catalog's
    /// packages, is never silent). REMEDY-FILES: and a line for each package location whose files
    /// its build could not list ([`BuiltTable::unlisted_lines`]). Each finding and each unreadable
    /// package the table it replaces did not have is written as a developer line (Fail Loud: a
    /// remedy nothing can serve, or a package the table could not read, is never silent).
    pub(crate) fn set_table(&mut self, table: BuiltTable) {
        #[cfg(test)]
        {
            self.counts.built += 1;
        }
        println!("{}", table.summary_line());
        if let Some(line) = table.unbound_line() {
            println!("{line}");
        }
        for line in table.unlisted_lines() {
            println!("{line}");
        }
        let previous = self.table.take();
        for finding in &table.findings {
            if previous
                .as_ref()
                .is_some_and(|previous| previous.findings.contains(finding))
            {
                continue;
            }
            println!(
                "actingd remedy_table finding remedy_problem={} task_id={} outcome_key={} need={} capability={} instance_id={} package_id={}",
                finding.problem.as_str(),
                finding.task_id,
                finding.outcome_key,
                finding.need,
                finding.capability.as_deref().unwrap_or("-"),
                finding.instance_id.as_deref().unwrap_or("-"),
                finding.package_id.as_deref().unwrap_or("-"),
            );
        }
        for package in &table.unreadable {
            if previous
                .as_ref()
                .is_some_and(|previous| previous.unreadable.contains(package))
            {
                continue;
            }
            println!("{}", package.developer_line());
        }
        self.table = Some(table);
    }

    /// Whether the table is to be (re)built for the active catalog `catalog_hash` at `now`: there
    /// is none or it is another catalog's (the start, an activation), or, Workflow #442 REM-1, it
    /// was built from another procedure manifest than the one in place, whose digest is
    /// `manifest_digest` (`None`: no manifest), so a manifest put in place after the table was
    /// built is read at once; #503 PLACE-R (register §1.569): or the scheduler workbench's check
    /// found the packages' files changed since it was built ([`Self::note_package_files_changed`]),
    /// so a placement that changes a package and not the catalogue is read at once; or, while a
    /// round is open or a stop is recorded, at most once per `interval_ms` (a package fixed in place
    /// is seen without a restart, as the suspension lift checks see it). REMEDY-FILES: that interval
    /// alone builds nothing: the files of the packages the table was built from are listed again and
    /// compared with those it keeps ([`PackageFiles::changed`]), and it is built when they differ or
    /// a location cannot be listed; when they are the same the interval runs again from now. A table
    /// that holds a package it could not read is built at every interval, so a read that failed for
    /// a reason no file shows is made again. The comparison is made here, under the policy's lock,
    /// in the evaluation's `remedy_table` call, as a build is. Workflow #513 B1-1b (the
    /// coordinator's ruling): or an instance was added while the Runtime runs since it was built
    /// ([`Self::note_instances_changed`]), or it was built over other instances than the policy
    /// inputs name since one was (an evaluation whose inputs were read before the change built
    /// it), so the table and its variable table are built over the instances in effect.
    pub(crate) fn table_due(
        &mut self,
        catalog_hash: &str,
        manifest_digest: Option<&str>,
        now_unix_ms: u64,
        interval_ms: u64,
        update_pending: bool,
    ) -> bool {
        match &mut self.table {
            None => true,
            Some(table) if table.catalog_hash != catalog_hash => true,
            Some(table) if table.manifest_digest.as_deref() != manifest_digest => true,
            Some(table) if table.files_changed => true,
            Some(table)
                if table.instances_changed
                    || self
                        .instances_in_effect
                        .as_ref()
                        .is_some_and(|instances| *instances != table.instances) =>
            {
                true
            }
            Some(table) => {
                // UPD-1 (design §4.2): an instance that waits for its client update has the table
                // looked at at the same interval, so a store update package placed in place counts.
                let interval_passed = (self.active || !self.stops.is_empty() || update_pending)
                    && now_unix_ms.saturating_sub(table.compared_at_unix_ms) >= interval_ms;
                if !interval_passed {
                    return false;
                }
                if !table.unreadable.is_empty() {
                    return true;
                }
                #[cfg(test)]
                {
                    self.counts.compared += 1;
                }
                #[cfg(not(test))]
                let budget = DECLARATIONS_BUDGET;
                #[cfg(test)]
                let budget = self.comparison_budget.unwrap_or(DECLARATIONS_BUDGET);
                table.compared_at_unix_ms = now_unix_ms;
                table.files.changed(Instant::now() + budget)
            }
        }
    }

    /// #503 PLACE-R (register §1.569): the scheduler workbench's check found the files of a game in
    /// use's packages changed. The table in effect stays the one the runs in flight were admitted
    /// with, and their settlements read it, until the next evaluation builds it again
    /// ([`Self::table_due`]); nothing is read here. Without a table there is nothing to mark.
    pub(crate) fn note_package_files_changed(&mut self) {
        if let Some(table) = &mut self.table {
            table.files_changed = true;
        }
    }

    /// Workflow #513 B1-1b (the coordinator's ruling): an instance was added while the Runtime
    /// runs, and the policy inputs now name `instances`. The table in effect stays the one the
    /// runs in flight were admitted with, and their settlements read it, until an evaluation
    /// builds it again over those instances ([`Self::table_due`]); nothing is read here.
    pub(crate) fn note_instances_changed(&mut self, instances: &[InstanceSnapshot]) {
        self.instances_in_effect = Some(instance_identities(instances));
        if let Some(table) = &mut self.table {
            table.instances_changed = true;
        }
    }

    /// Whether `task_id` declares a remedy in the table.
    pub(crate) fn declares_remedies(&self, task_id: &str) -> bool {
        self.table
            .as_ref()
            .is_some_and(|table| table.declares_remedies(task_id))
    }

    /// Records the outcome key the terminal of `decision_id`'s run names.
    pub(crate) fn note_key(&mut self, decision_id: &str, outcome_key: String) {
        self.keys.insert(decision_id.to_owned(), outcome_key);
    }

    /// The outcome key the terminal of `decision_id`'s run names, once noted.
    pub(crate) fn outcome_key(&self, decision_id: &str) -> Option<&str> {
        self.keys.get(decision_id).map(String::as_str)
    }

    /// Keeps the keys of the runs a journal still holds.
    pub(crate) fn retain_keys(&mut self, decisions: &BTreeSet<String>) {
        self.keys
            .retain(|decision_id, _| decisions.contains(decision_id));
    }

    pub(crate) fn seen(&self) -> &BTreeSet<String> {
        &self.seen
    }

    pub(crate) fn stops(&self) -> Vec<RemedyStop> {
        self.stops.values().cloned().collect()
    }

    /// One recorded planning signal, live or in ledger order at start: a `signal:remedy:` id is
    /// seen; a stop (one of the three stop codes, with its round's decision and inputs digest)
    /// is recorded for its round; a lift ends its round's stop.
    pub(crate) fn observe_signal(
        &mut self,
        signal_id: &str,
        instance_id: &str,
        task_id: Option<&str>,
        outcome: &Outcome,
    ) {
        let Some(rest) = signal_id.strip_prefix(SIGNAL_PREFIX) else {
            return;
        };
        self.seen.insert(signal_id.to_owned());
        if let Some(hex) = rest.strip_prefix("stopped:") {
            let text = |key: &str| {
                outcome
                    .value(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            };
            let stop_code = is_stop_code(outcome);
            if let (true, Some(task_id), Some(decision_id), Some(digest)) = (
                stop_code,
                task_id.map(str::to_owned).or_else(|| text("task_id")),
                text("decision_id"),
                text("remedy_inputs_digest"),
            ) {
                self.stops.insert(
                    hex.to_owned(),
                    RemedyStop {
                        task_id,
                        instance_id: instance_id.to_owned(),
                        decision_id,
                        remedy_inputs_digest: digest,
                        outcome: outcome.clone(),
                    },
                );
            }
        } else if let Some(hex) = rest.strip_prefix("lifted:") {
            self.stops.remove(hex);
        }
    }

    /// What an evaluation leaves: whether its plan acted, and its signals not yet recorded.
    pub(crate) fn finish_evaluation(
        &mut self,
        active: bool,
        pending: Vec<PolicyPlanningSignalEventData>,
    ) {
        self.active = active;
        self.pending = pending;
    }

    /// The signals of the last evaluation, once.
    pub(crate) fn take_pending(&mut self) -> Vec<PolicyPlanningSignalEventData> {
        std::mem::take(&mut self.pending)
    }
}

/// The host's codes of persistent gates an eligibility deferral can carry (the clock-slot
/// table's `policy_task_paused` and `pack_admission_suspended`; R2 req 6).
pub(crate) fn persistent_gates() -> Vec<Code> {
    vec![
        HostCode::PolicyTaskPaused.code(),
        SchedulingRuleHostCode::PackAdmissionSuspended.code(),
    ]
}

/// A choice row of the configuration as the plan reads it.
pub(crate) fn policy_row(row: &actingcommand_runtime_config::RemedyChoiceRow) -> RemedyChoiceRow {
    match row {
        actingcommand_runtime_config::RemedyChoiceRow::Allow { need, capability } => {
            RemedyChoiceRow::Allow {
                need: need.clone(),
                capability: capability.clone(),
            }
        }
        actingcommand_runtime_config::RemedyChoiceRow::NoRemedy { need } => {
            RemedyChoiceRow::NoRemedy { need: need.clone() }
        }
        actingcommand_runtime_config::RemedyChoiceRow::Parameter {
            capability,
            parameter,
            value,
        } => RemedyChoiceRow::Parameter {
            capability: capability.clone(),
            parameter: parameter.clone(),
            value: value.clone(),
        },
    }
}

/// A plan's stop, lift or expiry as the `goal_missed` planning signal the host appends: its
/// `instance_id` the alias, its `task_id` the round's root task, its outcome the code with its
/// values, observed at the evaluation time.
pub(crate) fn signal_event(
    signal: RemedySignal,
    observed_at_unix_ms: u64,
) -> PolicyPlanningSignalEventData {
    PolicyPlanningSignalEventData {
        signal_id: signal.signal_id,
        instance_id: signal.instance_id,
        task_id: Some(signal.task_id),
        kind: PolicyPlanningSignalKind::GoalMissed,
        outcome: signal.outcome,
        observed_at_unix_ms,
        detection_budget: None,
    }
}

/// Whether `outcome` carries one of the three codes a round stops with for a person
/// (`contracts/remedies.md` section 5.5): `policy_remedy_unchosen`, `policy_remedy_unavailable`
/// or `policy_remedy_exhausted`.
fn is_stop_code(outcome: &Outcome) -> bool {
    [
        PolicyCode::PolicyRemedyUnchosen,
        PolicyCode::PolicyRemedyUnavailable,
        PolicyCode::PolicyRemedyExhausted,
    ]
    .into_iter()
    .any(|code| outcome.is(code))
}

/// 0.12.145 (`contracts/remedies.md` section 5.5): whether `signal` is a round's stop for a
/// person, a `signal:remedy:stopped:` record with one of the three stop codes.
pub(crate) fn is_stop(signal: &PolicyPlanningSignalEventData) -> bool {
    signal
        .signal_id
        .strip_prefix(SIGNAL_PREFIX)
        .is_some_and(|rest| rest.starts_with("stopped:"))
        && is_stop_code(&signal.outcome)
}

/// Whether a reason of a dispatch's chain names a remedy round: `policy_remedy_requested` or
/// `policy_remedy_retry`.
pub(crate) fn is_round_reason(outcome: &Outcome) -> bool {
    outcome.is(PolicyCode::PolicyRemedyRequested) || outcome.is(PolicyCode::PolicyRemedyRetry)
}

/// Whether two round reasons name the same round and layer: the same code, blocked task, round
/// (`decision_id`) and layer (`remedy_depth`).
pub(crate) fn same_layer(current: &Outcome, named: &Outcome) -> bool {
    current.code() == named.code()
        && ["task_id", "decision_id", "remedy_depth"]
            .into_iter()
            .all(|key| current.value(key).is_some() && current.value(key) == named.value(key))
}

/// `policy_remedy_round_closed` (model §7.9) for the round reason `named` of a dispatch to
/// `instance_alias`: the round's blocked task, the instance and the round.
pub(crate) fn round_closed(named: &Outcome, instance_alias: &str) -> RuntimeHostError {
    let text = |key: &str| {
        named
            .value(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (task_id, decision_id) = (text("task_id"), text("decision_id"));
    RuntimeHostError::request(
        RemedyHostCode::PolicyRemedyRoundClosed,
        HostLocation::ValidatePolicyDispatch,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_outcome_values(|outcome| {
        outcome
            .task_id(task_id.as_str())
            .instance_id(instance_alias)
            .decision_id(decision_id.as_str())
    })
}
