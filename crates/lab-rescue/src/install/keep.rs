// SPDX-License-Identifier: AGPL-3.0-only

//! #503 INST-KEEP (`contracts/install-cli.md`, "What an update keeps"; the coordinator's work
//! order after a root kept every build it had installed and every program file its updates had
//! renamed aside until the state disk was full and the Runtime could not start; fix round 1, the
//! coordinator's rulings of 2026-12-04): the step `prune`, the last of an update that succeeded.
//!
//! - **Kept builds.** The listing is `state.json`'s `builds`, each entry appended when its build
//!   was kept (`release stage`, `adopt`, `new`); a build is kept when its entry and its folder
//!   `install\builds\<commit>` are both there. An entry whose folder is gone is dropped from the
//!   listing, noted. Of the others the [`KEEP_BUILDS`] listed last stay and, whatever their rank,
//!   the live build, the build it replaced (its rollback target), and the live build of the state
//!   before the live build's operation with the build that one replaced (what an undo of that
//!   operation makes live, and then its rollback target); every other one is set aside
//!   (`<commit>.pruning-<ms>`, `<ms>` the operation's), its entry dropped, and the folder set aside
//!   removed. A folder set aside that an earlier run could not remove is removed now.
//! - **Renamed program files.** `<file>.old-<ms>` and `<file>.rolledback-<ms>` directly in
//!   `runtime\` and `tools\` belong to the newest journalled operation that began at or before
//!   their `<ms>` (an update's own `.old-<ms>` to it, an undo's or an automatic rollback's
//!   `.rolledback-<ms2>` to the operation undone or rolled back); a `<ms>` before the first
//!   journal is an operation of its own. The files of this operation, of every operation whose
//!   `<ms>` is not before this one's (a clock set back), of the operation that installed the live
//!   build, and of the newest operation before this one that left any stay, whatever the clock;
//!   every other one is removed.
//!
//! Nothing else is touched: no other name, no subfolder of a program folder, no other folder of
//! `install\`, never the state root. A build folder that is or holds a junction or another reparse
//! point stays; while `install\` or `install\builds\` is one, is no folder or cannot be read, no
//! build is set aside and no entry dropped; a program folder that is one, or no folder, is not
//! read. So does an item a running process's image is or lies below, an item whose removal fails,
//! and every item while the running processes cannot be read. Each is noted, and none fails the
//! update: only a write of the journal does (then `install resume` ends it). The step is
//! journalled once every other step of an update is done and no automatic rollback began
//! ([`due`]), so an update refused, interrupted or rolled back removes nothing; `resume` runs it
//! again from the disk; `undo` reverses nothing of it.

use super::deploy::StepEnd;
use super::files;
use super::host::{Host, RunningImage};
use super::journal::{self, Journal, Operation, PlannedStep, Previous, StepKind, StepState};
use super::manifest::Half;
use super::state::{self, InstallState, KindLocation, OperationKind, Paths, StateProblem};
use crate::codes::InstallCaveat;
use actingcommand_contract::outcome::{Detail, IoOp, LIST_MAX_ITEMS, Outcome, OutcomeEnvelope};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// How many kept builds an update keeps, those listed last; the live build and its rollback
/// targets are kept beside them. A constant of the contract, not a configuration key.
pub(crate) const KEEP_BUILDS: usize = 10;
/// How many operations' renamed program files an update keeps, ordinarily: its own and those of
/// the newest operation before it that left any (and, whatever the clock, those of every
/// operation not before it and of the operation that installed the live build).
pub(crate) const KEEP_OPERATIONS: usize = 2;

/// The markers of the renamed program files the step removes, each followed by `<ms>`.
const RENAMED_MARKERS: [&str; 2] = [".old-", ".rolledback-"];
/// The marker of a build folder the step set aside, `<commit>.pruning-<ms>`, before it removes it.
pub(crate) const SET_ASIDE: &str = ".pruning-";
/// The longest `<ms>` of a name the step reads, in digits.
const STAMP_DIGITS: usize = 20;
/// Why the step left an item, in its evidence: a running process's image is it or lies below it;
/// its removal or a read it needed failed; it is or holds a junction or another reparse point.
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
    let pruned = prune(
        operation.host(),
        &paths,
        operation.journal(),
        operation.ms(),
    );
    Ok(StepEnd::Done(Some(pruned.evidence())))
}

/// The caveats the step `prune` of `journal` recorded, `note` links of the operation's result:
/// read from its evidence, so that an operation resumed after the step answers them as the run
/// that took it does. The evidence lists at most [`LIST_MAX_ITEMS`] items each, so there are at
/// most as many notes of items left.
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
        let note = super::caveat(command, InstallCaveat::BuildFolderMissing);
        let note = match evidence["builds_unlisted_total"].as_u64() {
            Some(total) => note.count(total),
            None => note.count(unlisted.len()),
        };
        notes.push(note.names(unlisted));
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
    /// The builds set aside and taken off the listing.
    builds_removed: Vec<String>,
    /// Entries of the listing whose folder was gone, dropped from it.
    builds_unlisted: Vec<String>,
    /// The folders set aside that were removed, this run's and an earlier run's.
    folders_removed: Vec<String>,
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

    /// The step's evidence; each list holds at most [`LIST_MAX_ITEMS`] items, with `<list>_total`
    /// their number when there are more (as the contract crate keeps an outcome's list).
    fn evidence(&self) -> Value {
        let mut evidence = Map::new();
        evidence.insert("keep_builds".to_owned(), json!(KEEP_BUILDS));
        evidence.insert("keep_operations".to_owned(), json!(KEEP_OPERATIONS));
        evidence.insert("protected".to_owned(), json!(self.protected));
        put_list(&mut evidence, "builds_removed", &self.builds_removed);
        put_list(&mut evidence, "builds_unlisted", &self.builds_unlisted);
        put_list(&mut evidence, "folders_removed", &self.folders_removed);
        put_list(&mut evidence, "files_removed", &self.files_removed);
        put_list(&mut evidence, "left", &self.left);
        evidence.insert(
            "unprobed".to_owned(),
            self.unprobed.as_ref().map_or(
                Value::Null,
                |(failure, count)| json!({"count": count, "failure": envelope(failure)}),
            ),
        );
        Value::Object(evidence)
    }
}

/// `items` under `key`: the first [`LIST_MAX_ITEMS`], and under `<key>_total` their number when
/// there are more.
fn put_list<T: Serialize>(evidence: &mut Map<String, Value>, key: &str, items: &[T]) {
    let kept = &items[..items.len().min(LIST_MAX_ITEMS)];
    evidence.insert(key.to_owned(), json!(kept));
    if items.len() > LIST_MAX_ITEMS {
        evidence.insert(format!("{key}_total"), json!(items.len()));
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

/// The step's work on the root `paths` for the operation `journal` of the milliseconds `own`
/// (module documentation): what it would remove is found first, the running processes are read
/// once when there is any, then the builds beyond the limit are set aside, the listing is written,
/// and the folders set aside and the renamed program files are removed.
fn prune(host: &dyn Host, paths: &Paths, journal: &Journal, own: u64) -> Pruned {
    let mut pruned = Pruned::default();
    let state = match state::load_state(paths) {
        Ok(state) => Some(state),
        Err(StateProblem::Missing) => None,
        Err(StateProblem::Invalid(cause)) => {
            pruned.leave(&paths.state(), FAILED, None, Some(&cause));
            None
        }
    };
    // The operation that installed the live build: its files stay whatever the clock.
    let live = state
        .as_ref()
        .and_then(|state| state.live.as_ref())
        .and_then(|live| live.operation_id.as_deref())
        .and_then(journal::operation_ms);
    let (beyond, earlier) = match &state {
        Some(state) if builds_readable(paths, &mut pruned) => {
            pruned.protected = protected(host, paths, journal, state);
            let beyond = beyond_limit(paths, state, &mut pruned);
            (beyond, set_aside_earlier(paths, &mut pruned))
        }
        _ => (Vec::new(), Vec::new()),
    };
    let renamed = renamed_beyond(paths, own, live, &mut pruned);
    let pending = beyond.len() + earlier.len() + renamed.len();
    let images = if pending == 0 {
        Ok(Vec::new())
    } else {
        host.processes_under(&paths.root)
    };
    let moved = match &images {
        Ok(images) => set_aside_builds(paths, own, &beyond, images, &mut pruned),
        Err(_) => Vec::new(),
    };
    if let Some(state) = state {
        record_listing(paths, state, &mut pruned);
    }
    match images {
        Ok(images) => {
            for (commit, folder) in &moved {
                remove_set_aside(folder, commit, &mut pruned);
            }
            for (commit, folder) in &earlier {
                if free(folder, commit, &images, &mut pruned) {
                    remove_set_aside(folder, commit, &mut pruned);
                }
            }
            remove_files(&renamed, &images, &mut pruned);
        }
        Err(failure) => pruned.unprobed = Some((failure, pending)),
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

/// Whether `install\` and `install\builds\` are folders, not reparse points (or are absent), so
/// that a build's folder is read where the listing names it. One that is a reparse point, no
/// folder or cannot be read is left noted, and then no build is set aside and no entry dropped.
fn builds_readable(paths: &Paths, pruned: &mut Pruned) -> bool {
    for base in [paths.install(), paths.builds()] {
        match fs::symlink_metadata(&base) {
            Ok(metadata) if is_reparse_point(&metadata) => {
                pruned.leave(&base, LINKED, None, None);
                return false;
            }
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                pruned.leave(&base, FAILED, None, Some(&not_a_folder(&base)));
                return false;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
            Err(error) => {
                let failure = files::os_failure(&base, &error, IoOp::Metadata);
                pruned.leave(&base, FAILED, None, Some(&failure));
                return false;
            }
        }
    }
    true
}

/// The listing aligned with the folders (an entry whose folder is gone recorded as unlisted, one
/// whose name holds no folder left noted), and the builds beyond the limit: newest first by the
/// listing's order (an entry is appended when its build is kept), the [`KEEP_BUILDS`] listed last
/// and the protected ones kept. An entry whose commit is not 40 lowercase hex digits is left as it
/// is.
fn beyond_limit(paths: &Paths, state: &InstallState, pruned: &mut Pruned) -> Vec<String> {
    let mut present = Vec::new();
    for build in &state.builds {
        if !files::is_commit(&build.commit) {
            continue;
        }
        let folder = paths.build(&build.commit);
        match fs::symlink_metadata(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !pruned.builds_unlisted.contains(&build.commit) {
                    pruned.builds_unlisted.push(build.commit.clone());
                }
            }
            Ok(metadata) if !metadata.is_dir() && !is_reparse_point(&metadata) => {
                let failure = not_a_folder(&folder);
                pruned.leave(&folder, FAILED, Some(build.commit.as_str()), Some(&failure));
            }
            _ => present.push(build.commit.as_str()),
        }
    }
    let mut ranked = BTreeSet::new();
    let mut beyond = Vec::new();
    for commit in present.into_iter().rev() {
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

/// The folders an earlier run of the step set aside and did not remove, each with its build:
/// `<commit>.pruning-<ms>` directly in `install\builds\` (a commit of 40 lowercase hex digits,
/// `<ms>` decimal digits alone). Such a name that is a reparse point or no folder is left noted,
/// as is `install\builds\` when it cannot be listed.
fn set_aside_earlier(paths: &Paths, pruned: &mut Pruned) -> Vec<(String, PathBuf)> {
    let builds = paths.builds();
    let entries = match fs::read_dir(&builds) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            let failure = files::os_failure(&builds, &error, IoOp::ReadDir);
            pruned.leave(&builds, FAILED, None, Some(&failure));
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let failure = files::os_failure(&builds, &error, IoOp::ReadDir);
                pruned.leave(&builds, FAILED, None, Some(&failure));
                break;
            }
        };
        let Some(commit) = entry.file_name().to_str().and_then(set_aside_commit) else {
            continue;
        };
        let path = entry.path();
        match fs::symlink_metadata(&path) {
            Ok(metadata) if is_reparse_point(&metadata) => {
                pruned.leave(&path, LINKED, Some(commit.as_str()), None);
            }
            Ok(metadata) if metadata.is_dir() => found.push((commit, path)),
            Ok(_) => {
                let failure = not_a_folder(&path);
                pruned.leave(&path, FAILED, Some(commit.as_str()), Some(&failure));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                let failure = files::os_failure(&path, &error, IoOp::Metadata);
                pruned.leave(&path, FAILED, Some(commit.as_str()), Some(&failure));
            }
        }
    }
    found
}

/// The commit of a set-aside build folder's name `<commit>.pruning-<ms>`; `None` for any other
/// name.
fn set_aside_commit(name: &str) -> Option<String> {
    let (commit, stamp) = name.split_once(SET_ASIDE)?;
    (files::is_commit(commit) && is_stamp(stamp)).then(|| commit.to_owned())
}

/// Whether `digits` is a `<ms>` the step reads: decimal digits alone, at most [`STAMP_DIGITS`].
fn is_stamp(digits: &str) -> bool {
    !digits.is_empty()
        && digits.len() <= STAMP_DIGITS
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// The renamed program files to remove: every plain file (no reparse point) directly in
/// `runtime\` and `tools\` named `<file>.old-<ms>` or `<file>.rolledback-<ms>`, by the operation
/// it belongs to, but those of the operation of `own` and of every operation not before it, of
/// the operation of `live` (that installed the live build) and of the newest operation before
/// `own` that left any. A program folder that is a reparse point or no folder is not read; that,
/// operations that cannot be listed, and a program folder that cannot be read are left noted, and
/// their files stay.
fn renamed_beyond(paths: &Paths, own: u64, live: Option<u64>, pruned: &mut Pruned) -> Vec<PathBuf> {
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
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if is_reparse_point(&metadata) => {
                pruned.leave(&folder, LINKED, None, None);
                continue;
            }
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                pruned.leave(&folder, FAILED, None, Some(&not_a_folder(&folder)));
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                let failure = files::os_failure(&folder, &error, IoOp::Metadata);
                pruned.leave(&folder, FAILED, None, Some(&failure));
                continue;
            }
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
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
                .find(|&&ms| ms <= stamp)
                .copied()
                .unwrap_or(stamp);
            renamed.push((owner, path));
        }
    }
    // Of the operations before this one, the newest that left any keep theirs.
    let earlier = renamed
        .iter()
        .map(|&(owner, _)| owner)
        .filter(|&owner| owner < own)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .take(KEEP_OPERATIONS - 1)
        .collect::<BTreeSet<_>>();
    renamed
        .into_iter()
        .filter(|&(owner, _)| owner < own && Some(owner) != live && !earlier.contains(&owner))
        .map(|(_, path)| path)
        .collect()
}

/// The `<ms>` of a renamed program file's name, `<file>.old-<ms>` or `<file>.rolledback-<ms>`
/// (`<file>` not empty, `<ms>` decimal digits alone); `None` for any other name.
fn stamp_of(name: &str) -> Option<u64> {
    RENAMED_MARKERS.iter().find_map(|marker| {
        let at = name.rfind(marker)?;
        let digits = &name[at + marker.len()..];
        if at == 0 || !is_stamp(digits) {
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

/// The failure of reading `path` as a folder when it is none: the OS's kind `not_a_directory`.
fn not_a_folder(path: &Path) -> Outcome {
    files::os_failure(
        path,
        &io::Error::from(io::ErrorKind::NotADirectory),
        IoOp::Metadata,
    )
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

/// Whether the image `image`, a path as the process probe names it, lies below `folder`.
fn lies_below(image: &str, folder: &Path) -> bool {
    let prefix = format!(
        "{}\\",
        files::plain(folder).trim_end_matches('\\').to_lowercase()
    );
    image.to_lowercase().starts_with(&prefix)
}

/// Whether the folder `folder` of the build `commit` may be set aside or removed: no running image
/// lies below it, and it is and holds no reparse point; else it is left noted.
fn free(folder: &Path, commit: &str, images: &[RunningImage], pruned: &mut Pruned) -> bool {
    if images.iter().any(|image| lies_below(&image.path, folder)) {
        pruned.leave(folder, HELD, Some(commit), None);
        return false;
    }
    match reparse_point_in(folder) {
        Ok(None) => true,
        Ok(Some(link)) => {
            pruned.leave(&link, LINKED, Some(commit), None);
            false
        }
        Err(failure) => {
            pruned.leave(folder, FAILED, Some(commit), Some(&failure));
            false
        }
    }
}

/// Sets aside the folder of each build of `beyond` that is [`free`]: renamed
/// `<commit>.pruning-<ms>`, `<ms>` the first free one from the operation's `ms`, the build counted
/// removed (its entry goes with [`record_listing`]); each folder set aside, with its build. A
/// rename that fails is left noted, the folder and its entry as they were.
fn set_aside_builds(
    paths: &Paths,
    ms: u64,
    beyond: &[String],
    images: &[RunningImage],
    pruned: &mut Pruned,
) -> Vec<(String, PathBuf)> {
    let mut moved = Vec::new();
    for commit in beyond {
        let folder = paths.build(commit);
        if !free(&folder, commit, images, pruned) {
            continue;
        }
        match set_aside(&folder, ms) {
            Ok(aside) => {
                pruned.builds_removed.push(commit.clone());
                moved.push((commit.clone(), aside));
            }
            Err(failure) => pruned.leave(&folder, FAILED, Some(commit.as_str()), Some(&failure)),
        }
    }
    moved
}

/// `folder` renamed `<name>.pruning-<ms>`, `<ms>` the first from `ms` that names nothing yet.
fn set_aside(folder: &Path, ms: u64) -> Result<PathBuf, Outcome> {
    let mut ms = ms;
    loop {
        let aside = files::with_suffix(folder, &format!("{SET_ASIDE}{ms}"));
        match fs::symlink_metadata(&aside) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                files::rename(folder, &aside)?;
                return Ok(aside);
            }
            Ok(_) => ms += 1,
            Err(error) => return Err(files::os_failure(&aside, &error, IoOp::Metadata)),
        }
    }
}

/// Removes the folder `folder` set aside for the build `commit`; one that is not wholly removed
/// stays under its name, noted, for the next run.
fn remove_set_aside(folder: &Path, commit: &str, pruned: &mut Pruned) {
    match fs::remove_dir_all(folder) {
        Ok(()) => pruned.folders_removed.push(files::plain(folder)),
        Err(_) if gone(folder) => pruned.folders_removed.push(files::plain(folder)),
        Err(error) => {
            let failure = files::os_failure(folder, &error, IoOp::Remove);
            pruned.leave(folder, FAILED, Some(commit), Some(&failure));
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

/// `state.json` without the entries of the builds set aside and of those whose folder was gone. A
/// write that fails is left noted; the entries then stay, none counts as dropped, and the next
/// update drops those of the builds set aside, whose folder is gone from its name.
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
