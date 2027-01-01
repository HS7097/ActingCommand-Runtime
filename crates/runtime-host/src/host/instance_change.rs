// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs):
//! `ApplyInstanceChange`, its dry run. Workflow #513 B1-1b: its apply, of one instance added
//! (`instance_add.rs`). Workflow #513 B1-3a: and of one instance removed (`instance_remove.rs`);
//! a dry run of a removal answers it as of any change, but a removal of an emulator in
//! a device group, of a handset bound to no device or (since 0.12.197) one whose id is the device key
//! of others, or of an instance the Runtime does not hold is `unsupported_change` naming it
//! (`HostShared::removal_refusal`), in a dry run and an apply alike, so it takes the restart path.
//! A dry run is not refused because the instance is not quiet: only an apply judges that. Workflow
//! #501 E1: a file that differs in the section `external_runners` alone is a change too, of no
//! instance; its apply is `runner_change.rs`'s, and a dry run answers it as any change, without
//! judging whether a run uses a runner it changes. Workflow #513 B1-4: and of one instance's entry
//! changed (`instance_edit.rs`), in the members a running Runtime takes
//! ([`actingcommand_contract::instance_member_change`]); a dry run answers it with the members that
//! differ, or refuses it `unsupported_change` naming what only a restart takes, and judges no quiet.
//! Hot slice 6 (since 0.12.200): and of one handset bound anew with the configuration as it was
//! (`instance_rebind.rs`), which the reader names [`DEVICE_BINDING_MEMBER`].
//!
//! - **The file is the one source.** The host does not know the daemon's configuration format.
//!   The daemon hands it an [`InstanceReassembler`] (`RuntimeHostConfig::with_instance_reassembler`)
//!   that reads a candidate file beside its configuration file (a dry run), or the configuration
//!   file itself (an apply, B1-1b), as its start reads that file, with the start's own assembly,
//!   adb requirement and recognition bindings, and compares the file's canonical form with that of
//!   the configuration in use: the two, each without the one instance's `instances[]` entry and
//!   its `policy.facts.instances` row, must be equal ([`ReassembledCandidate`]); it refuses what is
//!   not one instance's change ([`InstanceChangeRefusal`]). Workflow #513 B1-1b: of the resource
//!   packages it admits the one instance's alone, so a package of another instance broken on disk
//!   since the start is refused only by the next start of the file.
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
//!   (`checks_disagree`). Workflow #501 E1: the subsystem row `external_runners` is on or off by
//!   the runners' files as they were on disk when a file was last read, so it moves when a program
//!   is updated while the Runtime runs; it is compared by its name alone, or a program's file gone
//!   bad would send every later change of an instance to the restart path. For a change of the
//!   external runners that row and the parameter row `external_runners` are the change itself and
//!   may differ, one side without them included; every other subsystem and row must be as it is.
//!   Workflow #513 B1-4: likewise the row `recognition_packages` for a change of an instance's
//!   `recognition_package`: it is there once an entry names one and on once a start keeps one.
//!   Workflow #515 CONFIG-PREFLIGHT: last, each configuration fact an apply
//!   of the file records over those rows (`HostShared::applied_config_facts`) must be one the
//!   ledger takes (`candidate_invalid`, the record's refusal its cause: for a record list past its
//!   bound `runtime_fact_record_list_too_large` naming the record and the bound), the apply's own
//!   check of them. An apply makes the same checks with the same functions. Workflow #515
//!   CATALOG-PREFLIGHT: a dry run of an instance added in composer mode then composes the
//!   scheduler workbench's rules with that instance bound (its game and server as the candidate's
//!   policy facts give them, [`ReassembledCandidate::added_binding`]) beside the instances bound
//!   now, from the game roots as they are (`HostShared::standard_pack_refusal_with`); a
//!   composition refused as a whole refuses the change (`candidate_invalid` naming the instance,
//!   caused by that refusal: `policy_catalog_compile_failed` with `count` the instances composed,
//!   caused by the compiler's diagnostic with what the composition holds and the bound), as no
//!   check of the workbench could take the instance in. The apply that follows a dry run that
//!   passed does not compose again.
//! - **The host's own failures are not the candidate's.** A check context the host cannot build,
//!   a lock of its configuration that is poisoned, or instruction rows of its own that do not
//!   restore fail the request as every request's own failure does (the fatal path), never as a
//!   refusal of the candidate.
//! - **One at a time.** Every `ApplyInstanceChange`, a dry run or an apply, holds the host's
//!   instance change gate from its first check to its answer, so a dry run never judges against
//!   a configuration an apply is changing.
//! - **A dry run changes nothing.** It records nothing, in the ledger or elsewhere, and changes no
//!   state of the host: the reader and the checks only read, and every refusal is Denied with no
//!   record.

use super::*;
use crate::codes::{ConfigHostCode, InstanceChangeProblem};
use actingcommand_contract::{
    DEVICE_BINDING_MEMBER, HandsetBindingExpectation, HandsetGroupBindingExpectation,
    InstanceChange, InstanceChangeKind, SchedulingPauseReason,
};
use actingcommand_runtime_config::{
    EXTERNAL_RUNNERS, EffectiveConfig, RECOGNITION_PACKAGE, RestoreNote,
};

/// Workflow #513 B1-4: the subsystem row of the recognition packages, as the daemon's manifest names
/// it (added only for a file that names one, on when the start keeps one).
const RECOGNITION_PACKAGES_SUBSYSTEM: &str = "recognition_packages";

/// The rows the manifest derives from the number of entries, which a change of one instance may
/// change (actingd's manifest).
const INSTANCE_COUNT_ROWS: [&str; 3] = [
    "instances_count",
    "instances_deferred_count",
    "instances_startup_package_count",
];

/// What the daemon's reader made of a candidate file (module documentation): its sha256 as read,
/// the kind of the change its canonical form makes against the configuration in use, the instance
/// the change is of (alias and id; `None` for `unchanged` and, Workflow #501 E1, for
/// `external_runners`), the members of that instance's part that differ (for `change`; for
/// `external_runners` the runners that do), the manifest a start would hand the host for it, and
/// the instances its assembly binds by discovery (`instance_index` or `instance_name`), which a
/// start of it would register as such. Workflow #515 CATALOG-PREFLIGHT: and, of an instance it adds, the game
/// and server its policy facts bind that instance to (`policy.facts.instances`; `None` for any
/// other change and for an instance without a row there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReassembledCandidate {
    pub config_sha256: String,
    pub kind: InstanceChangeKind,
    pub instance: Option<(String, InstanceId)>,
    pub changed_members: Vec<String>,
    pub manifest: RuntimeConfigManifest,
    pub discovery_bound: BTreeSet<InstanceId>,
    pub added_binding: Option<(String, String)>,
}

impl ReassembledCandidate {
    /// Workflow #513 B1-4: whether the change is of one instance's entry and `member` is among the
    /// members that differ.
    pub(super) fn changes(&self, member: &str) -> bool {
        self.kind == InstanceChangeKind::Change
            && self.changed_members.iter().any(|changed| changed == member)
    }
}

/// Workflow #513 B1-1b: an instance bound by discovery as the Runtime holds it, which an added
/// instance may not share undeclared (a start refuses two entries outside one device group on one
/// emulator, `undeclared_shared_device`): its alias, its MuMu index and its bound endpoint (host
/// and port; none while it is pending).
pub type DiscoveredPlace = (String, u16, Option<(String, u16)>);

/// Workflow #513 B1-1b: what the daemon's reader made of the configuration file itself for an
/// apply: the judgement a dry run of the same file gives ([`ReassembledCandidate`]), what a start
/// of the file hands the host (`host`: its policy inputs, the added instance's startup package,
/// configured emulator start, stuck-recovery settings, admitted resource package, recognition
/// binding, device key and group name, `start_paused`, its place in the file, the manifest with
/// its recognition row and the configuration's selection), and, for an instance added or (since
/// 0.12.200) one whose changed members say which emulator it is
/// ([`actingcommand_contract::EMULATOR_MEMBERS`]), its registration.
pub struct AppliedConfiguration {
    pub candidate: ReassembledCandidate,
    pub host: RuntimeHostConfig,
    /// Hot slice 6: or that of a handset bound anew ([`DEVICE_BINDING_MEMBER`]), which takes the place of
    /// the one the Runtime holds.
    pub added: Option<AddedInstance>,
    /// Workflow #513 B1-4: the application the file's entry of a changed instance names, when its
    /// `application_id` is among the members that differ; `None` for every other change.
    pub application_id: Option<String>,
}

/// One unchanged configuration and all of the replacement registrations of its named
/// handset group. The candidate names the device key, the members are in alias order.
pub struct AppliedGroupBinding {
    pub candidate: ReassembledCandidate,
    pub host: RuntimeHostConfig,
    pub members: Vec<crate::InstanceSpec>,
}

/// What a client asks an apply to answer beside its change (`runtime-client` 40 and 46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AskedBeside {
    /// `with_paused_tasks`: a change of the external runners alone answers it.
    pub(super) paused_tasks: bool,
    /// `with_device`: a change that registers its instance anew alone answers it.
    pub(super) device: bool,
}

/// Workflow #513 B1-1b: the registration of an instance an apply adds, as a start registers it.
pub enum AddedInstance {
    /// An explicit or fixture entry, registered as it is.
    Registered(crate::InstanceSpec),
    /// An entry bound by discovery (`instance_index` or `instance_name`), completed from one
    /// discovery as the start completes its deferred entries.
    Deferred(Box<dyn DeferredInstanceRegistration>),
}

/// Workflow #513 B1-1b: an added entry bound by discovery (since 0.12.200 a changed one too), which the
/// daemon completes from one
/// discovery report with the start's own resolution of a deferred entry, after the host's
/// discovery (the backend table's own, `InstanceRegistry::discover_for_change`).
pub trait DeferredInstanceRegistration: Send {
    /// The entry's registration from `report`, as the start resolves it; its refusal (no match,
    /// several, a conflict of a declared value) is `discovery_failed` with the start's refusal as
    /// its cause, and an emulator another entry shares outside one device group (the start's
    /// `undeclared_shared_device`) `candidate_invalid`, since the file declares no group for them.
    fn resolve(
        self: Box<Self>,
        report: &actingcommand_device::MumuDiscoveryReport,
    ) -> Result<crate::InstanceSpec, InstanceChangeRefusal>;
}

/// Why the daemon's reader, or the host, refused a change (module documentation): the problem,
/// the instance it is about, the key paths or configuration keys it names, the other instances it
/// would reach, (Workflow #513 B1-1b) the installation's generation the Runtime runs from,
/// (Workflow #513 B1-4 fix round 1) the hold of the realtime takeover in the way, and the refusal
/// behind it.
#[derive(Debug, Clone)]
pub struct InstanceChangeRefusal {
    problem: InstanceChangeProblem,
    alias: Option<String>,
    keys: Vec<String>,
    aliases: Vec<String>,
    generation: Option<u64>,
    // Boxed, so the refusal stays below clippy's `result_large_err` size. Since 0.12.197 with the
    // hold's deadline, where the refusal names it.
    hold_reason: Option<Box<(SchedulingPauseReason, Option<u64>)>>,
    cause: Option<Outcome>,
}

impl InstanceChangeRefusal {
    pub fn new(problem: InstanceChangeProblem) -> Self {
        Self {
            problem,
            alias: None,
            keys: Vec::new(),
            aliases: Vec::new(),
            generation: None,
            hold_reason: None,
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

    /// Workflow #513 B1-H1 fix round 1: the other instances the refusal names, in order.
    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }

    /// The refusal behind this one, if there is one.
    pub fn cause(&self) -> Option<&Outcome> {
        self.cause.as_ref()
    }

    /// Workflow #513 B1-1b: the installation's generation the refusal names, if it names one.
    pub fn generation(&self) -> Option<u64> {
        self.generation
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

    /// The refusal naming the other instances `aliases` the change would reach (Workflow #513 B1-H1
    /// fix round 1: or whose private binding rows are not those in use).
    pub fn with_aliases(mut self, aliases: impl IntoIterator<Item = String>) -> Self {
        self.aliases = aliases.into_iter().collect();
        self
    }

    /// Workflow #513 B1-1b: the refusal of a Runtime started from the installation's
    /// `generation` (`unsupported_change`).
    pub fn with_generation(mut self, generation: u64) -> Self {
        self.generation = Some(generation);
        self
    }

    /// Workflow #513 B1-4 fix round 1: the refusal of a change the instance's realtime takeover
    /// stands in the way of, naming the reason of its hold (`instance_not_quiet`).
    pub(super) fn held_by(mut self, hold_reason: SchedulingPauseReason) -> Self {
        self.hold_reason = Some(Box::new((hold_reason, None)));
        self
    }

    /// Since 0.12.197: [`Self::held_by`] with the hold's deadline (`due_at_unix_ms`).
    pub(super) fn held_until(
        mut self,
        hold_reason: SchedulingPauseReason,
        due_unix_ms: u64,
    ) -> Self {
        self.hold_reason = Some(Box::new((hold_reason, Some(due_unix_ms))));
        self
    }

    /// The refusal with the refusal behind it.
    pub fn caused_by(mut self, cause: Outcome) -> Self {
        self.cause = Some(cause);
        self
    }

    /// `instance_change_refused` with the refusal's values, projected as an invalid request.
    pub(super) fn error(self) -> RuntimeHostError {
        let Self {
            problem,
            alias,
            keys,
            aliases,
            generation,
            hold_reason,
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
            let outcome = match generation {
                Some(generation) => outcome.generation(generation),
                None => outcome,
            };
            let outcome = match hold_reason.as_deref() {
                Some((hold_reason, Some(due_unix_ms))) => outcome
                    .hold_reason(hold_reason.as_str())
                    .due_at_unix_ms(*due_unix_ms),
                Some((hold_reason, None)) => outcome.hold_reason(hold_reason.as_str()),
                None => outcome,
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
    pub(super) fn denied(self) -> RequestFailure {
        RequestFailure::request(self.error(), RuntimeReceiptState::Denied, None)
    }
}

/// The daemon's reader of its own configuration file (module documentation). Assembly runs
/// under only the instance change gate. A guarded binding also rechecks the exact files before
/// committing, under admission and the settings gate, never under the queue or registry locks.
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

    /// Workflow #513 B1-1b: reads the configuration file itself (the file the start read, never a
    /// candidate) as the start reads it, its sha256 `config_sha256`, and judges it against the
    /// configuration in use with the same steps as [`Self::reassemble_candidate`]; for an instance
    /// added, hands over what a start of the file hands the host and the instance's registration
    /// ([`AppliedConfiguration`]); Workflow #513 B1-4: for one changed, what a start hands the host
    /// and the application its entry names, when that differs, and since 0.12.200 its registration when
    /// the entry says another emulator. `discovered`: the instances the
    /// Runtime holds bound by
    /// discovery. Reads only; the reader takes the file as the configuration in use at
    /// [`Self::adopt`]. A reader that applies nothing refuses (`unsupported_change`).
    fn reassemble_configuration(
        &self,
        config_sha256: &str,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        let _ = (config_sha256, discovered);
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    /// Workflow #513 B1-1b: the change of the file [`Self::reassemble_configuration`] last read
    /// with `config_sha256` was applied: from now on that file is the configuration in use. False
    /// when the reader holds no such file.
    fn adopt(&self, config_sha256: &str) -> bool {
        let _ = config_sha256;
        false
    }

    /// Assemble just the indicated handset binding. Even the preview needs the real candidate
    /// registration, but only an apply can leave a pending change for adoption.
    fn reassemble_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        let _ = (config_sha256, expected, dry_run, discovered);
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    /// Check that the configuration and binding files are still the ones just assembled.
    fn verify_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        let _ = (config_sha256, expected, dry_run);
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    /// Adopt only the pending binding matching this request, never a pending configuration.
    fn adopt_binding(&self, config_sha256: &str, expected: &HandsetBindingExpectation) -> bool {
        let _ = (config_sha256, expected);
        false
    }

    /// Assemble the full group from one file pair. An unsupported reader must not fall
    /// back to applying one member at a time.
    fn reassemble_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedGroupBinding, InstanceChangeRefusal> {
        let _ = (config_sha256, expected, dry_run, discovered);
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    /// Recheck both files immediately before sealing the old registrations.
    fn verify_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        let _ = (config_sha256, expected, dry_run);
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    /// Adopt only the pending complete group of this request.
    fn adopt_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
    ) -> bool {
        let _ = (config_sha256, expected);
        false
    }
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
pub(super) fn is_sha256(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

/// A subsystem of a manifest as the subsystem check compares it (module documentation): whether
/// it is on, and its reason's code. Workflow #501 E1: `external_runners` is always taken as on.
type ComparedSubsystem<'a> = (bool, &'a str);

/// Each subsystem of `manifest` by its name.
fn subsystems_by_name(manifest: &RuntimeConfigManifest) -> BTreeMap<&str, ComparedSubsystem<'_>> {
    manifest
        .subsystems
        .iter()
        .map(|subsystem| {
            // Workflow #501 E1 (module documentation): whether that row is on follows files on disk,
            // never the configuration.
            let enabled = subsystem.enabled || subsystem.name == EXTERNAL_RUNNERS;
            (
                subsystem.name.as_str(),
                (enabled, subsystem.outcome.code().as_str()),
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

/// Workflow #513 B1-1b: what the host's checks of a candidate found when it passed them: the
/// configuration in effect now, the configuration in effect over the candidate (its file layer
/// with the instruction values in effect restored over it, as a start restores them) and the
/// restore's notes, every one of them of the one instance's rows.
pub(super) struct CheckedCandidate {
    pub(super) current: EffectiveConfig,
    pub(super) over: EffectiveConfig,
    pub(super) notes: Vec<RestoreNote>,
}

impl HostShared {
    /// Workflow #513 B1-1a (module documentation): an `ApplyInstanceChange`. A dry run records
    /// nothing and changes nothing: the completed receipt carries the change and no terminal;
    /// every refusal is Denied `instance_change_refused` with no record, and a failure of the
    /// host's own fails the request as any request's own failure does. Workflow #513 B1-1b: an
    /// apply is `instance_add.rs`'s (Workflow #513 B1-3a: a removal's, `instance_remove.rs`'s).
    /// External runners E4: what is `asked` beside the change is an apply's alone; a dry run answers
    /// neither a paused task nor (since 0.12.200) a device, which it does not look for.
    pub(super) fn apply_instance_change(
        &self,
        original: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
        asked: AskedBeside,
    ) -> Result<OperationSuccess, RequestFailure> {
        if !dry_run {
            return self.apply_instance_change_live(
                original,
                validated,
                config_sha256,
                part,
                asked,
            );
        }
        let _gate = lock(
            &self.instance_change_gate,
            HostLocation::ApplyInstanceChange,
        )?;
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
        // Workflow #513 B1-3a: a removal this Runtime does not make takes the restart path.
        if candidate.kind == InstanceChangeKind::Remove
            && let Some((alias, instance_id)) = &candidate.instance
            && let Some(refused) = self.removal_refusal(alias, *instance_id)?
        {
            return Err(refused.denied());
        }
        // Workflow #513 B1-4: a change this Runtime does not make in place, likewise. Hot slice 6: of a
        // handset bound anew, one it does not hold.
        if candidate.kind == InstanceChangeKind::Change
            && let Some((alias, instance_id)) = &candidate.instance
        {
            let refused = if candidate.changes(DEVICE_BINDING_MEMBER) {
                self.rebind_refusal(alias, *instance_id)?
            } else {
                self.edit_refusal(&candidate, alias, *instance_id)?
            };
            if let Some(refused) = refused {
                return Err(refused.denied());
            }
        }
        let target = candidate
            .instance
            .as_ref()
            .map(|(_, instance_id)| crate::failure_identity::identifier_text(instance_id));
        let checked = self
            .check_over_candidate(&candidate, target.as_deref())?
            .map_err(InstanceChangeRefusal::denied)?;
        if let Some(refused) = super::instance_edit::moved_backends(&candidate, &checked) {
            return Err(refused.denied());
        }
        // Workflow #515 CONFIG-PREFLIGHT: the configuration facts an apply of the file would record
        // (a start of it records the same), checked as the apply checks them before it writes
        // anything, so the dry run refuses what the apply would.
        let facts =
            Self::applied_config_facts(&candidate.manifest, None, &checked.current, &checked.over);
        if let Some(cause) = facts.refusal() {
            let refused = InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                .caused_by(cause);
            let refused = match &candidate.instance {
                Some((alias, _)) => refused.with_alias(alias.as_str()),
                None => refused,
            };
            return Err(refused.denied());
        }
        // Workflow #515 CATALOG-PREFLIGHT (module documentation): an instance added is composed
        // beside the instances bound now, as the scheduler workbench would compose it; a
        // composition refused as a whole refuses the change before anything is written.
        if candidate.kind == InstanceChangeKind::Add
            && let (Some((alias, _)), Some((game, server))) =
                (&candidate.instance, &candidate.added_binding)
            && let Some(cause) = self.standard_pack_refusal_with(alias, game, server)?
        {
            return Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                    .with_alias(alias.as_str())
                    .caused_by(cause)
                    .denied(),
            );
        }
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::InstanceChangeApplied {
                change: instance_change(candidate, dry_run),
            },
            failure_outcome: None,
        })
    }

    /// The host's checks of a candidate (module documentation), on copies: its file layer's
    /// whole-section checks with the candidate's own instances bound by discovery, its subsystems
    /// against those in use, the instruction values in effect restored over its file layer, as a
    /// start restores them, and the rows in effect over it compared with the rows in effect now.
    /// `target`: the instance id of the one instance the change is of, as the configuration keys
    /// spell it. The outer error is a failure of the host's own (the fatal path); the inner one
    /// the candidate's refusal. Workflow #513 B1-1b: a candidate that passes answers what the
    /// checks found ([`CheckedCandidate`]), which an apply takes into effect.
    pub(super) fn check_over_candidate(
        &self,
        candidate: &ReassembledCandidate,
        target: Option<&str>,
    ) -> Result<Result<CheckedCandidate, InstanceChangeRefusal>, RequestFailure> {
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
        let mut over_candidate = match EffectiveConfig::from_manifest(&candidate.manifest)
            .and_then(|effective| effective.check(&context).map(|()| effective))
        {
            Ok(effective) => effective,
            Err(failure) => {
                return Ok(Err(InstanceChangeRefusal::new(
                    InstanceChangeProblem::CandidateInvalid,
                )
                .caused_by(failure.outcome())));
            }
        };
        let now = current.manifest();
        // Workflow #501 E1 (module documentation): the two rows a change of the external runners is
        // of, which may differ for it and for no other change.
        let runners_change = candidate.kind == InstanceChangeKind::ExternalRunners;
        // Workflow #513 B1-4 (module documentation): and the row a changed recognition package is of.
        let recognition_change = candidate.changes(RECOGNITION_PACKAGE);
        let mut subsystems = differing_subsystems(&now, &candidate.manifest);
        subsystems.retain(|name| {
            !(runners_change && name == EXTERNAL_RUNNERS)
                && !(recognition_change && name == RECOGNITION_PACKAGES_SUBSYSTEM)
        });
        if !subsystems.is_empty() {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::SubsystemsChanged,
            )
            .with_keys(subsystems)));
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
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::OtherInstancesAffected,
            )
            .with_keys(lost)));
        }
        let over = over_candidate.manifest();
        let differing = {
            let (now, over) = (rows_by_key(&now), rows_by_key(&over));
            now.keys()
                .chain(over.keys())
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter(|key| {
                    !INSTANCE_COUNT_ROWS.contains(key)
                        && !of_target(key, target)
                        && !(runners_change && *key == EXTERNAL_RUNNERS)
                        && now.get(key) != over.get(key)
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        if !differing.is_empty() {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::ChecksDisagree,
            )
            .with_keys(differing)));
        }
        Ok(Ok(CheckedCandidate {
            current,
            over: over_candidate,
            notes,
        }))
    }
}

/// The answer of a judged file: its hash, its kind, the instance and the members (External runners
/// E4: no paused task, and since 0.12.200 no device; an apply that is asked for either adds it).
pub(super) fn instance_change(candidate: ReassembledCandidate, dry_run: bool) -> InstanceChange {
    let (instance_alias, instance_id) = match candidate.instance {
        Some((alias, instance_id)) => (Some(alias), Some(instance_id)),
        None => (None, None),
    };
    InstanceChange {
        dry_run,
        config_sha256: candidate.config_sha256,
        kind: candidate.kind,
        instance_alias,
        instance_id,
        changed_members: candidate.changed_members,
        paused_tasks: Vec::new(),
        device: None,
    }
}
