// SPDX-License-Identifier: AGPL-3.0-only

//! External runners L3 (`contracts/install-cli.md`, "The hosts placed in the root";
//! `contracts/external-runner-declaration.md`, "The attachment of a host"): the hosts that run external
//! programs, placed in the install root so that a person gives the program's own folder and nothing
//! else: the rescue rows `external-runner host place <zip> --sums <file>` and `external-runner host
//! list`.
//!
//! - **Where.** `<root>\runner-hosts\<kind>\<version>\`, a new folder for each version: one that is there
//!   is refused, never replaced, and none is removed, since runners are registered with its files'
//!   digests; the refusal says whether what is there is the attachment, file by file ([`Compared`]). The
//!   kind is the declaration's identifier, the version what the host says of itself. No registration and
//!   no configuration is changed: a runner goes on with the version it was registered with until a person
//!   updates it.
//! - **What of** ([`Attachment`]): a zip and the `SHA256SUMS` that lists it, both on this machine;
//!   nothing is fetched. The zip is read into memory once and everything is judged there before anything
//!   is written: its digest, every entry's name and kind, how many and how large the files are, that each
//!   unpacks to what was packed, the declaration against the files, and that no file this system runs is
//!   one the declaration does not name.
//! - **The operation** (`runner_host_place`, on watchdog row 7a″'s pass list; journalled as `release
//!   stage` is, and as there `current.json` is what keeps a second operation away): `extract` into
//!   `install\runner-hosts\<kind>-<version>.new-<ms>.part`, on the root's own disk and off the folder a
//!   declaration is looked for in; `verify_tree`, that folder read again against the zip; `place_host`,
//!   its one rename. So a version's folder is whole or not there. A step that fails leaves the operation
//!   for `op resume` or `undo` and names what it left; a folder that is not what the zip holds is set
//!   aside and named, and the operation ends refused. Whether a Runtime runs makes no difference.
//! - **`undo`** moves the version's folder back beside the unpacked ones ([`reverse`]), but never one a
//!   registered runner uses ([`refuse_in_use`]).
//! - **Which is newest** ([`Age`]): what a version writes before its first `-` is compared part by part,
//!   its numbers as numbers; of two that are the same there, the one with nothing after it is the newer,
//!   else what follows is compared the same way. `1.10` is newer than `1.9`, `1.2.0` than `1.2`, and
//!   `1.2.0` than `1.2.0-rc2`; `1.2.0rc2`, which has no `-`, is newer than `1.2.0`.
//! - **What became of it** ([`verified`]): `host list --verify` reads every version again and compares it
//!   with the digests its placement journalled. Without it no file is read but the declarations.

use super::external_runner::{self, CONFIG, text_at};
use super::files;
use super::host::Host;
use super::instance_add;
use super::journal::{self, Opening, Operation, PlannedStep, Previous, Step, StepKind, StepState};
use super::place;
use super::runner_declaration::{DESCRIBE_NAME, DESCRIBE_VERSION, Declaration, MAX_FILES};
use super::runner_inspect::{DECLARATION_FILE, HOSTS_FOLDER, entries};
use super::state::{OperationKind, Paths};
use super::{Answer, undo};
use crate::cli_line::{self, Exit};
use crate::codes::{InstallLocation, InstallRefusal, RunnerHostProblem};
use crate::rescue::{self, Context};
use actingcommand_contract::outcome::{CauseRelation, Detail, FileState, IoOp, Outcome};
use actingcommand_contract::safe_source_path;
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_config::{
    ExternalRunner, ExternalRunners, RunnerFile, path_in_home, runner_home_valid,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Cursor, ErrorKind, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// The two rows.
pub(crate) const PLACE_ROW: &str = "external-runner host place";
pub(crate) const LIST_ROW: &str = "external-runner host list";
/// The commands of their outcomes.
const PLACE: InstallLocation = InstallLocation::ExternalRunnerHostPlace;
const LIST: InstallLocation = InstallLocation::ExternalRunnerHostList;
/// The parameters of a placement, and how its refusals name the two files.
const ZIP: &str = "zip";
const ZIP_WORD: &str = "<zip>";
const SUMS: &str = "sums";
const SUMS_FLAG: &str = "--sums";
const PLAN: &str = "plan";
/// The list's parameter, and what it answers with it.
const VERIFY: &str = "verify";
const VERIFIED: &str = "verified";
/// What is in a version's folder beside what was packed ([`Compared`]).
const COMPARED: &str = "compared";
/// The text every attachment has beside its declaration: the notices of what the host is made of.
pub(crate) const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";
/// The most bytes of a zip, and of its files together once unpacked; of files a host has as many as a
/// runner may register ([`MAX_FILES`]).
const MAX_BYTES: u64 = 256 * 1_024 * 1_024;
/// The longest name of a kind's or a version's folder.
const MAX_NAME_BYTES: usize = 64;
/// How the names end of the files this system runs, loads or hands to a program that runs them.
const RUNS: [&str; 27] = [
    "bat", "cmd", "com", "cpl", "dll", "exe", "hta", "jar", "js", "jse", "lnk", "msi", "ocx",
    "ps1", "psm1", "pth", "py", "pyc", "pyd", "pyw", "pyz", "scr", "sys", "vbe", "vbs", "wsf",
    "wsh",
];
/// How the bytes begin of such a file whatever its name: a program or a library, and a zip (one with
/// files, one with none and one in parts), since a host may load what it runs out of one.
const RUNS_BEGIN: [&[u8]; 4] = [b"MZ", b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"];

/// `runner_host_attachment_invalid` of `problem`, `path` what of the attachment has it.
fn unfit(problem: RunnerHostProblem, path: impl AsRef<Path>) -> Outcome {
    super::refusal(PLACE, InstallRefusal::RunnerHostAttachmentInvalid)
        .runner_host_problem(problem)
        .path(path)
}

/// The zip `zip`, or the file at `path` of it, does not read: `cause` its reader's failure.
fn unreadable(path: impl AsRef<Path>, cause: Outcome) -> Outcome {
    unfit(RunnerHostProblem::ZipUnreadable, path).caused_by(cause)
}

/// The zip `zip` is larger than an attachment may be, or unpacks to more.
fn too_large(zip: &Path) -> Outcome {
    unfit(RunnerHostProblem::BytesTooMany, zip).limit_bytes(MAX_BYTES)
}

/// The zip `zip`, whose SHA-256 is `actual`, is not the file meant, whose SHA-256 is `expected`.
fn another_zip(zip: &Path, expected: &str, actual: &str) -> Outcome {
    unfit(RunnerHostProblem::SumsMismatch, zip)
        .expected_sha256(format!("sha256:{expected}"))
        .actual_sha256(format!("sha256:{actual}"))
}

/// The place of the entry `name` of `zip` as an outcome names it: below the zip, as it is written there.
fn within(zip: &Path, name: &str) -> PathBuf {
    let mut place = zip.as_os_str().to_owned();
    place.push("\\");
    place.push(name.replace('/', "\\"));
    PathBuf::from(place)
}

/// Whether `path` is a plain relative path of a file or folder of this system, `/` between its
/// components: by the contract crate's rule of a package's paths, and none of the devices that rule does
/// not know.
fn place_valid(path: &str) -> bool {
    const DEVICES: [&str; 8] = [
        "CONIN$", "CONOUT$", "COM¹", "COM²", "COM³", "LPT¹", "LPT²", "LPT³",
    ];
    path != "."
        && safe_source_path(path)
        && path.split('/').all(|part| {
            let stem = part.split('.').next().unwrap_or(part).to_uppercase();
            !DEVICES.contains(&stem.as_str())
        })
}

/// Whether `name` may be the folder of a kind or a version: a short name of `a-z`, `0-9` and `._-`.
fn name_valid(name: &str) -> bool {
    name.len() <= MAX_NAME_BYTES
        && !name.starts_with('.')
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        })
        && place_valid(name)
}

/// Whether the file `name`, whose bytes are `content`, is one this system or a host runs or loads
/// ([`RUNS`], [`RUNS_BEGIN`]).
fn runs(name: &str, content: &[u8]) -> bool {
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase());
    RUNS_BEGIN.iter().any(|begin| content.starts_with(begin))
        || ending.is_some_and(|ending| RUNS.contains(&ending.as_str()))
}

/// Whether anything is at `path`, a link that leads nowhere too.
fn there(path: &Path) -> Result<bool, Outcome> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(false)
        }
        Err(error) => Err(files::os_failure(path, &error, IoOp::Metadata)),
    }
}

/// The zip of an attachment, opened over its bytes.
pub(super) struct Contents<'b> {
    zip: &'b Path,
    archive: ZipArchive<Cursor<&'b [u8]>>,
}

impl<'b> Contents<'b> {
    pub(super) fn open(zip: &'b Path, bytes: &'b [u8]) -> Result<Self, Outcome> {
        let archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| unreadable(zip, files::zip_failure(&error).path(zip)))?;
        Ok(Self { zip, archive })
    }

    /// The names of its files, once every entry is one a host may have: a plain relative path
    /// (`member_path`), a file or a folder (`member_link`), its place its own whatever the case and each
    /// folder of it written in one way (`member_repeated`), and all of them within the two bounds.
    fn names(&mut self) -> Result<Vec<String>, Outcome> {
        const KIND: u32 = 0o170_000;
        const FOLDER: u32 = 0o040_000;
        const FILE: u32 = 0o100_000;
        let zip = self.zip;
        let mut names = Vec::new();
        // Each place in lowercase, the folders around an entry too: how it is written, and whether a file
        // has it.
        let mut places = BTreeMap::<String, (String, bool)>::new();
        let mut bytes = 0_u64;
        for index in 0..self.archive.len() {
            let entry = self
                .archive
                .by_index(index)
                .map_err(|error| unreadable(zip, files::zip_failure(&error).path(zip)))?;
            let name = entry.name().to_owned();
            let is_folder = entry.is_dir();
            let place = if is_folder {
                name.strip_suffix(['/', '\\']).unwrap_or(&name)
            } else {
                name.as_str()
            };
            if !place_valid(place) {
                return Err(unfit(RunnerHostProblem::MemberPath, within(zip, &name)));
            }
            // A zip that says nothing of the kind says 0.
            let plain = entry
                .unix_mode()
                .is_none_or(|mode| matches!(mode & KIND, 0 | FOLDER | FILE));
            if !plain {
                return Err(unfit(RunnerHostProblem::MemberLink, within(zip, &name)));
            }
            let around = place.match_indices('/').map(|(end, _)| end);
            for end in around.chain([place.len()]) {
                let written = &place[..end];
                let is_file = !is_folder && end == place.len();
                let had = places.insert(written.to_lowercase(), (written.to_owned(), is_file));
                // A folder may be there again, before or after what is in it, and only as it was written:
                // this system would make one folder of two that differ in case.
                if had.is_some_and(|(before, was_file)| is_file || was_file || before != written) {
                    return Err(unfit(RunnerHostProblem::MemberRepeated, within(zip, &name)));
                }
            }
            if !is_folder {
                bytes = bytes.saturating_add(entry.size());
                names.push(name);
            }
        }
        if names.len() > MAX_FILES {
            return Err(unfit(RunnerHostProblem::FilesTooMany, zip)
                .count(names.len())
                .limit_count(MAX_FILES));
        }
        if bytes > MAX_BYTES {
            return Err(too_large(zip));
        }
        Ok(names)
    }

    /// The bytes the file `name` unpacks to, checked by the zip's own sum; at most `left` of them,
    /// whatever size the zip says.
    pub(super) fn read(&mut self, name: &str, left: u64) -> Result<Vec<u8>, Outcome> {
        let zip = self.zip;
        let entry = self
            .archive
            .by_name(name)
            .map_err(|error| unreadable(within(zip, name), files::zip_failure(&error).path(zip)))?;
        let mut bytes = Vec::new();
        entry
            .take(left.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| {
                let cause = files::os_failure(zip, &error, IoOp::Read);
                unreadable(within(zip, name), cause)
            })?;
        if bytes.len() as u64 > left {
            return Err(too_large(zip));
        }
        Ok(bytes)
    }
}

/// One file of an attachment as it unpacks.
struct Member {
    sha256: String,
    bytes: u64,
    runs: bool,
}

/// What is placed: a placement's inputs, which its journal records before its first step, and what its
/// answers say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placing {
    zip: String,
    zip_sha256: String,
    sums: String,
    /// The declaration's identifier.
    kind: String,
    label: Option<String>,
    /// The host's own name and version, as it says them.
    name: String,
    version: String,
    /// The relative path of the program a runner starts.
    program: String,
    /// Every file with its SHA-256, by its relative path.
    files: BTreeMap<String, String>,
    bytes: u64,
    /// The files beside the two every attachment has that the declaration does not name, none of which this
    /// system runs: placed, and held by no registered digest.
    unnamed: Vec<String>,
    /// The other versions of the kind in the root, the newest first.
    beside: Vec<String>,
}

impl Placing {
    /// The version's folder, relative to the root.
    fn folder(&self) -> String {
        format!("{HOSTS_FOLDER}/{}/{}", self.kind, self.version)
    }

    /// The folder it is kept in when it is not placed, relative to the root, `marked` as the installer
    /// marks what it keeps.
    fn aside(&self, marked: &str) -> String {
        format!(
            "install/{HOSTS_FOLDER}/{}-{}.{marked}",
            self.kind, self.version
        )
    }

    /// Whether it is newer than every other version of its kind there.
    fn newest(&self) -> bool {
        let own = Age::of(&self.version);
        self.beside.iter().all(|other| Age::of(other) < own)
    }

    /// What an answer says of it, placed in the root of `paths` or to be.
    fn members(&self, paths: &Paths) -> Map<String, Value> {
        let folder = paths.at(&self.folder());
        let below = |relative: &str| files::plain(&files::join_relative(&folder, relative));
        cli_line::members(
            json!({
                "kind": self.kind,
                "label": self.label,
                "name": self.name,
                "version": self.version,
                "folder": files::plain(&folder),
                "declaration": below(DECLARATION_FILE),
                "program": below(&self.program),
                "files": self.files.len(),
                "bytes": self.bytes,
                "unnamed": self.unnamed,
                "beside": self.beside,
                "newest": self.newest(),
                "zip": self.zip,
                "zip_sha256": self.zip_sha256,
            }),
            "placed",
        )
    }
}

/// An attachment read whole and found to be one a host can be placed from; nothing of it is written.
struct Attachment {
    placing: Placing,
    members: BTreeMap<String, Member>,
    /// The bytes of the zip, which what is written is unpacked from: the ones that were judged.
    bytes: Vec<u8>,
}

impl Attachment {
    /// The zip at `zip`, listed by the `SHA256SUMS` at `sums` (module documentation). Refused
    /// `runner_host_attachment_invalid`, and `runner_declaration_invalid` for a declaration that does
    /// not read.
    fn read(zip: &Path, sums: &Path) -> Result<Self, Outcome> {
        let mut bytes = Vec::new();
        File::open(zip)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|error| unreadable(zip, files::os_failure(zip, &error, IoOp::Read)))?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(too_large(zip));
        }
        let zip_sha256 = files::sha256_bytes(&bytes);
        check_sums(zip, &zip_sha256, sums)?;
        let (placing, members) = Self::judged(zip, sums, zip_sha256, &bytes)?;
        Ok(Self {
            placing,
            members,
            bytes,
        })
    }

    /// What the zip `zip`, listed by `sums` with the SHA-256 `zip_sha256`, places, and its files, by its
    /// bytes `bytes` alone.
    fn judged(
        zip: &Path,
        sums: &Path,
        zip_sha256: String,
        bytes: &[u8],
    ) -> Result<(Placing, BTreeMap<String, Member>), Outcome> {
        let mut contents = Contents::open(zip, bytes)?;
        let names = contents.names()?;
        let mut members = BTreeMap::new();
        let mut unpacked = 0_u64;
        for name in &names {
            let content = contents.read(name, MAX_BYTES - unpacked)?;
            let member = Member {
                sha256: files::sha256_bytes(&content),
                bytes: content.len() as u64,
                runs: runs(name, &content),
            };
            unpacked += member.bytes;
            members.insert(name.clone(), member);
        }
        for needed in [DECLARATION_FILE, NOTICES_FILE] {
            if !members.contains_key(needed) {
                return Err(unfit(RunnerHostProblem::FileMissing, within(zip, needed)));
            }
        }

        let declared = within(zip, DECLARATION_FILE);
        let written = contents.read(DECLARATION_FILE, MAX_BYTES)?;
        let declaration = Declaration::of_bytes(PLACE, &declared, &written)?;
        let host = declaration.host(&names)?;
        let unnamed = names
            .iter()
            .map(String::as_str)
            .filter(|name| !host.named.contains(*name))
            .collect::<Vec<_>>();
        let unheld = unnamed
            .iter()
            .filter(|name| members.get(**name).is_some_and(|member| member.runs))
            .collect::<Vec<_>>();
        if let Some(first) = unheld.first() {
            return Err(
                unfit(RunnerHostProblem::ExecutableUnnamed, within(zip, first)).count(unheld.len()),
            );
        }

        // What the host says of itself, where a runner's description will read it.
        let about = within(zip, &host.about);
        let said = contents.read(&host.about, MAX_BYTES)?;
        let said = serde_json::from_slice::<Value>(files::without_bom(&said)).map_err(|error| {
            unfit(RunnerHostProblem::AboutUnread, &about).caused_by(files::json_failure(&error))
        })?;
        let text = |pointer: &str, member: &str| {
            text_at(&said, pointer).ok_or_else(|| {
                unfit(RunnerHostProblem::AboutUnread, &about)
                    .json_pointer(format!("/describe/{member}"))
            })
        };
        let name = text(&host.name_at, DESCRIBE_NAME)?;
        let version = text(&host.version_at, DESCRIBE_VERSION)?;
        let folders = [
            (declaration.id.as_str(), &declared, "/id"),
            (version.as_str(), &about, "/describe/version"),
        ];
        if let Some((_, path, pointer)) = folders.iter().find(|(name, _, _)| !name_valid(name)) {
            return Err(unfit(RunnerHostProblem::NameInvalid, path).json_pointer(*pointer));
        }
        let placing = Placing {
            zip: files::plain(zip),
            zip_sha256,
            sums: files::plain(sums),
            kind: declaration.id.clone(),
            label: declaration.label().map(str::to_owned),
            name,
            version,
            program: host.program,
            files: members
                .iter()
                .map(|(name, member)| (name.clone(), member.sha256.clone()))
                .collect(),
            bytes: unpacked,
            unnamed: unnamed
                .into_iter()
                .filter(|name| ![DECLARATION_FILE, NOTICES_FILE].contains(name))
                .map(str::to_owned)
                .collect(),
            beside: Vec::new(),
        };
        Ok((placing, members))
    }

    /// The attachment a placement that is taken up again began with, `placing` as its journal has it: the
    /// same zip, else `sums_mismatch` with both digests.
    fn again(placing: &Placing) -> Result<Self, Outcome> {
        let zip = Path::new(&placing.zip);
        let attachment = Self::read(zip, Path::new(&placing.sums))?;
        let actual = &attachment.placing.zip_sha256;
        if *actual != placing.zip_sha256 {
            return Err(another_zip(zip, &placing.zip_sha256, actual));
        }
        Ok(attachment)
    }

    /// What is in it, for a plan: a row `{path, bytes}` for each file.
    fn contents(&self) -> Value {
        self.members
            .iter()
            .map(|(path, member)| json!({"path": path, "bytes": member.bytes}))
            .collect()
    }

    /// Unpacks every file into the folder `into`, each flushed to disk.
    fn unpack(&self, into: &Path) -> Result<(), Outcome> {
        let zip = PathBuf::from(&self.placing.zip);
        let mut contents = Contents::open(&zip, &self.bytes)?;
        for name in self.members.keys() {
            let content = contents.read(name, MAX_BYTES)?;
            place::write_file(&files::join_relative(into, name), &content)?;
        }
        Ok(())
    }
}

/// Holds `zip`, whose SHA-256 is `actual`, to the `SHA256SUMS` at `sums`: `sums_missing` for one that is
/// no text or does not list it, `sums_mismatch` for one that lists another file by its name.
fn check_sums(zip: &Path, actual: &str, sums: &Path) -> Result<(), Outcome> {
    let missing = || unfit(RunnerHostProblem::SumsMissing, sums);
    let bytes = files::read_all(sums).map_err(|cause| missing().caused_by(cause))?;
    let listed = std::str::from_utf8(files::without_bom(&bytes))
        .ok()
        .and_then(|text| place::listed_digest(text, zip))
        .filter(|digest| files::is_sha256_hex(digest))
        .ok_or_else(missing)?;
    if listed == actual {
        Ok(())
    } else {
        Err(another_zip(zip, &listed, actual))
    }
}

/// The file the parameter `name`, shown as `shown`, gives: there, and on a drive of this machine
/// (`unusable`), since nothing is fetched; resolved, so that `op resume` finds it from anywhere.
fn file_given(params: Params<'_>, name: &str, shown: &str) -> Result<PathBuf, Outcome> {
    let written = instance_add::required_text(params, name, shown)?;
    let written = Path::new(&written);
    let resolved = fs::canonicalize(written).map_err(|error| {
        super::unusable(shown).caused_by(files::os_failure(written, &error, IoOp::Canonicalize))
    })?;
    let resolved = PathBuf::from(files::plain(&resolved));
    if resolved.is_file() && runner_home_valid(&resolved) {
        Ok(resolved)
    } else {
        Err(super::unusable(shown))
    }
}

/// The paths of the root the Lab runs from, for the row `command`.
fn paths_of(context: &Context<'_>, command: InstallLocation) -> Result<Paths, Outcome> {
    let root = &context.location.root;
    Paths::resolve(root).map_err(|cause| {
        super::refusal(command, InstallRefusal::StateInvalid)
            .path(root)
            .caused_by(cause)
    })
}

/// `external-runner host place <zip> --sums <file> [--plan]` (module documentation).
pub(crate) fn place_row(context: &Context<'_>, params: Params<'_>) -> Exit {
    let run = || -> Result<Exit, Outcome> {
        let plan_only = params.get(PLAN).and_then(Value::as_bool).unwrap_or(false);
        let zip = file_given(params, ZIP, ZIP_WORD)?;
        let sums = file_given(params, SUMS, SUMS_FLAG)?;
        let paths = paths_of(context, PLACE)?;
        super::refuse_ab(PLACE, &paths)?;
        if !plan_only {
            journal::refuse_unfinished(PLACE, &paths)?;
        }
        let mut attachment = Attachment::read(&zip, &sums)?;
        let hosts = Hosts::placed_in(&paths.root)?;
        attachment.placing.beside = hosts.versions_of(&attachment.placing.kind);
        let folder = paths.at(&attachment.placing.folder());
        if there(&folder)? {
            let refused = already_there(&attachment.placing, &folder);
            let mut members = Map::new();
            members.insert(COMPARED.to_owned(), json!(refused.compared));
            return Ok(cli_line::receipt(members, &refused.outcome, true));
        }
        if plan_only {
            let mut members = attachment.placing.members(&paths);
            members.insert(PLAN.to_owned(), Value::Bool(true));
            members.insert("contents".to_owned(), attachment.contents());
            let done = super::done(PLACE)
                .path(files::plain(&folder))
                .installation_changed(false);
            return Ok(cli_line::success(members, &done));
        }
        let operation = open(context.host, context.initiator, &paths, &attachment.placing)?;
        let answer = carry_out(operation, Some(attachment))?;
        Ok(super::print(rescue::module_answer(context, answer)))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// The intent of a placement's steps, each relative to the root.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostIntent {
    /// What the zip is unpacked into.
    part: String,
    /// The version's folder.
    folder: String,
}

/// Opens the operation of `placing` with its three steps (module documentation).
fn open<'h>(
    host: &'h dyn Host,
    initiator: Initiator,
    paths: &Paths,
    placing: &Placing,
) -> Result<Operation<'h>, Outcome> {
    let opening = Opening {
        kind: OperationKind::RunnerHostPlace,
        initiator: Some(initiator),
        one_way: false,
        inputs: serde_json::to_value(placing).map_err(|error| files::json_failure(&error))?,
        plan_id: None,
        plan: None,
        acknowledged: Vec::new(),
        s0: None,
        previous: Previous {
            live: None,
            state: None,
        },
    };
    Operation::open(host, paths, opening, |ms| -> Vec<PlannedStep> {
        let (part, folder) = (placing.aside(&format!("new-{ms}.part")), placing.folder());
        let intent = json!({"part": part, "folder": folder});
        vec![
            (StepKind::Extract, part.clone(), intent.clone()),
            (StepKind::VerifyTree, part, intent.clone()),
            (StepKind::PlaceHost, folder, intent),
        ]
    })
}

/// What the journal of `operation` says is placed.
fn placing_of(operation: &Operation<'_>) -> Result<Placing, Outcome> {
    serde_json::from_value(operation.journal().inputs.clone()).map_err(|error| {
        journal::state_invalid(
            PLACE,
            operation.paths().journal(operation.id()),
            Some(files::json_failure(&error)),
        )
    })
}

/// A packed file that is not in a folder as it was packed.
struct Other {
    /// Its relative path.
    file: String,
    state: FileState,
    /// Why it was not read, of one that is `unreadable`.
    cause: Option<Outcome>,
}

/// What is in a folder beside the files that were packed: whole when it holds every one of them, byte for
/// byte, and no other.
struct Compared {
    others: Vec<Other>,
    /// The files that were not packed, by their relative paths.
    extra: Vec<String>,
}

impl Compared {
    /// The folder `folder`, which is there, beside `packed`, every packed file's SHA-256 by its relative
    /// path. Each file that is there is read whole.
    fn of(packed: &BTreeMap<String, String>, folder: &Path) -> Result<Self, Outcome> {
        let listed = files::list_files(folder)?
            .into_iter()
            .collect::<BTreeSet<_>>();
        let mut others = Vec::new();
        for (file, sha256) in packed {
            let (state, cause) = if listed.contains(file) {
                let path = files::join_relative(folder, file);
                match files::sha256_file(&path) {
                    Ok((actual, _)) if actual == *sha256 => continue,
                    Ok(_) => (FileState::Sha256Mismatch, None),
                    Err(error) => {
                        let cause = files::os_failure(&path, &error, IoOp::Read);
                        (FileState::Unreadable, Some(cause))
                    }
                }
            } else {
                (FileState::Missing, None)
            };
            others.push(Other {
                file: file.clone(),
                state,
                cause,
            });
        }
        let extra = listed
            .into_iter()
            .filter(|file| !packed.contains_key(file))
            .collect();
        Ok(Self { others, extra })
    }

    /// As an answer has it: `{whole, files, extra}`, `files` a row `{file, state, cause?}` for each packed
    /// file that is not there as it was packed, `state` `missing`, `sha256_mismatch` or `unreadable`.
    fn value(&self) -> Value {
        let detail = cli_line::detail().unwrap_or(Detail::Full);
        let row = |other: &Other| {
            let mut row = json!({"file": other.file, "state": other.state.as_str()});
            if let Some(cause) = &other.cause {
                row["cause"] = cli_line::outcome_value(cause, detail);
            }
            row
        };
        let whole = self.others.is_empty() && self.extra.is_empty();
        let rows = self.others.iter().map(row).collect::<Vec<_>>();
        json!({"whole": whole, "files": rows, "extra": self.extra})
    }
}

/// The first file that keeps the folder `folder` from holding the files of `placing` and no other, by its
/// relative path: one that is not there, one of another content or one too many. One that cannot be read
/// is the operating system's failure.
fn differing(placing: &Placing, folder: &Path) -> Result<Option<String>, Outcome> {
    let Compared { mut others, extra } = Compared::of(&placing.files, folder)?;
    if let Some(unread) = others.iter_mut().find_map(|other| other.cause.take()) {
        return Err(unread);
    }
    Ok(others
        .into_iter()
        .map(|other| other.file)
        .chain(extra)
        .next())
}

/// Why a placement is not made.
struct Refused {
    outcome: Outcome,
    /// Of a version that is there already, what is there beside the attachment ([`Compared::value`]);
    /// `None` when it could not be read, which the outcome links.
    compared: Option<Value>,
}

/// The root holds the version of `placing`, whose folder is `folder`, already.
fn already_there(placing: &Placing, folder: &Path) -> Refused {
    let outcome =
        super::refusal(PLACE, InstallRefusal::RunnerHostVersionExists).path(files::plain(folder));
    match Compared::of(&placing.files, folder) {
        Ok(compared) => Refused {
            outcome,
            compared: Some(compared.value()),
        },
        Err(unread) => Refused {
            outcome: outcome.link(CauseRelation::Related, unread),
            compared: None,
        },
    }
}

/// Carries out the placement `operation`: from `attachment` as it was judged before the operation opened;
/// without one, taken up again, from what its earlier run left. A step that fails leaves the operation
/// unfinished, the answer naming the folder it unpacked into (`left`) and the two ways on; what is refused
/// after something was written ends it ([`give_up`]).
fn carry_out(
    mut operation: Operation<'_>,
    attachment: Option<Attachment>,
) -> Result<Answer, Outcome> {
    let placing = placing_of(&operation).map_err(|cause| operation.interrupted(cause))?;
    let intent: HostIntent = operation
        .intent(1)
        .map_err(|cause| operation.interrupted(cause))?;
    let paths = operation.paths().clone();
    let id = operation.id().to_owned();
    let part = paths.at(&intent.part);
    match steps(&mut operation, &placing, &intent, attachment) {
        Ok(None) => {}
        Ok(Some(refused)) => return give_up(operation, &part, refused),
        Err(cause) => {
            // One that cannot be told is named too.
            let left = there(&part)
                .unwrap_or(true)
                .then(|| files::plain(&part))
                .into_iter()
                .collect::<Vec<_>>();
            return Answer::new(operation.interrupted(cause))
                .with("left", left)?
                .with("operation_id", &id)?
                .with(
                    "next",
                    json!({"resume": ["op", "resume", id], "undo": ["undo", id]}),
                );
        }
    }
    let done = super::done(PLACE)
        .path(files::plain(&paths.at(&intent.folder)))
        .install_operation_id(id.clone())
        .installation_changed(true);
    operation.finish(&done)?;
    let mut answer = Answer::new(done);
    answer.members = placing.members(&paths);
    answer
        .with("operation_id", &id)?
        .with("next", json!({"undo": ["undo", id]}))
}

/// The three steps of [`carry_out`], each made only when what it leaves is not there; the refusal of a
/// placement that cannot be made, else `None`. An error is a step's that failed.
fn steps(
    operation: &mut Operation<'_>,
    placing: &Placing,
    intent: &HostIntent,
    attachment: Option<Attachment>,
) -> Result<Option<Refused>, Outcome> {
    let paths = operation.paths().clone();
    let (part, folder) = (paths.at(&intent.part), paths.at(&intent.folder));
    let resumed = attachment.is_none();
    let checked = operation.journal().steps[1].state == StepState::Done;
    // The rename was made, and the run ended before it was recorded.
    let placed = resumed
        && checked
        && !there(&part)?
        && there(&folder)?
        && differing(placing, &folder)?.is_none();
    if !placed {
        let whole = resumed && there(&part)? && differing(placing, &part)?.is_none();
        if !whole {
            operation.start(1)?;
            let attachment = match attachment {
                Some(attachment) => attachment,
                None => Attachment::again(placing)?,
            };
            attachment.unpack(&part)?;
        }
        operation.done(1, None)?;
        operation.start(2)?;
        if !whole && let Some(file) = differing(placing, &part)? {
            let file = within(Path::new(&placing.zip), &file);
            return Ok(Some(Refused {
                outcome: unfit(RunnerHostProblem::WrittenDiffers, file),
                compared: None,
            }));
        }
        operation.done(2, None)?;
        operation.start(3)?;
        if there(&folder)? {
            return Ok(Some(already_there(placing, &folder)));
        }
        if let Some(around) = folder.parent() {
            files::create_dir_all(around)?;
        }
        files::rename(&part, &folder)?;
    }
    operation.done(3, None)?;
    Ok(None)
}

/// Ends the placement `operation`, refused after it unpacked into `part`: that folder is set aside as the
/// installer keeps what it gave up and named (`abandoned`), and no step stands, so that an `undo` finds
/// nothing of it to take back.
fn give_up(mut operation: Operation<'_>, part: &Path, refused: Refused) -> Result<Answer, Outcome> {
    let aside = undo::set_aside(part, "abandoned", operation.ms())
        .map_err(|cause| operation.interrupted(cause))?;
    for n in 1..=operation.journal().steps.len() {
        if operation.journal().steps[n - 1].state != StepState::Planned {
            operation
                .undone(n, Some(json!({"abandoned": aside})))
                .map_err(|cause| operation.interrupted(cause))?;
        }
    }
    operation.finish(&refused.outcome)?;
    let answer = Answer::new(refused.outcome).with("abandoned", aside)?;
    match refused.compared {
        Some(compared) => answer.with(COMPARED, compared),
        None => Ok(answer),
    }
}

/// `op resume` of a placement: taken up from what its folders hold now, the attachment read again only
/// when something has to be unpacked again.
pub(crate) fn resume(operation: Operation<'_>) -> Result<Answer, Outcome> {
    carry_out(operation, None)
}

/// `undo` of the step `place_host`: the version's folder moved, whole, to where hosts that are not placed
/// are kept, `.rolledback-<ms2>`; its path. What it was unpacked into is still there when the rename was
/// not made: what is in the version's place then is not this operation's.
pub(crate) fn reverse(
    operation: &Operation<'_>,
    step: &Step,
    ms2: u64,
) -> Result<Vec<String>, Outcome> {
    let placing = placing_of(operation)?;
    let intent: HostIntent = operation.intent(step.n)?;
    let paths = operation.paths();
    let folder = paths.at(&intent.folder);
    if there(&paths.at(&intent.part))? || !there(&folder)? {
        return Ok(Vec::new());
    }
    files::create_dir_all(&paths.hosts_aside())?;
    let mut ms = ms2;
    let aside = loop {
        let aside = paths.at(&placing.aside(&format!("rolledback-{ms}")));
        if !there(&aside)? {
            break aside;
        }
        ms += 1;
    };
    files::rename(&folder, &aside)?;
    Ok(vec![files::plain(&aside)])
}

/// Refuses the undo of the placement `operation` while a runner the root's configuration registers uses
/// the version it placed: `runner_host_version_in_use` (`path` the folder, `external_runner`, `alias`). A
/// configuration that does not read says nothing of it, and refuses the undo too (`config_unreadable`).
pub(crate) fn refuse_in_use(operation: &Operation<'_>) -> Result<(), Outcome> {
    const UNDO: InstallLocation = InstallLocation::Undo;
    let Some(step) = undo::reversed_steps(&operation.journal().steps)
        .find(|step| step.kind == StepKind::PlaceHost)
    else {
        return Ok(());
    };
    let intent: HostIntent = operation.intent(step.n)?;
    let paths = operation.paths();
    let folder = paths.at(&intent.folder);
    if there(&paths.at(&intent.part))? || !there(&folder)? {
        return Ok(());
    }
    let config = paths.config();
    let live = files::read_all(&config).map_err(|cause| {
        super::refusal(UNDO, InstallRefusal::ConfigUnreadable)
            .path(&config)
            .caused_by(cause)
    })?;
    let (_, runners) = external_runner::decode(&config, &live, UNDO)?;
    let Some(runner) = users(&runners, &folder).into_iter().next() else {
        return Ok(());
    };
    let refused = super::refusal(UNDO, InstallRefusal::RunnerHostVersionInUse)
        .path(files::plain(&folder))
        .external_runner(runner.id.clone());
    Err(match &runner.instance {
        Some(alias) => refused.alias(alias.clone()),
        None => refused,
    })
}

/// The runners among `runners` whose program or one of whose files lies in the folder `folder`, as it is
/// written and as it is resolved, which is how the Lab registers a file.
fn users<'r>(runners: &'r ExternalRunners, folder: &Path) -> Vec<&'r ExternalRunner> {
    let resolved = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let uses = |file: &RunnerFile| {
        [folder, resolved.as_path()]
            .iter()
            .any(|folder| path_in_home(&file.path, folder).is_some())
    };
    runners
        .runners()
        .iter()
        .filter(|runner| uses(&runner.program) || runner.files.iter().any(uses))
        .collect()
}

/// A part of a version: a word, or a number by how many digits it has and which.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Word(String),
    Number(usize, String),
}

/// What makes one version newer than another (module documentation), in the order it is compared.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Age {
    release: Vec<Part>,
    /// Whether nothing follows the release.
    whole: bool,
    rest: Vec<Part>,
    /// Of two that differ in none of that (`1.02` and `1.2`), the name.
    name: String,
}

impl Age {
    fn of(version: &str) -> Self {
        let (release, rest) = match version.split_once('-') {
            Some((release, rest)) => (release, Some(rest)),
            None => (version, None),
        };
        Self {
            release: Self::parts(release),
            whole: rest.is_none(),
            rest: rest.map(Self::parts).unwrap_or_default(),
            name: version.to_owned(),
        }
    }

    /// The runs of digits and of letters of `text`, which `.`, `_` and `-` part and are none of.
    fn parts(text: &str) -> Vec<Part> {
        let mut parts = Vec::new();
        for mut run in text.split(['.', '_', '-']) {
            while let Some(first) = run.bytes().next() {
                let digits = first.is_ascii_digit();
                let end = run
                    .bytes()
                    .position(|byte| byte.is_ascii_digit() != digits)
                    .unwrap_or(run.len());
                let (part, after) = run.split_at(end);
                parts.push(if digits {
                    let number = part.trim_start_matches('0');
                    Part::Number(number.len(), number.to_owned())
                } else {
                    Part::Word(part.to_owned())
                });
                run = after;
            }
        }
        parts
    }
}

/// One version of a host placed in the root, and its folder.
struct Version {
    version: String,
    folder: PathBuf,
}

impl Version {
    /// Its row in the list: `{version, folder, label, used_by, cause?}`, `used_by` each registered runner
    /// that uses it, `{external_runner, instance}`; `cause` why its declaration does not read.
    fn row(&self, runners: &ExternalRunners) -> Value {
        let declaration = Declaration::read(LIST, &self.folder.join(DECLARATION_FILE));
        let used_by = users(runners, &self.folder)
            .into_iter()
            .map(|runner| json!({"external_runner": runner.id, "instance": runner.instance}))
            .collect::<Vec<_>>();
        let mut row = json!({
            "version": self.version,
            "folder": files::plain(&self.folder),
            "label": declaration.as_ref().ok().and_then(Declaration::label),
            "used_by": used_by,
        });
        if let Err(unread) = &declaration {
            let detail = cli_line::detail().unwrap_or(Detail::Full);
            row["cause"] = cli_line::outcome_value(unread, detail);
        }
        row
    }
}

/// The hosts placed in a root.
pub(crate) struct Hosts {
    /// Each kind with its versions, the newest first.
    kinds: BTreeMap<String, Vec<Version>>,
    /// What else is there: neither a kind's folder nor a version's.
    others: Vec<PathBuf>,
}

impl Hosts {
    /// Those of the root `root`: every folder of a version's name with a declaration in it, in a folder
    /// of a kind's name. None for a root no host was placed in; a folder that cannot be listed is the
    /// operating system's failure.
    pub(crate) fn placed_in(root: &Path) -> Result<Self, Outcome> {
        let named = |folder: &Path| {
            let name = folder.file_name()?.to_str()?;
            (name_valid(name) && folder.is_dir()).then(|| name.to_owned())
        };
        let mut kinds = BTreeMap::new();
        let mut others = Vec::new();
        for of_a_kind in entries(&root.join(HOSTS_FOLDER))? {
            let Some(kind) = named(&of_a_kind) else {
                others.push(of_a_kind);
                continue;
            };
            let mut versions = Vec::new();
            for folder in entries(&of_a_kind)? {
                match named(&folder) {
                    Some(version) if folder.join(DECLARATION_FILE).is_file() => {
                        versions.push(Version { version, folder });
                    }
                    _ => others.push(folder),
                }
            }
            versions.sort_by_cached_key(|version| Reverse(Age::of(&version.version)));
            kinds.insert(kind, versions);
        }
        Ok(Self { kinds, others })
    }

    /// The declaration of the newest version of each kind, by kind.
    pub(crate) fn newest(&self) -> Vec<PathBuf> {
        self.kinds
            .values()
            .filter_map(|versions| versions.first())
            .map(|version| version.folder.join(DECLARATION_FILE))
            .collect()
    }

    /// The kinds a version of which is there.
    pub(crate) fn kinds_there(&self) -> BTreeSet<String> {
        let there = self
            .kinds
            .iter()
            .filter(|(_, versions)| !versions.is_empty());
        there.map(|(kind, _)| kind.clone()).collect()
    }

    /// The versions of `kind`, the newest first.
    fn versions_of(&self, kind: &str) -> Vec<String> {
        self.kinds
            .get(kind)
            .into_iter()
            .flatten()
            .map(|version| version.version.clone())
            .collect()
    }
}

/// The placements that stand, each by its kind and version, with the operation that made it.
type Placements = BTreeMap<(String, String), (String, Placing)>;

/// What the journals of the root of `paths` say was placed and is there, by the newest of a version. One
/// that was taken back or given up is none, nor is one whose folder is gone; a journal this build does not
/// read says nothing.
fn placements(host: &dyn Host, paths: &Paths) -> Result<Placements, Outcome> {
    let mut placed = Placements::new();
    for id in journal::operation_ids(paths)? {
        let Ok(operation) = Operation::load(host, paths, &id, LIST) else {
            continue;
        };
        let journal = operation.journal();
        // One begun is one made when the version's folder is there: its rename is all there is to it.
        let stands = journal.kind == OperationKind::RunnerHostPlace
            && journal.steps.iter().any(|step| {
                step.kind == StepKind::PlaceHost
                    && matches!(step.state, StepState::Started | StepState::Done)
            });
        if !stands {
            continue;
        }
        let placing = placing_of(&operation)?;
        if there(&paths.at(&placing.folder()))? {
            placed.insert(
                (placing.kind.clone(), placing.version.clone()),
                (id, placing),
            );
        }
    }
    Ok(placed)
}

/// Every version of `hosts` read again beside the digests its placement journalled: a row `{kind, version,
/// operation_id, compared}` for each, `compared` as [`Compared::value`] has it, and both `null` for one no
/// journal says was placed. One that was placed and has lost its declaration, which `hosts` does not list,
/// has its row after them.
fn verified(host: &dyn Host, paths: &Paths, hosts: &Hosts) -> Result<Vec<Value>, Outcome> {
    let mut placed = placements(host, paths)?;
    let mut rows = Vec::new();
    for (kind, versions) in &hosts.kinds {
        for version in versions {
            let place = (kind.clone(), version.version.clone());
            let record = placed.remove(&place);
            rows.push((place, record));
        }
    }
    rows.extend(
        placed
            .into_iter()
            .map(|(place, record)| (place, Some(record))),
    );
    rows.into_iter()
        .map(|((kind, version), record)| {
            let (id, compared) = match record {
                Some((id, placing)) => {
                    let compared = Compared::of(&placing.files, &paths.at(&placing.folder()))?;
                    (Some(id), Some(compared.value()))
                }
                None => (None, None),
            };
            Ok(json!({
                "kind": kind,
                "version": version,
                "operation_id": id,
                COMPARED: compared,
            }))
        })
        .collect()
}

/// `external-runner host list [--verify]`: each kind with its versions and the runners the root's
/// configuration registers that use each, read only, whether or not a Runtime runs; with `--verify` each
/// version read again too ([`verified`]).
pub(crate) fn list_row(context: &Context<'_>, params: Params<'_>) -> Exit {
    let run = || -> Result<Exit, Outcome> {
        let verify = params.get(VERIFY).and_then(Value::as_bool).unwrap_or(false);
        let paths = paths_of(context, LIST)?;
        let file = &context.location.config;
        let live = files::read_all(file).map_err(|cause| {
            super::refusal(LIST, InstallRefusal::ConfigUnreadable)
                .path(file)
                .caused_by(cause)
        })?;
        let (_, runners) = external_runner::decode(file, &live, LIST)?;
        let sha256 = format!("sha256:{}", files::sha256_bytes(&live));
        let mut warnings = Vec::new();
        let in_effect = external_runner::read_in_effect(Some(context), &sha256, &mut warnings).file;
        let hosts = Hosts::placed_in(&paths.root)?;
        let rows = hosts
            .kinds
            .iter()
            .map(|(kind, versions)| {
                let newest = versions.first().map(|version| version.version.as_str());
                let rows = versions
                    .iter()
                    .map(|version| version.row(&runners))
                    .collect::<Vec<_>>();
                json!({"kind": kind, "newest": newest, "versions": rows})
            })
            .collect::<Vec<_>>();
        let others = hosts.others.iter().map(|path| files::plain(path));
        let mut members = Map::new();
        members.insert(
            "folder".to_owned(),
            json!(files::plain(&paths.root.join(HOSTS_FOLDER))),
        );
        members.insert("hosts".to_owned(), Value::Array(rows));
        members.insert("others".to_owned(), others.collect());
        if verify {
            let rows = verified(context.host, &paths, &hosts)?;
            members.insert(VERIFIED.to_owned(), Value::Array(rows));
        }
        members.insert(
            CONFIG.to_owned(),
            external_runner::file_member(file, &sha256, in_effect),
        );
        external_runner::with_warnings(&mut members, &warnings);
        let done = super::done(LIST).path(file).installation_changed(false);
        Ok(cli_line::success(members, &done))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}
