// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E3 (`contracts/external-runner-declaration.md`): the declaration file of an
//! external runner, read against the folders this machine has it in, as the entry of the
//! configuration's `external_runners` it registers. Nothing is written, fetched or started here.
//!
//! - **The folders** ([`Folders`], `--dir <name>=<absolute path>`, one for each name, as many as
//!   the declaration uses). A place in the declaration is `<name>:<relative path>`; the name may be
//!   left out when one folder alone is given. Each is resolved, so that the entry holds canonical
//!   absolute paths. A folder the declaration uses and nobody gave, and one given that it never
//!   uses, refuse the command's own words.
//! - **The files** (`files`, less `exclude`). Folder components are literal, but one `**` may stand
//!   for any number of folders; the last component is a file name in which `*` stands for any
//!   characters. Names match whatever their case, as the file system finds them. What is found is
//!   sorted by its relative path in lowercase with `/` (then by its folder's name), each file once,
//!   the program not among them; at most [`MAX_FILES`]. `**` enters no folder that is a link, and what
//!   it passes over so is named. How many files each item matches is counted
//!   ([`Expanded::matched`]).
//! - **What leads out.** A link on the way to a place may lead out of the folder its place names. An
//!   installation may be made so, and it is no mistake; everything registered or filled in that is
//!   somewhere else is named with the item and where it is ([`Expanded::outside`]).
//! - **The digests** (`digests`, `files` by default): the SHA-256 of the program and of every file,
//!   or none at all (`none`).
//! - **The arguments.** `{dir:<name>}`, `{dir:<name>:<relative folder>}` and
//!   `{file:<name>:<relative file>}` stand for that place's canonical path, the last only for a file
//!   the entry registers; any other brace is refused.
//! - **Every other member** (`max_ms`, `handshake_ms`, `device_access`, `capture_interval_ms`,
//!   `probe`, `label`, and `describe` but for its file's place) goes into the entry as it is
//!   written; the entry's shape is judged by the reader a start uses (`ExternalRunners::parse`),
//!   not here.
//! - **What it does not say** (External runners L1): which folder is the program's own and which
//!   application the runner is attached to. The row asks both beside the declaration and writes them,
//!   and `{home}` for that folder in the arguments, into the entry (`super::runner_edit`).

use super::files;
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallLocation, InstallRefusal};
use actingcommand_contract::canonical;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::external_runner_id_valid;
use actingcommand_contract::outcome::{IoOp, Outcome, RawSource};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::ExternalRunners;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The schema a declaration names.
pub(crate) const SCHEMA: &str = "actingcommand.external-runner-declaration.v1";
/// The most files a declaration may match, its program not counted: a declaration lists what the
/// program reads as code or configuration, never its resources.
pub(crate) const MAX_FILES: usize = 512;
/// The parameter that names the folders, and its flag.
pub(crate) const DIR: &str = "dir";
const DIR_FLAG: &str = "--dir";
/// The longest member name a refusal's pointer names.
const MAX_SHOWN_MEMBER_BYTES: usize = 64;

/// The declaration's members.
const SCHEMA_VERSION: &str = "schema_version";
const ID: &str = "id";
const PROGRAM: &str = "program";
const FILES: &str = "files";
const EXCLUDE: &str = "exclude";
const ARGS: &str = "args";
const DIGESTS: &str = "digests";
const DESCRIBE: &str = "describe";
/// The member of `describe` that names a place.
const DESCRIBE_FILE: &str = "file";
/// The members the entry takes as the declaration writes them, in the entry's order.
const COPIED: [&str; 6] = [
    "max_ms",
    "handshake_ms",
    "device_access",
    "capture_interval_ms",
    "probe",
    "label",
];
/// The words of `digests`.
const DIGESTS_FILES: &str = "files";
const DIGESTS_NONE: &str = "none";

/// Why something below a folder was passed over: a link to a folder, a name that is not UTF-8.
const PASSED_LINK: &str = "link";
const PASSED_NAME: &str = "name_not_utf8";

/// The folders the caller gave, by name, each resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    by_name: BTreeMap<String, PathBuf>,
}

impl Folders {
    /// The folders `params` gives: each `<name>=<absolute path>`, its name of an identifier's form
    /// (`not_recognised`), the path absolute (`not_absolute`) and a folder there (`unusable`), no
    /// name twice (`repeated`).
    pub(crate) fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let refused = |problem: ArgumentProblem| cli_line::usage_invalid(Some(DIR_FLAG), problem);
        let mut by_name = BTreeMap::new();
        for given in params
            .get(DIR)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (name, path) = given
                .as_str()
                .and_then(|given| given.split_once('='))
                .filter(|(name, _)| external_runner_id_valid(name))
                .ok_or_else(|| refused(ArgumentProblem::NotRecognised))?;
            if by_name.contains_key(name) {
                return Err(refused(ArgumentProblem::Repeated));
            }
            by_name.insert(name.to_owned(), folder_given(DIR_FLAG, Path::new(path))?);
        }
        Ok(Self { by_name })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// The one folder's name, when one alone was given.
    fn only(&self) -> Option<&str> {
        match self.by_name.len() {
            1 => self.by_name.keys().next().map(String::as_str),
            _ => None,
        }
    }
}

/// A declaration read against its folders: the runner's identifier as it declares it, the entry it
/// registers, and what a person is told beside it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Expanded {
    pub(crate) declared_id: String,
    pub(crate) entry: Value,
    /// The bytes of the program and of every file.
    pub(crate) bytes: u64,
    /// `{files, exclude}`, each a row `{item, count}` for each of its items in the declaration's
    /// order: how many files the item matches (before `exclude`, and before a file two items match
    /// is listed once), and how many the item takes out.
    pub(crate) matched: Value,
    /// The items of `exclude` that took no file out, as the declaration writes them.
    pub(crate) exclude_unmatched: Vec<String>,
    /// What was passed over below the folders: its place and why.
    pub(crate) passed_over: Vec<Value>,
    /// What a link led out of the folder its place names, each `{item, place, path}`: the JSON
    /// pointer of the item of the declaration, the place, and where it is.
    pub(crate) outside: Vec<Value>,
}

/// The files a declaration lists, and what is said of its items.
struct Listed {
    files: Vec<PathBuf>,
    matched: Value,
    exclude_unmatched: Vec<String>,
}

/// One place of the declaration: its folder's name, the folder, and its relative path's components.
struct Place<'a> {
    folder: String,
    base: &'a Path,
    parts: Vec<String>,
}

/// One file found below a folder: its relative path with `/`, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    relative: String,
    path: PathBuf,
}

/// The reading of one declaration.
struct Reading<'a> {
    command: InstallLocation,
    path: &'a Path,
    folders: &'a Folders,
    used: RefCell<BTreeSet<String>>,
    passed_over: RefCell<BTreeSet<(String, &'static str)>>,
    /// The item, the place and the path of what leads out of its folder.
    outside: RefCell<BTreeSet<(String, String, String)>>,
}

/// Reads the declaration at `path` for the command `command` against `folders`. Refused
/// `runner_declaration_invalid` (`path`, `json_pointer` the member at fault, the reader's failure as
/// the cause where there is one), `runner_file_unmatched` (`path` the place looked at,
/// `json_pointer` the item that names it) or `runner_files_too_many` (`count`, `limit_count`).
pub(crate) fn expand(
    command: InstallLocation,
    path: &Path,
    folders: &Folders,
) -> Result<Expanded, Outcome> {
    Reading {
        command,
        path,
        folders,
        used: RefCell::new(BTreeSet::new()),
        passed_over: RefCell::new(BTreeSet::new()),
        outside: RefCell::new(BTreeSet::new()),
    }
    .expand()
}

impl<'a> Reading<'a> {
    /// `runner_declaration_invalid` of this declaration at `pointer`.
    fn invalid(&self, pointer: &str) -> Outcome {
        super::refusal(self.command, InstallRefusal::RunnerDeclarationInvalid)
            .path(self.path)
            .json_pointer(pointer.to_owned())
    }

    /// `runner_file_unmatched`: nothing at `place`, which the item at `pointer` names.
    fn unmatched(&self, pointer: &str, place: &Place<'_>) -> Outcome {
        super::refusal(self.command, InstallRefusal::RunnerFileUnmatched)
            .path(files::join_relative(place.base, &place.parts.join("/")))
            .json_pointer(pointer.to_owned())
    }

    /// Names `path`, the resolved file or folder at `relative` below the folder of `place`, which the
    /// item at `item` names, when it is not below that folder (module documentation).
    fn note_outside(&self, item: &str, place: &Place<'_>, relative: &str, path: &Path) {
        if !Path::new(&identity(path)).starts_with(identity(place.base)) {
            self.outside.borrow_mut().insert((
                item.to_owned(),
                format!("{}:{relative}", place.folder),
                files::plain(path),
            ));
        }
    }

    fn expand(self) -> Result<Expanded, Outcome> {
        let document = self.document()?;
        let declared_id = self.required_text(&document, ID).and_then(|id| {
            external_runner_id_valid(id)
                .then(|| id.to_owned())
                .ok_or_else(|| self.invalid("/id"))
        })?;
        let digests = match document.get(DIGESTS) {
            None => true,
            Some(Value::String(word)) if word == DIGESTS_FILES => true,
            Some(Value::String(word)) if word == DIGESTS_NONE => false,
            Some(_) => return Err(self.invalid("/digests")),
        };
        let program = self.file(self.required_text(&document, PROGRAM)?, "/program")?;
        let listed = self.listed(&document, &program)?;
        let registered = std::iter::once(&program)
            .chain(&listed.files)
            .map(|path| identity(path))
            .collect::<BTreeSet<_>>();

        let mut entry = Map::new();
        let mut bytes = 0_u64;
        let mut measured = |path: &Path| -> Result<Option<String>, Outcome> {
            let (sha256, size) = measure(path, digests)?;
            bytes += size;
            Ok(sha256)
        };
        entry.insert(PROGRAM.to_owned(), json!(files::plain(&program)));
        if let Some(sha256) = measured(&program)? {
            entry.insert("sha256".to_owned(), Value::String(sha256));
        }
        let mut rows = Vec::with_capacity(listed.files.len());
        for path in &listed.files {
            let mut row = json!({"path": files::plain(path)});
            if let Some(sha256) = measured(path)? {
                row["sha256"] = Value::String(sha256);
            }
            rows.push(row);
        }
        entry.insert(FILES.to_owned(), Value::Array(rows));
        let args = self
            .texts(&document, ARGS)?
            .into_iter()
            .enumerate()
            .map(|(at, argument)| self.argument(argument, &format!("/args/{at}"), &registered))
            .collect::<Result<Vec<_>, _>>()?;
        entry.insert(ARGS.to_owned(), json!(args));
        for member in COPIED {
            if let Some(value) = document.get(member) {
                entry.insert(member.to_owned(), value.clone());
            }
        }
        if let Some(describe) = document.get(DESCRIBE) {
            entry.insert(DESCRIBE.to_owned(), self.describe(describe)?);
        }
        let entry = Value::Object(entry);
        // The entry's shape is the start's reader's to judge.
        ExternalRunners::parse(&json!({ declared_id.as_str(): entry }))
            .map_err(|failure| self.invalid("").caused_by(failure.outcome()))?;
        if let Some(unused) = self
            .folders
            .by_name
            .keys()
            .find(|name| !self.used.borrow().contains(*name))
        {
            return Err(cli_line::usage_invalid(
                Some(format!("{DIR_FLAG} {unused}").as_str()),
                ArgumentProblem::Unusable,
            ));
        }
        Ok(Expanded {
            declared_id,
            entry,
            bytes,
            matched: listed.matched,
            exclude_unmatched: listed.exclude_unmatched,
            passed_over: self
                .passed_over
                .into_inner()
                .into_iter()
                .map(|(place, why)| json!({"place": place, "why": why}))
                .collect(),
            outside: self
                .outside
                .into_inner()
                .into_iter()
                .map(|(item, place, path)| json!({"item": item, "place": place, "path": path}))
                .collect(),
        })
    }

    /// The declaration's members: a JSON object without a member twice or a number that is no
    /// integer, of [`SCHEMA`], with no member the format does not have.
    fn document(&self) -> Result<Map<String, Value>, Outcome> {
        let unread = |cause: Outcome| {
            super::refusal(self.command, InstallRefusal::RunnerDeclarationInvalid)
                .path(self.path)
                .caused_by(cause)
        };
        let bytes = files::read_all(self.path).map_err(unread)?;
        let bytes = files::without_bom(&bytes);
        canonical::parse_canonical_json(bytes).map_err(|error| {
            unread(
                Outcome::new(ContractCode::ForeignDataError)
                    .raw_source(RawSource::Json)
                    .raw_text(error.to_string()),
            )
        })?;
        let document = serde_json::from_slice::<Value>(bytes)
            .map_err(|error| unread(files::json_failure(&error)))?;
        let Value::Object(document) = document else {
            return Err(self.invalid(""));
        };
        if document.get(SCHEMA_VERSION).and_then(Value::as_str) != Some(SCHEMA) {
            return Err(self.invalid("/schema_version"));
        }
        let known = [
            SCHEMA_VERSION,
            ID,
            PROGRAM,
            FILES,
            EXCLUDE,
            ARGS,
            DIGESTS,
            DESCRIBE,
        ];
        if let Some(unknown) = document
            .keys()
            .find(|name| !known.contains(&name.as_str()) && !COPIED.contains(&name.as_str()))
        {
            return Err(self.invalid(&member_pointer(unknown)));
        }
        Ok(document)
    }

    /// The text member `name`, which the format requires.
    fn required_text<'d>(
        &self,
        document: &'d Map<String, Value>,
        name: &str,
    ) -> Result<&'d str, Outcome> {
        document
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| self.invalid(&format!("/{name}")))
    }

    /// The optional member `name`, a list of texts: empty when it is left out.
    fn texts<'d>(
        &self,
        document: &'d Map<String, Value>,
        name: &str,
    ) -> Result<Vec<&'d str>, Outcome> {
        match document.get(name) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(at, item)| {
                    item.as_str()
                        .ok_or_else(|| self.invalid(&format!("/{name}/{at}")))
                })
                .collect(),
            Some(_) => Err(self.invalid(&format!("/{name}"))),
        }
    }

    /// The folder named `name`, which the declaration uses; one nobody gave refuses the command's
    /// words (`required`), naming it.
    fn folder(&self, name: &str) -> Result<&'a Path, Outcome> {
        let folder = self.folders.by_name.get(name).ok_or_else(|| {
            cli_line::usage_invalid(
                Some(format!("{DIR_FLAG} {name}").as_str()),
                ArgumentProblem::Required,
            )
        })?;
        self.used.borrow_mut().insert(name.to_owned());
        Ok(folder)
    }

    /// The place `text` names, for the item at `pointer`.
    fn place(&self, text: &str, pointer: &str) -> Result<Place<'a>, Outcome> {
        let (name, relative) = match (text.split_once(':'), self.folders.only()) {
            (Some(split), _) => split,
            (None, Some(only)) => (only, text),
            (None, None) => return Err(self.invalid(pointer)),
        };
        let parts = relative.split('/').map(str::to_owned).collect::<Vec<_>>();
        if !external_runner_id_valid(name) || !parts.iter().all(|part| component_valid(part)) {
            return Err(self.invalid(pointer));
        }
        Ok(Place {
            folder: name.to_owned(),
            base: self.folder(name)?,
            parts,
        })
    }

    /// The place of a pattern: at most one `**`, not its last component, and `*` in the last alone.
    fn pattern(&self, text: &str, pointer: &str) -> Result<Place<'a>, Outcome> {
        let place = self.place(text, pointer)?;
        let (last, folders) = place
            .parts
            .split_last()
            .ok_or_else(|| self.invalid(pointer))?;
        let any_depth = folders.iter().filter(|part| *part == "**").count();
        if last.contains("**")
            || any_depth > 1
            || folders
                .iter()
                .any(|part| part != "**" && part.contains('*'))
        {
            return Err(self.invalid(pointer));
        }
        Ok(place)
    }

    /// The one file `text` names, resolved: a place without `*`.
    fn file(&self, text: &str, pointer: &str) -> Result<PathBuf, Outcome> {
        let place = self.place(text, pointer)?;
        if place.parts.iter().any(|part| part.contains('*')) {
            return Err(self.invalid(pointer));
        }
        let mut found = Vec::new();
        self.find(&place, place.base, String::new(), &place.parts, &mut found)?;
        match found.first() {
            Some(found) => {
                let path = resolved(&found.path)?;
                self.note_outside(pointer, &place, &found.relative, &path);
                Ok(path)
            }
            None => Err(self.unmatched(pointer, &place)),
        }
    }

    /// The files `files` matches less those `exclude` does and `program`, resolved, in their order
    /// (module documentation), each once; how many each item matched or took out, and the items of
    /// `exclude` that took none out.
    fn listed(&self, document: &Map<String, Value>, program: &Path) -> Result<Listed, Outcome> {
        // Each file with the place in `places` of the item that matched it.
        let mut places = Vec::new();
        let mut matched = Vec::new();
        let mut matches = Vec::new();
        for (at, item) in self.texts(document, FILES)?.into_iter().enumerate() {
            let pointer = format!("/{FILES}/{at}");
            let place = self.pattern(item, &pointer)?;
            let mut found = Vec::new();
            self.find(&place, place.base, String::new(), &place.parts, &mut found)?;
            if found.is_empty() {
                return Err(self.unmatched(&pointer, &place));
            }
            matches.push(json!({"item": item, "count": found.len()}));
            matched.extend(found.into_iter().map(|file| (at, file)));
            places.push((pointer, place));
        }
        let mut excludes = Vec::new();
        let mut unmatched = Vec::new();
        for (at, item) in self.texts(document, EXCLUDE)?.into_iter().enumerate() {
            let place = self.pattern(item, &format!("/{EXCLUDE}/{at}"))?;
            let before = matched.len();
            matched.retain(|(at, file)| {
                let parts = file.relative.split('/').collect::<Vec<_>>();
                places[*at].1.folder != place.folder || !path_matches(&place.parts, &parts)
            });
            let taken = before - matched.len();
            if taken == 0 {
                unmatched.push(item.to_owned());
            }
            excludes.push(json!({"item": item, "count": taken}));
        }
        matched.sort_by_cached_key(|(at, file)| {
            (file.relative.to_lowercase(), places[*at].1.folder.clone())
        });
        let mut seen = BTreeSet::from([identity(program)]);
        let mut listed = Vec::new();
        for (at, file) in matched {
            let path = resolved(&file.path)?;
            if seen.insert(identity(&path)) {
                let (pointer, place) = &places[at];
                self.note_outside(pointer, place, &file.relative, &path);
                listed.push(path);
            }
        }
        if listed.len() > MAX_FILES {
            return Err(
                super::refusal(self.command, InstallRefusal::RunnerFilesTooMany)
                    .path(self.path)
                    .count(listed.len())
                    .limit_count(MAX_FILES),
            );
        }
        Ok(Listed {
            files: listed,
            matched: json!({"files": matches, "exclude": excludes}),
            exclude_unmatched: unmatched,
        })
    }

    /// The files below `at` (whose path relative to the place's folder is `relative`) that `parts`
    /// matches, added to `found`. A folder that is not there holds none; one that cannot be listed
    /// is the operating system's failure.
    fn find(
        &self,
        place: &Place<'_>,
        at: &Path,
        relative: String,
        parts: &[String],
        found: &mut Vec<Found>,
    ) -> Result<(), Outcome> {
        let Some((part, rest)) = parts.split_first() else {
            return Ok(());
        };
        let entries = match std::fs::read_dir(at) {
            Ok(entries) => entries,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(files::os_failure(at, &error, IoOp::ReadDir)),
        };
        let any_depth = part == "**";
        if any_depth {
            // No folder at all, then each one below.
            self.find(place, at, relative.clone(), rest, found)?;
        }
        for entry in entries {
            let entry = entry.map_err(|error| files::os_failure(at, &error, IoOp::ReadDir))?;
            let name = entry.file_name();
            let below = |name: &str| {
                if relative.is_empty() {
                    name.to_owned()
                } else {
                    format!("{relative}/{name}")
                }
            };
            let pass_over = |why: &'static str| {
                let place = format!("{}:{}", place.folder, below(&name.to_string_lossy()));
                self.passed_over.borrow_mut().insert((place, why));
            };
            let wanted = any_depth || name_matches(part, &name.to_string_lossy());
            if !wanted {
                continue;
            }
            let Some(name) = name.to_str() else {
                pass_over(PASSED_NAME);
                continue;
            };
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| files::os_failure(&path, &error, IoOp::Metadata))?;
            // What a link leads to; one that leads nowhere is neither a file nor a folder.
            let leads_to = if kind.is_symlink() {
                std::fs::metadata(&path)
                    .ok()
                    .map(|target| target.file_type())
            } else {
                Some(kind)
            };
            let is_folder = leads_to.is_some_and(|kind| kind.is_dir());
            if leads_to.is_none() {
                pass_over(PASSED_LINK);
            } else if any_depth {
                if is_folder && kind.is_symlink() {
                    pass_over(PASSED_LINK);
                } else if is_folder {
                    self.find(place, &path, below(name), parts, found)?;
                }
            } else if rest.is_empty() {
                if leads_to.is_some_and(|kind| kind.is_file()) {
                    found.push(Found {
                        relative: below(name),
                        path,
                    });
                }
            } else if is_folder {
                self.find(place, &path, below(name), rest, found)?;
            }
        }
        Ok(())
    }

    /// The argument `text` at `pointer` with every placeholder filled in; `registered` are the
    /// files the entry names.
    fn argument(
        &self,
        text: &str,
        pointer: &str,
        registered: &BTreeSet<String>,
    ) -> Result<String, Outcome> {
        let mut filled = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['{', '}']) {
            filled.push_str(&rest[..at]);
            let (body, after) = rest[at..]
                .strip_prefix('{')
                .and_then(|open| open.split_once('}'))
                .ok_or_else(|| self.invalid(pointer))?;
            filled.push_str(&self.placeholder(body, pointer, registered)?);
            rest = after;
        }
        filled.push_str(rest);
        Ok(filled)
    }

    /// What the placeholder `{body}` stands for.
    fn placeholder(
        &self,
        body: &str,
        pointer: &str,
        registered: &BTreeSet<String>,
    ) -> Result<String, Outcome> {
        if let Some(named) = body.strip_prefix("file:") {
            let path = self.file(named, pointer)?;
            return if registered.contains(&identity(&path)) {
                Ok(files::plain(&path))
            } else {
                Err(self.invalid(pointer))
            };
        }
        let Some(named) = body.strip_prefix("dir:") else {
            return Err(self.invalid(pointer));
        };
        if !named.contains(':') {
            if !external_runner_id_valid(named) {
                return Err(self.invalid(pointer));
            }
            return Ok(files::plain(self.folder(named)?));
        }
        let place = self.place(named, pointer)?;
        if place.parts.iter().any(|part| part.contains('*')) {
            return Err(self.invalid(pointer));
        }
        let relative = place.parts.join("/");
        let path = files::join_relative(place.base, &relative);
        match std::fs::canonicalize(&path) {
            Ok(folder) if folder.is_dir() => {
                self.note_outside(pointer, &place, &relative, &folder);
                Ok(files::plain(&folder))
            }
            Ok(_) => Err(self.unmatched(pointer, &place)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(self.unmatched(pointer, &place))
            }
            Err(error) => Err(files::os_failure(&path, &error, IoOp::Canonicalize)),
        }
    }

    /// `describe` as the entry takes it: its file's place as its path, every other member as
    /// written.
    fn describe(&self, describe: &Value) -> Result<Value, Outcome> {
        let mut described = describe.clone();
        let file = describe
            .get(DESCRIBE_FILE)
            .and_then(Value::as_str)
            .ok_or_else(|| self.invalid("/describe/file"))?;
        described[DESCRIBE_FILE] = json!(files::plain(&self.file(file, "/describe/file")?));
        Ok(described)
    }
}

/// The JSON pointer of the member `name` of the document; the document's own for a name too long to
/// show or with a control character.
fn member_pointer(name: &str) -> String {
    if name.len() > MAX_SHOWN_MEMBER_BYTES || name.chars().any(char::is_control) {
        return String::new();
    }
    format!("/{}", name.replace('~', "~0").replace('/', "~1"))
}

/// Whether `part` may be a component of a relative path: not empty, not `.` or `..`, and without a
/// character no file name has but `*`.
fn component_valid(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains(['\\', ':', '?', '"', '<', '>', '|'])
        && !part.chars().any(char::is_control)
}

/// Whether the file or folder name `name` is one `pattern` names, whatever the case: `*` stands for
/// any characters, none included.
fn name_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let name = name.to_lowercase();
    let mut pieces = pattern.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut pieces = pieces.collect::<Vec<_>>();
    let Some(last) = pieces.pop() else {
        // Without a `*` the whole name is the pattern.
        return rest.is_empty();
    };
    for piece in pieces {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Whether the relative path `path` is one `pattern` matches, component by component, `**` any
/// number of folders.
fn path_matches(pattern: &[String], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((part, rest)) if part == "**" => {
            (0..path.len()).any(|skipped| path_matches(rest, &path[skipped..]))
        }
        Some((part, rest)) => path
            .split_first()
            .is_some_and(|(name, below)| name_matches(part, name) && path_matches(rest, below)),
    }
}

/// The folder `path` the option `flag` gives, resolved and in its ordinary spelling: absolute
/// (`not_absolute` otherwise) and a folder that is there (`unusable`).
pub(crate) fn folder_given(flag: &str, path: &Path) -> Result<PathBuf, Outcome> {
    let refused = |problem: ArgumentProblem| cli_line::usage_invalid(Some(flag), problem);
    if !path.is_absolute() {
        return Err(refused(ArgumentProblem::NotAbsolute));
    }
    let resolved = std::fs::canonicalize(path).map_err(|error| {
        refused(ArgumentProblem::Unusable).caused_by(files::os_failure(
            path,
            &error,
            IoOp::Canonicalize,
        ))
    })?;
    if !resolved.is_dir() {
        return Err(refused(ArgumentProblem::Unusable));
    }
    Ok(PathBuf::from(files::plain(&resolved)))
}

/// The path of a file or folder that is there, resolved and in its ordinary spelling.
fn resolved(path: &Path) -> Result<PathBuf, Outcome> {
    std::fs::canonicalize(path)
        .map(|path| PathBuf::from(files::plain(&path)))
        .map_err(|error| files::os_failure(path, &error, IoOp::Canonicalize))
}

/// What tells one resolved file from another, whatever the case it is written in.
fn identity(path: &Path) -> String {
    files::plain(path).to_lowercase()
}

/// The SHA-256 of the file at `path` when `digest`, and its size.
pub(crate) fn measure(path: &Path, digest: bool) -> Result<(Option<String>, u64), Outcome> {
    if digest {
        files::sha256_file(path)
            .map(|(sha256, size)| (Some(sha256), size))
            .map_err(|error| files::os_failure(path, &error, IoOp::Read))
    } else {
        std::fs::metadata(path)
            .map(|metadata| (None, metadata.len()))
            .map_err(|error| files::os_failure(path, &error, IoOp::Metadata))
    }
}
