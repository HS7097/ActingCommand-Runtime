// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E3 (`contracts/install-cli.md`, "Changing one external runner";
//! `contracts/external-runner-declaration.md`): what the rescue rows `external-runner add`,
//! `external-runner remove <runner>` and `external-runner update <runner>` make of a
//! configuration: the same document with one entry of `external_runners` added, taken out or
//! replaced, every other value and the members' order as they were. How the root's own file is then
//! put in place and in effect is `crate::rescue`'s and `super::runner_change`'s; a candidate that is
//! not swapped in (`--config <file>`) is written here ([`write_candidate`]).
//!
//! - **What is asked** ([`Asked`]). `add` takes a declaration with its folders and, with `--id`,
//!   another identifier than the declaration's own; `update` the same, or neither: then the entry's
//!   own list of files stays and only their digests are computed again (`file_list` `kept`), a file
//!   without a written digest still without one. Folders without a declaration say nothing (the
//!   configuration keeps no folder's name) and are refused.
//! - **The entry's digest** ([`entry_sha256`]): the SHA-256 of the entry's canonical JSON, its
//!   program, files, arguments, limits and device access all in it. `--plan` answers it and writes
//!   nothing; an `add` and an `update` that changes the entry carry it back as `--expect`, so that
//!   what is registered is what was looked at. `remove` takes none.
//! - **What a removal leaves.** Only the entry goes. The folder the Runtime keeps for the runner's
//!   process stays and is named (`work_dir`), and so are the installed packages whose external
//!   steps name the runner (`named_by`, for a person; it refuses nothing).

use super::external_runner;
use super::files;
use super::host::Host;
use super::instance_add;
use super::runner_declaration::{self, Folders};
use crate::cli_line::{self, Exit};
use crate::codes::{ArgumentProblem, ConfigInEffect, InstallLocation, InstallRefusal};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Outcome, RawSource};
use actingcommand_contract::{BundleIndex, STANDARD_PACK_BUNDLE_FILE, canonical};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::devices;
use actingcommand_runtime_config::{EXTERNAL_RUNNERS, ExternalRunner};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The three rows.
pub(crate) const ADD_ROW: &str = "external-runner add";
pub(crate) const REMOVE_ROW: &str = "external-runner remove";
pub(crate) const UPDATE_ROW: &str = "external-runner update";
/// The rows' parameters, but the declaration's folders (`runner_declaration::DIR`) and the
/// candidate (`external_runner::CONFIG`).
const RUNNER: &str = "runner";
const NEW_ID: &str = "id";
const DECLARATION: &str = "declaration";
const PLAN: &str = "plan";
const EXPECT: &str = "expect";
const EXPECT_FLAG: &str = "--expect";
/// The key that names the standard-pack root.
const PACKS_ROOT: &str = "standard_packs.root";
/// The folder of the state root's private folder that holds each runner's working folder, as the
/// runtime host makes it (`crates/runtime-host/src/host/external_step.rs`).
const WORK_FOLDER: &str = "external-runners";

/// What one of the rows does to the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Add,
    Remove,
    Update,
}

impl Action {
    /// The action of the row `name`; `None` for any other row.
    pub(crate) fn of(name: &str) -> Option<Self> {
        match name {
            ADD_ROW => Some(Self::Add),
            REMOVE_ROW => Some(Self::Remove),
            UPDATE_ROW => Some(Self::Update),
            _ => None,
        }
    }

    /// The command of the row's outcomes.
    pub(crate) const fn location(self) -> InstallLocation {
        match self {
            Self::Add => InstallLocation::ExternalRunnerAdd,
            Self::Remove => InstallLocation::ExternalRunnerRemove,
            Self::Update => InstallLocation::ExternalRunnerUpdate,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Remove => "remove",
            Self::Update => "update",
        }
    }
}

/// What the caller asked for.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    pub(crate) action: Action,
    /// The runner removed or updated, or the identifier an added one takes (`--id`).
    runner: Option<String>,
    declaration: Option<PathBuf>,
    folders: Folders,
    pub(crate) plan: bool,
    /// `--expect`, as `sha256:<lowercase hex>`.
    expect: Option<String>,
}

impl Asked {
    /// The parameters of the row of `action`; what does not hold together is
    /// `actingctl_usage_invalid` naming the word at fault.
    pub(crate) fn of(action: Action, params: Params<'_>) -> Result<Self, Outcome> {
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let refused = |argument: &str, problem: ArgumentProblem| {
            Err(cli_line::usage_invalid(Some(argument), problem))
        };
        let plan = params.get(PLAN).and_then(Value::as_bool).unwrap_or(false);
        let mut asked = Self {
            action,
            runner: None,
            declaration: None,
            folders: Folders::default(),
            plan,
            expect: None,
        };
        match action {
            Action::Add => {
                asked.runner = text(NEW_ID).map(str::to_owned);
                if asked
                    .runner
                    .as_deref()
                    .is_some_and(|id| !actingcommand_contract::external_runner_id_valid(id))
                {
                    return refused("--id", ArgumentProblem::NotRecognised);
                }
            }
            Action::Remove | Action::Update => {
                asked.runner = Some(instance_add::required_text(params, RUNNER, "<runner>")?);
            }
        }
        if action == Action::Remove {
            return Ok(asked);
        }
        asked.declaration = text(DECLARATION).map(PathBuf::from);
        asked.folders = Folders::of(params)?;
        match (&asked.declaration, asked.folders.is_empty()) {
            (None, true) if action == Action::Update => {}
            (None, _) => return refused("--declaration", ArgumentProblem::Required),
            (Some(_), true) => return refused("--dir", ArgumentProblem::Required),
            (Some(_), false) => {}
        }
        if let Some(expect) = text(EXPECT) {
            if plan {
                return refused(EXPECT_FLAG, ArgumentProblem::Conflicting);
            }
            let digest = expect
                .strip_prefix("sha256:")
                .unwrap_or(expect)
                .to_ascii_lowercase();
            if !files::is_sha256_hex(&digest) {
                return refused(EXPECT_FLAG, ArgumentProblem::NotRecognised);
            }
            asked.expect = Some(format!("sha256:{digest}"));
        }
        Ok(asked)
    }

    /// Whether `composed` is what the caller looked at: a change of the entry needs `--expect`
    /// (`actingctl_usage_invalid`, `required`), the digest of the entry as it was composed now, else
    /// `runner_entry_changed` with both. A removal, and an update that changes nothing, need none.
    pub(crate) fn expects(&self, composed: &Composed) -> Result<(), Outcome> {
        let Some(actual) = composed
            .entry_sha256
            .as_ref()
            .filter(|_| composed.bytes.is_some())
        else {
            return Ok(());
        };
        match &self.expect {
            None => Err(cli_line::usage_invalid(
                Some(EXPECT_FLAG),
                ArgumentProblem::Required,
            )),
            Some(expected) if expected == actual => Ok(()),
            Some(expected) => Err(super::refusal(
                self.action.location(),
                InstallRefusal::RunnerEntryChanged,
            )
            .external_runner(composed.runner.clone())
            .expected_sha256(expected.clone())
            .actual_sha256(actual.clone())),
        }
    }
}

/// The configuration with the change made.
pub(crate) struct Composed {
    pub(crate) runner: String,
    /// The digest of the entry as the change leaves it; none for a removal.
    pub(crate) entry_sha256: Option<String>,
    /// The digest of the entry before the change; none when there was none.
    replaced_entry_sha256: Option<String>,
    /// The new document; none when the change leaves the entry as it was.
    pub(crate) bytes: Option<Vec<u8>>,
    /// What an answer says of the change (`--plan`'s answer and the finished command's).
    pub(crate) members: Map<String, Value>,
    action: Action,
}

impl Composed {
    /// What `--plan`'s answer adds: that it is one, and whether the change would leave the entry as
    /// it is.
    pub(crate) fn planned(&self) -> Map<String, Value> {
        cli_line::members(
            json!({"plan": true, "unchanged": self.bytes.is_none()}),
            PLAN,
        )
    }

    /// What the journal records of the change (its input `external_runner`).
    pub(crate) fn record(&self) -> Value {
        json!({
            "action": self.action.as_str(),
            "runner": self.runner,
            "entry_sha256": self.entry_sha256,
            "replaced_entry_sha256": self.replaced_entry_sha256,
        })
    }
}

/// The digest of an entry of `external_runners` (`sha256:<hex>`): the SHA-256 of its canonical JSON
/// (members in order of their names, no space, `actingcommand_contract::canonical`), so that it is
/// the same however the file writes the entry.
pub(crate) fn entry_sha256(entry: &Value) -> Result<String, Outcome> {
    let mut bytes = Vec::new();
    canonical::canonical_value_of(entry)
        .and_then(|value| value.write(&mut bytes))
        .map_err(|error| {
            Outcome::new(ContractCode::ForeignDataError)
                .raw_source(RawSource::Json)
                .raw_text(error.to_string())
        })?;
    Ok(format!("sha256:{}", files::sha256_bytes(&bytes)))
}

/// An entry as the change leaves it.
struct NewEntry {
    entry: Value,
    bytes: u64,
    /// `listed` by the declaration, or `kept` as the configuration had it.
    file_list: &'static str,
    /// What the declaration said beside the entry, for a person.
    told: Map<String, Value>,
}

/// Makes the change `asked` asks for in the configuration whose file is `path` and whose bytes are
/// `live` (whether it is the root's own or a candidate). Refused before anything is written:
/// `config_unreadable` for a file a start would not read this section of, `runner_exists`,
/// `runner_not_registered`, and what the declaration's reading refuses.
pub(crate) fn compose(asked: &Asked, path: &Path, live: &[u8]) -> Result<Composed, Outcome> {
    let command = asked.action.location();
    let (mut document, runners) = external_runner::decode(path, live, command)?;
    let new = match &asked.declaration {
        Some(declaration) => Some(declared(command, declaration, &asked.folders)?),
        None => None,
    };
    let runner = asked
        .runner
        .clone()
        .or_else(|| new.as_ref().map(|(declared_id, _)| declared_id.clone()))
        .unwrap_or_default();
    let before = document
        .get(EXTERNAL_RUNNERS)
        .and_then(|section| section.get(&runner))
        .cloned();
    match (asked.action, &before) {
        (Action::Add, Some(_)) => {
            return Err(super::refusal(command, InstallRefusal::RunnerExists)
                .path(path)
                .external_runner(runner));
        }
        (Action::Remove | Action::Update, None) => {
            return Err(external_runner::not_registered(command, path, &runner));
        }
        _ => {}
    }
    let new = match (asked.action, new, &before) {
        (Action::Remove, ..) => None,
        (_, Some((_, new)), _) => Some(new),
        (_, None, Some(entry)) => Some(recomputed(command, entry)?),
        (_, None, None) => None,
    };

    let mut members = Map::new();
    members.insert("action".to_owned(), json!(asked.action.as_str()));
    members.insert(RUNNER.to_owned(), json!(runner));
    let entry_sha256 = new
        .as_ref()
        .map(|new| self::entry_sha256(&new.entry))
        .transpose()?;
    let replaced_entry_sha256 = before.as_ref().map(self::entry_sha256).transpose()?;
    members.insert("entry_sha256".to_owned(), json!(entry_sha256));
    if asked.action != Action::Add {
        members.insert(
            "replaced_entry_sha256".to_owned(),
            json!(replaced_entry_sha256),
        );
    }
    let changed = entry_sha256 != replaced_entry_sha256;
    if asked.action == Action::Remove {
        members.extend(left_behind(&document, path, &runner));
    }
    put(&mut document, path, command, &runner, new.as_ref())?;
    if let Some(new) = new {
        let read = external_runner::sections(&document, path, command)?;
        if let Some(read) = read.get(&runner) {
            members.extend(entry_members(read, &new));
        }
        if let Some(before) = runners
            .get(&runner)
            .filter(|_| asked.action == Action::Update)
        {
            members.insert("changes".to_owned(), changes(before, read.get(&runner)));
        }
        members.extend(new.told);
    }
    let bytes = if changed {
        let crlf = live.windows(2).any(|pair| pair == b"\r\n");
        Some(instance_add::encoded(&document, crlf)?)
    } else {
        None
    };
    Ok(Composed {
        runner,
        entry_sha256,
        replaced_entry_sha256,
        bytes,
        members,
        action: asked.action,
    })
}

/// The entry the declaration at `path` registers from `folders`, with its own identifier.
fn declared(
    command: InstallLocation,
    path: &Path,
    folders: &Folders,
) -> Result<(String, NewEntry), Outcome> {
    let expanded = runner_declaration::expand(command, path, folders)?;
    let mut told = Map::new();
    told.insert("declared_id".to_owned(), json!(expanded.declared_id));
    if !expanded.exclude_unmatched.is_empty() {
        told.insert(
            "exclude_unmatched".to_owned(),
            json!(expanded.exclude_unmatched),
        );
    }
    if !expanded.passed_over.is_empty() {
        told.insert("passed_over".to_owned(), Value::Array(expanded.passed_over));
    }
    Ok((
        expanded.declared_id,
        NewEntry {
            entry: expanded.entry,
            bytes: expanded.bytes,
            file_list: "listed",
            told,
        },
    ))
}

/// `entry` with each digest it writes computed again from the file as it is now, its list of files
/// and everything else as they were; a file that is not there is `runner_file_unmatched` naming it.
fn recomputed(command: InstallLocation, entry: &Value) -> Result<NewEntry, Outcome> {
    let mut entry = entry.clone();
    let mut bytes = 0_u64;
    let mut again = |holder: &mut Value, path_member: &str| -> Result<(), Outcome> {
        let path = PathBuf::from(
            holder
                .get(path_member)
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        if !path.is_file() {
            return Err(super::refusal(command, InstallRefusal::RunnerFileUnmatched).path(path));
        }
        let (sha256, size) = runner_declaration::measure(&path, holder.get("sha256").is_some())?;
        bytes += size;
        if let Some(sha256) = sha256 {
            holder["sha256"] = Value::String(sha256);
        }
        Ok(())
    };
    again(&mut entry, "program")?;
    for file in entry
        .get_mut("files")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        again(file, "path")?;
    }
    Ok(NewEntry {
        entry,
        bytes,
        file_list: "kept",
        told: Map::new(),
    })
}

/// Puts `new` as the entry `runner` of `document`'s section, which is made when the file has none,
/// or takes the entry out; every other member stays where it is.
fn put(
    document: &mut Value,
    path: &Path,
    command: InstallLocation,
    runner: &str,
    new: Option<&NewEntry>,
) -> Result<(), Outcome> {
    let unreadable = || super::refusal(command, InstallRefusal::ConfigUnreadable).path(path);
    let members = document.as_object_mut().ok_or_else(unreadable)?;
    if members.get(EXTERNAL_RUNNERS).is_none_or(Value::is_null) {
        members.insert(EXTERNAL_RUNNERS.to_owned(), json!({}));
    }
    let section = members
        .get_mut(EXTERNAL_RUNNERS)
        .and_then(Value::as_object_mut)
        .ok_or_else(unreadable)?;
    match new {
        Some(new) => {
            section.insert(runner.to_owned(), new.entry.clone());
        }
        None => {
            section.shift_remove(runner);
        }
    }
    Ok(())
}

/// What an answer says of the entry as the change leaves it.
fn entry_members(runner: &ExternalRunner, new: &NewEntry) -> Map<String, Value> {
    let mut members = cli_line::members(
        json!({
            "program": runner.program.path.to_string_lossy(),
            "program_sha256_written": runner.program.sha256.is_some(),
            "args": runner.args,
            "files": runner.files.len(),
            "files_sha256_written": runner
                .files
                .iter()
                .filter(|file| file.sha256.is_some())
                .count(),
            "bytes": new.bytes,
            "file_list": new.file_list,
            "device_access": runner.device_access.as_str(),
            "max_ms": runner.max_ms,
        }),
        "entry",
    );
    members.extend(external_runner::shown(runner));
    members
}

/// The files an update changes, by path: those whose digest differs (one written or left out where
/// it was not among them), those the entry gains and those it loses, the program among each.
fn changes(before: &ExternalRunner, after: Option<&ExternalRunner>) -> Value {
    let paths = |runner: &ExternalRunner| {
        std::iter::once(&runner.program)
            .chain(&runner.files)
            .map(|file| {
                (
                    file.path.to_string_lossy().into_owned(),
                    file.sha256.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let before = paths(before);
    let after = after.map(paths).unwrap_or_default();
    let missing = |from: &[(String, Option<String>)], of: &[(String, Option<String>)]| {
        of.iter()
            .filter(|(path, _)| !from.iter().any(|(other, _)| other == path))
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>()
    };
    let changed = after
        .iter()
        .filter(|(path, sha256)| {
            before
                .iter()
                .any(|(other, was)| other == path && was != sha256)
        })
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    json!({
        "changed": changed,
        "added": missing(&before, &after),
        "removed": missing(&after, &before),
    })
}

/// What a removal leaves (module documentation): the runner's working folder below the state root
/// `document` names, and the installed packages that name the runner.
fn left_behind(document: &Value, path: &Path, runner: &str) -> Map<String, Value> {
    let mut members = Map::new();
    let work_dir = document
        .get(super::plan::STATE_ROOT_MEMBER)
        .and_then(Value::as_str)
        .map(|state_root| {
            let folder = devices::private_folder(Path::new(state_root))
                .join(WORK_FOLDER)
                .join(runner);
            json!({"path": files::plain(&folder), "exists": folder.is_dir()})
        });
    members.insert("work_dir".to_owned(), json!(work_dir));
    members.insert("named_by".to_owned(), named_by(document, path, runner));
    members
}

/// The packages of the game roots below the standard-pack root `document` names (a relative one
/// against the folder of its file `path`) with an external step of `runner`: `packages`, each
/// `{game, package_id}`, and `unread`, the files that would say so and could not be read.
fn named_by(document: &Value, path: &Path, runner: &str) -> Value {
    let mut packages = Vec::new();
    let mut unread = Vec::new();
    let root = actingcommand_runtime_config::member(document, PACKS_ROOT)
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .map(|root| path.parent().unwrap_or(Path::new("")).join(root));
    let mut games = Vec::new();
    if let Some(root) = root.filter(|root| root.exists()) {
        match std::fs::read_dir(&root) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => games.push(entry.path()),
                        Err(_) => unread.push(files::plain(&root)),
                    }
                }
            }
            Err(_) => unread.push(files::plain(&root)),
        }
    }
    games.sort();
    for game in games {
        let bundle = game.join(STANDARD_PACK_BUNDLE_FILE);
        if !bundle.is_file() {
            continue;
        }
        let Ok(index) = files::read_json::<BundleIndex>(&bundle) else {
            unread.push(files::plain(&bundle));
            continue;
        };
        for pack in &index.packs {
            let folder = files::join_relative(&game, &pack.path);
            let Ok(listed) = files::list_files(&folder) else {
                unread.push(files::plain(&folder));
                continue;
            };
            let mut names = false;
            for file in listed.iter().filter(|file| file.ends_with(".json")) {
                let file = files::join_relative(&folder, file);
                match files::read_json::<Value>(&file) {
                    Ok(document) => names |= names_runner(&document, runner),
                    Err(_) => unread.push(files::plain(&file)),
                }
            }
            if names {
                packages.push(json!({"game": index.game, "package_id": pack.package_id}));
            }
        }
    }
    json!({"packages": packages, "unread": unread})
}

/// Whether `document`, a file of a package, holds an external step of `runner`: an object whose
/// member `external` names it (`contracts/linear-steps.md`, "External steps").
fn names_runner(document: &Value, runner: &str) -> bool {
    match document {
        Value::Object(members) => {
            members
                .get("external")
                .and_then(|external| external.get("runner"))
                .and_then(Value::as_str)
                == Some(runner)
                || members.values().any(|value| names_runner(value, runner))
        }
        Value::Array(items) => items.iter().any(|item| names_runner(item, runner)),
        _ => false,
    }
}

/// The row of `action` against the candidate configuration `file`, which no Runtime reads and no
/// operation journals: with `--plan` only what the change would be; else the file replaced whole,
/// the one before kept beside it (`backup`). `own`, the located root's own configuration, is no
/// candidate: `--config` naming it is refused `unusable`, since that file is changed under the
/// writer lock and with its Runtime, by the row without the option.
pub(crate) fn against_candidate(
    host: &dyn Host,
    own: Option<&Path>,
    action: Action,
    params: Params<'_>,
    file: &Path,
) -> Exit {
    let command = action.location();
    let run = || -> Result<Exit, Outcome> {
        let asked = Asked::of(action, params)?;
        if own.is_some_and(|own| same_file(own, file)) {
            return Err(super::unusable("--config"));
        }
        let live = files::read_all(file).map_err(|cause| {
            super::refusal(command, InstallRefusal::ConfigUnreadable)
                .path(file)
                .caused_by(cause)
        })?;
        let mut composed = compose(&asked, file, &live)?;
        let mut members = std::mem::take(&mut composed.members);
        let mut in_place = files::sha256_bytes(&live);
        let mut written = false;
        if asked.plan {
            members.extend(composed.planned());
        } else if let Some(bytes) = &composed.bytes {
            asked.expects(&composed)?;
            let backup = write_candidate(host, command, file, &live, bytes)?;
            members.insert("backup".to_owned(), json!(backup));
            in_place = files::sha256_bytes(bytes);
            written = true;
        } else {
            members.insert("unchanged".to_owned(), Value::Bool(true));
        }
        members.insert(
            external_runner::CONFIG.to_owned(),
            external_runner::file_member(
                file,
                &format!("sha256:{in_place}"),
                ConfigInEffect::NotApplicable,
            ),
        );
        let done = super::done(command)
            .path(file)
            .external_runner(composed.runner)
            .installation_changed(written);
        Ok(cli_line::success(members, &done))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Whether the two paths lead to one file.
fn same_file(left: &Path, right: &Path) -> bool {
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Writes `bytes` over the candidate `file`, which held `live`: that version kept as
/// `<file>.prev-<ms>`, the new one written whole beside it and renamed over it in one step, so that
/// the path never goes without a file. A file another hand changed since it was read is
/// `config_base_changed`, left as it is. The kept copy's path.
fn write_candidate(
    host: &dyn Host,
    command: InstallLocation,
    file: &Path,
    live: &[u8],
    bytes: &[u8],
) -> Result<String, Outcome> {
    let unchanged = || -> Result<(), Outcome> {
        if files::read_all(file)? == live {
            Ok(())
        } else {
            Err(super::refusal(command, InstallRefusal::ConfigBaseChanged).path(file))
        }
    };
    unchanged()?;
    let mut ms = host.now_unix_ms();
    let kept = loop {
        let kept = files::with_suffix(file, &format!(".prev-{ms}"));
        if files::create_new(&kept, live)? {
            break kept;
        }
        ms += 1;
    };
    let part = loop {
        let part = files::with_suffix(file, &format!(".new-{ms}.part"));
        if files::create_new(&part, bytes)? {
            break part;
        }
        ms += 1;
    };
    unchanged()?;
    files::rename(&part, file)?;
    Ok(files::plain(&kept))
}
