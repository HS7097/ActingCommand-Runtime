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
//!
//! External runners L2: **the second version** ([`SCHEMA_SECOND`], [`Second`]). One of the first reads
//! as before. One of the second says where each of its folders is from, so that a person gives the
//! program's own folder and nothing else:
//! - `home` names the folder that is the program's own: the entry's `home`, which the caller gives by
//!   `--home` (or `--dir <that name>`, the same folder), and [`Second::missing_in`] says whether
//!   it is one: every file of `detect` is in it. A folder that is no such program is
//!   `runner_not_recognised`, whatever row asks. Fix round 1: the folder the declaration is in is the
//!   host's, so a program's own folder that is that one, lies in it or holds it is
//!   `runner_home_of_host`: attached by the folders of two hosts, two applications would be told of
//!   one program.
//! - `folders` names every other one: `caller`, given by `--dir`, which an `optional` one may be left
//!   out of; or `declaration`, the folder the declaration itself is in, where its host is.
//! - With an optional folder nobody gave, what names it goes: an item of `files` and of `exclude`,
//!   `describe`, and an argument with the group it is written in (an item of `args` may be a list of
//!   texts, which stay or go together).
//! - The digests are of what is not in the program's own folder by its place: that folder is updated
//!   freely, so its files are only registered to be there. Fix round 1: `program`, and every file of
//!   the folder the declaration is in, by its place or where a link leads, have theirs whatever the
//!   declaration calls their folder and whatever `digests` says ([`Filed`]).
//! - `versions` ([`Versions`]) and `adb_server`, which every one of the second version answers: whether
//!   the program has a switch or a command that stops or restarts this computer's adb server, and how
//!   its host keeps it from doing so. A person is shown the answer as it is written; no code reads it.
//!
//! External runners L3: a declaration that comes with its host in an attachment is read before its
//! folder is on this machine, against the files the attachment has ([`Declaration::host`]); what is
//! placed is then read as any other.

use super::files;
use super::runner_version::Versions;
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallLocation, InstallRefusal, RunnerHostProblem};
use actingcommand_contract::canonical;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::external_runner_id_valid;
use actingcommand_contract::outcome::{IoOp, Outcome, RawSource};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::{
    ExternalRunners, home_in_text, path_in_home, runner_home_valid,
};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The schema a declaration of the first version names.
pub(crate) const SCHEMA: &str = "actingcommand.external-runner-declaration.v1";
/// External runners L2: the schema one of the second names.
pub(crate) const SCHEMA_SECOND: &str = "actingcommand.external-runner-declaration.v2";
/// The most files a declaration may match, its program not counted: a declaration lists what the
/// program reads as code or configuration, never its resources.
pub(crate) const MAX_FILES: usize = 512;
/// The parameter that names the folders, and its flag.
pub(crate) const DIR: &str = "dir";
const DIR_FLAG: &str = "--dir";
/// The option that gives the program's own folder.
const HOME_FLAG: &str = "--home";
/// The longest member name a refusal's pointer names.
const MAX_SHOWN_MEMBER_BYTES: usize = 64;
/// External runners L2: the longest answer of `adb_server`, in bytes.
const MAX_ADB_SERVER_BYTES: usize = 2_048;

/// The declaration's members.
const SCHEMA_VERSION: &str = "schema_version";
const ID: &str = "id";
const PROGRAM: &str = "program";
const FILES: &str = "files";
const EXCLUDE: &str = "exclude";
const ARGS: &str = "args";
const DIGESTS: &str = "digests";
const DESCRIBE: &str = "describe";
/// External runners L2: the members only a declaration of the second version has.
const HOME: &str = "home";
const DETECT: &str = "detect";
const VERSIONS: &str = "versions";
const ADB_SERVER: &str = "adb_server";
const FOLDERS: &str = "folders";
const OF_THE_SECOND: [&str; 5] = [HOME, DETECT, VERSIONS, ADB_SERVER, FOLDERS];
/// The members of one of `folders`, and the words of `from`.
const FROM: &str = "from";
const OPTIONAL: &str = "optional";
const FROM_CALLER: &str = "caller";
const FROM_DECLARATION: &str = "declaration";
/// The member of `describe` that names a place, and those that are pointers into the file there.
const DESCRIBE_FILE: &str = "file";
pub(crate) const DESCRIBE_NAME: &str = "name";
pub(crate) const DESCRIBE_VERSION: &str = "version";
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
}

/// External runners L2: the program's own folder as a row knows it: the one it was given, resolved, and
/// the one the runner it changes is registered with.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct KnownHome<'a> {
    pub(crate) given: Option<&'a Path>,
    pub(crate) registered: Option<&'a Path>,
}

/// The folders of a declaration, by name, each resolved; `None` one that was left out.
type Held = BTreeMap<String, Option<PathBuf>>;

/// A declaration file as it is written.
#[derive(Debug, Clone)]
pub(crate) struct Declaration {
    command: InstallLocation,
    pub(crate) path: PathBuf,
    /// The identifier it declares.
    pub(crate) id: String,
    /// External runners L2: what only one of the second version says; `None` for one of the first.
    pub(crate) second: Option<Second>,
    document: Map<String, Value>,
}

/// External runners L2: what only a declaration of the second version says (module documentation).
#[derive(Debug, Clone)]
pub(crate) struct Second {
    /// The name of the folder that is the program's own.
    home: String,
    /// The relative paths of the files by which that folder is known, one at least.
    detect: Vec<String>,
    pub(crate) versions: Option<Versions>,
    pub(crate) adb_server: String,
    /// Where every other folder is from.
    folders: BTreeMap<String, FolderFrom>,
}

/// External runners L2: where a folder of a declaration is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderFrom {
    /// The caller gives it, or, when it is optional, may leave it out.
    Caller { optional: bool },
    /// It is the folder the declaration is in.
    Declaration,
}

impl FolderFrom {
    /// What `value`, one of `folders`, says; `None` when it is not of the format.
    fn of(value: &Value) -> Option<Self> {
        let members = value.as_object()?;
        if members
            .keys()
            .any(|name| ![FROM, OPTIONAL].contains(&name.as_str()))
        {
            return None;
        }
        let optional = match members.get(OPTIONAL) {
            None => false,
            Some(optional) => optional.as_bool()?,
        };
        match (members.get(FROM)?.as_str()?, optional) {
            (FROM_CALLER, optional) => Some(Self::Caller { optional }),
            (FROM_DECLARATION, false) => Some(Self::Declaration),
            _ => None,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Caller { .. } => FROM_CALLER,
            Self::Declaration => FROM_DECLARATION,
        }
    }
}

impl Second {
    /// What `document` says; `invalid` is the declaration's refusal at a JSON pointer.
    fn of(
        document: &Map<String, Value>,
        invalid: &dyn Fn(&str) -> Outcome,
    ) -> Result<Self, Outcome> {
        let at = |name: &str| invalid(&format!("/{name}"));
        let text = |name: &str| {
            let text = document.get(name).and_then(Value::as_str);
            text.ok_or_else(|| at(name))
        };
        let home = text(HOME)?;
        if !external_runner_id_valid(home) {
            return Err(at(HOME));
        }
        let detect = document
            .get(DETECT)
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
            .ok_or_else(|| at(DETECT))?
            .iter()
            .enumerate()
            .map(|(item, file)| {
                file.as_str()
                    .filter(|file| names_a_file(file))
                    .map(str::to_owned)
                    .ok_or_else(|| at(&format!("{DETECT}/{item}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let versions = document
            .get(VERSIONS)
            .map(|versions| Versions::of(versions, invalid))
            .transpose()?;
        let adb_server = text(ADB_SERVER)?;
        let answers = !adb_server.trim().is_empty()
            && adb_server.len() <= MAX_ADB_SERVER_BYTES
            && !adb_server
                .chars()
                .any(|letter| letter.is_control() && letter != '\n');
        if !answers {
            return Err(at(ADB_SERVER));
        }
        let mut folders = BTreeMap::new();
        if let Some(said) = document.get(FOLDERS) {
            for (name, said) in said.as_object().ok_or_else(|| at(FOLDERS))? {
                let from = FolderFrom::of(said)
                    .filter(|_| external_runner_id_valid(name) && name != home)
                    .ok_or_else(|| invalid(&format!("/{FOLDERS}{}", member_pointer(name))))?;
                folders.insert(name.clone(), from);
            }
        }
        let of_the_program = text(PROGRAM)?
            .split_once(':')
            .and_then(|(folder, _)| folders.get(folder));
        if of_the_program == Some(&FolderFrom::Caller { optional: true }) {
            return Err(at(PROGRAM));
        }
        Ok(Self {
            home: home.to_owned(),
            detect,
            versions,
            adb_server: adb_server.to_owned(),
            folders,
        })
    }

    /// The place in `detect` of the first file that is not in the folder `home`; `None` when every one
    /// is, and the folder is one of this program.
    pub(crate) fn missing_in(&self, home: &Path) -> Result<Option<usize>, Outcome> {
        for (at, file) in self.detect.iter().enumerate() {
            let path = files::join_relative(home, file);
            match std::fs::metadata(&path) {
                Ok(found) if found.is_file() => {}
                Ok(_) => return Ok(Some(at)),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    return Ok(Some(at));
                }
                Err(error) => return Err(files::os_failure(&path, &error, IoOp::Metadata)),
            }
        }
        Ok(None)
    }

    /// The file of `detect` at `at`.
    pub(crate) fn detected(&self, at: usize) -> Option<&str> {
        self.detect.get(at).map(String::as_str)
    }
}

/// External runners L2: `runner_not_recognised` of the row `command`: the folder `home` is none of a
/// program `count` declarations say how to know.
pub(crate) fn not_recognised(command: InstallLocation, home: &Path, count: usize) -> Outcome {
    super::refusal(command, InstallRefusal::RunnerNotRecognised)
        .path(files::plain(home))
        .count(count)
}

/// `runner_declaration_invalid` of the declaration at `path` for the row `command`, at `pointer`.
fn invalid(command: InstallLocation, path: &Path, pointer: &str) -> Outcome {
    super::refusal(command, InstallRefusal::RunnerDeclarationInvalid)
        .path(path)
        .json_pointer(pointer.to_owned())
}

impl Declaration {
    /// Reads the declaration at `path` for the row `command`: refused `runner_declaration_invalid`
    /// (`path`, `json_pointer` the member at fault, the reader's failure as the cause where there is
    /// one).
    pub(crate) fn read(command: InstallLocation, path: &Path) -> Result<Self, Outcome> {
        let bytes = files::read_all(path).map_err(|cause| unread(command, path, cause))?;
        Self::of_bytes(command, path, &bytes)
    }

    /// External runners L3: the declaration whose file is, or is to be named, `path` and holds `bytes`,
    /// for the row `command`; refused as [`Self::read`] refuses it.
    pub(crate) fn of_bytes(
        command: InstallLocation,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Self, Outcome> {
        let (document, of_the_second) = document(command, path, bytes)?;
        let invalid = |pointer: &str| invalid(command, path, pointer);
        let id = document
            .get(ID)
            .and_then(Value::as_str)
            .filter(|id| external_runner_id_valid(id))
            .ok_or_else(|| invalid("/id"))?
            .to_owned();
        let second = of_the_second
            .then(|| Second::of(&document, &invalid))
            .transpose()?;
        Ok(Self {
            command,
            path: path.to_path_buf(),
            id,
            second,
            document,
        })
    }

    /// The name a person is shown, when it writes one.
    pub(crate) fn label(&self) -> Option<&str> {
        self.document.get("label").and_then(Value::as_str)
    }

    /// Reads it against the folders `given` and, one of the second version, the program's own folder
    /// `home`. Refused `runner_file_unmatched` (`path` the place looked at, `json_pointer` the item that
    /// names it), `runner_files_too_many` (`count`, `limit_count`), `runner_declaration_invalid`, and one
    /// of the second version `runner_not_recognised` and, fix round 1, `runner_home_of_host`.
    pub(crate) fn expand(&self, given: &Folders, home: KnownHome<'_>) -> Result<Expanded, Outcome> {
        let (folders, home, host) = match &self.second {
            None => {
                let given = given.by_name.iter();
                let folders = given.map(|(name, folder)| (name.clone(), Some(folder.clone())));
                (folders.collect::<Held>(), None, None)
            }
            Some(second) => {
                let host = self.folder()?;
                let home = self.home_of(second, given, home, &host)?;
                let folders = self.folders_of(second, given, &home, &host)?;
                (folders, Some(home), Some(host))
            }
        };
        Reading {
            declaration: self,
            folders: &folders,
            home: home.as_deref(),
            host: host.as_deref(),
            used: RefCell::new(BTreeSet::new()),
            passed_over: RefCell::new(BTreeSet::new()),
            outside: RefCell::new(BTreeSet::new()),
        }
        .expand()
    }

    /// External runners L2: the program's own folder: the one the row was given, as `--home` or under
    /// the name the declaration has for it, which are one folder (`--home` `conflicting`); else the one
    /// the runner is registered with. One that is not the program's is refused ([`not_recognised`]).
    /// Fix round 1: so is one that is `host`, the folder the declaration is in, lies in it or holds it
    /// (`runner_home_of_host`: `path` that home, `json_pointer` the declaration's `home`), by the
    /// comparison of two homes; both are resolved.
    fn home_of(
        &self,
        second: &Second,
        given: &Folders,
        known: KnownHome<'_>,
        host: &Path,
    ) -> Result<PathBuf, Outcome> {
        let named = given.by_name.get(&second.home).map(PathBuf::as_path);
        let home = match (known.given, named) {
            (Some(home), Some(named)) if identity(home) != identity(named) => {
                return Err(cli_line::usage_invalid(
                    Some(HOME_FLAG),
                    ArgumentProblem::Conflicting,
                ));
            }
            (Some(home), _) => home.to_path_buf(),
            (None, Some(named)) if runner_home_valid(named) => named.to_path_buf(),
            (None, Some(_)) => return Err(folder_refused(&second.home, ArgumentProblem::Unusable)),
            (None, None) => match known.registered {
                Some(registered) => folder_given(HOME_FLAG, registered)?,
                None => {
                    return Err(cli_line::usage_invalid(
                        Some(HOME_FLAG),
                        ArgumentProblem::Required,
                    ));
                }
            },
        };
        if let Some(at) = second.missing_in(&home)? {
            return Err(
                not_recognised(self.command, &home, 1).json_pointer(format!("/{DETECT}/{at}"))
            );
        }
        if path_in_home(&home, host).is_some() || path_in_home(host, &home).is_some() {
            return Err(
                super::refusal(self.command, InstallRefusal::RunnerHomeOfHost)
                    .path(files::plain(&home))
                    .json_pointer(format!("/{HOME}")),
            );
        }
        Ok(home)
    }

    /// External runners L2: every folder of the declaration, `home` the program's own and `host` the one
    /// it is in. One the caller is to give and did not is refused by name (`required`), and so is one
    /// given that is not the caller's to give (`unusable`).
    fn folders_of(
        &self,
        second: &Second,
        given: &Folders,
        home: &Path,
        host: &Path,
    ) -> Result<Held, Outcome> {
        let of_the_caller = |name: &String| {
            *name == second.home
                || matches!(second.folders.get(name), Some(FolderFrom::Caller { .. }))
        };
        if let Some(name) = given.by_name.keys().find(|name| !of_the_caller(name)) {
            return Err(folder_refused(name, ArgumentProblem::Unusable));
        }
        let mut folders = Held::from([(second.home.clone(), Some(home.to_path_buf()))]);
        for (name, from) in &second.folders {
            let folder = match (from, given.by_name.get(name)) {
                (FolderFrom::Declaration, _) => Some(host.to_path_buf()),
                (FolderFrom::Caller { optional: false }, None) => {
                    return Err(folder_refused(name, ArgumentProblem::Required));
                }
                (FolderFrom::Caller { .. }, folder) => folder.cloned(),
            };
            folders.insert(name.clone(), folder);
        }
        Ok(folders)
    }

    /// The folder the declaration is in, resolved.
    fn folder(&self) -> Result<PathBuf, Outcome> {
        let around = self.path.parent().unwrap_or(Path::new(""));
        if around.as_os_str().is_empty() {
            return resolved(Path::new("."));
        }
        resolved(around)
    }

    /// External runners L2: what an answer says of the folders beside the program's own: a row `{name,
    /// from, optional, path}` for each, in name order, `path` `null` for one the caller gives and has not
    /// `given`. None for a declaration of the first version, which does not say.
    pub(crate) fn folder_rows(&self, given: &Folders) -> Result<Value, Outcome> {
        let mut rows = Vec::new();
        for (name, from) in self.second.iter().flat_map(|second| &second.folders) {
            let path = match from {
                FolderFrom::Declaration => Some(self.folder()?),
                FolderFrom::Caller { .. } => given.by_name.get(name).cloned(),
            };
            rows.push(json!({
                "name": name,
                FROM: from.as_str(),
                OPTIONAL: *from == FolderFrom::Caller { optional: true },
                "path": path.as_deref().map(files::plain),
            }));
        }
        Ok(Value::Array(rows))
    }

    /// External runners L3 (`contracts/external-runner-declaration.md`, "The attachment of a host"):
    /// what this declaration says of the folder it is in, the files of which are `there`, by their
    /// relative paths, before that folder is anywhere on this machine. Refused
    /// `runner_host_attachment_invalid` with `json_pointer` the member at fault: `declaration_unfit` for
    /// one that is none of a host (`path` the declaration), `file_missing` for one that names a file
    /// that is not there (`path` its place); and, for members no start would read, as [`Self::expand`]
    /// refuses them.
    pub(crate) fn host(&self, there: &[String]) -> Result<Host, Outcome> {
        let refused = |problem: RunnerHostProblem, path: &Path, pointer: &str| {
            super::refusal(self.command, InstallRefusal::RunnerHostAttachmentInvalid)
                .runner_host_problem(problem)
                .path(path)
                .json_pointer(pointer.to_owned())
        };
        let unfit =
            |pointer: &str| refused(RunnerHostProblem::DeclarationUnfit, &self.path, pointer);
        let missing = |parts: &[String], pointer: &str| {
            let around = self.path.parent().unwrap_or(Path::new(""));
            let place = files::join_relative(around, &parts.join("/"));
            refused(RunnerHostProblem::FileMissing, &place, pointer)
        };
        let second = self
            .second
            .as_ref()
            .ok_or_else(|| unfit(&format!("/{SCHEMA_VERSION}")))?;
        // The components of the place `text` names of that folder; `None` for one of another folder.
        let own = |text: &str, pointer: &str| -> Result<Option<Vec<String>>, Outcome> {
            let (folder, relative) = text.split_once(':').ok_or_else(|| unfit(pointer))?;
            let parts = relative.split('/').map(str::to_owned).collect::<Vec<_>>();
            let from = second.folders.get(folder);
            let written = parts.iter().all(|part| component_valid(part)) && pattern_valid(&parts);
            if !written || (from.is_none() && folder != second.home) {
                return Err(unfit(pointer));
            }
            Ok((from == Some(&FolderFrom::Declaration)).then_some(parts))
        };
        let matched = |parts: &[String]| {
            there
                .iter()
                .filter(|file| path_matches(parts, &file.split('/').collect::<Vec<_>>()))
                .cloned()
                .collect::<Vec<_>>()
        };
        // The one file `text` names, as it is spelled there.
        let one = |text: Option<&str>, pointer: &str| -> Result<String, Outcome> {
            let parts = match text {
                Some(text) => own(text, pointer)?,
                None => None,
            };
            let parts = parts
                .filter(|parts| !parts.iter().any(|part| part.contains('*')))
                .ok_or_else(|| unfit(pointer))?;
            let found = matched(&parts).into_iter().next();
            found.ok_or_else(|| missing(&parts, pointer))
        };
        let program = one(
            self.document.get(PROGRAM).and_then(Value::as_str),
            &format!("/{PROGRAM}"),
        )?;

        let mut named = BTreeSet::new();
        for member in [FILES, EXCLUDE] {
            let items: &[Value] = match self.document.get(member) {
                None => &[],
                Some(items) => items
                    .as_array()
                    .ok_or_else(|| unfit(&format!("/{member}")))?,
            };
            for (at, item) in items.iter().enumerate() {
                let pointer = format!("/{member}/{at}");
                let text = item.as_str().ok_or_else(|| unfit(&pointer))?;
                let Some(parts) = own(text, &pointer)? else {
                    continue;
                };
                let found = matched(&parts);
                if member == EXCLUDE {
                    named.retain(|file| !found.contains(file));
                } else if found.is_empty() {
                    return Err(missing(&parts, &pointer));
                } else {
                    named.extend(found);
                }
            }
        }
        named.insert(program.clone());

        let describe = self.document.get(DESCRIBE);
        let said = |name: &str| describe?.get(name)?.as_str().map(str::to_owned);
        let of_describe = |name: &str| format!("/{DESCRIBE}/{name}");
        let at_file = of_describe(DESCRIBE_FILE);
        let about = one(said(DESCRIBE_FILE).as_deref(), &at_file)?;
        // A start shows a person nothing but a registered file.
        if !named.contains(&about) {
            return Err(unfit(&at_file));
        }
        let pointer = |name: &str| said(name).ok_or_else(|| unfit(&of_describe(name)));
        let (name_at, version_at) = (pointer(DESCRIBE_NAME)?, pointer(DESCRIBE_VERSION)?);

        // What the entry takes as it is written, by the start's reader, any file standing for the rest.
        let file = json!(files::plain(&self.path));
        let mut entry = json!({ PROGRAM: file, DESCRIBE: describe });
        entry[DESCRIBE][DESCRIBE_FILE] = file;
        for member in COPIED {
            if let Some(value) = self.document.get(member) {
                entry[member] = value.clone();
            }
        }
        ExternalRunners::parse(&json!({ self.id.as_str(): entry })).map_err(|failure| {
            invalid(self.command, &self.path, "").caused_by(failure.outcome())
        })?;
        Ok(Host {
            program,
            named,
            about,
            name_at,
            version_at,
        })
    }
}

/// External runners L3: what a declaration says of the folder it is in ([`Declaration::host`]), each
/// file by its relative path as it is spelled there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) program: String,
    /// The files its entry would register of that folder, the program among them.
    pub(crate) named: BTreeSet<String>,
    /// The file that says the host's own name and version, and the JSON pointers of the two in it.
    pub(crate) about: String,
    pub(crate) name_at: String,
    pub(crate) version_at: String,
}

/// The refusal of the folder `name` of the command's words.
fn folder_refused(name: &str, problem: ArgumentProblem) -> Outcome {
    cli_line::usage_invalid(Some(format!("{DIR_FLAG} {name}").as_str()), problem)
}

/// A declaration read against its folders: the entry it registers, and what a person is told beside it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Expanded {
    pub(crate) entry: Value,
    /// External runners L2: the program's own folder, when the declaration says which that is.
    pub(crate) home: Option<PathBuf>,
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

/// A file an entry registers, resolved.
struct Filed {
    path: PathBuf,
    /// Whether its digest is the entry's too when `digests` asks for them, which that of a file of the
    /// program's own folder is not (External runners L2).
    held: bool,
    /// Fix round 1 of L2: whether it is the host's, whose digest is the entry's whatever the declaration
    /// says: a file of the folder a declaration of the second version is in, by its place or where a
    /// link leads.
    of_the_host: bool,
}

/// The files a declaration lists, and what is said of its items.
struct Listed {
    files: Vec<Filed>,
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

/// The reading of one declaration against its folders.
struct Reading<'a> {
    declaration: &'a Declaration,
    folders: &'a Held,
    /// External runners L2: the program's own folder, when the declaration says which that is.
    home: Option<&'a Path>,
    /// Fix round 1 of L2: the folder a declaration of the second version is in, its host's.
    host: Option<&'a Path>,
    used: RefCell<BTreeSet<String>>,
    passed_over: RefCell<BTreeSet<(String, &'static str)>>,
    /// The item, the place and the path of what leads out of its folder.
    outside: RefCell<BTreeSet<(String, String, String)>>,
}

impl<'a> Reading<'a> {
    /// `runner_declaration_invalid` of this declaration at `pointer`.
    fn invalid(&self, pointer: &str) -> Outcome {
        invalid(self.declaration.command, &self.declaration.path, pointer)
    }

    /// External runners L2: whether the folder named `folder` is the program's own.
    fn own(&self, folder: &str) -> bool {
        let second = self.declaration.second.as_ref();
        second.is_some_and(|second| second.home == folder)
    }

    /// The file found at `found` below the folder named `folder`, resolved at `path`.
    fn filed(&self, folder: &str, found: &Path, path: PathBuf) -> Filed {
        let in_the_hosts = |at: &Path| {
            self.host
                .is_some_and(|host| path_in_home(at, host).is_some())
        };
        Filed {
            held: !self.own(folder),
            of_the_host: in_the_hosts(found) || in_the_hosts(&path),
            path,
        }
    }

    /// The one folder's name, when a declaration of the first version was given one alone.
    fn only(&self) -> Option<&'a str> {
        let alone = self.declaration.second.is_none() && self.folders.len() == 1;
        let name = self.folders.keys().next().filter(|_| alone);
        name.map(String::as_str)
    }

    /// `runner_file_unmatched`: nothing at `place`, which the item at `pointer` names.
    fn unmatched(&self, pointer: &str, place: &Place<'_>) -> Outcome {
        super::refusal(
            self.declaration.command,
            InstallRefusal::RunnerFileUnmatched,
        )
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
        let document = &self.declaration.document;
        let digests = match document.get(DIGESTS) {
            None => true,
            Some(Value::String(word)) if word == DIGESTS_FILES => true,
            Some(Value::String(word)) if word == DIGESTS_NONE => false,
            Some(_) => return Err(self.invalid("/digests")),
        };
        // Its folder is never left out ([`Second::of`]).
        let program = document
            .get(PROGRAM)
            .and_then(Value::as_str)
            .and_then(|program| self.file(program, "/program").transpose())
            .ok_or_else(|| self.invalid("/program"))??;
        let listed = self.listed(document, &program.path)?;
        let registered = std::iter::once(&program)
            .chain(&listed.files)
            .map(|file| identity(&file.path))
            .collect::<BTreeSet<_>>();

        let mut entry = Map::new();
        let mut bytes = 0_u64;
        let mut measured = |file: &Filed, always: bool| -> Result<Option<String>, Outcome> {
            let held = always || file.of_the_host || (digests && file.held);
            let (sha256, size) = measure(&file.path, held)?;
            bytes += size;
            Ok(sha256)
        };
        entry.insert(PROGRAM.to_owned(), json!(files::plain(&program.path)));
        // Fix round 1 of L2: what is started is what a person looked at, whichever folder it is in.
        if let Some(sha256) = measured(&program, self.declaration.second.is_some())? {
            entry.insert("sha256".to_owned(), Value::String(sha256));
        }
        let mut rows = Vec::with_capacity(listed.files.len());
        for file in &listed.files {
            let mut row = json!({"path": files::plain(&file.path)});
            if let Some(sha256) = measured(file, false)? {
                row["sha256"] = Value::String(sha256);
            }
            rows.push(row);
        }
        entry.insert(FILES.to_owned(), Value::Array(rows));
        let args = self.arguments(document, &registered)?;
        // External runners L2: of the folder a declaration calls the program's own the program is told,
        // or it lies in it: else nothing ties that folder to what runs.
        if let Some(home) = self.home {
            let told = args.iter().any(|text| home_in_text(text, home).is_some());
            if !told && path_in_home(&program.path, home).is_none() {
                return Err(self.invalid("/home"));
            }
        }
        entry.insert(ARGS.to_owned(), json!(args));
        for member in COPIED {
            if let Some(value) = document.get(member) {
                entry.insert(member.to_owned(), value.clone());
            }
        }
        if let Some(describe) = document.get(DESCRIBE)
            && let Some(described) = self.describe(describe)?
        {
            entry.insert(DESCRIBE.to_owned(), described);
        }
        let entry = Value::Object(entry);
        // The entry's shape is the start's reader's to judge.
        ExternalRunners::parse(&json!({ self.declaration.id.as_str(): entry }))
            .map_err(|failure| self.invalid("").caused_by(failure.outcome()))?;
        if let Some(unused) = self
            .folders
            .keys()
            .find(|name| !self.used.borrow().contains(*name))
        {
            return Err(match self.declaration.second {
                None => folder_refused(unused, ArgumentProblem::Unusable),
                Some(_) => self.invalid(&format!("/{FOLDERS}/{unused}")),
            });
        }
        Ok(Expanded {
            entry,
            home: self.home.map(Path::to_path_buf),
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

    /// The arguments of `document` with every placeholder filled in; `registered` are the files the
    /// entry names. External runners L2: an item of a declaration of the second version may be a list of
    /// texts, and one that names a folder that was left out is left out whole.
    fn arguments(
        &self,
        document: &Map<String, Value>,
        registered: &BTreeSet<String>,
    ) -> Result<Vec<String>, Outcome> {
        let items = match document.get(ARGS) {
            None => return Ok(Vec::new()),
            Some(items) => items.as_array().ok_or_else(|| self.invalid("/args"))?,
        };
        let mut arguments = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let pointer = format!("/{ARGS}/{at}");
            let group = match item {
                Value::String(text) => vec![self.argument(text, &pointer, registered)?],
                Value::Array(texts) if self.declaration.second.is_some() && !texts.is_empty() => {
                    let texts = texts.iter().enumerate().map(|(within, text)| {
                        let pointer = format!("{pointer}/{within}");
                        let text = text.as_str().ok_or_else(|| self.invalid(&pointer))?;
                        self.argument(text, &pointer, registered)
                    });
                    texts.collect::<Result<Vec<_>, _>>()?
                }
                _ => return Err(self.invalid(&pointer)),
            };
            arguments.extend(
                group
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default(),
            );
        }
        Ok(arguments)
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

    /// The folder named `name`, which the item at `pointer` uses; `None` for one that was left out. One
    /// nobody gave a declaration of the first version refuses the command's words (`required`), naming
    /// it; one that one of the second does not declare is a mistake of the item.
    fn folder(&self, name: &str, pointer: &str) -> Result<Option<&'a Path>, Outcome> {
        let folder = self
            .folders
            .get(name)
            .ok_or_else(|| match self.declaration.second {
                None => folder_refused(name, ArgumentProblem::Required),
                Some(_) => self.invalid(pointer),
            })?;
        self.used.borrow_mut().insert(name.to_owned());
        Ok(folder.as_deref())
    }

    /// The place `text` names, for the item at `pointer`; `None` for one of a folder that was left out.
    fn place(&self, text: &str, pointer: &str) -> Result<Option<Place<'a>>, Outcome> {
        let (name, relative) = match (text.split_once(':'), self.only()) {
            (Some(split), _) => split,
            (None, Some(only)) => (only, text),
            (None, None) => return Err(self.invalid(pointer)),
        };
        let parts = relative.split('/').map(str::to_owned).collect::<Vec<_>>();
        if !external_runner_id_valid(name) || !parts.iter().all(|part| component_valid(part)) {
            return Err(self.invalid(pointer));
        }
        Ok(self.folder(name, pointer)?.map(|base| Place {
            folder: name.to_owned(),
            base,
            parts,
        }))
    }

    /// The place of a pattern: at most one `**`, not its last component, and `*` in the last alone.
    fn pattern(&self, text: &str, pointer: &str) -> Result<Option<Place<'a>>, Outcome> {
        let Some(place) = self.place(text, pointer)? else {
            return Ok(None);
        };
        if pattern_valid(&place.parts) {
            Ok(Some(place))
        } else {
            Err(self.invalid(pointer))
        }
    }

    /// The one file `text` names, resolved: a place without `*`; `None` for one of a folder that was
    /// left out.
    fn file(&self, text: &str, pointer: &str) -> Result<Option<Filed>, Outcome> {
        let Some(place) = self.place(text, pointer)? else {
            return Ok(None);
        };
        if place.parts.iter().any(|part| part.contains('*')) {
            return Err(self.invalid(pointer));
        }
        let mut found = Vec::new();
        self.find(&place, place.base, String::new(), &place.parts, &mut found)?;
        match found.first() {
            Some(found) => {
                let path = resolved(&found.path)?;
                self.note_outside(pointer, &place, &found.relative, &path);
                Ok(Some(self.filed(&place.folder, &found.path, path)))
            }
            None => Err(self.unmatched(pointer, &place)),
        }
    }

    /// The files `files` matches less those `exclude` does and `program`, resolved, in their order
    /// (module documentation), each once; how many each item matched or took out, and the items of
    /// `exclude` that took none out. An item of a folder that was left out is none of them.
    fn listed(&self, document: &Map<String, Value>, program: &Path) -> Result<Listed, Outcome> {
        // Each file with the place in `places` of the item that matched it.
        let mut places = Vec::new();
        let mut matched = Vec::new();
        let mut matches = Vec::new();
        for (at, item) in self.texts(document, FILES)?.into_iter().enumerate() {
            let pointer = format!("/{FILES}/{at}");
            let Some(place) = self.pattern(item, &pointer)? else {
                continue;
            };
            let mut found = Vec::new();
            self.find(&place, place.base, String::new(), &place.parts, &mut found)?;
            if found.is_empty() {
                return Err(self.unmatched(&pointer, &place));
            }
            matches.push(json!({"item": item, "count": found.len()}));
            matched.extend(found.into_iter().map(|file| (places.len(), file)));
            places.push((pointer, place));
        }
        let mut excludes = Vec::new();
        let mut unmatched = Vec::new();
        for (at, item) in self.texts(document, EXCLUDE)?.into_iter().enumerate() {
            let Some(place) = self.pattern(item, &format!("/{EXCLUDE}/{at}"))? else {
                continue;
            };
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
        // Where each file listed is in `listed`; the program is not in it.
        let mut seen = BTreeMap::from([(identity(program), None::<usize>)]);
        let mut listed = Vec::<Filed>::new();
        for (at, file) in matched {
            let (pointer, place) = &places[at];
            let filed = self.filed(&place.folder, &file.path, resolved(&file.path)?);
            match seen.get(&identity(&filed.path)) {
                Some(None) => {}
                // A file of the program's own folder that is one of another folder too is held.
                Some(Some(at)) => {
                    listed[*at].held |= filed.held;
                    listed[*at].of_the_host |= filed.of_the_host;
                }
                None => {
                    seen.insert(identity(&filed.path), Some(listed.len()));
                    self.note_outside(pointer, place, &file.relative, &filed.path);
                    listed.push(filed);
                }
            }
        }
        if listed.len() > MAX_FILES {
            return Err(super::refusal(
                self.declaration.command,
                InstallRefusal::RunnerFilesTooMany,
            )
            .path(&self.declaration.path)
            .count(listed.len())
            .limit_count(MAX_FILES));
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
    /// files the entry names. `None` when one names a folder that was left out.
    fn argument(
        &self,
        text: &str,
        pointer: &str,
        registered: &BTreeSet<String>,
    ) -> Result<Option<String>, Outcome> {
        let mut left_out = false;
        let mut filled = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['{', '}']) {
            filled.push_str(&rest[..at]);
            let (body, after) = rest[at..]
                .strip_prefix('{')
                .and_then(|open| open.split_once('}'))
                .ok_or_else(|| self.invalid(pointer))?;
            match self.placeholder(body, pointer, registered)? {
                Some(path) => filled.push_str(&path),
                None => left_out = true,
            }
            rest = after;
        }
        filled.push_str(rest);
        Ok((!left_out).then_some(filled))
    }

    /// What the placeholder `{body}` stands for; `None` for one of a folder that was left out.
    fn placeholder(
        &self,
        body: &str,
        pointer: &str,
        registered: &BTreeSet<String>,
    ) -> Result<Option<String>, Outcome> {
        if let Some(named) = body.strip_prefix("file:") {
            return match self.file(named, pointer)? {
                None => Ok(None),
                Some(file) if registered.contains(&identity(&file.path)) => {
                    Ok(Some(files::plain(&file.path)))
                }
                Some(_) => Err(self.invalid(pointer)),
            };
        }
        let Some(named) = body.strip_prefix("dir:") else {
            return Err(self.invalid(pointer));
        };
        if !named.contains(':') {
            if !external_runner_id_valid(named) {
                return Err(self.invalid(pointer));
            }
            return Ok(self.folder(named, pointer)?.map(files::plain));
        }
        let Some(place) = self.place(named, pointer)? else {
            return Ok(None);
        };
        if place.parts.iter().any(|part| part.contains('*')) {
            return Err(self.invalid(pointer));
        }
        let relative = place.parts.join("/");
        let path = files::join_relative(place.base, &relative);
        match std::fs::canonicalize(&path) {
            Ok(folder) if folder.is_dir() => {
                self.note_outside(pointer, &place, &relative, &folder);
                Ok(Some(files::plain(&folder)))
            }
            Ok(_) => Err(self.unmatched(pointer, &place)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(self.unmatched(pointer, &place))
            }
            Err(error) => Err(files::os_failure(&path, &error, IoOp::Canonicalize)),
        }
    }

    /// `describe` as the entry takes it: its file's place as its path, every other member as
    /// written; `None` when that place is in a folder that was left out.
    fn describe(&self, describe: &Value) -> Result<Option<Value>, Outcome> {
        let mut described = describe.clone();
        let file = describe
            .get(DESCRIBE_FILE)
            .and_then(Value::as_str)
            .ok_or_else(|| self.invalid("/describe/file"))?;
        let Some(file) = self.file(file, "/describe/file")? else {
            return Ok(None);
        };
        described[DESCRIBE_FILE] = json!(files::plain(&file.path));
        Ok(Some(described))
    }
}

/// `runner_declaration_invalid` of the declaration at `path` for the row `command`, which does not read:
/// `cause` its reader's failure.
fn unread(command: InstallLocation, path: &Path, cause: Outcome) -> Outcome {
    super::refusal(command, InstallRefusal::RunnerDeclarationInvalid)
        .path(path)
        .caused_by(cause)
}

/// The members of the declaration at `path`, whose bytes are `bytes`, for the row `command`: a JSON
/// object without a member twice or a number that is no integer, of a schema this build reads, with no
/// member that version of the format does not have; and whether it is of the second version.
fn document(
    command: InstallLocation,
    path: &Path,
    bytes: &[u8],
) -> Result<(Map<String, Value>, bool), Outcome> {
    let unread = |cause: Outcome| unread(command, path, cause);
    let invalid = |pointer: &str| invalid(command, path, pointer);
    let bytes = files::without_bom(bytes);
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
        return Err(invalid(""));
    };
    let of_the_second = match document.get(SCHEMA_VERSION).and_then(Value::as_str) {
        Some(SCHEMA) => false,
        Some(SCHEMA_SECOND) => true,
        _ => return Err(invalid("/schema_version")),
    };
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
    if let Some(unknown) = document.keys().find(|name| {
        let name = name.as_str();
        !known.contains(&name)
            && !COPIED.contains(&name)
            && !(of_the_second && OF_THE_SECOND.contains(&name))
    }) {
        return Err(invalid(&member_pointer(unknown)));
    }
    Ok((document, of_the_second))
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

/// Whether the components `parts` of a place are a pattern's: at most one `**`, not its last, and `*` in
/// the last alone.
fn pattern_valid(parts: &[String]) -> bool {
    let Some((last, folders)) = parts.split_last() else {
        return false;
    };
    let any_depth = folders.iter().filter(|part| *part == "**").count();
    !last.contains("**")
        && any_depth <= 1
        && folders
            .iter()
            .all(|part| part == "**" || !part.contains('*'))
}

/// External runners L2: whether `relative` is the relative path of one file: components with `/` between
/// them ([`component_valid`]), none with a `*`.
pub(crate) fn names_a_file(relative: &str) -> bool {
    relative
        .split('/')
        .all(|part| component_valid(part) && !part.contains('*'))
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
