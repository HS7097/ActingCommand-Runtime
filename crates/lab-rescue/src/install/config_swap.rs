// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `config replace <file>` and `config restore <backup>` (Workflow #434
//! LAB-3; `contracts/lab-two-entries.md` §7; `contracts/install-cli.md`, "The Lab's rescue
//! module"): the root's configuration file replaced by another, as one journalled operation
//! (`kind` `config_replace`). The file's content is never printed.
//!
//! Before anything changes: the file is read (`--sha`, when given, must be its SHA-256) and the
//! live build's check-config (`--install-root <root>`) must pass it. Then, while a Runtime runs:
//! the hold and its guards (they report, never refuse), the formal close, the swap (the file
//! staged as `actingd.config.json.new-<ms>.part`, a copy of the live file kept as
//! `actingd.config.json.prev-<ms>` and the part renamed over it, so that its path never goes without
//! a file (since 0.12.205, `super::update::swap_step`), its SHA-256 checked), the start and
//! its post-start checks (the `config` check against the new file); the operation ends with the
//! hold kept, and the module reads `alive` and releases it (`crate::rescue`). Without a running
//! Runtime only the swap runs; the next start reads the new file.
//!
//! Workflow #421 INST-5 (first slice): `instance add` commits the candidate it composed the same
//! way, as one `config_replace` operation ([`Staged`]): the candidate, written beside the live file
//! as `actingd.config.json.new-<ms>.part`, is the swap's own part (so no copy of it stays), and the
//! journal's inputs record what was added (`instance_add`).
//!
//! Workflow #513 B1-3b (the coordinator's rulings 88 to 96 on board #513): `instance remove`
//! commits its candidate as one `config_replace` operation too, with the hold of its one instance
//! and no close or start: the pause step, the files, then the apply ([`REMOVED_INPUT`]); once its
//! target is held, the live file must still be the one the candidate was composed from
//! ([`base_moved`]).
//!
//! Workflow #513 B1-4 (`contracts/install-cli.md`, "Replacing the configuration without a restart"):
//! `config replace` and `config restore` of a file that changes one instance's entry in members the
//! running Runtime takes: one `config_replace` operation with no close or start ([`CHANGED_INPUT`]):
//! the files, then the apply; with a member that needs the instance quiet, the hold of that one
//! instance first and its release after the apply.
//!
//! Workflow #513 hot slice 1: an operation of `instance add`, `instance remove` or one changed entry
//! looks at the live file again before each step until its configuration is swapped in, whoever runs
//! it ([`base_changed`]), and ends there when another hand changed it since ([`end_on_changed_base`]).
//!
//! Since 0.12.201 (`contracts/install-cli.md`, "Between an emulator and a handset without a restart"):
//! `instance device` to a Runtime that takes the change: the hold of its one instance, which no step
//! releases, then both files and the apply, the binding file first where a row goes in and last where
//! one goes out ([`BindingsSwap`]), so that a stop between the two leaves a row no handset has.

use super::deploy::{HoldStart, StepEnd};
use super::files;
use super::host::Host;
use super::instance_change::ApplyKind;
use super::journal::{self, Opening, Operation, PlannedStep, Previous, StepKind, StepState};
use super::manifest::Half;
use super::plan::Loaded;
use super::programs::{self, Deadline};
use super::state::{KindLocation, OperationKind, Paths};
use super::update::SwapIntent;
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CauseRelation, FileState, IoOp, Outcome, Record};
use actingcommand_lab_ops::devices::{self, AliasRow};
use actingcommand_lab_ops::diagnose::same_directory;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_config::ConfigCode;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The configuration file of a single-location root.
const CONFIG_FILE: &str = "actingd.config.json";

/// The file a `config replace` or `config restore` puts in place, read and checked.
pub(crate) struct Candidate {
    /// Its path, resolved.
    pub(crate) path: PathBuf,
    /// Its SHA-256, lowercase hex.
    pub(crate) sha256: String,
    /// The live configuration's SHA-256.
    pub(crate) live_sha256: String,
    /// Workflow #515 CATALOG-PREFLIGHT: the composition of the scheduler workbench's rules
    /// check-config found refused as a whole for the file ([`refused_as_a_whole`]), which the
    /// commit refuses before its hold when a Runtime runs and the file makes the composition worse
    /// ([`whole_refusal`], `crate::rescue`); `None` when it found none.
    pub(crate) refused_whole: Option<Outcome>,
}

/// Workflow #515 CATALOG-PREFLIGHT (`contracts/install-cli.md`, the composites;
/// `contracts/standard-pack-schedule.md`, "A composition refused as a whole"): what check-config's
/// report (`report`, whole: no bound of the outcome cuts it) says of
/// the composition the scheduler workbench of a Runtime started from the checked file makes: in
/// composer mode (`standard_pack_schedule.composer_mode`), the first of its problems that is
/// `policy_catalog_compile_failed` naming no game, the composition refused as a whole (caused by
/// the compiler's diagnostic with what the composition holds and the bound), as check-config gives
/// it (fix round 1: that code by name, so no other problem naming no game is read as one; a problem
/// that cannot be read as an outcome is check-config's whole answer `received`, so a refusal is
/// never lost). `None` otherwise: a problem of a game's own file names its game and refuses nothing
/// here, and catalog mode composes nothing.
fn refused_as_a_whole(report: &Value, received: &Outcome) -> Option<Outcome> {
    let schedule = report.get("standard_pack_schedule")?;
    if schedule.get("composer_mode").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let problem = schedule
        .get("problems")?
        .as_array()?
        .iter()
        .find(|problem| {
            problem.get("code").and_then(Value::as_str)
                == Some(SharedCode::PolicyCatalogCompileFailed.as_str())
                && problem.pointer("/values/game").is_none()
        })?;
    Some(serde_json::from_value::<Outcome>(problem.clone()).unwrap_or_else(|_| received.clone()))
}

/// Workflow #515 CATALOG-PREFLIGHT fix round 1 (the coordinator's ruling on the review of the
/// first round; `contracts/install-cli.md`, the composites): the refusal of a commit that puts
/// `candidate` in place with a Runtime running, when check-config found its composition refused as
/// a whole ([`Candidate::refused_whole`]) and the change makes the composition worse: the live
/// configuration's composition is not refused as a whole, or `candidate` binds to the composition
/// an instance the live configuration does not ([`binds_more`]). Only then is the live file
/// judged, by the live build's check-config (`--install-root <root>`) read by
/// [`refused_as_a_whole`]; a check-config that does not answer for it, or refuses it, counts as a
/// live composition not refused, its failure a `note` of the refusal (`check_config_unanswered`,
/// or `config_refused_by_target` caused by check-config's refusal, each naming the live file).
/// The refusal: `config_refused_by_target` of `command` naming the candidate, caused by its
/// refusal as a whole. `None`: no refusal as a whole, or one the live composition has too while
/// the candidate binds no instance more (an instance removed or moved to another device, a
/// parameter changed, the same file put back: none makes the composition worse, and some mend it).
pub(crate) fn whole_refusal(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    candidate: &Candidate,
    command: InstallLocation,
) -> Option<Outcome> {
    let refused = candidate.refused_whole.as_ref()?;
    let refusal = super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
        .path(&candidate.path)
        .joined(CauseRelation::CausedBy, refused.clone());
    let live = paths.config();
    let checked = match programs::check_config(
        host,
        &paths.root.join(Half::Runtime.dir()),
        &live,
        Some(&paths.root),
        Deadline::check_config(&loaded.settings),
    ) {
        Ok(checked) if checked.passed() => checked,
        Ok(checked) => {
            let unread = super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                .path(&live)
                .joined(CauseRelation::CausedBy, checked.received);
            return Some(refusal.joined(CauseRelation::Note, unread));
        }
        Err(failure) => {
            let unanswered = failure
                .onto(super::refusal(command, InstallRefusal::CheckConfigUnanswered).path(&live));
            return Some(refusal.joined(CauseRelation::Note, unanswered));
        }
    };
    if refused_as_a_whole(&checked.report, &checked.received).is_none() {
        return Some(refusal);
    }
    match binds_more(&candidate.path, &loaded.config) {
        Ok(false) => None,
        Ok(true) => Some(refusal),
        Err(unread) => Some(refusal.joined(CauseRelation::Note, unread)),
    }
}

/// Workflow #515 CATALOG-PREFLIGHT fix round 1: whether the configuration file at `path` binds to
/// the composition an instance `live` (the live configuration's document) does not: an alias of
/// its `policy.facts.instances` rows (each row's `instance_id`) that no row of `live` names. A file
/// that cannot be read again is the read's failure.
fn binds_more(path: &Path, live: &Value) -> Result<bool, Outcome> {
    let document = files::read_json::<Value>(path)?;
    let live = bound_aliases(live);
    Ok(bound_aliases(&document)
        .iter()
        .any(|alias| !live.contains(alias)))
}

/// The instance aliases `config` binds to the composition: the `instance_id` of each row of its
/// `policy.facts.instances`.
fn bound_aliases(config: &Value) -> BTreeSet<&str> {
    config
        .pointer("/policy/facts/instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("instance_id").and_then(Value::as_str))
        .collect()
}

/// Reads and checks `file` for the command `command`: `--sha`, when given, its SHA-256; the live
/// build's check-config passes it as the root's configuration. A file that cannot be resolved,
/// or whose SHA-256 is not `--sha`, is `actingctl_usage_invalid` (`unusable`); a check-config
/// that does not answer refuses `check_config_unanswered`, one that refuses the file
/// `config_refused_by_target`. Workflow #479 INST-H: with `bindings`, the candidate binding file,
/// check-config judges the file with it in place of the state root's private file
/// (`--device-bindings`), once.
pub(crate) fn candidate(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    command: InstallLocation,
    file: &Path,
    sha: Option<&str>,
    bindings: Option<&Path>,
) -> Result<Candidate, Outcome> {
    let path = std::fs::canonicalize(file).map_err(|error| {
        super::unusable("<file>").caused_by(files::os_failure(file, &error, IoOp::Canonicalize))
    })?;
    let (sha256, _) = files::sha256_file(&path).map_err(|error| {
        super::unusable("<file>").caused_by(files::os_failure(&path, &error, IoOp::Read))
    })?;
    if let Some(sha) = sha
        && !sha.eq_ignore_ascii_case(&sha256)
    {
        return Err(super::unusable("--sha"));
    }
    let live_sha256 = loaded
        .config_sha256
        .strip_prefix("sha256:")
        .unwrap_or(&loaded.config_sha256)
        .to_owned();
    let runtime = paths.root.join(Half::Runtime.dir());
    let deadline = Deadline::check_config(&loaded.settings);
    let checked = match bindings {
        Some(bindings) => programs::check_config_candidate(
            host,
            &runtime,
            &path,
            &paths.root,
            Some(bindings),
            None,
            deadline,
        ),
        None => programs::check_config(host, &runtime, &path, Some(&paths.root), deadline),
    }
    .map_err(|failure| {
        failure.onto(super::refusal(
            command,
            InstallRefusal::CheckConfigUnanswered,
        ))
    })?;
    if !checked.passed() {
        return Err(
            super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                .path(&path)
                .joined(CauseRelation::CausedBy, checked.received),
        );
    }
    let refused_whole = refused_as_a_whole(&checked.report, &checked.received);
    Ok(Candidate {
        path,
        sha256,
        live_sha256,
        refused_whole,
    })
}

/// Workflow #421 INST-5: a candidate `instance add` composed and staged itself beside the live
/// file. The swap takes it as its part, `part` (a file name in the root), so nothing more is
/// staged; `added` is what the command added, journalled as the input `input` ([`ADDED_INPUT`];
/// Workflow #479 INST-H: or [`DEVICE_INPUT`]). Workflow #479 INST-H: `bindings`, the private
/// binding file the command staged beside the live one, swapped in by the same operation. Workflow
/// #513 B1-2: `apply`, the running Runtime is asked to apply the added instance after the swap (the
/// step `apply_change`, `super::instance_change`), with no hold. Hot slice 5: `bindings` also for the
/// part of a file `config replace` puts in place without a handset whose row no start would take
/// (`crate::rescue`). Workflow #513 B1-H2: an Android
/// handset's apply comes after both swaps, the binding file's first ([`BindingsSwap`]). Workflow
/// #513 B1-3b: `instance remove`'s, its input [`REMOVED_INPUT`] and `added` the removed instance's
/// record, applied after the pause step of its hold (no close, no start). Workflow #513 B1-4: a
/// changed entry's, its input [`CHANGED_INPUT`] and `added` the record of the change; and the part of
/// a file `config replace` puts in place on the restart path, staged for its dry run, which records
/// no input of its own (`None`).
pub(crate) struct Staged {
    pub(crate) part: String,
    pub(crate) input: Option<&'static str>,
    pub(crate) added: Value,
    pub(crate) bindings: Option<BindingsSwap>,
    pub(crate) apply: bool,
}

/// Workflow #479 INST-H (`contracts/install-cli.md`, "A handset"): the private binding file put in
/// place with the configuration: the file (there or not), the part staged beside it, and whether it
/// is swapped in before the configuration (a binding taken away: `instance device` back to an
/// emulator) or after it (a binding added: a handset added or made one), so that an operation that
/// stops between the two swaps leaves a handset the file does not bind, never a row of an alias the
/// configuration has no handset of. Fix round 1: `read_sha256`, the live file's SHA-256 as it was
/// read when the part was staged (none: it was not there), the version the swap replaces and the
/// only one it replaces ([`bindings_as_staged`], [`bindings_changed`]). Workflow #513 B1-H2 (the
/// coordinator's rulings of 12-05, 42): an Android handset added without a restart swaps the file
/// first, so that a stop between the two swaps leaves a row of an alias no handset has yet (a
/// start notes it, `device_binding_unused`, and binds nothing) and never a handset the file does
/// not bind, which a Runtime started in between would hold unbound until its next start; `op
/// resume` then swaps the configuration in and asks the apply of both. Workflow #513 hot slice 5: a
/// handset removed without a restart is the same the other way round, for the same reason: the
/// configuration first, then the file without its row. Such a row beside another alias's of the same
/// phone is one no start takes (`duplicate_serial`), as the other order's unbound member of a group is:
/// neither order leaves a phone of several startable in between, and the operation is unfinished then.
/// Since 0.12.201: `instance device` without a restart takes both the way round they have there, the
/// reverse of its restart path's.
#[derive(Clone)]
pub(crate) struct BindingsSwap {
    pub(crate) live: PathBuf,
    pub(crate) part: PathBuf,
    pub(crate) read_sha256: Option<String>,
    pub(crate) first: bool,
}

/// All binding swaps, including an older operation resumed by this Lab, share the
/// directory writer with direct binds. The file itself may be absent or between
/// renames. Compare its name and its actual parent, not a spelling of the root.
pub(crate) fn guarded_destination(
    writer: &devices::BindingWriter,
    destination: &Path,
    command: InstallLocation,
) -> Result<(), Outcome> {
    writer.check()?;
    let live = writer.live();
    if !destination.is_absolute()
        || live.file_name() != destination.file_name()
        || !matches!((live.parent(), destination.parent()),
            (Some(left), Some(right)) if same_directory(left, right))
    {
        return Err(super::refusal(command, InstallRefusal::BindingsChanged).path(destination));
    }
    Ok(())
}

pub(crate) fn needs_binding_writer(log: &journal::Journal) -> bool {
    log.kind == OperationKind::ConfigReplace
        && (log
            .steps
            .iter()
            .any(|step| step.kind == StepKind::SwapFile && step.target != CONFIG_FILE)
            || log
                .inputs
                .get(DEVICE_INPUT)
                .is_some_and(|input| input.get(FIXED_BINDINGS).is_some()))
}

/// Called under the install writer, before any resumed step or undo. A config
/// replacement can move to another state root; then only its checked candidate
/// can identify the other directory. Never take a path in a swap as a root.
pub(crate) fn resume_binding_writer(
    operation: &Operation<'_>,
    state_root: &Path,
    command: InstallLocation,
) -> Result<Option<devices::BindingWriter>, Outcome> {
    let log = operation.journal();
    if !needs_binding_writer(log) {
        return Ok(None);
    }
    let Some(step) = log
        .steps
        .iter()
        .find(|step| step.kind == StepKind::SwapFile && step.target != CONFIG_FILE)
    else {
        return devices::binding_writer(state_root).map(Some);
    };
    let changed = || super::refusal(command, InstallRefusal::BindingsChanged);
    let intent: SwapIntent = operation.intent(step.n)?;
    let destination = Path::new(&intent.dst);
    if step.target != intent.dst
        || !destination.is_absolute()
        || intent
            .part
            .strip_prefix(&format!("{}.new-", intent.dst))
            .and_then(|rest| rest.strip_suffix(".part"))
            .is_none_or(|ms| ms.parse::<u64>().is_err())
        || intent.old
            != intent
                .old_sha256
                .as_ref()
                .map(|_| format!("{}.prev-{}", intent.dst, operation.ms()))
    {
        return Err(changed());
    }
    let folder = destination.parent().ok_or_else(changed)?;
    let root = if same_directory(folder, &devices::private_folder(state_root)) {
        state_root.to_path_buf()
    } else {
        let config = log
            .steps
            .iter()
            .find(|step| step.kind == StepKind::SwapFile && step.target == CONFIG_FILE)
            .ok_or_else(changed)?;
        let config: SwapIntent = operation.intent(config.n)?;
        let candidate = operation.paths().step(&config.part);
        if !file_is(&candidate, Some(&config.sha256)) {
            return Err(changed());
        }
        let root = actingcommand_lab_ops::locate::configured_state_root(&candidate)?;
        if !same_directory(folder, &devices::private_folder(&root)) {
            return Err(changed());
        }
        root
    };
    let writer = devices::binding_writer(&root)?;
    guarded_destination(&writer, destination, command)?;
    Ok(Some(writer))
}

/// Workflow #479 INST-H fix round 1 (`contracts/install-cli.md`, "A handset"): before the operation
/// opens, the live binding file of `swap` must still be the one its part was staged against (absent
/// when it was); otherwise another hand changed it since (a `devices bind`, a person), and the
/// command is refused `bindings_changed` of `command` naming it, before anything is written.
pub(crate) fn bindings_as_staged(
    swap: &BindingsSwap,
    command: InstallLocation,
) -> Result<(), Outcome> {
    if file_is(&swap.live, swap.read_sha256.as_deref()) {
        Ok(())
    } else {
        Err(super::refusal(command, InstallRefusal::BindingsChanged).path(&swap.live))
    }
}

/// An unchanged binding file has no swap step to identify it. The operation records its
/// original SHA-256, or an explicit null when no file existed. A missing field proves neither.
pub(crate) const FIXED_BINDINGS: &str = "unchanged_bindings_sha256";

pub(crate) fn binding_version(
    state_root: &Path,
    expected: Option<&Value>,
    command: InstallLocation,
) -> Result<(), Outcome> {
    let changed = || super::refusal(command, InstallRefusal::BindingsChanged);
    let Some(expected) = expected else {
        return Err(changed());
    };
    let actual = devices::live_sha256(state_root)
        .map_err(|cause| changed().joined(CauseRelation::CausedBy, cause))?;
    if expected != &json!(actual) {
        return Err(changed());
    }
    Ok(())
}

/// A device operation without a binding swap depends on that file even if the required row
/// was absent. Never take a new baseline from a resumed operation's current files.
pub(crate) fn fixed_bindings(journal: &journal::Journal, state_root: &Path) -> Result<(), Outcome> {
    let Some(record) = journal.inputs.get(DEVICE_INPUT) else {
        return Ok(());
    };
    if journal
        .steps
        .iter()
        .any(|step| step.kind == StepKind::SwapFile && step.target != CONFIG_FILE)
    {
        return Ok(());
    }
    binding_version(
        state_root,
        record.get(FIXED_BINDINGS),
        journal.kind.location(),
    )
}

/// Workflow #513 B1-2 fix round 1 (the coordinator's ruling 34; `contracts/install-cli.md`,
/// "Without a restart"): under the writer lock and before any `config_replace` of `instance add`
/// opens (without a restart, on its way back to the restart path, or on the restart path itself),
/// the live configuration must still be the file `candidate` was composed from (`live_sha256`, as
/// the command read it when it loaded the root); another hand's change since (a concurrent
/// `instance add`, a person) is `config_base_changed` of `command` naming the file, before
/// anything is held, swapped or journalled.
pub(crate) fn base_unchanged(
    paths: &Paths,
    candidate: &Candidate,
    command: InstallLocation,
) -> Result<(), Outcome> {
    let live = paths.config();
    if file_is(&live, Some(candidate.live_sha256.as_str())) {
        Ok(())
    } else {
        Err(super::refusal(command, InstallRefusal::ConfigBaseChanged).path(&live))
    }
}

/// Workflow #513 B1-3b (the coordinator's ruling 90): the pause step of `instance remove`'s
/// operation `operation` (its input [`REMOVED_INPUT`]), once its target is held and before any file
/// moves: the live configuration must still be the file the candidate was composed from (the
/// input `replaced_sha256`, as the command read it when it loaded the root); another hand's change
/// since is `config_base_changed` of the operation's command naming the file, and the step's caller
/// hands the pause back. `None` for any other operation, and while the file is that one.
pub(crate) fn base_moved(operation: &Operation<'_>) -> Option<Outcome> {
    let journal = operation.journal();
    if journal.kind != OperationKind::ConfigReplace || journal.inputs.get(REMOVED_INPUT).is_none() {
        return None;
    }
    let replaced = journal
        .inputs
        .get("replaced_sha256")
        .and_then(Value::as_str)?;
    let replaced = replaced.strip_prefix("sha256:").unwrap_or(replaced);
    let live = operation.paths().config();
    (!file_is(&live, Some(replaced))).then(|| {
        super::refusal(journal.kind.location(), InstallRefusal::ConfigBaseChanged).path(&live)
    })
}

/// Workflow #513 hot slice 1 (since 0.12.196; `contracts/install-cli.md`, "The base, looked at again"):
/// whether the live configuration of the `config_replace` `operation` of `instance add`, `instance
/// remove` or one changed entry is still the file its candidate was composed from, asked before each
/// step that closes the Runtime, stages a file or swaps one in while the configuration's own swap is
/// not recorded done. The command looked at it before it opened the operation (a removal in its pause
/// step too), and `op resume` of one stopped before the swap would put the candidate over what
/// another hand wrote since, as a drain that took long would in the first run. The swap goes on over
/// that file (`old_sha256`), over the operation's own version already there, and from between its two
/// renames (no file there, the kept one beside it); any other file, or none, is `config_base_changed`
/// of the operation's command naming the configuration. A file that is there and cannot be read says
/// neither: the read's failure, the operation left for `op resume`. `None` for any other operation.
/// Workflow #513 hot slice 5: of a handset's removal, whose binding file is swapped in after the
/// configuration, that file is looked at with it: one that is no longer the version its part was staged
/// against is `bindings_changed` naming it, before the first of the two is swapped, so that nothing is
/// to be put back. Since 0.12.201: of an `instance device` without a restart both files alike, whichever
/// of them goes in first; its restart path looks at neither here, as before.
pub(crate) fn base_changed(operation: &Operation<'_>) -> Result<Option<Outcome>, Outcome> {
    let journal = operation.journal();
    let moves_device = super::instance_change::moves_device(journal);
    let composed = moves_device
        || [ADDED_INPUT, REMOVED_INPUT, CHANGED_INPUT]
            .iter()
            .any(|input| journal.inputs.get(*input).is_some());
    if journal.kind != OperationKind::ConfigReplace || !composed {
        return Ok(None);
    }
    let Some(swap) = journal.steps.iter().find(|step| {
        step.kind == StepKind::SwapFile
            && step.target == CONFIG_FILE
            && matches!(step.state, StepState::Planned | StepState::Started)
    }) else {
        return Ok(None);
    };
    let intent = operation.intent::<SwapIntent>(swap.n)?;
    let paths = operation.paths();
    let live = paths.step(&intent.dst);
    let goes_on = match files::sha256_file(&live) {
        Ok((actual, _)) => {
            actual == intent.sha256 || intent.old_sha256.as_deref() == Some(actual.as_str())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => intent
            .old
            .as_deref()
            .is_some_and(|old| paths.step(old).exists()),
        Err(error) => return Err(files::os_failure(&live, &error, IoOp::Read)),
    };
    let command = journal.kind.location();
    if !goes_on {
        return Ok(Some(
            super::refusal(command, InstallRefusal::ConfigBaseChanged).path(&live),
        ));
    }
    // Hot slice 5: a handset removed, whose binding file goes in after the configuration.
    if journal.inputs.get(REMOVED_INPUT).is_none() && !moves_device {
        return Ok(None);
    }
    let Some(bindings) = journal.steps.iter().find(|step| {
        step.kind == StepKind::SwapFile
            && step.target != CONFIG_FILE
            && matches!(step.state, StepState::Planned | StepState::Started)
    }) else {
        return Ok(None);
    };
    let intent = operation.intent::<SwapIntent>(bindings.n)?;
    // The operation's own version, its part gone in with it: a stop right after the swap, before it was
    // recorded done, of a file that goes in first.
    let own = moves_device
        && !paths.step(&intent.part).exists()
        && file_is(&paths.step(&intent.dst), Some(intent.sha256.as_str()));
    if own {
        return Ok(None);
    }
    Ok(bindings_changed(operation, &intent, command))
}

/// Workflow #513 hot slice 1: what is left to do before `operation` ends with `refusal`, its
/// configuration's base changed ([`base_changed`]), so that it leaves nothing unfinished: the binding
/// file of an Android handset, which goes in before the configuration, is put back when it was swapped
/// in (one another hand replaced since stays and is named, [`replaced`]), then the operation's own
/// pauses are handed back, as [`base_moved`]'s caller does. The refusal and the members of the answer;
/// a Runtime the operation closed and that does not run, or (fix round 1) one whose close began and is
/// not recorded done, has `next` name the start, beside the `release-hold` of the pauses that stay.
/// The other hand's configuration is not touched. Hot slice 5 fix round 1: with a binding file another
/// hand replaced after its swap, the two files must agree on the operation's instance (or differ by a
/// row a start only notes): otherwise the operation is not over ([`stays_apart`]).
pub(crate) fn end_on_changed_base(
    operation: &mut Operation<'_>,
    state_root: &Path,
    mut refusal: Outcome,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let host = operation.host();
    let steps = operation.journal().steps.clone();
    let config = steps
        .iter()
        .find(|step| step.kind == StepKind::SwapFile && step.target == CONFIG_FILE)
        .map(|step| step.n);
    let mut apart = None;
    for n in put_back_order(&steps) {
        if steps[n - 1].target == CONFIG_FILE {
            continue;
        }
        if let Some(found) = replaced(operation, n)? {
            refusal = refusal.joined(CauseRelation::Related, found);
            if taken_over(operation, n)?
                && let Some(config) = config
            {
                for alias in changed_aliases(operation.journal()) {
                    let said = PairSaid::live(operation, config, n, &alias)?;
                    if said.agreed().is_none() && !said.row_left() {
                        apart = Some((alias, said));
                    }
                }
            }
            continue;
        }
        let by_hand = back_already(operation, n)?;
        if !by_hand {
            put_back(operation, n)?;
        }
        operation.undone(n, Some(put_back_record(by_hand)))?;
        host.after_undone(operation.id(), n)?;
    }
    // Fix round 1: a close begun and not recorded done may have asked the Runtime to stop, which then
    // still answers while it goes down, so the start is named whatever answers now, as the close
    // step's own refusal names it (`install start` refuses a Runtime still running).
    let close = |state: StepState| {
        steps
            .iter()
            .any(|step| step.kind == StepKind::Close && step.state == state)
    };
    let down = close(StepState::Started)
        || (close(StepState::Done) && !matches!(host.runtime().status(state_root), Ok(Some(_))));
    let members = super::deploy::hand_back_own_at(operation, state_root, notes, down)?;
    Ok(match apart {
        Some((alias, said)) => stays_apart(operation, refusal, members, &alias, said),
        None => StepEnd::Ends(refusal, members),
    })
}

/// Whether the file at `path` holds `sha256` (lowercase hex), or is not there when that is none.
pub(crate) fn file_is(path: &Path, sha256: Option<&str>) -> bool {
    match sha256 {
        Some(sha256) => files::sha256_file(path).is_ok_and(|(actual, _)| actual == sha256),
        None => !path.exists(),
    }
}

/// Workflow #479 INST-H fix round 1: the swap step `intent` of `operation` about to replace the
/// private binding file (the one swap of a `config_replace` whose file is named absolute, outside the
/// root), whose file is no longer the version the part was staged against: before its first rename
/// the file must hold `old_sha256`, or be absent when that is none. `bindings_changed` of `command`
/// naming it; `None` for every other swap, and for one stopped between its two renames (its kept file
/// is there).
pub(crate) fn bindings_changed(
    operation: &Operation<'_>,
    intent: &SwapIntent,
    command: InstallLocation,
) -> Option<Outcome> {
    if operation.journal().kind != OperationKind::ConfigReplace
        || !Path::new(&intent.dst).is_absolute()
    {
        return None;
    }
    let paths = operation.paths();
    if intent
        .old
        .as_deref()
        .is_some_and(|old| paths.step(old).exists())
    {
        return None;
    }
    let dst = paths.step(&intent.dst);
    (!file_is(&dst, intent.old_sha256.as_deref()))
        .then(|| super::refusal(command, InstallRefusal::BindingsChanged).path(&dst))
}

/// Workflow #479 INST-H fix round 1: the `schema` of the file the Lab hands to check-config's
/// `--instructions` (`contracts/actingd-check-config.md`, "Invocation"), as actingd reads it.
const INSTRUCTIONS_SCHEMA: &str = "actingcommand.actingd.check-config.instructions.v1";
/// Workflow #479 INST-H fix round 1: the codes check-config gives an instruction a start would not
/// restore as it was, the configuration mechanism's own.
const NOT_RESTORED: [ConfigCode; 2] = [
    ConfigCode::ConfigOverrideDropped,
    ConfigCode::ConfigOverrideSuperseded,
];

/// Workflow #479 INST-H fix round 1 (`contracts/install-cli.md`, "A handset", "What device drives an
/// instance"): the run-time instructions check of the `config_replace` `operation` of `instance add`
/// or `instance device`, which its hold's pause step runs after the instances are paused and before
/// the close. The running Runtime's `host.config_overrides` rows, when it holds any, are written
/// whole to the private folder of the state root as `instructions.new-<ms>.part` (never printed) and
/// handed to the live build's check-config with the candidate configuration and its binding file
/// (`--instructions`), which restores them over the candidate as a start restores them. Each
/// instruction it reports a start would not restore as it was (`config_override_dropped`,
/// `config_override_superseded`) makes the refusal `instance_instruction_conflict` (`alias`,
/// `count`), one `caused_by` link per instruction with its `config_key` and that code, never its
/// value. `Ok(None)` for any other operation, with no instruction, or with each one restored; a
/// check-config that does not answer is `check_config_unanswered`, one that refuses (or answers
/// without the report's `instructions`) `config_refused_by_target`. Workflow #515 CONFIG-PREFLIGHT
/// (`contracts/install-cli.md`, "The run-time instructions"): `config replace` and `config restore`
/// too, whose hold's pause step hands the rows over with the file they put in place; check-config
/// refuses a file whose configuration in effect over them a start could not record (a record list
/// past its bound: `runtime_fact_record_list_too_large` with `fact_key`, `count` and
/// `limit_count`), which is `config_refused_by_target` with that refusal as its cause, before the
/// close; an instruction it would not restore as it was refuses neither of them. Fix round 1: their
/// configuration's part is copied only by the stage step after the close, so until it is there
/// check-config is handed the file the stage step copies (its `source`, the file the command
/// checked before the operation opened), once that file still holds the stage step's `sha256`;
/// another hand's change since is `build_invalid` naming it, as the stage step refuses its copy.
pub(crate) fn instructions_refusal(
    operation: &Operation<'_>,
    loaded: &Loaded,
) -> Result<Option<Outcome>, Outcome> {
    let journal = operation.journal();
    // Workflow #513 B1-3b: `instance remove`'s operation is applied by the running Runtime, which
    // judges the file itself. Workflow #513 B1-4: a changed entry's too.
    let applied = [REMOVED_INPUT, CHANGED_INPUT]
        .iter()
        .any(|input| journal.inputs.get(*input).is_some());
    if journal.kind != OperationKind::ConfigReplace || applied {
        return Ok(None);
    }
    let command = journal.kind.location();
    let host = operation.host();
    let rows = host
        .runtime()
        .config(&loaded.state_root, &operation.paths().root)
        .map_err(|cause| {
            super::refusal(command, InstallRefusal::RuntimeNotRunning)
                .joined(CauseRelation::CausedBy, cause)
        })?
        .instruction_rows;
    if rows.is_empty() {
        return Ok(None);
    }
    let paths = operation.paths();
    // The candidate's parts, as the operation staged them: the configuration's and the binding
    // file's (its file named absolute).
    let staged = |configuration: bool| {
        journal
            .steps
            .iter()
            .filter(|step| step.kind == StepKind::StageFile)
            .filter_map(|step| {
                Some((
                    step.intent.get("dst")?.as_str()?,
                    step.intent.get("part")?.as_str()?,
                ))
            })
            .find(|(dst, _)| (*dst == CONFIG_FILE) == configuration)
            .map(|(_, part)| paths.step(part))
    };
    let Some(part) = staged(true) else {
        return Err(journal::state_invalid(
            command,
            paths.journal(operation.id()),
            None,
        ));
    };
    let bindings = staged(false);
    // Workflow #515 CONFIG-PREFLIGHT fix round 1: `instance add` and `instance device` staged
    // their part before the operation opened; `config replace` and `config restore` copy theirs
    // from the stage step's `source` after the close, so until then the file handed over is that
    // source, held to the stage step's `sha256`.
    let config = if part.exists() {
        part
    } else {
        let intent = journal
            .steps
            .iter()
            .filter(|step| step.kind == StepKind::StageFile)
            .map(|step| &step.intent)
            .find(|intent| intent.get("dst").and_then(Value::as_str) == Some(CONFIG_FILE));
        let source = intent
            .and_then(|intent| intent.get("source")?.as_str())
            .map(|source| paths.step(source));
        let sha256 = intent.and_then(|intent| intent.get("sha256")?.as_str());
        let (Some(source), Some(sha256)) = (source, sha256) else {
            return Err(journal::state_invalid(
                command,
                paths.journal(operation.id()),
                None,
            ));
        };
        if !file_is(&source, Some(sha256)) {
            return Ok(Some(
                super::refusal(command, InstallRefusal::BuildInvalid).path(&source),
            ));
        }
        source
    };
    check_instructions(operation, loaded, &rows, &config, bindings.as_deref())
}

/// Use the same restore check on staged parts at the pause and on the live pair just before a
/// device apply. Instructions may have changed since the pause, especially across `op resume`.
pub(crate) fn check_instructions(
    operation: &Operation<'_>,
    loaded: &Loaded,
    rows: &[Value],
    config: &Path,
    bindings: Option<&Path>,
) -> Result<Option<Outcome>, Outcome> {
    let journal = operation.journal();
    let command = journal.kind.location();
    let host = operation.host();
    let paths = operation.paths();
    // The rows whole, values included, in the private folder alone.
    let private = actingcommand_lab_ops::devices::private_folder(&loaded.state_root);
    files::create_dir_all(&private)?;
    let mut bytes =
        serde_json::to_vec_pretty(&json!({"schema": INSTRUCTIONS_SCHEMA, "rows": rows}))
            .map_err(|error| files::json_failure(&error))?;
    bytes.push(b'\n');
    let mut ms = host.now_unix_ms();
    let file = loop {
        let file = private.join(format!("instructions.new-{ms}.part"));
        if files::create_new(&file, &bytes)? {
            break file;
        }
        ms += 1;
    };
    let checked = programs::check_config_candidate(
        host,
        &paths.root.join(Half::Runtime.dir()),
        config,
        &paths.root,
        bindings,
        Some(&file),
        Deadline::check_config(&loaded.settings),
    )
    .map_err(|failure| {
        failure.onto(super::refusal(
            command,
            InstallRefusal::CheckConfigUnanswered,
        ))
    })?;
    let refused_by_target = |received: Outcome| {
        super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
            .path(config)
            .joined(CauseRelation::CausedBy, received)
    };
    if !checked.passed() {
        return Ok(Some(refused_by_target(checked.received)));
    }
    let Some(count) = checked.report["instructions"]["not_restored"]
        .as_array()
        .map(Vec::len)
    else {
        return Ok(Some(refused_by_target(checked.received)));
    };
    // Workflow #515 CONFIG-PREFLIGHT: a file `config replace` or `config restore` puts in place is
    // the person's: an instruction it supersedes or that no longer fits is the start's to drop (the
    // post-start check's `instructions` row names it), so only check-config's refusal above refuses
    // it.
    let Some(record) = entry_record(journal) else {
        return Ok(None);
    };
    if count == 0 {
        return Ok(None);
    }
    let alias = record
        .get("alias")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut refusal = super::refusal(command, InstallRefusal::InstanceInstructionConflict)
        .alias(alias)
        .count(count);
    for link in checked.received.causes() {
        if link.relation().as_str() == "note"
            && NOT_RESTORED
                .iter()
                .any(|code| code.as_str() == link.outcome().code().as_str())
        {
            refusal = refusal.joined(CauseRelation::CausedBy, link.outcome().clone());
        }
    }
    Ok(Some(refusal))
}

/// The input of a `config_replace` journal that records the instance `instance add` added.
pub(crate) const ADDED_INPUT: &str = "instance_add";
/// Workflow #479 INST-H: the input of a `config_replace` journal that records the instance whose
/// device `instance device` changed.
pub(crate) const DEVICE_INPUT: &str = "instance_device";
/// Workflow #513 B1-3b: the input of a `config_replace` journal that records the instance
/// `instance remove` removed (`super::instance_remove::Removed::value`).
pub(crate) const REMOVED_INPUT: &str = "instance_remove";
/// Workflow #513 B1-4: the input of a `config_replace` journal that records the change of one
/// instance's entry a running Runtime was asked to apply: its `alias` and `instance_id`, the
/// `changed_members` the Runtime's dry run named, whether the instance is held first (`quiet`) and
/// then the hold's `pause_reason`.
pub(crate) const CHANGED_INPUT: &str = "instance_change";
/// External runners E3: the input of a `config_replace` journal that records the change of an
/// external runner's entry (`super::runner_edit::Composed::record`).
pub(crate) const RUNNER_INPUT: &str = "external_runner";
/// Workflow #513 hot slice 5 fix round 1: the input of a `config_replace` journal of `config replace` or
/// `config restore` that names the aliases whose rows of the private binding file went with the file,
/// and the member of the answer that does.
pub(crate) const UNBOUND_INPUT: &str = "unbound";

/// Workflow #479 INST-H: the binding file's two steps as the journal plans them: the file and its
/// part in their ordinary spelling, their SHA-256 (none for a file that is not there), and the
/// order.
struct BindingsPlan {
    live: String,
    part: String,
    sha256: String,
    live_sha256: Option<String>,
    first: bool,
}

impl BindingsPlan {
    /// The plan of `swap`; a part that cannot be read is the OS's failure. Fix round 1: the file it
    /// replaces is the version read when the part was staged (`read_sha256`), which
    /// [`bindings_as_staged`] held the live file to before the operation opened.
    fn of(swap: &BindingsSwap) -> Result<Self, Outcome> {
        let sha256 = files::sha256_file(&swap.part)
            .map(|(sha256, _)| sha256)
            .map_err(|error| files::os_failure(&swap.part, &error, IoOp::Read))?;
        Ok(Self {
            live: files::plain(&swap.live),
            part: files::plain(&swap.part),
            sha256,
            live_sha256: swap.read_sha256.clone(),
            first: swap.first,
        })
    }

    /// Its `stage_file` step: nothing to copy, the part is staged.
    fn stage(&self) -> PlannedStep {
        (
            StepKind::StageFile,
            self.part.clone(),
            json!({
                "dst": self.live,
                "part": self.part,
                "source": self.part,
                "sha256": self.sha256,
            }),
        )
    }

    /// Its `swap_file` step: a file there kept as `<file>.prev-<ms>`.
    fn swap(&self, ms: u64) -> PlannedStep {
        let old = self
            .live_sha256
            .as_ref()
            .map(|_| format!("{}.prev-{ms}", self.live));
        (
            StepKind::SwapFile,
            self.live.clone(),
            json!({
                "dst": self.live,
                "part": self.part,
                "old": old,
                "old_sha256": self.live_sha256,
                "sha256": self.sha256,
            }),
        )
    }
}

/// The input of a `config_replace` journal that names the file the swap keeps the live one as.
pub(crate) const BACKUP_INPUT: &str = "backup";

/// Workflow #453 S3 fix 1 (the coordinator's answer 3): whether the `config_replace` `operation`
/// began while no Runtime answered (`config replace`, `config restore` or `instance add` while the
/// Runtime is stopped): its journal holds no hold and no S0. Its `resume` and `undo` apply the
/// stopped rule before anything is moved, as those of a placement begun while stopped do. Workflow
/// #513 B1-2: an `instance add` that a running Runtime applies holds no hold and no S0 either, and
/// is not cold: its journal has the step `apply_change`.
pub(crate) fn is_cold(operation: &Operation<'_>) -> bool {
    let journal = operation.journal();
    journal.s0.is_none()
        && journal.inputs.get("hold").is_none_or(Value::is_null)
        && !super::instance_change::is_hot(journal)
}

/// Workflow #453 S3 fix 1: the state root and the writer lock's wait (`install.lock_wait_ms`) the
/// undo of a cold `config_replace` `operation` judges by: from the live configuration, or, when
/// there is none (a swap or an undo of a build before 0.12.205, stopped between its two renames),
/// from the copy the swap kept of it, so that the undo still puts that file back;
/// `super::recover::settle` reads it so too. Since 0.12.205 that copy is the one the swap's intent
/// names below the root as it lies now: the input `backup` names it where the root lay when the
/// operation began. A file that cannot be read refuses `config_unreadable` of `command`, an `install`
/// section that does not read `install_section_invalid`.
pub(crate) fn stopped_target(
    paths: &Paths,
    operation: &Operation<'_>,
    command: InstallLocation,
) -> Result<(PathBuf, u64), Outcome> {
    let live = paths.config();
    let swap = operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::SwapFile && step.target == CONFIG_FILE);
    let path = match swap {
        Some(swap) if !live.exists() => operation
            .intent::<SwapIntent>(swap.n)?
            .old
            .map_or(live, |old| paths.step(&old)),
        _ => live,
    };
    let unreadable = || super::refusal(command, InstallRefusal::ConfigUnreadable).path(&path);
    let config = files::read_json::<Value>(&path).map_err(|cause| unreadable().caused_by(cause))?;
    let settings = actingcommand_runtime_config::install::settings(&config).map_err(|failure| {
        super::refusal(command, InstallRefusal::InstallSectionInvalid)
            .path(&path)
            .caused_by(failure.outcome())
    })?;
    let state_root = config
        .get(super::plan::STATE_ROOT_MEMBER)
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(unreadable)?;
    Ok((state_root, settings.lock_wait_ms))
}

/// The steps: with a hold, the pause and the close first, and after the swap the start, its
/// checks and the release; the swap alone otherwise. The part is `staged`'s when given (INST-5).
/// Workflow #479 INST-H: with `bindings`, the binding file's part staged after the configuration's,
/// and its swap before or after the configuration's by the plan's order. Workflow #513 B1-3b: an
/// apply with a hold (`instance remove`'s, [`REMOVED_INPUT`]) has the pause step first, then the
/// files and the apply, and no close, start or checks after a start. Workflow #513 B1-4: a changed
/// entry's ([`CHANGED_INPUT`]) alike, and with a hold its release after the apply. Since 0.12.201: an
/// `instance device`'s ([`DEVICE_INPUT`]) without that release: a person ends its hold.
fn steps(
    candidate: &Candidate,
    commit: Option<&str>,
    hold: Option<(&HoldStart, &Loaded)>,
    staged: Option<&Staged>,
    bindings: Option<&BindingsPlan>,
    ms: u64,
) -> Vec<PlannedStep> {
    let part = staged.map_or_else(
        || format!("{CONFIG_FILE}.new-{ms}.part"),
        |staged| staged.part.clone(),
    );
    let kept = format!("{CONFIG_FILE}.prev-{ms}");
    let applies = staged
        .filter(|staged| staged.apply)
        .map(|staged| ApplyKind::of(staged.input));
    let mut steps: Vec<PlannedStep> = Vec::new();
    if let Some(staged) = staged
        && matches!(staged.input, Some(ADDED_INPUT | REMOVED_INPUT))
        && staged.added.get(super::instance_change::HOT_ONLY) == Some(&Value::Bool(true))
    {
        steps.push((
            StepKind::GuardInstance,
            "runtime".to_owned(),
            json!({"input": staged.input}),
        ));
    }
    if let Some((begun, loaded)) = hold {
        steps.push((
            StepKind::Pause,
            "runtime".to_owned(),
            super::hold::pause_intent(
                &begun.hold,
                &begun.held,
                loaded.settings.stop_drain_timeout_ms,
            ),
        ));
        if applies.is_none() {
            steps.push((
                StepKind::Close,
                "runtime".to_owned(),
                json!({"shutdown_wait_ms": loaded.settings.stop_shutdown_wait_ms}),
            ));
        }
    }
    steps.push((
        StepKind::StageFile,
        part.clone(),
        json!({
            "dst": CONFIG_FILE,
            "part": part,
            "source": files::plain(&candidate.path),
            "sha256": candidate.sha256,
        }),
    ));
    let config_swap = (
        StepKind::SwapFile,
        CONFIG_FILE.to_owned(),
        json!({
            "dst": CONFIG_FILE,
            "part": part,
            "old": kept,
            "old_sha256": candidate.live_sha256,
            "sha256": candidate.sha256,
        }),
    );
    match bindings {
        None => steps.push(config_swap),
        Some(bindings) => {
            steps.push(bindings.stage());
            if bindings.first {
                steps.push(bindings.swap(ms));
                steps.push(config_swap);
            } else {
                steps.push(config_swap);
                steps.push(bindings.swap(ms));
            }
        }
    }
    // Workflow #513 B1-2: the apply of the added instance, after the swaps, naming the
    // configuration's swap (put back when the Runtime refuses the change). Workflow #513 B1-H2:
    // and the binding file's, when there is one (put back after it).
    if let (Some(staged), Some(kind)) = (staged, applies) {
        let swap_of = |configuration: bool| {
            steps
                .iter()
                .position(|(kind, target, _)| {
                    *kind == StepKind::SwapFile && (target == CONFIG_FILE) == configuration
                })
                .map(|index| index + 1)
        };
        let swap = swap_of(true).unwrap_or(steps.len());
        let bindings_swap = swap_of(false);
        steps.push(if staged.input == Some(RUNNER_INPUT) {
            // External runners E3: the change of the external runners, of no instance.
            super::runner_change::planned(candidate, &staged.added, swap)
        } else {
            super::instance_change::planned(candidate, &staged.added, swap, bindings_swap, kind)
        });
    }
    // The hold stays after the checks: the module reads `alive` first, then releases it. Workflow
    // #513 B1-3b: a removal's hold goes with the instance its apply removes. Workflow #513 B1-4: a
    // change's is handed back once its apply is checked; since 0.12.201 a changed device's stays.
    match (hold, applies) {
        (Some(_), None) => {
            let commit = json!({"commit": commit});
            steps.push((StepKind::Start, "runtime".to_owned(), commit.clone()));
            steps.push((StepKind::PostCheck, "runtime".to_owned(), commit));
        }
        (Some((begun, _)), Some(ApplyKind::Change)) => steps.push((
            StepKind::ReleaseHold,
            "runtime".to_owned(),
            super::hold::ReleaseIntent::value(&begun.hold.reason, false),
        )),
        (Some(_) | None, _) => {}
    }
    steps
}

/// Opens the operation (`config_replace`) for `candidate`, with the hold `hold` (its S0, guards
/// and deferred record journalled) when a Runtime runs; the kept file's name is the inputs'
/// `backup`. Workflow #421 INST-5: `staged`, `instance add`'s candidate already in its part, with
/// what it added as the input [`ADDED_INPUT`].
pub(crate) fn open<'h>(
    host: &'h dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    candidate: &Candidate,
    hold: Option<&HoldStart>,
    initiator: Option<Initiator>,
    staged: Option<&Staged>,
) -> Result<Operation<'h>, Outcome> {
    let commit = loaded.state.live.as_ref().map(|live| live.commit.clone());
    let mut inputs = json!({
        "commit": commit,
        "file": files::plain(&candidate.path),
        // The `config` post-start check judges the file the operation puts in place.
        "config_sha256": format!("sha256:{}", candidate.sha256),
        "replaced_sha256": format!("sha256:{}", candidate.live_sha256),
        "hold": hold.map(|begun| begun.hold.reason.clone()),
        "known_pauses": hold.map(|begun| begun.hold.known.clone()),
    });
    if let Some(staged) = staged
        && let Some(input) = staged.input
    {
        inputs[input] = staged.added.clone();
    }
    // Workflow #479 INST-H: the binding file's part and the file it replaces, read before the
    // operation opens.
    let bindings = match staged.and_then(|staged| staged.bindings.as_ref()) {
        Some(swap) => Some(BindingsPlan::of(swap)?),
        None => None,
    };
    let opening = Opening {
        kind: OperationKind::ConfigReplace,
        initiator,
        one_way: false,
        inputs,
        plan_id: None,
        plan: None,
        acknowledged: Vec::new(),
        s0: hold.map(|begun| super::hold::s0_of(&begun.seen, &begun.config)),
        previous: Previous {
            live: commit.clone(),
            state: None,
        },
    };
    let mut operation = Operation::open(host, paths, opening, |ms| {
        steps(
            candidate,
            commit.as_deref(),
            hold.map(|begun| (begun, loaded)),
            staged,
            bindings.as_ref(),
            ms,
        )
    })?;
    // The kept file's name, by the operation's own milliseconds.
    let backup = files::plain(
        &paths
            .root
            .join(format!("{CONFIG_FILE}.prev-{}", operation.ms())),
    );
    operation
        .set_input(BACKUP_INPUT, Value::String(backup))
        .map_err(|cause| operation.interrupted(cause))?;
    if let Some(begun) = hold {
        operation
            .record_guards(super::guards::values(&begun.rows), &[])
            .map_err(|cause| operation.interrupted(cause))?;
        operation
            .progress(1, json!({"deferred": begun.deferred}))
            .map_err(|cause| operation.interrupted(cause))?;
    }
    Ok(operation)
}

/// Workflow #479 INST-H (`contracts/install-cli.md`, "A handset"): the swap step `n` of
/// `operation` failed with `cause` (not a crash: a rename the system refused, a file that does not
/// hold its SHA-256 after it, or, fix round 1, a binding file another hand changed,
/// `bindings_changed`). Of a `config_replace` whose earlier swap is done (the configuration and the
/// private binding file swapped one after the other), a half the failed swap did (its file renamed
/// aside, its part not in) is put back, then the earlier swap ([`unswap`]: a copy of its file kept as
/// its part again, the file it replaced renamed back over it in one replacing rename, so that its
/// path never goes without a file; both checked by their SHA-256), which is recorded started again
/// (`resume` swaps it again, `undo` sets its part aside). Fix round 1: a half that cannot be put
/// back does not keep the earlier swap from being put back. The answer is
/// `install_operation_interrupted` caused by `cause`; when a file cannot be put back, by
/// `swap_not_reversed` with `files` ([`file_records`]: each file of the two swaps as it is now
/// against its version from before the operation, and each copy kept), caused by `cause` and by
/// what kept each one. Any other operation, or one with no earlier swap done, is interrupted as
/// before.
pub(crate) fn swap_failed(operation: &mut Operation<'_>, n: usize, cause: Outcome) -> Outcome {
    let earlier = operation.journal().steps[..n.saturating_sub(1)]
        .iter()
        .filter(|step| step.kind == StepKind::SwapFile && step.state == StepState::Done)
        .map(|step| step.n)
        .collect::<Vec<_>>();
    if operation.journal().kind != OperationKind::ConfigReplace || earlier.is_empty() {
        return operation.interrupted(cause);
    }
    let paths = operation.paths().clone();
    let command = operation.journal().kind.location();
    let mut failures = Vec::new();
    let mut reported = Vec::new();
    // The failed swap's own first half: its file renamed aside, its part not renamed in.
    if let Ok(intent) = operation.intent::<SwapIntent>(n) {
        let dst = paths.step(&intent.dst);
        if let Some(old) = intent.old.as_deref().map(|old| paths.step(old))
            && old.exists()
            && !dst.exists()
            && let Err(failure) = files::rename(&old, &dst)
        {
            failures.push(failure);
        }
        reported.push(intent);
    }
    for step in earlier.into_iter().rev() {
        let intent = match operation.intent::<SwapIntent>(step) {
            Ok(intent) => intent,
            Err(failure) => {
                return operation.interrupted(cause.joined(CauseRelation::Related, failure));
            }
        };
        match unswap(command, &paths, &intent) {
            Ok(()) => {
                if let Err(failure) = operation.started_again(step, json!({"put_back": true})) {
                    return operation.interrupted(cause.joined(CauseRelation::Related, failure));
                }
            }
            Err(failure) => failures.push(failure),
        }
        reported.push(intent);
    }
    if failures.is_empty() {
        return operation.interrupted(cause);
    }
    let records = reported
        .iter()
        .flat_map(|intent| file_records(&paths, intent))
        .collect::<Vec<_>>();
    let mut refusal = super::refusal(command, InstallRefusal::SwapNotReversed)
        .files(records)
        .joined(CauseRelation::CausedBy, cause);
    for failure in failures {
        refusal = refusal.joined(CauseRelation::CausedBy, failure);
    }
    operation.interrupted(refusal)
}

/// Workflow #513 B1-2 (the coordinator's ruling 28): the configuration's swap step `n` of the
/// `config_replace` `operation` put back as it was before the operation, once the running Runtime
/// refused the change it was to apply ([`unswap`]: the candidate kept as its part again, the file it
/// replaced renamed back; only the operation's own version is replaced, so a file another hand put
/// there is never overwritten). One that cannot be put back is `swap_not_reversed` of the
/// operation's command with `files` ([`file_records`]), caused by what kept it.
pub(crate) fn put_back(operation: &Operation<'_>, n: usize) -> Result<(), Outcome> {
    let paths = operation.paths();
    let command = operation.journal().kind.location();
    let intent = operation.intent::<SwapIntent>(n)?;
    unswap(command, paths, &intent).map_err(|failure| {
        super::refusal(command, InstallRefusal::SwapNotReversed)
            .files(file_records(paths, &intent))
            .joined(CauseRelation::CausedBy, failure)
    })
}

/// Workflow #515 START-ROLLBACK (`contracts/install-cli.md`, "The return to the replaced
/// configuration"; the coordinator's ruling of 12-16 on fix round 1): the swap steps of a
/// `config_replace` operation's `steps` that its automatic return puts back ([`put_back`]), in the
/// order it puts them back: the reverse of the order they were swapped in, the last one swapped
/// first, as `install undo` and [`swap_failed`] put them back. A handset added or made one (the
/// configuration swapped, then the binding file): the binding file's first, then the
/// configuration's; a binding taken away (`instance device` back to an emulator: the binding file
/// swapped, then the configuration): the configuration's first, then the binding file's. The
/// forward order is chosen ([`BindingsSwap`]) "so that an operation that stops between the two
/// swaps leaves a handset the file does not bind, never a row of an alias the configuration has no
/// handset of"; put back in reverse, a return stopped between the two leaves the same state the
/// forward order passes through. Each only while it is started or done (one already put back is
/// undone).
pub(crate) fn put_back_order(steps: &[journal::Step]) -> Vec<usize> {
    steps
        .iter()
        .rev()
        .filter(|step| {
            step.kind == StepKind::SwapFile
                && matches!(step.state, StepState::Started | StepState::Done)
        })
        .map(|step| step.n)
        .collect()
}

/// External runners E3: whether another hand put the file from before the configuration's swap step
/// `n` of `operation` back already, as a person who copies the kept copy over the live file does: the
/// file is that version, and the operation's own is nowhere (its part went in with the swap).
/// [`put_back`] keeps the operation's version in its part and fails without one, whatever is run
/// after it, so its callers ask this first; there is then nothing to put back, and nothing for
/// [`swap_again`] to swap in. Workflow #513 hot slice 1: of a swap that added a file where there was
/// none (the first binding file), the version from before is no file there. Fix round 1: the automatic
/// return of a `config_replace` whose new file did not start asks it too
/// (`super::deploy::reverse_config`).
pub(crate) fn back_already(operation: &Operation<'_>, n: usize) -> Result<bool, Outcome> {
    let paths = operation.paths();
    let intent = operation.intent::<SwapIntent>(n)?;
    Ok(!paths.step(&intent.part).exists()
        && file_is(&paths.step(&intent.dst), intent.old_sha256.as_deref()))
}

/// Workflow #513 hot slice 1 fix round 1: the file of the swap step `n` of `operation` when it is not
/// the version the operation swapped in: another hand put the one from before back, put another there
/// or took it away. `None` while it is that version; a file that is there and cannot be read says
/// neither, the read's failure.
pub(crate) fn not_in_place(
    operation: &Operation<'_>,
    n: usize,
) -> Result<Option<PathBuf>, Outcome> {
    let intent = operation.intent::<SwapIntent>(n)?;
    let dst = operation.paths().step(&intent.dst);
    match files::sha256_file(&dst) {
        Ok((actual, _)) if actual == intent.sha256 => Ok(None),
        Ok(_) => Ok(Some(dst)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Some(dst)),
        Err(error) => Err(files::os_failure(&dst, &error, IoOp::Read)),
    }
}

/// Workflow #513 hot slice 1: the member of a swap step's record, and of the record of the apply it
/// was for, that says another hand had put the file from before back ([`back_already`]), so that the
/// operation's own version is nowhere any more.
pub(crate) const BY_HAND: &str = "by_hand";

/// Workflow #513 hot slice 1: what a swap step put back is recorded undone with: `put_back`, and
/// [`BY_HAND`] when another hand did it.
pub(crate) fn put_back_record(by_hand: bool) -> Value {
    let mut record = json!({"put_back": true});
    if by_hand {
        record[BY_HAND] = Value::Bool(true);
    }
    record
}

/// Workflow #513 hot slice 1: whether the swap step `n` of `journal` was recorded put back by another
/// hand ([`put_back_record`]), by this run or an earlier one.
pub(crate) fn put_back_by_hand(journal: &journal::Journal, n: usize) -> bool {
    journal
        .steps
        .get(n.saturating_sub(1))
        .and_then(|step| step.evidence.as_ref())
        .and_then(|evidence| evidence.get(BY_HAND))
        .and_then(Value::as_bool)
        == Some(true)
}

/// External runners E3: the configuration's swap step `n` of the `config_replace` `operation` done
/// again after [`put_back`] put it back, for an undo the running Runtime refused: the file from
/// before the operation kept aside again, the operation's own renamed in from its part. Each half is
/// done only while it is missing; one that leaves another file there is `build_invalid` naming it.
pub(crate) fn swap_again(operation: &Operation<'_>, n: usize) -> Result<(), Outcome> {
    let paths = operation.paths();
    let command = operation.journal().kind.location();
    let intent = operation.intent::<SwapIntent>(n)?;
    let dst = paths.step(&intent.dst);
    super::update::swap_step(command, paths, &intent, || Ok(()))?;
    if file_is(&dst, Some(intent.sha256.as_str())) {
        Ok(())
    } else {
        Err(super::refusal(command, InstallRefusal::BuildInvalid).path(&dst))
    }
}

/// Workflow #513 B1-2 fix round 1 (the coordinator's ruling 37): the configuration's swap step `n`
/// of `operation`, about to be put back, whose file is neither the operation's own version nor the
/// one from before it: another hand replaced it since the swap, so [`put_back`] would never succeed.
/// `swap_not_reversed` of the operation's command with `files` ([`file_records`]: the file, the
/// copy kept as `.prev-<ms>` and the part), caused by `build_invalid` naming the file, as
/// [`put_back`] fails; `None` while the file is either version or is not there (then [`put_back`]
/// puts it back).
pub(crate) fn replaced(operation: &Operation<'_>, n: usize) -> Result<Option<Outcome>, Outcome> {
    let paths = operation.paths();
    let command = operation.journal().kind.location();
    let intent = operation.intent::<SwapIntent>(n)?;
    let dst = paths.step(&intent.dst);
    let either = file_is(&dst, Some(intent.sha256.as_str()))
        || intent
            .old_sha256
            .as_deref()
            .is_some_and(|old| file_is(&dst, Some(old)));
    if either || !dst.exists() {
        return Ok(None);
    }
    Ok(Some(
        super::refusal(command, InstallRefusal::SwapNotReversed)
            .files(file_records(paths, &intent))
            .joined(
                CauseRelation::CausedBy,
                super::refusal(command, InstallRefusal::BuildInvalid).path(&dst),
            ),
    ))
}

/// Workflow #513 hot slice 5 fix round 1: whether another hand's file stands where the operation's own
/// version was swapped in by the step `n`: neither that version nor the one from before, and the part
/// went in with the swap (a part still there was never swapped in, or was put back since).
fn taken_over(operation: &Operation<'_>, n: usize) -> Result<bool, Outcome> {
    let part = operation.intent::<SwapIntent>(n)?.part;
    Ok(!operation.paths().step(&part).exists() && replaced(operation, n)?.is_some())
}

/// Workflow #513 hot slice 5 fix round 1 (`contracts/install-cli.md`, "The applications of one phone"):
/// the operation's own version of the file of its swap step `n` in place, where an earlier run of it, or
/// a stop, left the one from before: swapped in again from its part and recorded done. Nothing when it is
/// in place, and nothing when its part is gone too: what the file has then is read, never supposed
/// ([`PairSaid`]).
pub(crate) fn keep_own(operation: &mut Operation<'_>, n: usize) -> Result<(), Outcome> {
    if not_in_place(operation, n)?.is_none() {
        return Ok(());
    }
    let intent = operation.intent::<SwapIntent>(n)?;
    let part = operation.paths().step(&intent.part);
    if !file_is(&part, Some(intent.sha256.as_str())) {
        return Ok(());
    }
    swap_again(operation, n)?;
    operation.done(n, None)
}

/// Workflow #513 hot slice 5 fix round 1: the member of an answer, and of a refused apply's record, that
/// says what each of the two files of a handset's operation has of its instance, once another hand
/// replaced one of them: `alias`, `in_configuration` (a handset of that alias) and `in_device_bindings`
/// (a row of it), each `null` when the file cannot be read, and what that means in words (`note`).
pub(crate) const PAIR: &str = "pair";
const APART_NOTE: &str = "the two files do not agree on this application: in_configuration and \
                          in_device_bindings say which of them has it (null: the file cannot be \
                          read), and a start may refuse them. Another hand wrote what is there, so \
                          only a person can say which is right: give both files the application, or \
                          neither, then run op resume, which ends the operation; it is not over \
                          until then";
const UNDO_NOTE: &str = "another hand replaced one of the two files since, which an undo leaves as it is: \
                         in_configuration and in_device_bindings say what each file would have of this \
                         application after one, and they would not agree. Nothing was changed";

/// Workflow #513 hot slice 5 fix round 1: what the configuration and the private binding file have of
/// one alias, read from the two files, whoever wrote them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PairSaid {
    /// Whether the configuration has a handset of that alias.
    pub(crate) config: Option<bool>,
    /// What the binding file has of it.
    pub(crate) row: Option<AliasRow>,
}

impl PairSaid {
    /// The files at `config` and `bindings` (none: no file there) of `alias`.
    fn of(config: Option<&Path>, bindings: Option<&Path>, alias: &str) -> Self {
        Self {
            config: config.and_then(|config| devices::handset_in(config, alias)),
            row: bindings.map_or(Some(AliasRow::Absent), |bindings| {
                devices::row_of(bindings, alias)
            }),
        }
    }

    /// The live files of the swap steps `config` and `bindings` of `operation`.
    pub(crate) fn live(
        operation: &Operation<'_>,
        config: usize,
        bindings: usize,
        alias: &str,
    ) -> Result<Self, Outcome> {
        let paths = operation.paths();
        let config = paths.step(&operation.intent::<SwapIntent>(config)?.dst);
        let bindings = paths.step(&operation.intent::<SwapIntent>(bindings)?.dst);
        Ok(Self::of(
            Some(config.as_path()),
            Some(bindings.as_path()),
            alias,
        ))
    }

    /// Whether the binding file has a row of the alias, when it can be read.
    pub(crate) fn bound(self) -> Option<bool> {
        self.row.map(|row| row != AliasRow::Absent)
    }

    /// Whether both have it (`Some(true)`) or neither does; `None` when they differ or one says nothing.
    pub(crate) fn agreed(self) -> Option<bool> {
        self.config.filter(|has| self.bound() == Some(*has))
    }

    /// Whether all that differs is a row of no handset that is the only one of its phone, which a start
    /// only notes.
    pub(crate) fn row_left(self) -> bool {
        self.config == Some(false) && self.row == Some(AliasRow::Alone)
    }

    /// The member [`PAIR`] of an answer.
    pub(crate) fn value(self, alias: &str, note: &str) -> Value {
        json!({
            "alias": alias,
            "in_configuration": self.config,
            "in_device_bindings": self.bound(),
            "note": note,
        })
    }
}

/// Workflow #513 hot slice 5 fix round 1: `operation` as it stays, unfinished, with two files that do
/// not agree on `alias` (`said`), `refusal` its cause: `members` with the [`PAIR`] and `next` naming `op
/// resume` alone, which looks at the files again and ends the operation once they agree.
pub(crate) fn stays_apart(
    operation: &Operation<'_>,
    refusal: Outcome,
    mut members: Map<String, Value>,
    alias: &str,
    said: PairSaid,
) -> StepEnd {
    members.insert(PAIR.to_owned(), said.value(alias, APART_NOTE));
    members.insert(
        "next".to_owned(),
        json!({"resume": ["op", "resume", operation.id()]}),
    );
    StepEnd::Stays(refusal, members)
}

/// The record of the instance whose entry the command of the `config_replace` `journal` wrote and
/// committed with a restart: the one `instance add` added or `instance device` changed. `None` for
/// `config replace` and `config restore`, which record no instance.
fn entry_record(journal: &journal::Journal) -> Option<&Value> {
    [ADDED_INPUT, DEVICE_INPUT]
        .iter()
        .find_map(|input| journal.inputs.get(*input))
}

/// Since 0.12.200: the two configurations [`entries_changed`] compares, as the row `emulators` names
/// the one it could not: the file the operation replaced, which its swap kept, and the one it put in
/// place.
const REPLACED_CONFIG: &str = "replaced_config";
const CURRENT_CONFIG: &str = "current_config";

/// Since 0.12.200: a configuration [`entries_changed`] could not compare the entries of.
pub(crate) struct ConfigUnread {
    /// Which of the two: [`REPLACED_CONFIG`] or [`CURRENT_CONFIG`].
    pub(crate) config: &'static str,
    /// Why: its read's failure, or `build_invalid` for a file that is no longer the version the
    /// operation recorded.
    pub(crate) outcome: Outcome,
}

/// Since 0.12.200: the members of an entry by which a start finds its emulator, all of them (actingd's
/// `resolve_declared_instance`, which names this list): the index or the name it looks up in its
/// discovery's answer, and the adb path, the host and the port the entry declares, which must be the
/// discovered ones. An entry whose device a start finds another way (a handset, an address or a serial of
/// its own) names neither index nor name, so one that becomes bound by discovery differs in them.
const EMULATOR_LOOKUP: [&str; 5] = [
    "instance_index",
    "instance_name",
    "adb_path",
    "host",
    "port",
];

/// Since 0.12.200 (`contracts/install-cli.md`, "An instance the start left without an emulator"; the
/// coordinator's rulings of 12-28): those of `aliases` whose emulator the operation of the
/// `config_replace` `journal` has a start look for anew. Of `instance add` and `instance device` the one
/// they record ([`entry_record`]). Of `config replace` and `config restore` every one whose entry differs
/// in a member of [`EMULATOR_LOOKUP`] between the file the operation replaced and the one it put in place,
/// or that only the second has, under that alias and id; any other member may differ, as when a file moves
/// every package. Both files are read here, each held to the SHA-256 the journal has of it, so that `op
/// resume` finds the same. Nothing of an entry leaves this function: the files may hold a salt.
pub(crate) fn entries_changed<'a>(
    paths: &Paths,
    journal: &journal::Journal,
    aliases: Vec<&'a str>,
) -> Result<Vec<&'a str>, ConfigUnread> {
    if let Some(record) = entry_record(journal) {
        let recorded = record.get("alias").and_then(Value::as_str);
        return Ok(aliases
            .into_iter()
            .filter(|alias| recorded == Some(*alias))
            .collect());
    }
    let kept = journal
        .inputs
        .get(BACKUP_INPUT)
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let replaced = recorded_config(paths, journal, REPLACED_CONFIG, kept, "replaced_sha256")?;
    let current = recorded_config(
        paths,
        journal,
        CURRENT_CONFIG,
        Some(paths.config()),
        "config_sha256",
    )?;
    Ok(aliases
        .into_iter()
        .filter(|alias| lookups_of(&replaced, alias) != lookups_of(&current, alias))
        .collect())
}

/// The document of the configuration `config` of [`entries_changed`] at `path`, once its bytes have
/// the SHA-256 the input `sha256` of `journal` records. A journal without the path or the SHA-256 is
/// `state_invalid`.
fn recorded_config(
    paths: &Paths,
    journal: &journal::Journal,
    config: &'static str,
    path: Option<PathBuf>,
    sha256: &str,
) -> Result<Value, ConfigUnread> {
    let unread = |outcome: Outcome| ConfigUnread { config, outcome };
    let command = journal.kind.location();
    let recorded = journal.inputs.get(sha256).and_then(Value::as_str);
    let (Some(path), Some(recorded)) = (path, recorded) else {
        let record = paths.journal(&journal.operation_id);
        return Err(unread(journal::state_invalid(command, record, None)));
    };
    let bytes = files::read_all(&path).map_err(unread)?;
    let actual = format!("sha256:{}", files::sha256_bytes(&bytes));
    if actual != recorded {
        return Err(unread(
            super::refusal(command, InstallRefusal::BuildInvalid)
                .path(&path)
                .expected_sha256(recorded)
                .actual_sha256(actual),
        ));
    }
    serde_json::from_slice(files::without_bom(&bytes))
        .map_err(|error| unread(files::json_failure(&error).path(&path)))
}

/// Since 0.12.200: what [`entries_changed`] compares of an entry: which instance it is, since its alias
/// given to another id is an instance taken out and added again, and what it says in the members of
/// [`EMULATOR_LOOKUP`], in that order. A `null` is a member left out, as a start reads it.
#[derive(PartialEq)]
struct EmulatorLookup<'a> {
    instance_id: Option<&'a Value>,
    members: [Option<&'a Value>; EMULATOR_LOOKUP.len()],
}

/// The [`EmulatorLookup`] of each entry of `alias` in the `instances` of the configuration `document`
/// (one in a file a start takes; none when it has no such instance).
fn lookups_of<'a>(document: &'a Value, alias: &str) -> Vec<EmulatorLookup<'a>> {
    document
        .get("instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| entry.get("alias").and_then(Value::as_str) == Some(alias))
        .map(|entry| EmulatorLookup {
            instance_id: entry.get("instance_id"),
            members: EMULATOR_LOOKUP
                .map(|member| entry.get(member).filter(|value| !value.is_null())),
        })
        .collect()
}

/// The aliases whose handset or row the `config_replace` `journal` put in or took out: the one its input
/// names, or (`UNBOUND_INPUT`) those whose rows went with the file.
fn changed_aliases(journal: &journal::Journal) -> Vec<String> {
    let named = [ADDED_INPUT, REMOVED_INPUT, DEVICE_INPUT]
        .into_iter()
        .filter_map(|input| journal.inputs.get(input)?.get("alias"));
    let unbound = journal
        .inputs
        .get(UNBOUND_INPUT)
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    named
        .chain(unbound)
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// One of the two files as an undo would leave it ([`undo_pair`]).
struct AfterUndo {
    /// The file whose content is there then; none: no file.
    content: Option<PathBuf>,
    /// The live file.
    live: PathBuf,
    /// Whether the undo moves it.
    moved: bool,
    /// Whether another hand's file stands there ([`taken_over`]), which an undo leaves.
    left: bool,
}

impl AfterUndo {
    /// As `super::undo::reverse_step` reverses the swap `step`.
    fn of(operation: &Operation<'_>, step: &journal::Step) -> Result<Self, Outcome> {
        let paths = operation.paths();
        let intent = operation.intent::<SwapIntent>(step.n)?;
        let live = paths.step(&intent.dst);
        let old = intent.old.as_deref().map(|old| paths.step(old));
        let own = file_is(&live, Some(intent.sha256.as_str())) || (!live.exists() && old.is_some());
        let moved = own && matches!(step.state, StepState::Started | StepState::Done);
        Ok(Self {
            content: if moved { old } else { Some(live.clone()) },
            left: taken_over(operation, step.n)?,
            live,
            moved,
        })
    }
}

/// Workflow #513 hot slice 5 fix round 1: why an undo is refused before it moves anything: its refusal
/// and what each file would have after it ([`PAIR`]).
pub(crate) struct UndoApart {
    pub(crate) refusal: Outcome,
    pub(crate) pair: Value,
}

/// Workflow #513 hot slice 5 fix round 1 (`contracts/install-cli.md`, "Undo and resume"): the undo of a
/// `config_replace` `operation` that swapped the configuration and the private binding file, one of which
/// another hand replaced since: an undo leaves that one and puts the other back, so it is refused before
/// anything is moved, `swap_not_reversed` naming both files, when they would then not agree on an alias
/// the operation put in or took out ([`changed_aliases`]). Where nothing is left to put back, a row that
/// is the only one of its phone refuses nothing. Otherwise the paths of the files it leaves to that hand,
/// for the answer; none, in the usual case and for any other operation.
pub(crate) fn undo_pair(
    operation: &Operation<'_>,
) -> Result<Result<Vec<String>, UndoApart>, Outcome> {
    let journal = operation.journal();
    let swap_of = |configuration: bool| {
        journal.steps.iter().find(|step| {
            step.kind == StepKind::SwapFile && (step.target == CONFIG_FILE) == configuration
        })
    };
    if journal.kind != OperationKind::ConfigReplace {
        return Ok(Ok(Vec::new()));
    }
    let (Some(config_step), Some(bindings_step)) = (swap_of(true), swap_of(false)) else {
        return Ok(Ok(Vec::new()));
    };
    let config = AfterUndo::of(operation, config_step)?;
    let bindings = AfterUndo::of(operation, bindings_step)?;
    let left = [&config, &bindings]
        .into_iter()
        .filter(|file| file.left)
        .map(|file| files::plain(&file.live))
        .collect::<Vec<_>>();
    if left.is_empty() {
        return Ok(Ok(left));
    }
    let moves = config.moved || bindings.moved;
    for alias in changed_aliases(journal) {
        let said = PairSaid::of(
            config.content.as_deref(),
            bindings.content.as_deref(),
            &alias,
        );
        if said.agreed().is_some() || (!moves && said.row_left()) {
            continue;
        }
        let mut records = swap_files(operation, config_step.n)?;
        records.extend(swap_files(operation, bindings_step.n)?);
        return Ok(Err(UndoApart {
            refusal: super::refusal(InstallLocation::Undo, InstallRefusal::SwapNotReversed)
                .install_operation_id(operation.id().to_owned())
                .alias(alias.clone())
                .files(records),
            pair: said.value(&alias, UNDO_NOTE),
        }));
    }
    Ok(Ok(left))
}

/// Workflow #513 B1-H2 fix round 1 (the coordinator's ruling 62 of 12-05): the files of the swap
/// step `n` of `operation` as they are now ([`file_records`]), for the answer of a refused apply
/// that leaves a file another hand replaced.
pub(crate) fn swap_files(operation: &Operation<'_>, n: usize) -> Result<Vec<Record>, Outcome> {
    let intent = operation.intent::<SwapIntent>(n)?;
    Ok(file_records(operation.paths(), &intent))
}

/// Workflow #479 INST-H fix round 1: the files of the swap `intent` as `swap_not_reversed` reports
/// them (`files` records): the file itself against its version from before the operation
/// (`expected_sha256`; `state` `ok` when it holds it, `sha256_mismatch` when it holds another,
/// `actual_sha256` naming which, `missing` when it is not there, without `expected_sha256` where
/// there was none before), then the copy of that version (`.prev-<ms>`), when the swap kept one, and
/// the part that holds the operation's version, each against the version it should hold.
fn file_records(paths: &Paths, intent: &SwapIntent) -> Vec<Record> {
    let mut records = vec![file_record(
        &paths.step(&intent.dst),
        intent.old_sha256.as_deref(),
    )];
    if let (Some(old), Some(old_sha256)) = (&intent.old, &intent.old_sha256) {
        records.push(file_record(&paths.step(old), Some(old_sha256.as_str())));
    }
    records.push(file_record(
        &paths.step(&intent.part),
        Some(intent.sha256.as_str()),
    ));
    records
}

/// One file against the version `expected` (lowercase hex; none: no file is expected there).
fn file_record(path: &Path, expected: Option<&str>) -> Record {
    let actual = files::sha256_file(path).ok().map(|(sha256, _)| sha256);
    let state = match (&actual, expected) {
        (None, _) if !path.exists() => FileState::Missing,
        (None, _) => FileState::Unreadable,
        (Some(actual), Some(expected)) if actual == expected => FileState::Ok,
        (Some(_), _) => FileState::Sha256Mismatch,
    };
    let record = Record::new().path(path).state(state);
    let record = match expected {
        Some(expected) => record.expected_sha256(format!("sha256:{expected}")),
        None => record,
    };
    match actual {
        Some(actual) => record.actual_sha256(format!("sha256:{actual}")),
        None => record,
    }
}

/// Workflow #479 INST-H: the done swap `intent` put back as it was before the operation. Fix round
/// 1: its path never goes without a file: the file there (the operation's version) is copied to its
/// part again when the part is gone (since 0.12.205 whole before it has that name,
/// [`files::write_copy`]: a stop in its write leaves no half of a part, which every later run would
/// refuse), then the kept file (`old`, the version from before) is renamed
/// over it in one replacing rename. A swap that added a file where there was none has its file
/// renamed over its part (the same bytes), leaving no file there, as before the operation. Then the
/// part must hold the swap's SHA-256 and the path the replaced file's (no file there when the swap
/// replaced none), `build_invalid` of `command` naming the file that does not; a kept file that is
/// neither there nor put back already refuses before anything is moved, naming it.
fn unswap(command: InstallLocation, paths: &Paths, intent: &SwapIntent) -> Result<(), Outcome> {
    let dst = paths.step(&intent.dst);
    let part = paths.step(&intent.part);
    let old = intent.old.as_deref().map(|old| paths.step(old));
    let refused = |path: &Path| super::refusal(command, InstallRefusal::BuildInvalid).path(path);
    match (&old, intent.old_sha256.as_deref()) {
        (Some(old), Some(old_sha256)) => {
            // Put back already (an earlier run of this) when the path holds the version from before;
            // its part is checked below.
            if !file_is(&dst, Some(old_sha256)) {
                if !old.exists() {
                    return Err(refused(old));
                }
                if dst.exists() {
                    // Only the operation's own version is replaced, once its part holds a copy.
                    if !file_is(&dst, Some(intent.sha256.as_str())) {
                        return Err(refused(&dst));
                    }
                    if !part.exists() {
                        files::write_copy(&part, &files::read_all(&dst)?)?;
                    }
                    if !file_is(&part, Some(intent.sha256.as_str())) {
                        return Err(refused(&part));
                    }
                }
                files::rename(old, &dst)?;
            }
            if !file_is(&dst, Some(old_sha256)) {
                return Err(refused(&dst));
            }
        }
        _ => {
            if file_is(&dst, Some(intent.sha256.as_str())) {
                files::rename(&dst, &part)?;
            }
            if dst.exists() {
                return Err(refused(&dst));
            }
        }
    }
    if !file_is(&part, Some(intent.sha256.as_str())) {
        return Err(refused(&part));
    }
    Ok(())
}
