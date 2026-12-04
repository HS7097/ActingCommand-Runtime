// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs):
//! `ApplyInstanceChange`, of which this slice serves the dry run.
//!
//! - **The file is the one source.** The host does not know the daemon's configuration format.
//!   The daemon hands it an [`InstanceReassembler`] (`RuntimeHostConfig::with_instance_reassembler`)
//!   that reads a candidate file beside its configuration file as its start reads that file, with
//!   the start's own assembly, adb requirement, resource package admission and recognition
//!   bindings, and compares the candidate's canonical form with that of the configuration in use:
//!   the two, each without the one instance's `instances[]` entry and its `policy.facts.instances`
//!   row, must be equal ([`ReassembledCandidate`]); it refuses what is not one instance's change
//!   ([`InstanceChangeRefusal`]).
//! - **The host's checks.** A `config_sha256` that is not `sha256:` and 64 lowercase hexadecimal
//!   digits is refused before the reader is asked (`config_changed`). The candidate's file layer
//!   passes the whole-section checks a start makes, and every check that asks which instances are
//!   bound by discovery is answered with the candidate's own ([`ReassembledCandidate`]'s
//!   `discovery_bound`), never with the instances running, so an instance the candidate adds is
//!   judged as a start of the candidate would judge it (`candidate_invalid`). Its subsystems must
//!   be those in use: the same subsystems, each on or off as it is and for the same reason (its
//!   outcome's code; the counts and notes its outcome carries follow the entries and are not
//!   compared), or the change is refused (`subsystems_changed`, the subsystems named). Over its
//!   file layer the host restores the instruction values in effect, as a start restores them: one
//!   of another instance, or of no instance, that would be dropped or superseded refuses the change
//!   (`other_instances_affected`). Then the rows in effect over the candidate are compared with the
//!   rows in effect now: outside the one instance's rows and the counts of instances
//!   (`instances_count`, `instances_deferred_count`, `instances_startup_package_count`) every row's
//!   value, source and `settable` must be as it is; a row that differs while the files differ in
//!   that instance alone, or in none, is a disagreement of the two checks and refuses the change
//!   (`checks_disagree`).
//! - **The host's own failures are not the candidate's.** A check context the host cannot build,
//!   a lock of its configuration that is poisoned, or instruction rows of its own that do not
//!   restore fail the request as every request's own failure does (the fatal path), never as a
//!   refusal of the candidate.
//! - **Nothing changes.** A dry run records nothing, in the ledger or elsewhere, and changes no
//!   state of the host: the reader and the checks only read, and every refusal is Denied with no
//!   record. A request without `dry_run` is refused (`unsupported_change`): this slice applies no
//!   change.

use super::*;
use crate::codes::{ConfigHostCode, InstanceChangeProblem};
use actingcommand_contract::{InstanceChange, InstanceChangeKind};
use actingcommand_runtime_config::EffectiveConfig;

/// The rows the manifest derives from the number of entries, which a change of one instance may
/// change (actingd's manifest).
const INSTANCE_COUNT_ROWS: [&str; 3] = [
    "instances_count",
    "instances_deferred_count",
    "instances_startup_package_count",
];

/// What the daemon's reader made of a candidate file (module documentation): its sha256 as read,
/// the kind of the change its canonical form makes against the configuration in use, the instance
/// the change is of (alias and id; `None` for `unchanged`), the members of that instance's part
/// that differ (for `change`), the manifest a start would hand the host for it, and the instances
/// its assembly binds by discovery (`instance_index` or `instance_name`), which a start of it
/// would register as such.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReassembledCandidate {
    pub config_sha256: String,
    pub kind: InstanceChangeKind,
    pub instance: Option<(String, InstanceId)>,
    pub changed_members: Vec<String>,
    pub manifest: RuntimeConfigManifest,
    pub discovery_bound: BTreeSet<InstanceId>,
}

/// Why the daemon's reader, or the host, refused a change (module documentation): the problem,
/// the instance it is about, the key paths or configuration keys it names, the other instances it
/// would reach, and the refusal behind it.
#[derive(Debug, Clone)]
pub struct InstanceChangeRefusal {
    problem: InstanceChangeProblem,
    alias: Option<String>,
    keys: Vec<String>,
    aliases: Vec<String>,
    cause: Option<Outcome>,
}

impl InstanceChangeRefusal {
    pub fn new(problem: InstanceChangeProblem) -> Self {
        Self {
            problem,
            alias: None,
            keys: Vec::new(),
            aliases: Vec::new(),
            cause: None,
        }
    }

    /// The refusal's problem.
    pub fn problem(&self) -> InstanceChangeProblem {
        self.problem
    }

    /// The key paths or configuration keys the refusal names, in order.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// The instance the refusal is about, if it names one.
    pub fn alias(&self) -> Option<&str> {
        self.alias.as_deref()
    }

    /// The refusal behind this one, if there is one.
    pub fn cause(&self) -> Option<&Outcome> {
        self.cause.as_ref()
    }

    /// The refusal about the instance `alias`.
    pub fn with_alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// The refusal naming `keys`.
    pub fn with_keys(mut self, keys: impl IntoIterator<Item = String>) -> Self {
        self.keys = keys.into_iter().collect();
        self
    }

    /// The refusal naming the other instances `aliases` the change would reach.
    pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = String>) -> Self {
        self.aliases = aliases.into_iter().collect();
        self
    }

    /// The refusal with the refusal behind it.
    pub fn caused_by(mut self, cause: Outcome) -> Self {
        self.cause = Some(cause);
        self
    }

    /// `instance_change_refused` with the refusal's values, projected as an invalid request.
    fn error(self) -> RuntimeHostError {
        let Self {
            problem,
            alias,
            keys,
            aliases,
            cause,
        } = self;
        let error = RuntimeHostError::request(
            HostCode::InstanceChangeRefused,
            HostLocation::ApplyInstanceChange,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome.instance_change_problem(problem);
            let outcome = match alias {
                Some(alias) => outcome.alias(alias),
                None => outcome,
            };
            let outcome = if keys.is_empty() {
                outcome
            } else {
                outcome.keys(keys)
            };
            if aliases.is_empty() {
                outcome
            } else {
                outcome.aliases(aliases)
            }
        });
        match cause {
            Some(cause) => error.with_caused_by(cause),
            None => error,
        }
    }

    /// The request's refusal: Denied, with no record.
    fn denied(self) -> RequestFailure {
        RequestFailure::request(self.error(), RuntimeReceiptState::Denied, None)
    }
}

/// The daemon's reader of its own configuration file (module documentation). The host calls it
/// under no lock of its own.
pub trait InstanceReassembler: Send + Sync {
    /// Reads the candidate `part` (a file name beside the configuration file, never a path) as
    /// the start reads its configuration file; the file's sha256 must be `config_sha256`. Then
    /// assembles it as the start does and compares its canonical form with that of the
    /// configuration in use (module documentation). Reads only: it changes nothing.
    fn reassemble_candidate(
        &self,
        part: &str,
        config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal>;
}

/// A row of a manifest as the second check compares it: its value, source and `settable`.
type ComparedRow<'a> = (
    &'a FactScalar,
    actingcommand_contract::ConfigParameterSource,
    bool,
);

/// Each row of `manifest` by its key.
fn rows_by_key(manifest: &RuntimeConfigManifest) -> BTreeMap<&str, ComparedRow<'_>> {
    manifest
        .parameters
        .iter()
        .map(|row| (row.key.as_str(), (&row.value, row.source, row.settable)))
        .collect()
}

/// The instance id a configuration key names (`instance.<id>.<member>`), if it names one.
fn key_instance(key: &str) -> Option<&str> {
    actingcommand_runtime_config::find_row(key).and_then(|(_, instance)| instance)
}

/// Whether `key` is one of `target`'s rows (`target`: the instance id as the configuration keys
/// spell it; `None` for a change of no instance).
fn of_target(key: &str, target: Option<&str>) -> bool {
    target.is_some() && key_instance(key) == target
}

/// Whether `value` is a hash of the request's form: `sha256:` and 64 lowercase hexadecimal digits.
fn is_sha256(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

/// A subsystem of a manifest as the subsystem check compares it (module documentation): whether
/// it is on, and its reason's code.
type ComparedSubsystem<'a> = (bool, &'a str);

/// Each subsystem of `manifest` by its name.
fn subsystems_by_name(manifest: &RuntimeConfigManifest) -> BTreeMap<&str, ComparedSubsystem<'_>> {
    manifest
        .subsystems
        .iter()
        .map(|subsystem| {
            (
                subsystem.name.as_str(),
                (subsystem.enabled, subsystem.outcome.code().as_str()),
            )
        })
        .collect()
}

/// The names of the subsystems `now` and `over` do not hold alike, in order.
fn differing_subsystems(now: &RuntimeConfigManifest, over: &RuntimeConfigManifest) -> Vec<String> {
    let (now, over) = (subsystems_by_name(now), subsystems_by_name(over));
    now.keys()
        .chain(over.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|name| now.get(name) != over.get(name))
        .map(str::to_owned)
        .collect()
}

impl HostShared {
    /// Workflow #513 B1-1a (module documentation): an `ApplyInstanceChange`. Only a dry run is
    /// served, and it records nothing and changes nothing: the completed receipt carries the
    /// change and no terminal; every refusal is Denied `instance_change_refused` with no record,
    /// and a failure of the host's own fails the request as any request's own failure does.
    pub(super) fn apply_instance_change(
        &self,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        if !dry_run {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).denied(),
            );
        }
        let Some(reassembler) = self.instance_reassembler.as_ref() else {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).denied(),
            );
        };
        let Some(part) = part else {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateNameInvalid).denied(),
            );
        };
        // A hash not of the request's form names no file: refused before anything is read.
        if !is_sha256(config_sha256) {
            return Err(InstanceChangeRefusal::new(InstanceChangeProblem::ConfigChanged).denied());
        }
        let candidate = reassembler
            .reassemble_candidate(part, config_sha256)
            .map_err(InstanceChangeRefusal::denied)?;
        if candidate.config_sha256 != config_sha256 {
            return Err(InstanceChangeRefusal::new(InstanceChangeProblem::ConfigChanged).denied());
        }
        let target = candidate
            .instance
            .as_ref()
            .map(|(_, instance_id)| crate::failure_identity::identifier_text(instance_id));
        self.check_over_candidate(&candidate, target.as_deref())?;
        let (instance_alias, instance_id) = match candidate.instance {
            Some((alias, instance_id)) => (Some(alias), Some(instance_id)),
            None => (None, None),
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::InstanceChangeApplied {
                change: InstanceChange {
                    dry_run,
                    config_sha256: candidate.config_sha256,
                    kind: candidate.kind,
                    instance_alias,
                    instance_id,
                    changed_members: candidate.changed_members,
                },
            },
            failure_outcome: None,
        })
    }

    /// The host's checks of a candidate (module documentation), on copies: its file layer's
    /// whole-section checks with the candidate's own instances bound by discovery, its subsystems
    /// against those in use, the instruction values in effect restored over its file layer, as a
    /// start restores them, and the rows in effect over it compared with the rows in effect now.
    /// `target`: the instance id of the one instance the change is of, as the configuration keys
    /// spell it. A refusal is Denied; a failure of the host's own goes the fatal path.
    fn check_over_candidate(
        &self,
        candidate: &ReassembledCandidate,
        target: Option<&str>,
    ) -> Result<(), RequestFailure> {
        // Ruling of the coordinator: every check that asks which instances are bound by discovery
        // answers with the candidate's, not with the registry's (which never holds an instance
        // the candidate adds).
        let context = self
            .config_check()
            .map_err(RequestFailure::poison_without_terminal)?
            .with_discovery_bound(
                candidate
                    .discovery_bound
                    .iter()
                    .map(crate::failure_identity::identifier_text)
                    .collect(),
            );
        let current = lock(&self.runtime_config, HostLocation::ApplyInstanceChange)
            .map_err(RequestFailure::poison_without_terminal)?
            .clone();
        let mut over_candidate = EffectiveConfig::from_manifest(&candidate.manifest)
            .and_then(|effective| effective.check(&context).map(|()| effective))
            .map_err(|failure| {
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                    .caused_by(failure.outcome())
                    .denied()
            })?;
        let now = current.manifest();
        let subsystems = differing_subsystems(&now, &candidate.manifest);
        if !subsystems.is_empty() {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::SubsystemsChanged)
                    .with_keys(subsystems)
                    .denied(),
            );
        }
        // The host's own instruction rows, which a start of this build restores: a row that does
        // not restore is the host's failure, not the candidate's.
        let notes = over_candidate
            .restore(&current.override_rows(), &context)
            .map_err(|_| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    ConfigHostCode::OverridesFactInvalid,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        let lost = notes
            .iter()
            .filter(|note| !note.restored() && !of_target(&note.config_key, target))
            .map(|note| note.config_key.clone())
            .collect::<Vec<_>>();
        if !lost.is_empty() {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::OtherInstancesAffected)
                    .with_keys(lost)
                    .denied(),
            );
        }
        let over = over_candidate.manifest();
        let (now, over) = (rows_by_key(&now), rows_by_key(&over));
        let differing = now
            .keys()
            .chain(over.keys())
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|key| {
                !INSTANCE_COUNT_ROWS.contains(key)
                    && !of_target(key, target)
                    && now.get(key) != over.get(key)
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if differing.is_empty() {
            Ok(())
        } else {
            Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::ChecksDisagree)
                    .with_keys(differing)
                    .denied(),
            )
        }
    }
}
