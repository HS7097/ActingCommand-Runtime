// SPDX-License-Identifier: AGPL-3.0-only

//! #503 INST-KEEP (`contracts/install-cli.md`, "What an update keeps"; the coordinator's work
//! order after a root kept every build it had installed and every program file its updates had
//! renamed aside until the state disk was full and the Runtime could not start): the step
//! `prune`, the last of an update that succeeded.
//!
//! - **Kept builds.** The listing is `state.json`'s `builds`, each entry naming the operation that
//!   kept it (`release stage`, `adopt`, `new`); a build is kept when its entry and its folder
//!   `install\builds\<commit>` are both there. An entry whose folder is gone is dropped from the
//!   listing, noted. Of the others the [`KEEP_BUILDS`] newest by that operation stay and, whatever
//!   their rank, the live build, the build it replaced (its rollback target), and the live build
//!   of the state before the live build's operation with the build that one replaced (what an
//!   undo of that operation makes live, and then its rollback target); every other one is removed,
//!   its folder and then its entry.
//! - **Renamed program files.** `<file>.old-<ms>` and `<file>.rolledback-<ms>` directly in
//!   `runtime\` and `tools\` belong to the newest journalled operation that began at or before
//!   their `<ms>` (an update's own `.old-<ms>` to it, an undo's or an automatic rollback's
//!   `.rolledback-<ms2>` to the operation undone or rolled back); a `<ms>` before the first
//!   journal is an operation of its own. The files of the [`KEEP_OPERATIONS`] newest such
//!   operations stay; every other one is removed.
//!
//! Nothing else is touched: no other name, no subfolder of a program folder, no other folder of
//! `install\`, never the state root. A build folder that is or holds a junction or another reparse
//! point stays (and every build while `install\` or `install\builds\` is one); so does an item a
//! running process's image is or lies below, an item whose removal fails, and every item while the
//! running processes cannot be read. Each is noted, and none fails the update: only a write of the
//! journal does. The step is journalled once every other step of an update is done and no
//! automatic rollback began ([`due`]), so an update refused, interrupted or rolled back removes
//! nothing; `resume` runs it again from the disk; `undo` reverses nothing of it.

use super::deploy::StepEnd;
use super::files;
use super::host::{Host, RunningImage};
use super::journal::{self, Journal, Operation, PlannedStep, Previous, StepKind, StepState};
use super::manifest::Half;
use super::state::{self, InstallState, KindLocation, OperationKind, Paths, StateProblem};
use crate::codes::InstallCaveat;
use actingcommand_contract::outcome::{Detail, IoOp, Outcome, OutcomeEnvelope};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// How many kept builds an update keeps, the newest by the operation that kept each; the live
/// build and its rollback targets are kept beside them. A constant of the contract, not a
/// configuration key.
pub(crate) const KEEP_BUILDS: usize = 10;
/// How many operations' renamed program files an update keeps: those of the newest operations
/// that left any.
pub(crate) const KEEP_OPERATIONS: usize = 2;

/// The markers of the renamed program files the step removes, each followed by `<ms>`.
const RENAMED_MARKERS: [&str; 2] = [".old-", ".rolledback-"];
/// Why the step left an item, in its evidence: a running process's image is it or lies below it;
/// its removal failed; it is or holds a junction or another reparse point.
const HELD: &str = "held";
const FAILED: &str = "failed";
const LINKED: &str = "linked";
/// The step's target in the journal: what it changes beside the program folders.
const TARGET: &str = "install/builds";
/// `FILE_ATTRIBUTE_REPARSE_POINT`: a junction, a symbolic link or another reparse point.
const REPARSE_POINT: u32 = 0x0400;

/// Whether `journal` is due its `prune` step: an update whose every step is done, with no
/// automatic rollback and no undo begun, and no `prune` step yet.
pub(crate) fn due(journal: &Journal) -> bool {
    journal.kind == OperationKind::Update
        && journal.rollback.is_none()
        && journal.undo.is_none()
        && journal
            .steps
            .iter()
            .all(|step| step.state == StepState::Done)
        && journal
            .steps
            .iter()
            .all(|step| step.kind != StepKind::Prune)
}

/// The step `prune`, its intent the two limits it keeps by.
pub(crate) fn planned() -> PlannedStep {
    (
        StepKind::Prune,
        TARGET.to_owned(),
        json!({"keep_builds": KEEP_BUILDS, "keep_operations": KEEP_OPERATIONS}),
    )
}

/// Runs the step `prune` `n` of `operation` (module documentation): done with what it removed,
/// dropped and left. Only a write of the journal fails it.
pub(crate) fn step(operation: &mut Operation<'_>, n: usize) -> Result<StepEnd, Outcome> {
    operation.start(n)?;
    let paths = operation.paths().clone();
    let pruned = prune(operation.host(), &paths, operation.journal());
    Ok(StepEnd::Done(Some(pruned.evidence())))
}

/// The caveats the step `prune` of `journal` recorded, `note` links of the operation's result:
/// read from its evidence, so that an operation resumed after the step answers them as the run
/// that took it does.
pub(crate) fn notes(journal: &Journal) -> Vec<Outcome> {
    let command = journal.kind.location();
    let Some(evidence) = journal
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::Prune && step.state == StepState::Done)
        .find_map(|step| step.evidence.as_ref())
    else {
        return Vec::new();
    };
    let mut notes = Vec::new();
    let unlisted = evidence["builds_unlisted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !unlisted.is_empty() {
        notes.push(
            super::caveat(command, InstallCaveat::BuildFolderMissing)
                .count(unlisted.len())
                .names(unlisted),
        );
    }
    for item in evidence["left"].as_array().into_iter().flatten() {
        let caveat = match item["why"].as_str() {
            Some(HELD) => InstallCaveat::PruneItemHeld,
            Some(LINKED) => InstallCaveat::PruneBuildLinked,
            _ => InstallCaveat::PruneItemFailed,
        };
        let mut note = super::caveat(command, caveat);
        if let Some(path) = item["path"].as_str() {
            note = note.path(path);
        }
        if let Some(commit) = item["commit"].as_str() {
            note = note.commit_sha(commit);
        }
        if let Some(failure) = failure_of(&item["failure"]) {
            note = note.caused_by(failure);
        }
        notes.push(note);
    }
    if let Some(unprobed) = evidence
        .get("unprobed")
        .filter(|unprobed| !unprobed.is_null())
    {
        let mut note = super::caveat(command, InstallCaveat::PruneUnprobed)
            .count(unprobed["count"].as_u64().unwrap_or_default());
        if let Some(failure) = failure_of(&unprobed["failure"]) {
            note = note.caused_by(failure);
        }
        notes.push(note);
    }
    notes
}

/// What one run of the step did.
#[derive(Default)]
struct Pruned {
    /// The builds kept whatever their rank.
    protected: BTreeSet<String>,
    builds_removed: Vec<String>,
    /// Entries of the listing whose folder was gone, dropped from it.
    builds_unlisted: Vec<String>,
    files_removed: Vec<String>,
    /// Each item left, with why.
    left: Vec<Value>,
    /// The process probe's failure and the items left for it, when it failed.
    unprobed: Option<(Outcome, usize)>,
}

impl Pruned {
    /// Records `path` left for `why`, of the build `commit` when it is one's, with `failure`.
    fn leave(&mut self, path: &Path, why: &str, commit: Option<&str>, failure: Option<&Outcome>) {
        self.left.push(json!({
            "path": files::plain(path),
            "why": why,
            "commit": commit,
            "failure": failure.map(envelope),
        }));
    }

    fn evidence(&self) -> Value {
        json!({
            "keep_builds": KEEP_BUILDS,
            "keep_operations": KEEP_OPERATIONS,
            "protected": self.protected,
            "builds_removed": self.builds_removed,
            "builds_unlisted": self.builds_unlisted,
            "files_removed": self.files_removed,
            "left": self.left,
            "unprobed": self.unprobed.as_ref().map(|(failure, count)| {
                json!({"count": count, "failure": envelope(failure)})
            }),
        })
    }
}

/// An outcome as the journal keeps it: its full envelope.
fn envelope(outcome: &Outcome) -> Value {
    // An envelope is plain data; should it not serialize, the evidence says `null`.
    serde_json::to_value(outcome.envelope(Detail::Full)).unwrap_or(Value::Null)
}

/// The outcome an evidence's envelope holds; `None` for `null`.
fn failure_of(value: &Value) -> Option<Outcome> {
    serde_json::from_value::<OutcomeEnvelope>(value.clone())
        .ok()
        .map(OutcomeEnvelope::into_outcome)
}

/// The step's work on the root `paths` for the operation `journal` (module documentation): what
/// it would remove is found first, the running processes are read once when there is any, then
/// the builds are removed, the renamed program files, and the listing is written.
fn prune(host: &dyn Host, paths: &Paths, journal: &Journal) -> Pruned {
    let mut pruned = Pruned::default();
    let state = match state::load_state(paths) {
        Ok(state) => Some(state),
        Err(StateProblem::Missing) => None,
        Err(StateProblem::Invalid(cause)) => {
            pruned.leave(&paths.state(), FAILED, None, Some(&cause));
            None
        }
    };
    let beyond = match &state {
        Some(state) => {
            pruned.protected = protected(host, paths, journal, state);
            beyond_limit(paths, state, &mut pruned)
        }
        None => Vec::new(),
    };
    let renamed = renamed_beyond(paths, &mut pruned);
    let images = if beyond.is_empty() && renamed.is_empty() {
        Ok(Vec::new())
    } else {
        host.processes_under(&paths.root)
    };
    match images {
        Ok(images) => {
            remove_builds(paths, &beyond, &images, &mut pruned);
            remove_files(&renamed, &images, &mut pruned);
        }
        Err(failure) => pruned.unprobed = Some((failure, beyond.len() + renamed.len())),
    }
    if let Some(state) = state {
        record_listing(paths, state, &mut pruned);
    }
    pruned
}

/// The builds kept whatever their rank: the target and the build this operation replaced; the
/// live build and the build its operation replaced (its rollback target); and the live build of
/// the state before that operation with the build that one's operation replaced, which an undo of
/// the live build's operation makes live and then the rollback target. A journal that cannot be
/// read adds nothing.
fn protected(
    host: &dyn Host,
    paths: &Paths,
    journal: &Journal,
    state: &InstallState,
) -> BTreeSet<String> {
    let mut protected = BTreeSet::new();
    protected.extend(
        journal
            .inputs
            .get("commit")
            .and_then(Value::as_str)
            .map(str::to_owned),
    );
    protected.extend(journal.previous.live.clone());
    protected.extend(state.live.as_ref().map(|live| live.commit.clone()));
    // The build an operation replaced and the state before it, by its journal.
    let previous_of = |id: &str| -> Option<Previous> {
        if id == journal.operation_id {
            return Some(journal.previous.clone());
        }
        Operation::load(host, paths, id, journal.kind.location())
            .ok()
            .map(|operation| operation.journal().previous.clone())
    };
    if let Some(id) = state
        .live
        .as_ref()
        .and_then(|live| live.operation_id.as_deref())
        && let Some(previous) = previous_of(id)
    {
        protected.extend(previous.live);
        if let Some(before) = previous.state.and_then(|before| before.live) {
            if let Some(id) = before.operation_id.as_deref()
                && let Some(earlier) = previous_of(id)
            {
                protected.extend(earlier.live);
            }
            protected.insert(before.commit);
        }
    }
    protected
}

/// The listing aligned with the folders (an entry whose folder is gone recorded as unlisted), and
/// the builds beyond the limit: newest first by the operation that kept each (an entry whose
/// operation id does not read counts as the newest; a tie by the listing's order, the later
/// newer), the first [`KEEP_BUILDS`] and the protected ones kept. An entry whose commit is not 40
/// hex digits is left as it is.
fn beyond_limit(paths: &Paths, state: &InstallState, pruned: &mut Pruned) -> Vec<String> {
    let mut present = Vec::new();
    for (index, build) in state.builds.iter().enumerate() {
        if !files::is_commit(&build.commit) {
            continue;
        }
        match fs::symlink_metadata(paths.build(&build.commit)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !pruned.builds_unlisted.contains(&build.commit) {
                    pruned.builds_unlisted.push(build.commit.clone());
                }
            }
            _ => present.push((
                journal::operation_ms(&build.operation_id).unwrap_or(u64::MAX),
                index,
                build.commit.as_str(),
            )),
        }
    }
    present.sort_by_key(|&(ms, index, _)| std::cmp::Reverse((ms, index)));
    let mut ranked = BTreeSet::new();
    let mut beyond = Vec::new();
    for (_, _, commit) in present {
        if !ranked.insert(commit)
            || ranked.len() <= KEEP_BUILDS
            || pruned.protected.contains(commit)
        {
            continue;
        }
        beyond.push(commit.to_owned());
    }
    beyond
}

/// The renamed program files beyond the newest [`KEEP_OPERATIONS`] operations: every plain file
/// (no reparse point) directly in `runtime\` and `tools\` named `<file>.old-<ms>` or
/// `<file>.rolledback-<ms>`, by the operation it belongs to. Operations that cannot be listed, or
/// a program folder that cannot be read, are left noted, and their files stay.
fn renamed_beyond(paths: &Paths, pruned: &mut Pruned) -> Vec<PathBuf> {
    let operations = match journal::operation_ids(paths) {
        Ok(ids) => ids
            .iter()
            .map(String::as_str)
            .filter_map(journal::operation_ms)
            .collect::<Vec<_>>(),
        Err(failure) => {
            pruned.leave(&paths.operations(), FAILED, None, Some(&failure));
            return Vec::new();
        }
    };
    let mut renamed = Vec::new();
    for half in [Half::Runtime, Half::Tools] {
        let folder = paths.root.join(half.dir());
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                let failure = files::os_failure(&folder, &error, IoOp::ReadDir);
                pruned.leave(&folder, FAILED, None, Some(&failure));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    let failure = files::os_failure(&folder, &error, IoOp::ReadDir);
                    pruned.leave(&folder, FAILED, None, Some(&failure));
                    break;
                }
            };
            let Some(stamp) = entry.file_name().to_str().and_then(stamp_of) else {
                continue;
            };
            let path = entry.path();
            let plain_file = fs::symlink_metadata(&path)
                .is_ok_and(|metadata| metadata.is_file() && !is_reparse_point(&metadata));
            if !plain_file {
                continue;
            }
            // The newest journalled operation that began at or before the stamp; before the
            // first, the stamp alone.
            let owner = operations
                .iter()
                .rev()
                .find(|ms| **ms <= stamp)
                .copied()
                .unwrap_or(stamp);
            renamed.push((owner, path));
        }
    }
    let owners = renamed
        .iter()
        .map(|(owner, _)| *owner)
        .collect::<BTreeSet<_>>();
    let kept = owners
        .iter()
        .rev()
        .take(KEEP_OPERATIONS)
        .copied()
        .collect::<BTreeSet<_>>();
    renamed
        .into_iter()
        .filter(|(owner, _)| !kept.contains(owner))
        .map(|(_, path)| path)
        .collect()
}

/// The `<ms>` of a renamed program file's name, `<file>.old-<ms>` or `<file>.rolledback-<ms>`
/// (`<file>` not empty, `<ms>` decimal digits alone); `None` for any other name.
fn stamp_of(name: &str) -> Option<u64> {
    RENAMED_MARKERS.iter().find_map(|marker| {
        let at = name.rfind(marker)?;
        let digits = &name[at + marker.len()..];
        if at == 0
            || digits.is_empty()
            || digits.len() > 20
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        digits.parse().ok()
    })
}

/// Whether `metadata`, read without following, is a junction, a symbolic link or another reparse
/// point.
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    metadata.file_attributes() & REPARSE_POINT != 0
}

/// Whether nothing is at `path` any more.
fn gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// The first junction or other reparse point at or below `folder`, never followed; the OS's
/// failure when a part of it cannot be read.
fn reparse_point_in(folder: &Path) -> Result<Option<PathBuf>, Outcome> {
    let mut pending = vec![folder.to_path_buf()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| files::os_failure(&path, &error, IoOp::Metadata))?;
        if is_reparse_point(&metadata) {
            return Ok(Some(path));
        }
        if metadata.is_dir() {
            let entries = fs::read_dir(&path)
                .map_err(|error| files::os_failure(&path, &error, IoOp::ReadDir))?;
            for entry in entries {
                let entry =
                    entry.map_err(|error| files::os_failure(&path, &error, IoOp::ReadDir))?;
                pending.push(entry.path());
            }
        }
    }
    Ok(None)
}

/// `install\` or `install\builds\` when it is a junction or another reparse point.
fn linked_base(paths: &Paths) -> Option<PathBuf> {
    [paths.install(), paths.builds()]
        .into_iter()
        .find(|path| fs::symlink_metadata(path).is_ok_and(|metadata| is_reparse_point(&metadata)))
}

/// Whether the image `image`, a path as the process probe names it, lies below `folder`.
fn lies_below(image: &str, folder: &Path) -> bool {
    let prefix = format!(
        "{}\\",
        files::plain(folder).trim_end_matches('\\').to_lowercase()
    );
    image.to_lowercase().starts_with(&prefix)
}

/// Removes the folder of each build of `beyond` (its entry goes with [`record_listing`]), unless
/// `install\` or `install\builds\` is a reparse point, a running image lies below it, or it is or
/// holds a reparse point; a path that is no folder is no build's and stays as it is.
fn remove_builds(paths: &Paths, beyond: &[String], images: &[RunningImage], pruned: &mut Pruned) {
    if beyond.is_empty() {
        return;
    }
    if let Some(base) = linked_base(paths) {
        pruned.leave(&base, LINKED, None, None);
        return;
    }
    for commit in beyond.iter().map(String::as_str) {
        let folder = paths.build(commit);
        let metadata = match fs::symlink_metadata(&folder) {
            Ok(metadata) => metadata,
            Err(error) => {
                let failure = files::os_failure(&folder, &error, IoOp::Metadata);
                pruned.leave(&folder, FAILED, Some(commit), Some(&failure));
                continue;
            }
        };
        if !metadata.is_dir() && !is_reparse_point(&metadata) {
            continue;
        }
        if images.iter().any(|image| lies_below(&image.path, &folder)) {
            pruned.leave(&folder, HELD, Some(commit), None);
            continue;
        }
        match reparse_point_in(&folder) {
            Ok(Some(link)) => {
                pruned.leave(&link, LINKED, Some(commit), None);
                continue;
            }
            Ok(None) => {}
            Err(failure) => {
                pruned.leave(&folder, FAILED, Some(commit), Some(&failure));
                continue;
            }
        }
        match fs::remove_dir_all(&folder) {
            Ok(()) => pruned.builds_removed.push(commit.to_owned()),
            Err(_) if gone(&folder) => pruned.builds_removed.push(commit.to_owned()),
            Err(error) => {
                let failure = files::os_failure(&folder, &error, IoOp::Remove);
                pruned.leave(&folder, FAILED, Some(commit), Some(&failure));
            }
        }
    }
}

/// Removes each file of `renamed`, unless a running process's image is it.
fn remove_files(renamed: &[PathBuf], images: &[RunningImage], pruned: &mut Pruned) {
    for path in renamed {
        let plain = files::plain(path);
        if images
            .iter()
            .any(|image| image.path.eq_ignore_ascii_case(&plain))
        {
            pruned.leave(path, HELD, None, None);
            continue;
        }
        match fs::remove_file(path) {
            Ok(()) => pruned.files_removed.push(plain),
            Err(_) if gone(path) => {}
            Err(error) => {
                let failure = files::os_failure(path, &error, IoOp::Remove);
                pruned.leave(path, FAILED, None, Some(&failure));
            }
        }
    }
}

/// `state.json` without the entries of the builds removed and of those whose folder was gone. A
/// write that fails is left noted; the entries then stay, and none counts as dropped.
fn record_listing(paths: &Paths, mut state: InstallState, pruned: &mut Pruned) {
    if pruned.builds_removed.is_empty() && pruned.builds_unlisted.is_empty() {
        return;
    }
    state.builds.retain(|build| {
        !pruned.builds_removed.contains(&build.commit)
            && !pruned.builds_unlisted.contains(&build.commit)
    });
    if let Err(cause) = state::write_state(paths, &state) {
        pruned.leave(&paths.state(), FAILED, None, Some(&cause));
        pruned.builds_unlisted.clear();
    }
}
