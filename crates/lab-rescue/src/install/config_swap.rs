// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `config replace <file>` and `config restore <backup>` (Workflow #434
//! LAB-3; `contracts/lab-two-entries.md` §7; `contracts/install-cli.md`, "The Lab's rescue
//! module"): the root's configuration file replaced by another, as one journalled operation
//! (`kind` `config_replace`). The file's content is never printed.
//!
//! Before anything changes: the file is read (`--sha`, when given, must be its SHA-256) and the
//! live build's check-config (`--install-root <root>`) must pass it. Then, while a Runtime runs:
//! the hold and its guards (they report, never refuse), the formal close, the swap (the file
//! staged as `actingd.config.json.new-<ms>.part`, the live file kept as
//! `actingd.config.json.prev-<ms>`, the part renamed in and its SHA-256 checked), the start and
//! its post-start checks (the `config` check against the new file); the operation ends with the
//! hold kept, and the module reads `alive` and releases it (`crate::rescue`). Without a running
//! Runtime only the swap runs; the next start reads the new file.
//!
//! Workflow #421 INST-5 (first slice): `instance add` commits the candidate it composed the same
//! way, as one `config_replace` operation ([`Staged`]): the candidate, written beside the live file
//! as `actingd.config.json.new-<ms>.part`, is the swap's own part (so no copy of it stays), and the
//! journal's inputs record what was added (`instance_add`).

use super::deploy::HoldStart;
use super::files;
use super::host::Host;
use super::journal::{Opening, Operation, PlannedStep, Previous, StepKind, StepState};
use super::manifest::Half;
use super::plan::Loaded;
use super::programs::{self, Deadline};
use super::state::{OperationKind, Paths};
use super::update::SwapIntent;
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Value, json};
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
        Some(bindings) => programs::check_config_with_bindings(
            host,
            &runtime,
            &path,
            &paths.root,
            bindings,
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
    Ok(Candidate {
        path,
        sha256,
        live_sha256,
    })
}

/// Workflow #421 INST-5: a candidate `instance add` composed and staged itself beside the live
/// file. The swap takes it as its part, `part` (a file name in the root), so nothing more is
/// staged; `added` is what the command added, journalled as the input `input` ([`ADDED_INPUT`];
/// Workflow #479 INST-H: or [`DEVICE_INPUT`]). Workflow #479 INST-H: `bindings`, the private
/// binding file the command staged beside the live one, swapped in by the same operation.
pub(crate) struct Staged {
    pub(crate) part: String,
    pub(crate) input: &'static str,
    pub(crate) added: Value,
    pub(crate) bindings: Option<BindingsSwap>,
}

/// Workflow #479 INST-H (`contracts/install-cli.md`, "A handset"): the private binding file put in
/// place with the configuration: the file (there or not), the part staged beside it, and whether it
/// is swapped in before the configuration (a binding taken away: `instance device` back to an
/// emulator) or after it (a binding added: a handset added or made one), so that an operation that
/// stops between the two swaps leaves a handset the file does not bind, never a row of an alias the
/// configuration has no handset of.
pub(crate) struct BindingsSwap {
    pub(crate) live: PathBuf,
    pub(crate) part: PathBuf,
    pub(crate) first: bool,
}

/// The input of a `config_replace` journal that records the instance `instance add` added.
pub(crate) const ADDED_INPUT: &str = "instance_add";
/// Workflow #479 INST-H: the input of a `config_replace` journal that records the instance whose
/// device `instance device` changed.
pub(crate) const DEVICE_INPUT: &str = "instance_device";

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
    /// The plan of `swap`; a part or a file there that cannot be read is the OS's failure.
    fn of(swap: &BindingsSwap) -> Result<Self, Outcome> {
        let sha = |path: &Path| {
            files::sha256_file(path)
                .map(|(sha256, _)| sha256)
                .map_err(|error| files::os_failure(path, &error, IoOp::Read))
        };
        Ok(Self {
            live: files::plain(&swap.live),
            part: files::plain(&swap.part),
            sha256: sha(&swap.part)?,
            live_sha256: if swap.live.exists() {
                Some(sha(&swap.live)?)
            } else {
                None
            },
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
const BACKUP_INPUT: &str = "backup";

/// Workflow #453 S3 fix 1 (the coordinator's answer 3): whether the `config_replace` `operation`
/// began while no Runtime answered (`config replace`, `config restore` or `instance add` while the
/// Runtime is stopped): its journal holds no hold and no S0. Its `resume` and `undo` apply the
/// stopped rule before anything is moved, as those of a placement begun while stopped do.
pub(crate) fn is_cold(operation: &Operation<'_>) -> bool {
    let journal = operation.journal();
    journal.s0.is_none() && journal.inputs.get("hold").is_none_or(Value::is_null)
}

/// Workflow #453 S3 fix 1: the state root and the writer lock's wait (`install.lock_wait_ms`) the
/// undo of a cold `config_replace` `operation` judges by: from the live configuration, or, when
/// there is none (a swap stopped between its two renames), from the file the swap kept it as (the
/// input `backup`), so that the undo still puts that file back. A file that cannot be read refuses
/// `config_unreadable` of `command`, an `install` section that does not read
/// `install_section_invalid`.
pub(crate) fn stopped_target(
    paths: &Paths,
    operation: &Operation<'_>,
    command: InstallLocation,
) -> Result<(PathBuf, u64), Outcome> {
    let live = paths.config();
    let path = if live.exists() {
        live
    } else {
        operation
            .journal()
            .inputs
            .get(BACKUP_INPUT)
            .and_then(Value::as_str)
            .map_or(live, PathBuf::from)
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
/// and its swap before or after the configuration's by the plan's order.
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
    let mut steps: Vec<PlannedStep> = Vec::new();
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
        steps.push((
            StepKind::Close,
            "runtime".to_owned(),
            json!({"shutdown_wait_ms": loaded.settings.stop_shutdown_wait_ms}),
        ));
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
    // The hold stays after the checks: the module reads `alive` first, then releases it.
    if hold.is_some() {
        let commit = json!({"commit": commit});
        steps.push((StepKind::Start, "runtime".to_owned(), commit.clone()));
        steps.push((StepKind::PostCheck, "runtime".to_owned(), commit));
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
    if let Some(staged) = staged {
        inputs[staged.input] = staged.added.clone();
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
/// `operation` failed with `cause` (not a crash: a rename the system refused, or a file that does
/// not hold its SHA-256 after it). Of a `config_replace` whose earlier swap is done (the
/// configuration and the private binding file swapped one after the other), that swap is put back
/// as it was before the operation ([`unswap`]: its file renamed its part again, the file it
/// replaced renamed back in its place, both checked by their SHA-256) and recorded started again
/// (`resume` swaps it again, `undo` sets its part aside); a half the failed swap did (its file
/// renamed aside, its part not in) is put back first. The answer is `install_operation_interrupted`
/// caused by `cause`; when a file cannot be put back, by `swap_not_reversed` with the `path` of the
/// copy kept (the replaced file as `.prev-<ms>`, or the file the swap added where there was none),
/// caused by `cause` and by what kept it. Any other operation, or one with no earlier swap done, is
/// interrupted as before.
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
    let not_reversed = |kept: &Path, cause: Outcome, failure: Outcome| {
        super::refusal(command, InstallRefusal::SwapNotReversed)
            .path(kept)
            .joined(CauseRelation::CausedBy, cause)
            .joined(CauseRelation::CausedBy, failure)
    };
    // The failed swap's own first half: its file renamed aside, its part not renamed in.
    if let Ok(intent) = operation.intent::<SwapIntent>(n) {
        let dst = paths.step(&intent.dst);
        if let Some(old) = intent.old.as_deref().map(|old| paths.step(old))
            && old.exists()
            && !dst.exists()
            && let Err(failure) = files::rename(&old, &dst)
        {
            return operation.interrupted(not_reversed(&old, cause, failure));
        }
    }
    for step in earlier.into_iter().rev() {
        let intent = match operation.intent::<SwapIntent>(step) {
            Ok(intent) => intent,
            Err(failure) => {
                return operation.interrupted(cause.joined(CauseRelation::Related, failure));
            }
        };
        let dst = paths.step(&intent.dst);
        let old = intent.old.as_deref().map(|old| paths.step(old));
        if let Err(failure) = unswap(
            command,
            &dst,
            &paths.step(&intent.part),
            old.as_deref(),
            &intent,
        ) {
            let kept = old.unwrap_or(dst);
            return operation.interrupted(not_reversed(&kept, cause, failure));
        }
        if let Err(failure) = operation.started_again(step, json!({"put_back": true})) {
            return operation.interrupted(cause.joined(CauseRelation::Related, failure));
        }
    }
    operation.interrupted(cause)
}

/// Workflow #479 INST-H: a done swap put back: when the file it replaced is still kept (`old`), the
/// file at `dst` renamed `part` again (unless the part is there) and the kept file renamed back to
/// `dst`; then `part` must hold the swap's SHA-256 and `dst` the replaced file's (no file there when
/// the swap replaced none), `build_invalid` of `command` naming the file that does not. A kept file
/// that is gone refuses before anything is moved, naming it.
fn unswap(
    command: InstallLocation,
    dst: &Path,
    part: &Path,
    old: Option<&Path>,
    intent: &SwapIntent,
) -> Result<(), Outcome> {
    let holds = |path: &Path, sha256: &str| {
        files::sha256_file(path).is_ok_and(|(actual, _)| actual == sha256)
    };
    let refused = |path: &Path| super::refusal(command, InstallRefusal::BuildInvalid).path(path);
    if let (Some(old), Some(old_sha256)) = (old, &intent.old_sha256)
        && !old.exists()
        && !holds(dst, old_sha256)
    {
        return Err(refused(old));
    }
    if holds(dst, &intent.sha256) && !part.exists() {
        files::rename(dst, part)?;
    }
    if let Some(old) = old
        && old.exists()
        && !dst.exists()
    {
        files::rename(old, dst)?;
    }
    if !holds(part, &intent.sha256) {
        return Err(refused(part));
    }
    let put_back = match (&intent.old_sha256, old) {
        (Some(sha256), Some(_)) => holds(dst, sha256),
        _ => !dst.exists(),
    };
    if !put_back {
        return Err(refused(dst));
    }
    Ok(())
}
