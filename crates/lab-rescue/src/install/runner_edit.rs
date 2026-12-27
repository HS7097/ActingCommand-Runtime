// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E3 (`contracts/install-cli.md`, "Changing one external runner";
//! `contracts/external-runner-declaration.md`): what the rescue rows `external-runner add`,
//! `external-runner remove <runner>` and `external-runner update <runner>` make of a
//! configuration: the same document with one entry of `external_runners` added, taken out or
//! replaced, every other value and the members' order as they were. How the root's own file is then
//! put in place and in effect is `crate::rescue`'s and `super::runner_change`'s; a candidate that is
//! not swapped in (`--config <file>`) is written here ([`write_candidate`]).
//!
//! - **What is asked** ([`Asked`]). `add` takes a declaration with its folders and, with `--id`, the
//!   identifier to register it by; `update` the declaration and its folders, or, External runners L1,
//!   neither: then where the runner belongs is another and the entry's own list of files stays
//!   (`file_list` `kept`). Folders without a declaration say nothing (the configuration keeps no
//!   folder's name) and are refused.
//! - **The digests are the declaration's** (fix round 1 of L1). They hold a program to the files a
//!   person looked at, so none is computed again but from a declaration: an `update` without one
//!   writes each as it is registered, and one that says nothing at all is refused. A version of the
//!   program that was updated in place, or beside the old one, is registered from its declaration
//!   again, and `changes` names each file whose digest is another.
//! - **The entry's digest** ([`entry_sha256`]): the SHA-256 of the entry's canonical JSON, its
//!   program, files, arguments, limits and device access all in it. `--plan` answers it and writes
//!   nothing; an `add` and an `update` that changes the entry carry it back as `--expect`, so that
//!   what is registered is what was looked at. `remove` takes none.
//! - **What takes effect with it** ([`Composed::also_takes_effect`]). A file may hold another
//!   runner's change that never took effect, made by hand. The Runtime takes the file whole, so
//!   `--plan` names each such runner beforehand and the finished command's answer names it again.
//! - **What a removal leaves.** Only the entry goes. The folder the Runtime keeps for the runner's
//!   process stays and is named (`work_dir`), and so are the installed packages whose external
//!   steps name the runner (`named_by`, for a person; it refuses nothing).
//! - **Attached to an application** (External runners L1; `contracts/runtime-config.md`, *One copy,
//!   one application*). A runner is registered for one application, by one entry, so registering it
//!   and attaching it are one change. `add` takes the application (`--instance`) and the program's own
//!   folder (`--home`), and what packages name it by (`--kind`, the declaration's identifier
//!   without it); without `--id` it is registered by that word, or by the first `<kind>_<n>` that is
//!   free. `update` takes either, to give the runner to another application, to follow a program that
//!   was moved, or both to attach an entry of before `actingd-config` 71; what is not given stays as
//!   the entry has it, and an entry attached to nothing stays so while neither is.
//!   - The entry's arguments then say `{home}` where they name that folder or a place in it
//!     ([`attach`]), so that the folder compared is the one the program is told; fix round 1: only
//!     where it fills back to the same text, letter for letter. A folder its program does not lie in
//!     and no argument names is `runner_home_unrelated`; fix round 1: so is one the program lies in
//!     that no argument names while one names another folder: that program is a host of its own, and
//!     what it loads is there.
//!   - Without a declaration, the program and the files of an entry that lie in the folder it has now
//!     are those at the same places of the folder given ([`moved`]); fix round 1: each the very file
//!     registered (`runner_file_changed` else), and an argument that goes on naming the folder it had
//!     in another spelling is `runner_home_left_named` ([`refuse_left_named`]).
//!   - One copy serves one application: an entry that would be the copy another runner has already is
//!     `runner_home_in_use`, by the comparison a start refuses such a file by
//!     (`ExternalRunners::one_copy_with`), what the arguments of the two name in it, and a second
//!     runner of a kind on one application `runner_kind_in_use` ([`refuse_taken`]).
//!   - A removal takes the entry with its application: no entry stays that is attached to nothing.
//! - **From the program's folder alone** (External runners L2). An `add` without `--declaration` takes
//!   the one declaration that knows the program in `--home` (`super::runner_inspect`). One of the second
//!   version says which of its folders is the program's own, so that folder is the entry's `home`: a
//!   `--home` that is no such program is refused before anything is composed, and so are two applications
//!   given wrong folders of one copy. What it says beside the entry (`version`, `adb_server`, `folders`)
//!   is in the answer. [`registration`] composes the entry of an `add` for the row that only looks.
//!   External runners L3: the hosts placed in the root the Lab runs from are looked among too.

use super::external_runner;
use super::files;
use super::host::Host;
use super::instance_add;
use super::manifest::{Half, MANIFEST_FILE};
use super::runner_declaration::{self, Declaration, Folders, KnownHome};
use super::runner_inspect::{self, Search, Source};
use crate::cli_line::{self, Exit};
use crate::codes::{ArgumentProblem, ConfigInEffect, InstallLocation, InstallRefusal};
use crate::watchdog::decide::OwnerLock;
use crate::watchdog::observe;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Outcome, RawSource};
use actingcommand_contract::{
    BundleIndex, INSTALL_SELECTION_PATH, STANDARD_PACK_BUNDLE_FILE, canonical,
    external_runner_id_valid, validate_instance_alias,
};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::devices;
use actingcommand_lab_ops::packs::ROOT_CONFIG_FILE;
use actingcommand_runtime_config::external_runners::MAX_RUNNER_ID_BYTES;
use actingcommand_runtime_config::{
    EXTERNAL_RUNNERS, ExternalRunner, ExternalRunners, HOME_PLACEHOLDER, RunnerPart, home_in_text,
    names_another_folder, names_folder_left, path_in_home, runner_home_valid,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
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
const DECLARATION_FLAG: &str = "--declaration";
const PLAN: &str = "plan";
const EXPECT: &str = "expect";
const EXPECT_FLAG: &str = "--expect";
/// External runners L1: what attaches a runner to an application, each a parameter and the entry's
/// member of the same name.
const KIND: &str = "kind";
const KIND_FLAG: &str = "--kind";
const HOME: &str = "home";
const HOME_FLAG: &str = "--home";
/// External runners L2: the same folder as the row that only looks takes it.
const HOME_WORD: &str = "<home>";
const INSTANCE: &str = "instance";
const INSTANCE_FLAG: &str = "--instance";
/// The three members, in the order an entry is written with them.
const ATTACHMENT: [&str; 3] = [KIND, HOME, INSTANCE];
/// The entry's list of arguments.
const ARGS: &str = "args";
/// The digest of an entry's program, and of each of its files.
const SHA256: &str = "sha256";
/// Where an entry's list of files is from, as an answer says it (`file_list`).
const LISTED: &str = "listed";
const KEPT: &str = "kept";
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
    /// The row that asks: the action's, or External runners L2 the one that only looks at an `add`.
    command: InstallLocation,
    /// The runner removed or updated, or the identifier an added one takes (`--id`).
    runner: Option<String>,
    declaration: Option<PathBuf>,
    folders: Folders,
    pub(crate) plan: bool,
    /// `--expect`, as `sha256:<lowercase hex>`.
    expect: Option<String>,
    /// External runners L1: what packages name an added runner by (`--kind`).
    kind: Option<String>,
    /// External runners L1: the application it is attached to (`--instance`).
    instance: Option<String>,
    /// External runners L1: the program's own folder (`--home`), resolved.
    home: Option<PathBuf>,
    /// External runners L3: the install root the Lab runs from, whose placed hosts a declaration that is
    /// not named is looked for among too ([`Self::in_root`]).
    root: Option<PathBuf>,
}

/// External runners L1: the folder `written` a row gives under `flag`, resolved: absolute
/// (`not_absolute`), there and on a drive of this machine (`unusable`), as a runner's `home` is.
fn home_given(flag: &str, written: &str) -> Result<PathBuf, Outcome> {
    let home = runner_declaration::folder_given(flag, Path::new(written))?;
    if runner_home_valid(&home) {
        Ok(home)
    } else {
        Err(super::unusable(flag))
    }
}

/// The identifier `params` give as `name`, shown as `flag`, when they give one; `not_recognised` when it
/// is not of an identifier's form.
fn identifier_given(params: Params<'_>, name: &str, flag: &str) -> Result<Option<String>, Outcome> {
    let given = params.get(name).and_then(Value::as_str);
    if given.is_some_and(|id| !external_runner_id_valid(id)) {
        return Err(cli_line::usage_invalid(
            Some(flag),
            ArgumentProblem::NotRecognised,
        ));
    }
    Ok(given.map(str::to_owned))
}

/// External runners L1: the application `params` name, when they name one; `unusable` when no alias can
/// be that text.
fn instance_given(params: Params<'_>) -> Result<Option<String>, Outcome> {
    let given = params.get(INSTANCE).and_then(Value::as_str);
    if given.is_some_and(|alias| validate_instance_alias(alias).is_err()) {
        return Err(super::unusable(INSTANCE_FLAG));
    }
    Ok(given.map(str::to_owned))
}

/// External runners L1: the refusal of a row that leaves out the option `flag` it needs.
fn required(flag: &str) -> Outcome {
    cli_line::usage_invalid(Some(flag), ArgumentProblem::Required)
}

impl Asked {
    /// Nothing asked yet of `action` by the row `command`.
    fn nothing(action: Action, command: InstallLocation) -> Self {
        Self {
            action,
            command,
            runner: None,
            declaration: None,
            folders: Folders::default(),
            plan: false,
            expect: None,
            kind: None,
            instance: None,
            home: None,
            root: None,
        }
    }

    /// External runners L3: the same, asked of a Lab that runs from the install root `root`.
    pub(crate) fn in_root(self, root: Option<&Path>) -> Self {
        Self {
            root: root.map(Path::to_path_buf),
            ..self
        }
    }

    /// External runners L2: the parameters of `external-runner inspect` as an `add` that writes nothing,
    /// and the folder it is asked about. The application may be left out.
    pub(crate) fn to_inspect(params: Params<'_>) -> Result<(Self, PathBuf), Outcome> {
        let written = instance_add::required_text(params, HOME, HOME_WORD)?;
        let home = home_given(HOME_WORD, &written)?;
        let asked = Self {
            plan: true,
            kind: identifier_given(params, KIND, KIND_FLAG)?,
            instance: instance_given(params)?,
            home: Some(home.clone()),
            declaration: params
                .get(DECLARATION)
                .and_then(Value::as_str)
                .map(PathBuf::from),
            folders: Folders::of(params)?,
            ..Self::nothing(Action::Add, InstallLocation::ExternalRunnerInspect)
        };
        Ok((asked, home))
    }

    /// External runners L2: whether the row only looks, and what it composes is registered by none.
    fn only_looks(&self) -> bool {
        self.command == InstallLocation::ExternalRunnerInspect
    }

    /// The declaration the caller named.
    pub(crate) fn declaration(&self) -> Option<&Path> {
        self.declaration.as_deref()
    }

    /// The folders the caller gave by name.
    pub(crate) fn folders(&self) -> &Folders {
        &self.folders
    }

    /// What packages name an added runner by, whose declaration has the identifier `declared`.
    pub(crate) fn kind_of(&self, declared: &str) -> String {
        self.kind.clone().unwrap_or_else(|| declared.to_owned())
    }

    /// The parameters of the row of `action`; what does not hold together is
    /// `actingctl_usage_invalid` naming the word at fault. External runners L1: an `add` names the
    /// application and the program's folder.
    pub(crate) fn of(action: Action, params: Params<'_>) -> Result<Self, Outcome> {
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let refused = |argument: &str, problem: ArgumentProblem| {
            Err(cli_line::usage_invalid(Some(argument), problem))
        };
        let plan = params.get(PLAN).and_then(Value::as_bool).unwrap_or(false);
        let mut asked = Self {
            plan,
            ..Self::nothing(action, action.location())
        };
        match action {
            Action::Add => {
                asked.runner = identifier_given(params, NEW_ID, "--id")?;
                asked.kind = identifier_given(params, KIND, KIND_FLAG)?;
            }
            Action::Remove | Action::Update => {
                asked.runner = Some(instance_add::required_text(params, RUNNER, "<runner>")?);
            }
        }
        if action == Action::Remove {
            return Ok(asked);
        }
        asked.instance = instance_given(params)?;
        asked.home = text(HOME)
            .map(|written| home_given(HOME_FLAG, written))
            .transpose()?;
        if action == Action::Add {
            if asked.instance.is_none() {
                return Err(required(INSTANCE_FLAG));
            }
            if asked.home.is_none() {
                return Err(required(HOME_FLAG));
            }
        }
        asked.declaration = text(DECLARATION).map(PathBuf::from);
        asked.folders = Folders::of(params)?;
        match (&asked.declaration, asked.folders.is_empty()) {
            // External runners L2: the declaration an `add` leaves out is looked for by its folder, and
            // which folders one uses is its own to say ([`declared`]).
            (None, _) if action == Action::Add => {}
            // Fix round 1 of L1: without a declaration only where the runner belongs is another; an
            // update that says nothing would compute no digest again.
            (None, true) if asked.attaches() => {}
            (None, _) => return refused(DECLARATION_FLAG, ArgumentProblem::Required),
            (Some(_), _) => {}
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

    /// External runners L1: whether the row says where the runner belongs, so that its entry names an
    /// application: every `add`, and an `update` with `--instance` or `--home`.
    pub(crate) fn attaches(&self) -> bool {
        self.instance.is_some() || self.home.is_some()
    }

    /// External runners L1: refuses an `--instance` no application of the configuration `document` has
    /// (`instance_invalid`, `alias` what was given).
    pub(crate) fn refuse_unknown_application(&self, document: &Value) -> Result<(), Outcome> {
        let Some(alias) = &self.instance else {
            return Ok(());
        };
        if external_runner::applications(document)
            .iter()
            .any(|application| application.alias == *alias)
        {
            return Ok(());
        }
        Err(super::refusal(self.command, InstallRefusal::InstanceInvalid).alias(alias.clone()))
    }

    /// External runners L1: the three members the entry of the change is written with
    /// ([`ATTACHMENT`]). A row that says nothing of them ([`Self::attaches`]) leaves those the entry
    /// `before` writes, none when it writes none. Else what is not given is what the runner
    /// `registered` has, and what neither has refuses the row (`required`): no entry is left half
    /// attached. `kind` is an added runner's. External runners L2: `declared` is the folder a declaration
    /// says is the program's own, which its arguments name `{home}`, so such an entry is always attached;
    /// the row that only looks may leave the application out, and the entry then names none.
    fn attachment(
        &self,
        kind: &str,
        declared: Option<&Path>,
        before: Option<&Value>,
        registered: Option<&ExternalRunner>,
    ) -> Result<Map<String, Value>, Outcome> {
        if declared.is_none() && !self.attaches() {
            return Ok(before
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(name, _)| ATTACHMENT.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect());
        }
        let home = declared
            .or(self.home.as_deref())
            .or_else(|| registered.and_then(|runner| runner.home.as_deref()))
            .ok_or_else(|| required(HOME_FLAG))?;
        let instance = self
            .instance
            .as_deref()
            .or_else(|| registered.and_then(|runner| runner.instance.as_deref()));
        let mut attachment = cli_line::members(
            json!({
                KIND: registered.map_or(kind, |runner| runner.kind.as_str()),
                HOME: home.to_string_lossy(),
            }),
            KIND,
        );
        match instance {
            Some(alias) => {
                attachment.insert(INSTANCE.to_owned(), json!(alias));
            }
            None if self.only_looks() => {}
            None => return Err(required(INSTANCE_FLAG)),
        }
        Ok(attachment)
    }

    /// The declaration the change is composed from, and how it was found: the one the caller named; of an
    /// `add` that names none, External runners L2, the one that knows the program in the folder given
    /// ([`Search::recognised`]); none for every other change.
    fn declared_by(&self) -> Result<Option<(Declaration, Source)>, Outcome> {
        if let Some(path) = &self.declaration {
            let declaration = Declaration::read(self.command, path)?;
            return Ok(Some((declaration, Source::Given)));
        }
        match &self.home {
            Some(home) if self.action == Action::Add => {
                let search = Search::of(self.command, home, None, self.root.as_deref())?;
                let (declaration, source) = search.recognised()?;
                Ok(Some((declaration.clone(), source)))
            }
            _ => Ok(None),
        }
    }

    /// The entry an `add` or an `update` leaves: composed from the declaration (`declared`), else the
    /// entry `before`, the one whose parameters `registered` read. External runners L1: with what
    /// attaches it ([`Self::attachment`], [`attach`]). Fix round 1: an entry `before` keeps its files
    /// and their digests as they are registered; where its program was moved, those of the folder it
    /// had are at their places of the folder given ([`moved`]; [`refuse_other_files`] looks at them),
    /// and no argument still names the first ([`refuse_left_named`]).
    fn entry_left(
        &self,
        kind: &str,
        declared: Option<NewEntry>,
        before: Option<&Value>,
        registered: Option<&ExternalRunner>,
    ) -> Result<NewEntry, Outcome> {
        // External runners L2: a declaration that says which folder is the program's own settles it.
        let own = declared.as_ref().and_then(|new| new.home.clone());
        let attachment = self.attachment(kind, own.as_deref(), before, registered)?;
        let given = own.as_deref().or(self.home.as_deref());
        let had = registered.and_then(|runner| runner.home.as_deref());
        let command = self.command;
        // The runner whose program was moved, the folder it was in and the one it is in now. A
        // declaration was given its folders anew: nothing of the entry before is in the new one.
        let moves = match (registered, had, given) {
            (Some(runner), Some(from), Some(to))
                if declared.is_none() && !same_folder(from, to) =>
            {
                Some((runner.id.as_str(), from, to))
            }
            _ => None,
        };
        let mut new = match (declared, before) {
            (Some(new), _) => new,
            (None, None) => return Err(required(DECLARATION_FLAG)),
            (None, Some(entry)) => kept(match moves {
                Some((_, from, to)) => moved(entry, from, to),
                None => entry.clone(),
            }),
        };
        // An argument that names the folder a moved program was in names the one it is in now.
        let homes = match moves {
            Some((_, from, to)) => vec![from, to],
            None => given.or(had).into_iter().collect(),
        };
        new.entry = attach(new.entry, attachment, &homes);
        if let Some((runner, from, to)) = moves {
            refuse_left_named(command, runner, &new.entry, from, to)?;
        }
        Ok(new)
    }

    /// Whether `composed` is what the caller looked at: a change of the entry needs `--expect`
    /// (`actingctl_usage_invalid`, `required`), the digest of the entry as it was composed now, else
    /// `runner_entry_changed` with both. A removal takes none, and an update that changes nothing
    /// needs none; one that is given is compared all the same, since what was looked at is then not
    /// what is registered.
    pub(crate) fn expects(&self, composed: &Composed) -> Result<(), Outcome> {
        let Some(actual) = composed.entry_sha256.as_ref() else {
            return Ok(());
        };
        match &self.expect {
            None if composed.bytes.is_none() => Ok(()),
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
    /// The entries of the new document's section, by runner.
    entries: Map<String, Value>,
}

impl Composed {
    /// The other runners that take effect with the change in a Runtime whose section in effect is
    /// `in_effect`: those the file has otherwise than the Runtime, since the apply takes the whole
    /// file. A row `{runner, change, undo_takes_back}` for each, in identifier order: `change` `add`,
    /// `remove` or `update` as the Runtime sees it, `undo_takes_back` always `false` (an undo applies
    /// the file from before the change, which has them too). None for a change that leaves the entry
    /// as it is, which applies nothing; `null` when no Runtime's configuration was read.
    pub(crate) fn also_takes_effect(&self, in_effect: Option<&Value>) -> Value {
        let Some(in_effect) = in_effect else {
            return Value::Null;
        };
        if self.bytes.is_none() {
            return json!([]);
        }
        let used = in_effect.as_object().into_iter().flat_map(Map::keys);
        self.entries
            .keys()
            .chain(used)
            .filter(|runner| **runner != self.runner)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|runner| {
                let change = match (in_effect.get(runner), self.entries.get(runner)) {
                    (None, Some(_)) => Action::Add,
                    (Some(_), None) => Action::Remove,
                    (Some(was), Some(is)) if was != is => Action::Update,
                    _ => return None,
                };
                Some(json!({
                    "runner": runner,
                    "change": change.as_str(),
                    "undo_takes_back": false,
                }))
            })
            .collect()
    }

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
    /// External runners L2: the program's own folder, when the declaration says which that is.
    home: Option<PathBuf>,
    /// The bytes of its program and files; `None` when one of an entry kept is not there.
    bytes: Option<u64>,
    /// [`LISTED`] by the declaration, or [`KEPT`] as the configuration had it.
    file_list: &'static str,
    /// What the declaration said beside the entry, for a person.
    told: Map<String, Value>,
}

/// Makes the change `asked` asks for in the configuration whose file is `path` and whose bytes are
/// `live` (whether it is the root's own or a candidate). Refused before anything is written:
/// `config_unreadable` for a file a start would not read this section of, `runner_exists`,
/// `runner_not_registered`, and what the declaration's reading refuses. External runners L1: an
/// application the file does not have, and what [`refuse_taken`] refuses.
pub(crate) fn compose(asked: &Asked, path: &Path, live: &[u8]) -> Result<Composed, Outcome> {
    let command = asked.command;
    let (mut document, runners) = external_runner::decode(path, live, command)?;
    asked.refuse_unknown_application(&document)?;
    let of_the_asked = asked
        .runner
        .as_deref()
        .and_then(|runner| runners.get(runner));
    let (declared_id, composed) = match asked.declared_by()? {
        Some((declaration, source)) => {
            // One of the second version may take the program's folder from the runner it changes.
            if let (Action::Update, Some(_), Some(runner), None) = (
                asked.action,
                &declaration.second,
                &asked.runner,
                of_the_asked,
            ) {
                return Err(external_runner::not_registered(command, path, runner));
            }
            let said = |home: &Path| runner_inspect::said_of(&declaration, source, home);
            let new = declared(asked, &declaration, said, of_the_asked)?;
            (Some(declaration.id), Some(new))
        }
        None => (None, None),
    };
    // External runners L1: what packages name an added runner by, and the identifier it gives.
    let kind = asked.kind.clone().or(declared_id).unwrap_or_default();
    let runner = asked
        .runner
        .clone()
        .unwrap_or_else(|| free_id(&kind, &runners));
    let registered = runners.get(&runner);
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
    let new = match asked.action {
        Action::Remove => None,
        Action::Add | Action::Update => {
            let new = asked.entry_left(&kind, composed, before.as_ref(), registered)?;
            refuse_taken(command, &runner, &new, &runners)?;
            // Fix round 1 of L1: said first, a folder that is another runner's is no version of this.
            if let (KEPT, Some(before)) = (new.file_list, &before) {
                refuse_other_files(command, &runner, before, &new.entry)?;
            }
            Some(new)
        }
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
    if let Some(removed) = registered.filter(|_| asked.action == Action::Remove) {
        members.extend(external_runner::attachment(removed));
        members.extend(left_behind(&document, path, removed));
    }
    put(&mut document, path, command, &runner, new.as_ref())?;
    if let Some(new) = new {
        let read = external_runner::sections(&document, path, command)?;
        if let Some(read) = read.get(&runner) {
            members.extend(entry_members(read, &new));
        }
        if let Some(before) = registered.filter(|_| asked.action == Action::Update) {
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
    let entries = document
        .get(EXTERNAL_RUNNERS)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Ok(Composed {
        runner,
        entry_sha256,
        replaced_entry_sha256,
        bytes,
        members,
        action: asked.action,
        entries,
    })
}

/// External runners L2: what an `add` would register, for the row that only looks at it.
pub(crate) struct Registration {
    /// What the `add`'s `--plan` answers of the entry; `entry_sha256`, which its `--expect` takes, is
    /// `null` for an entry that names no application yet.
    pub(crate) members: Map<String, Value>,
    /// What the `add` would be refused for beside the registered runners ([`refuse_taken`]).
    pub(crate) refused: Option<Outcome>,
}

/// External runners L2: the registration of `asked`, an `add` that only looks, from `declaration` beside
/// `runners`; fix round 1: `said` is what the look said of the program already
/// ([`runner_inspect::said_of`]), so that its version is read once. Refused as the declaration's reading
/// refuses it.
pub(crate) fn registration(
    asked: &Asked,
    declaration: &Declaration,
    said: &Map<String, Value>,
    runners: &ExternalRunners,
) -> Result<Registration, Outcome> {
    let new = declared(asked, declaration, |_| said.clone(), None)?;
    let kind = asked.kind_of(&declaration.id);
    let runner = free_id(&kind, runners);
    let new = asked.entry_left(&kind, Some(new), None, None)?;
    let refused = refuse_taken(asked.command, &runner, &new, runners).err();
    let digest = asked
        .instance
        .is_some()
        .then(|| entry_sha256(&new.entry))
        .transpose()?;
    let mut members = cli_line::members(
        json!({
            "action": asked.action.as_str(),
            RUNNER: runner,
            "entry_sha256": digest,
        }),
        RUNNER,
    );
    let alone = ExternalRunners::parse(&json!({ runner.as_str(): new.entry }))
        .map_err(|failure| failure.outcome())?;
    if let Some(read) = alone.get(&runner) {
        members.extend(entry_members(read, &new));
    }
    members.extend(new.told);
    Ok(Registration { members, refused })
}

/// External runners L1: the identifier an added runner of `kind` takes when none is given: that word,
/// or, when a runner has it, `<kind>_<n>` from 2 on, the first none has, the word cut where both do
/// not fit an identifier.
fn free_id(kind: &str, runners: &ExternalRunners) -> String {
    let mut id = kind.to_owned();
    let mut number = 1_u32;
    while runners.get(&id).is_some() {
        number += 1;
        let suffix = format!("_{number}");
        // An identifier is ASCII: every byte begins a character.
        let fits = kind.len().min(MAX_RUNNER_ID_BYTES - suffix.len());
        id = format!("{}{suffix}", &kind[..fits]);
    }
    id
}

/// External runners L1: `entry` written with `attachment` (its `kind`, `home` and `instance`) first
/// and, in each of its arguments, `{home}` in place of each of `homes`, where that fills back to the
/// argument as it is (`home_in_text`): its folder, or the one its program was in and the one it is
/// in now.
fn attach(entry: Value, attachment: Map<String, Value>, homes: &[&Path]) -> Value {
    let written = match entry {
        Value::Object(written) => written,
        other => return other,
    };
    let mut attached = attachment;
    for (name, mut value) in written {
        if ATTACHMENT.contains(&name.as_str()) {
            continue;
        }
        if name == ARGS {
            for argument in value.as_array_mut().into_iter().flatten() {
                for home in homes {
                    let named = argument.as_str().and_then(|text| home_in_text(text, home));
                    if let Some(named) = named {
                        *argument = Value::String(named);
                    }
                }
            }
        }
        attached.insert(name, value);
    }
    Value::Object(attached)
}

/// Fix round 1 of L1: whether `left` and `right` are one folder by their letters.
fn same_folder(left: &Path, right: &Path) -> bool {
    path_in_home(right, left).is_some_and(|below| below.as_os_str().is_empty())
}

/// External runners L1: `entry` with its program and each of its files that lie in the folder `from`
/// at the same place of the folder `to` (the file `describe` names among them); what lies elsewhere
/// stays. Whether they are the files registered is [`refuse_other_files`]'s.
fn moved(entry: &Value, from: &Path, to: &Path) -> Value {
    let place = |holder: &mut Value, member: &str| {
        let below = holder
            .get(member)
            .and_then(Value::as_str)
            .and_then(|path| path_in_home(Path::new(path), from));
        if let Some(below) = below {
            holder[member] = Value::String(to.join(below).to_string_lossy().into_owned());
        }
    };
    let mut entry = entry.clone();
    place(&mut entry, "program");
    for file in entry
        .get_mut("files")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        place(file, "path");
    }
    if let Some(describe) = entry.get_mut("describe") {
        place(describe, "file");
    }
    entry
}

/// Fix round 1 of L1: the path and the digest of the program of `entry` and of each of its files, as
/// it writes them.
fn files_of(entry: &Value) -> impl Iterator<Item = (Option<&str>, Option<&str>)> {
    fn text<'v>(holder: &'v Value, member: &str) -> Option<&'v str> {
        holder.get(member).and_then(Value::as_str)
    }
    let files = entry
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    std::iter::once((text(entry, "program"), text(entry, SHA256)))
        .chain(files.map(|file| (text(file, "path"), text(file, SHA256))))
}

/// Fix round 1 of L1: refuses the entry `entry` of `runner`, which is `before` but for where its
/// program is ([`moved`]), unless each file it has at another place than `before` is the one
/// registered: a file there (`runner_file_unmatched`: `path`) of the digest the entry writes for it
/// (`runner_file_changed`: `path`, `expected_sha256`, `actual_sha256`), when it writes one. A file
/// that stays where it is is not looked at.
fn refuse_other_files(
    command: InstallLocation,
    runner: &str,
    before: &Value,
    entry: &Value,
) -> Result<(), Outcome> {
    for ((was, _), (path, registered)) in files_of(before).zip(files_of(entry)) {
        let Some(path) = path.filter(|path| was != Some(*path)).map(Path::new) else {
            continue;
        };
        if !path.is_file() {
            return Err(super::refusal(command, InstallRefusal::RunnerFileUnmatched).path(path));
        }
        let Some(registered) = registered else {
            continue;
        };
        let (actual, _) = runner_declaration::measure(path, true)?;
        let actual = actual.unwrap_or_default();
        if actual != registered {
            return Err(super::refusal(command, InstallRefusal::RunnerFileChanged)
                .path(path)
                .external_runner(runner)
                .expected_sha256(format!("sha256:{registered}"))
                .actual_sha256(format!("sha256:{actual}")));
        }
    }
    Ok(())
}

/// Fix round 1 of L1: refuses the entry `entry` of `runner`, whose program was moved from the folder
/// `from` to the folder `to`, while an argument of it still names the first, in a spelling `{home}`
/// does not stand for (`runner_home_left_named`: `path` that folder, `json_pointer` the argument): the
/// program would be told of two folders.
fn refuse_left_named(
    command: InstallLocation,
    runner: &str,
    entry: &Value,
    from: &Path,
    to: &Path,
) -> Result<(), Outcome> {
    let left = entry
        .get(ARGS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .position(|argument| {
            argument
                .as_str()
                .is_some_and(|text| names_folder_left(text, from, to))
        });
    match left {
        None => Ok(()),
        Some(at) => Err(super::refusal(command, InstallRefusal::RunnerHomeLeftNamed)
            .path(from)
            .external_runner(runner)
            .json_pointer(RunnerPart::Argument(at).json_pointer())),
    }
}

/// External runners L1: refuses the entry `entry` of `runner` beside the registered `runners`, by the
/// rules a start refuses a configuration by, each with its own word: a folder the program does not
/// belong to (`runner_home_unrelated`), a copy another runner has (`runner_home_in_use`: `path` the
/// folder in use, `external_runner` that runner, `alias` its application, when it is attached to one,
/// and, fix round 1, `json_pointer` what of `entry` is that copy) and a kind the application has
/// already (`runner_kind_in_use`: `alias`, `external_runner`). Fix round 1: and by one a start does
/// not have, since two programs may be told of one folder that is nobody's `home`: an attached entry
/// whose program lies in its folder and whose arguments name another and never this one is
/// `runner_home_unrelated` too (`json_pointer` the first such argument). External runners L2: not one
/// whose declaration says that folder is the program's own: what else it is told of is no program. Fix
/// round 1 of L2: nor one attached already and kept without a declaration, its folder and its arguments
/// as they are registered: which folder is the program's own was answered when it was attached, and an
/// update to another application makes no second entry of it.
fn refuse_taken(
    command: InstallLocation,
    runner: &str,
    new: &NewEntry,
    runners: &ExternalRunners,
) -> Result<(), Outcome> {
    let (entry, said, kept) = (&new.entry, new.home.is_some(), new.file_list == KEPT);
    // Everything else of the entry was read before: a declaration's by its own reading, a registered
    // one's with the file.
    let unrelated = || {
        let refused =
            super::refusal(command, InstallRefusal::RunnerHomeUnrelated).external_runner(runner);
        match entry.get(HOME).and_then(Value::as_str) {
            Some(home) => refused.path(home),
            None => refused,
        }
    };
    let alone = ExternalRunners::parse(&json!({ runner: entry }))
        .map_err(|failure| unrelated().caused_by(failure.outcome()))?;
    let Some(new) = alone.get(runner) else {
        return Ok(());
    };
    if let Some(copy) = runners.one_copy_with(new) {
        let refused = super::refusal(command, InstallRefusal::RunnerHomeInUse)
            .path(copy.folder)
            .external_runner(copy.runner.id.clone())
            .json_pointer(copy.part.json_pointer());
        return Err(match &copy.runner.instance {
            Some(alias) => refused.alias(alias.clone()),
            None => refused,
        });
    }
    if let Some(alias) = &new.instance
        && let Some(other) = runners
            .attached(&new.kind, alias)
            .filter(|other| other.id != new.id)
    {
        return Err(super::refusal(command, InstallRefusal::RunnerKindInUse)
            .alias(alias.clone())
            .external_runner(other.id.clone()));
    }
    let answered = kept
        && runners.get(runner).is_some_and(|had| {
            let homes = had.home.as_deref().zip(new.home.as_deref());
            had.instance.is_some()
                && had.args == new.args
                && homes.is_some_and(|(had, now)| same_folder(had, now))
        });
    // An argument that names the folder in another spelling names no other one.
    let told_home = |argument: &String| argument.contains(HOME_PLACEHOLDER);
    if !said
        && !answered
        && new.instance.is_some()
        && let Some(home) = &new.home
        && !new.args.iter().any(told_home)
        && let Some(at) = new
            .args
            .iter()
            .position(|argument| names_another_folder(argument, home))
    {
        return Err(unrelated().json_pointer(RunnerPart::Argument(at).json_pointer()));
    }
    Ok(())
}

/// The entry `declaration` registers for `asked`, whose runner is `registered` when it changes one;
/// `said` answers what one of the second version says of the program in the folder it is given
/// ([`runner_inspect::said_of`]). A declaration of the first version names its folders by `--dir` alone
/// (`required`).
fn declared(
    asked: &Asked,
    declaration: &Declaration,
    said: impl FnOnce(&Path) -> Map<String, Value>,
    registered: Option<&ExternalRunner>,
) -> Result<NewEntry, Outcome> {
    if declaration.second.is_none() && asked.folders.is_empty() {
        return Err(required("--dir"));
    }
    let home = KnownHome {
        given: asked.home.as_deref(),
        registered: registered.and_then(|runner| runner.home.as_deref()),
    };
    let expanded = declaration.expand(&asked.folders, home)?;
    let mut told = Map::new();
    told.insert("declared_id".to_owned(), json!(declaration.id));
    told.insert("matched".to_owned(), expanded.matched);
    if !expanded.exclude_unmatched.is_empty() {
        told.insert(
            "exclude_unmatched".to_owned(),
            json!(expanded.exclude_unmatched),
        );
    }
    if !expanded.passed_over.is_empty() {
        told.insert("passed_over".to_owned(), Value::Array(expanded.passed_over));
    }
    if !expanded.outside.is_empty() {
        told.insert("outside".to_owned(), Value::Array(expanded.outside));
    }
    // External runners L2: what a declaration of the second version says of the program.
    if let Some(home) = &expanded.home {
        told.extend(said(home));
        told.insert(
            "folders".to_owned(),
            declaration.folder_rows(&asked.folders)?,
        );
    }
    Ok(NewEntry {
        entry: expanded.entry,
        home: expanded.home,
        bytes: Some(expanded.bytes),
        file_list: LISTED,
        told,
    })
}

/// Fix round 1 of L1: `entry`, a registered one, kept with its files and digests as it writes them;
/// of a file only its size is asked, and one that is not there refuses nothing here: the check before
/// each start of the program does.
fn kept(entry: Value) -> NewEntry {
    let bytes = files_of(&entry)
        .map(|(path, _)| {
            let found = std::fs::metadata(path?).ok()?;
            found.is_file().then_some(found.len())
        })
        .sum::<Option<u64>>();
    NewEntry {
        entry,
        home: None,
        bytes,
        file_list: KEPT,
        told: Map::new(),
    }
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
    members.extend(external_runner::attachment(runner));
    members.extend(external_runner::shown(runner));
    members
}

/// The files an update changes, by path: those whose digest differs (one written or left out where
/// it was not among them), those the entry gains and those it loses, the program among each. Fix
/// round 1 of L1: a file of the program's folder is compared with the one at its place of the folder
/// the program was in too, so one of another content there is among those that differ as well as
/// among those gained.
fn changes(before: &ExternalRunner, after: Option<&ExternalRunner>) -> Value {
    /// One of a runner's files: its path, its digest, and its place in the runner's folder, when it
    /// lies in it, whatever its case.
    struct Row {
        path: String,
        sha256: Option<String>,
        below: Option<String>,
    }
    let rows = |runner: &ExternalRunner| {
        let home = runner.home.as_deref();
        std::iter::once(&runner.program)
            .chain(&runner.files)
            .map(|file| Row {
                path: file.path.to_string_lossy().into_owned(),
                sha256: file.sha256.clone(),
                below: home
                    .and_then(|home| path_in_home(&file.path, home))
                    .map(|below| below.to_string_lossy().to_lowercase()),
            })
            .collect::<Vec<_>>()
    };
    let before = rows(before);
    let after = after.map(rows).unwrap_or_default();
    let missing = |from: &[Row], of: &[Row]| {
        of.iter()
            .filter(|row| !from.iter().any(|other| other.path == row.path))
            .map(|row| row.path.clone())
            .collect::<Vec<_>>()
    };
    let changed = after
        .iter()
        .filter(|is| {
            before.iter().any(|was| {
                let one_place =
                    was.path == is.path || (was.below.is_some() && was.below == is.below);
                one_place && was.sha256 != is.sha256
            })
        })
        .map(|row| row.path.clone())
        .collect::<Vec<_>>();
    json!({
        "changed": changed,
        "added": missing(&before, &after),
        "removed": missing(&after, &before),
    })
}

/// What a removal leaves (module documentation): the runner's working folder below the state root
/// `document` names, and the installed packages that name the runner (External runners L1: by its
/// kind, whatever identifier it was registered by).
fn left_behind(document: &Value, path: &Path, runner: &ExternalRunner) -> Map<String, Value> {
    let mut members = Map::new();
    let work_dir = document
        .get(super::plan::STATE_ROOT_MEMBER)
        .and_then(Value::as_str)
        .map(|state_root| {
            let folder = devices::private_folder(Path::new(state_root))
                .join(WORK_FOLDER)
                .join(&runner.id);
            json!({"path": files::plain(&folder), "exists": folder.is_dir()})
        });
    members.insert("work_dir".to_owned(), json!(work_dir));
    members.insert(
        "named_by".to_owned(),
        named_by(document, path, &runner.kind),
    );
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
    // A root that is not there says nothing of the packages: it is unread too.
    if let Some(root) = root {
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

/// The configuration of the root the program runs in, none outside any root; the failure when there is
/// a root and which file that is cannot be told.
pub(crate) type OwnConfig<'a> = &'a dyn Fn() -> Result<Option<PathBuf>, Outcome>;

/// The row of `action` against the candidate configuration `file`, which no Runtime reads and no
/// operation journals: with `--plan` only what the change would be; else the file replaced whole,
/// the one before kept beside it (`backup`). `own`, the located root's own configuration, is no
/// candidate: `--config` naming it is refused `unusable`, since that file is changed under the
/// writer lock and with its Runtime, by the row without the option. So is any file while `own`
/// cannot be told, its failure the cause, and so is the configuration a Runtime of another root runs
/// on ([`refuse_in_use`]). External runners L3: `root` is the install root the program runs in, none
/// outside any, for the hosts placed there ([`Asked::in_root`]).
pub(crate) fn against_candidate(
    host: &dyn Host,
    own: OwnConfig<'_>,
    root: Option<&Path>,
    action: Action,
    params: Params<'_>,
    file: &Path,
) -> Exit {
    let command = action.location();
    let run = || -> Result<Exit, Outcome> {
        let asked = Asked::of(action, params)?.in_root(root);
        let own = own().map_err(|unlocated| super::unusable("--config").caused_by(unlocated))?;
        if own.is_some_and(|own| same_file(&own, file)) {
            return Err(super::unusable("--config"));
        }
        let live = files::read_all(file).map_err(|cause| {
            super::refusal(command, InstallRefusal::ConfigUnreadable)
                .path(file)
                .caused_by(cause)
        })?;
        refuse_in_use(command, file, &live)?;
        let mut composed = compose(&asked, file, &live)?;
        if !asked.plan {
            asked.expects(&composed)?;
        }
        let mut members = std::mem::take(&mut composed.members);
        let mut in_place = files::sha256_bytes(&live);
        let mut written = false;
        if asked.plan {
            members.extend(composed.planned());
        } else if let Some(bytes) = &composed.bytes {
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

/// Refuses the candidate `file`, whose bytes are `live`, while a Runtime runs on it, or may: the file is
/// the one an install root's Runtime uses, or in a root that does not say which it is
/// ([`may_be_in_use`]), and the owner lock of the
/// state root it names is held (`owner_lock_held` with that state root). A change here takes no writer
/// lock, journals nothing and tells the Runtime
/// nothing. An owner journal that cannot be read is `processes_unreadable`. A file that does not read,
/// or names no state root, is left to [`compose`]. Since 0.12.195 a copy beside the file in use is a
/// candidate as any other, whatever runs.
fn refuse_in_use(command: InstallLocation, file: &Path, live: &[u8]) -> Result<(), Outcome> {
    let document = serde_json::from_slice::<Value>(files::without_bom(live)).unwrap_or(Value::Null);
    let Some(state_root) = document
        .get(super::plan::STATE_ROOT_MEMBER)
        .and_then(Value::as_str)
        .map(Path::new)
        .filter(|_| may_be_in_use(file))
    else {
        return Ok(());
    };
    let (lock, _) = observe::owner_journal(state_root).map_err(|cause| {
        super::refusal(command, InstallRefusal::ProcessesUnreadable).caused_by(cause)
    })?;
    if lock == OwnerLock::Locked {
        return Err(super::refusal(command, InstallRefusal::OwnerLockHeld).path(state_root));
    }
    Ok(())
}

/// Whether `file` is what the Runtime of an install root it is below uses, or may be. A single-location
/// root (it holds the Runtime member's manifest) uses its `actingd.config.json`, so another file in it
/// is a copy; with none there, the file in use was given another name, which may be this one's. A root
/// with an install selection keeps a configuration for each generation, and which of them its Runtime
/// was started on is not asked here: any file in it may be.
fn may_be_in_use(file: &Path) -> bool {
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    file.ancestors().skip(1).any(|folder| {
        if folder.join(INSTALL_SELECTION_PATH).is_file() {
            return true;
        }
        let single = folder
            .join(Half::Runtime.dir())
            .join(MANIFEST_FILE)
            .is_file();
        single
            && std::fs::canonicalize(folder.join(ROOT_CONFIG_FILE))
                .ok()
                .is_none_or(|used| used == file)
    })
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
