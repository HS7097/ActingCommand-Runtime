// SPDX-License-Identifier: AGPL-3.0-only

//! Build manifests (`BUILD-MANIFEST.json` of the Runtime and the Tools, as the Windows exact-SHA
//! build writes them) and their interface declarations (`contracts/component-interfaces.md`,
//! "Parse rules"), and the check of a folder against its manifest (Workflow #421 INST-1).

use super::files::{self, is_plain_relative, join_relative};
use actingcommand_contract::outcome::{FileState, Outcome, Record};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(crate) const MANIFEST_FILE: &str = "BUILD-MANIFEST.json";
/// The Runtime manifest's `runtime_payload_layout`.
pub(crate) const RUNTIME_LAYOUT: &str = "distribution-v1";
/// The Tools manifest's `tools_payload_layout`.
pub(crate) const TOOLS_LAYOUT: &str = "platform-tools-v3";
const INTERFACES_SCHEMA: &str = "actingcommand.component-interfaces.v1";
/// The six v1 interfaces every Runtime declaration names (Parse rules).
const V1_INTERFACES: [&str; 6] = [
    "actingd-config",
    "install-selection",
    "install-control",
    "ledger",
    "runtime-client",
    "package",
];
/// An interface added after v1, and the range a declaration without it is taken as.
const RUNTIME_OUTCOMES: (&str, [u64; 2]) = ("runtime-outcomes", [0, 0]);

/// The two halves of a build, each its own folder and manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Half {
    Runtime,
    Tools,
}

impl Half {
    /// Tools first, then the Runtime: the order an update swaps them in.
    pub(crate) const TOOLS_FIRST: [Self; 2] = [Self::Tools, Self::Runtime];

    /// The folder: `runtime` or `tools`.
    pub(crate) const fn dir(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Tools => "tools",
        }
    }

    /// The payload layout its manifest must name.
    pub(crate) const fn layout(self) -> &'static str {
        match self {
            Self::Runtime => RUNTIME_LAYOUT,
            Self::Tools => TOOLS_LAYOUT,
        }
    }

    /// The payload layout `manifest` names for this half.
    pub(crate) fn layout_of(self, manifest: &BuildManifest) -> Option<&str> {
        match self {
            Self::Runtime => manifest.runtime_payload_layout.as_deref(),
            Self::Tools => manifest.tools_payload_layout.as_deref(),
        }
    }
}

/// MCP-OPTIONAL (since 0.12.195; `contracts/install-cli.md`, "Without the MCP programs"): a part of
/// a build an installation may do without, by the choice `new` or `adopt` was given (`--mcp
/// false`), as `install\state.json` names it (`without`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OptionalPart {
    /// The two programs an agent's MCP client uses.
    Mcp,
}

impl OptionalPart {
    /// The part's files, by their paths in the Tools member: the one statement of them.
    pub(crate) const fn tools_files(self) -> &'static [&'static str] {
        match self {
            Self::Mcp => &[
                super::mcp_entry::SERVER_PROGRAM,
                super::mcp_config::ENTRY_PROGRAM,
            ],
        }
    }

    /// What `--mcp <placed>` leaves out.
    pub(crate) fn without_mcp(placed: bool) -> Vec<Self> {
        if placed { Vec::new() } else { vec![Self::Mcp] }
    }
}

/// The members of a build manifest the installer reads; the others are ignored.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct BuildManifest {
    pub(crate) repository: String,
    pub(crate) commit_sha: String,
    #[serde(default)]
    pub(crate) tree_sha: Option<String>,
    pub(crate) files: Vec<ManifestFile>,
    #[serde(default)]
    pub(crate) runtime_payload_layout: Option<String>,
    #[serde(default)]
    pub(crate) tools_payload_layout: Option<String>,
    #[serde(default)]
    pub(crate) interfaces: Option<Value>,
    /// A UI build's `installation_selection_schema` (Workflow #429 R-15b, A.4 b); a Runtime or
    /// Tools manifest has none.
    #[serde(default)]
    pub(crate) installation_selection_schema: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ManifestFile {
    pub(crate) path: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: String,
}

/// An interface declaration's ranges, by interface name.
pub(crate) type Speaks = BTreeMap<String, [u64; 2]>;

/// Reads `<dir>\BUILD-MANIFEST.json`; the failure is the OS's or the parser's.
pub(crate) fn read_manifest(dir: &Path) -> Result<BuildManifest, Outcome> {
    files::read_json(&dir.join(MANIFEST_FILE))
}

impl BuildManifest {
    /// Whether every listed path stays below its folder and is listed once.
    pub(crate) fn paths_valid(&self) -> bool {
        let mut seen = BTreeSet::new();
        self.files.iter().all(|file| {
            is_plain_relative(&file.path)
                && file.path != MANIFEST_FILE
                && seen.insert(file.path.to_ascii_lowercase())
        })
    }

    /// The declared interfaces by the parse rules, `None` when the declaration breaks them.
    pub(crate) fn speaks(&self) -> Option<Speaks> {
        parse_declaration(self.interfaces.as_ref()?)
    }

    /// The listed paths and the manifest itself.
    pub(crate) fn file_set(&self) -> BTreeSet<String> {
        self.files
            .iter()
            .map(|file| file.path.clone())
            .chain(std::iter::once(MANIFEST_FILE.to_owned()))
            .collect()
    }
}

/// A Runtime or Tools declaration by the parse rules of `component-interfaces.md`: the schema,
/// `speaks` with `[min, max]` integer pairs, all six v1 interfaces named, `runtime-outcomes`
/// taken as [0, 0] when absent. Interfaces the reader does not know are kept and never checked.
pub(crate) fn parse_declaration(value: &Value) -> Option<Speaks> {
    let object = value.as_object()?;
    if object.get("schema_version")?.as_str()? != INTERFACES_SCHEMA {
        return None;
    }
    let mut speaks = Speaks::new();
    for (name, range) in object.get("speaks")?.as_object()? {
        let pair = range.as_array()?;
        let [min, max] = pair.as_slice() else {
            return None;
        };
        let (min, max) = (min.as_u64()?, max.as_u64()?);
        if min > max {
            return None;
        }
        speaks.insert(name.clone(), [min, max]);
    }
    if V1_INTERFACES
        .iter()
        .any(|interface| !speaks.contains_key(*interface))
    {
        return None;
    }
    speaks
        .entry(RUNTIME_OUTCOMES.0.to_owned())
        .or_insert(RUNTIME_OUTCOMES.1);
    Some(speaks)
}

/// Workflow #451 PLACE-PKG: a resource bundle's declaration, the `interfaces.json` at the root of
/// its zip, by the bundle's own rule (`contracts/component-interfaces.md`, "Declaration",
/// "Resource bundle"; a resource repository's release declares `package` alone, beside
/// `validated_with`), under the parse rules every v1 reader applies: the schema, and every value
/// under `speaks` a `[min, max]` integer pair with `min <= max`, a malformed value under any name
/// making the declaration unreadable; `package` must be named. Other names are otherwise neither
/// required nor checked, and other members are not read; the six v1 interfaces of
/// [`parse_declaration`] are a Runtime's, Tools' or UI's rule, not a bundle's. The declared
/// `package` range; `None` when the declaration breaks this rule.
pub(crate) fn parse_bundle_package(value: &Value) -> Option<[u64; 2]> {
    let object = value.as_object()?;
    if object.get("schema_version")?.as_str()? != INTERFACES_SCHEMA {
        return None;
    }
    let mut package = None;
    for (name, range) in object.get("speaks")?.as_object()? {
        let pair = range.as_array()?;
        let [min, max] = pair.as_slice() else {
            return None;
        };
        let (min, max) = (min.as_u64()?, max.as_u64()?);
        if min > max {
            return None;
        }
        if name == "package" {
            package = Some([min, max]);
        }
    }
    package
}

/// Workflow #429 A.4 a (R-15a, since 0.12.30): party U*, a UI build's declaration. It is the UI
/// repository's `crates/acui-setup/component-interfaces.json`, which the UI build copies
/// unchanged into its manifest's `interfaces` (`contracts/component-interfaces.md`,
/// "Declaration"), read by the same parse rules as a Runtime declaration: all six v1 interfaces
/// named, `runtime-outcomes` taken as [0, 0] when absent. The release reader checks it when it
/// stages a UI build (R-15b); the layout (R-15c) and the edges (R-15d) read it next.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UiDeclaration {
    pub(crate) speaks: Speaks,
    /// Whether the declaration names `runtime-outcomes`; when it does not, its [0, 0] comes from
    /// the parse rules, and the edge rows say so (`source` `default`).
    pub(crate) names_outcomes: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
impl UiDeclaration {
    /// The declaration `value` by the parse rules; `None` when it breaks them.
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let speaks = parse_declaration(value)?;
        let names_outcomes = value
            .get("speaks")
            .and_then(Value::as_object)
            .is_some_and(|named| named.contains_key(RUNTIME_OUTCOMES.0));
        Some(Self {
            speaks,
            names_outcomes,
        })
    }

    /// The declaration a UI build's manifest carries (`interfaces`); `None` when it has none or
    /// it breaks the parse rules.
    pub(crate) fn of_manifest(manifest: &BuildManifest) -> Option<Self> {
        Self::parse(manifest.interfaces.as_ref()?)
    }

    /// Workflow #429 R-15b (A.4 b; `component-interfaces.md`, Parse rules): whether the UI
    /// manifest's `installation_selection_schema` agrees with this declaration, that is it is
    /// `actingcommand.install-selection.v<N>` with N in the declared `install-selection` range.
    /// Since 0.12.200 a UI that reads no installation selection agrees too: it declares [0, 0] and
    /// its manifest names no schema.
    pub(crate) fn agrees_with_schema(&self, schema: Option<&str>) -> bool {
        let declared = self.speaks.get("install-selection");
        if schema.is_none() && declared == Some(&NO_SELECTION) {
            return true;
        }
        let revision = schema
            .and_then(|schema| schema.strip_prefix(SELECTION_SCHEMA_PREFIX))
            .filter(|digits| {
                !digits.is_empty()
                    && digits.len() <= 9
                    && digits.bytes().all(|byte| byte.is_ascii_digit())
                    && !digits.starts_with('0')
            })
            .and_then(|digits| digits.parse::<u64>().ok());
        match (revision, declared) {
            (Some(revision), Some([min, max])) => *min <= revision && revision <= *max,
            _ => false,
        }
    }
}

/// The prefix of a UI manifest's `installation_selection_schema`, before its revision.
const SELECTION_SCHEMA_PREFIX: &str = "actingcommand.install-selection.v";
/// The `install-selection` range of a component that reads no installation selection.
const NO_SELECTION: [u64; 2] = [0, 0];

/// The UI member's folder in a UI build and in a slot.
pub(crate) const UI_DIR: &str = "ui";

/// A kept UI build (`install\ui-builds\<commit>\ui\` checked against its own manifest).
pub(crate) struct UiBuild {
    pub(crate) commit: String,
}

/// Reads the UI manifest of the UI build below `base` and checks every listed file (Workflow
/// #429 R-15b, A.4 b): `None` when the manifest cannot be read, lists a path that leaves its
/// folder or repeats, names no 40-hex commit, or a listed file differs.
pub(crate) fn verify_ui_build(base: &Path) -> Option<UiBuild> {
    let dir = base.join(UI_DIR);
    let manifest = read_manifest(&dir).ok()?;
    let valid = manifest.paths_valid()
        && files::is_commit(&manifest.commit_sha)
        && file_problems(&dir, &manifest).is_empty();
    valid.then_some(UiBuild {
        commit: manifest.commit_sha,
    })
}

/// One listed file that is not as its manifest says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileProblem {
    /// The file.
    pub(crate) path: PathBuf,
    /// Its path as the manifest lists it.
    pub(crate) listed: String,
    pub(crate) state: FileState,
    pub(crate) expected_sha256: String,
    pub(crate) actual_sha256: Option<String>,
}

impl FileProblem {
    /// The problem as a `files` record (`path`, `state`, the two digests when known).
    pub(crate) fn record(&self) -> Record {
        let record = Record::new().path(&self.path).state(self.state);
        let record = if files::is_sha256_hex(&self.expected_sha256) {
            record.expected_sha256(format!("sha256:{}", self.expected_sha256))
        } else {
            record
        };
        match &self.actual_sha256 {
            Some(actual) => record.actual_sha256(format!("sha256:{actual}")),
            None => record,
        }
    }
}

/// Every listed file of `manifest` under `dir` whose size or SHA-256 differs, or that cannot be
/// read. Files the manifest does not list are not looked at.
pub(crate) fn file_problems(dir: &Path, manifest: &BuildManifest) -> Vec<FileProblem> {
    manifest
        .files
        .iter()
        .filter_map(|file| {
            let path = join_relative(dir, &file.path);
            let expected = file.sha256.to_ascii_lowercase();
            match files::sha256_file(&path) {
                Ok((actual, size)) if actual == expected && size == file.size_bytes => None,
                Ok((actual, _)) => Some(FileProblem {
                    path,
                    listed: file.path.clone(),
                    state: FileState::Sha256Mismatch,
                    expected_sha256: expected,
                    actual_sha256: Some(actual),
                }),
                Err(error) => Some(FileProblem {
                    state: if error.kind() == std::io::ErrorKind::NotFound {
                        FileState::Missing
                    } else {
                        FileState::Unreadable
                    },
                    path,
                    listed: file.path.clone(),
                    expected_sha256: expected,
                    actual_sha256: None,
                }),
            }
        })
        .collect()
}

/// The files below `dir` that `manifest` does not list (nor is it), as relative paths.
pub(crate) fn unlisted_files(dir: &Path, manifest: &BuildManifest) -> Result<Vec<String>, Outcome> {
    let listed = manifest
        .file_set()
        .into_iter()
        .map(|path| path.to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    Ok(files::list_files(dir)?
        .into_iter()
        .filter(|path| !listed.contains(&path.to_ascii_lowercase()))
        .collect())
}

/// A build folder (`runtime\` and `tools\` below `base`) checked against its own manifests.
pub(crate) struct Build {
    pub(crate) commit: String,
    pub(crate) runtime: BuildManifest,
    pub(crate) tools: BuildManifest,
    /// MCP-OPTIONAL: the files the manifests on disk list that [`Self::leave_out`] took out of the
    /// ones above, relative to the root (`tools/<file>`); empty for a build taken whole.
    pub(crate) left_out: Vec<String>,
}

impl Build {
    pub(crate) fn manifest(&self, half: Half) -> &BuildManifest {
        match half {
            Half::Runtime => &self.runtime,
            Half::Tools => &self.tools,
        }
    }

    /// The Runtime manifest's declaration; `None` when it breaks the parse rules.
    pub(crate) fn speaks(&self) -> Option<Speaks> {
        self.runtime.speaks()
    }

    /// Whether both halves declare the same, valid interfaces.
    pub(crate) fn speaks_agree(&self) -> bool {
        match (self.runtime.speaks(), self.tools.speaks()) {
            (Some(runtime), Some(tools)) => runtime == tools,
            _ => false,
        }
    }

    /// MCP-OPTIONAL: this build without the files of `parts`: they leave its Tools manifest as it
    /// is held here (never the one on disk) for [`Self::left_out`], so that nothing that goes by
    /// this build checks, places, counts or finds them.
    pub(crate) fn leave_out(&mut self, parts: &[OptionalPart]) {
        let left_out = &mut self.left_out;
        self.tools.files.retain(|file| {
            let kept = !parts
                .iter()
                .flat_map(|part| part.tools_files())
                .any(|name| file.path.eq_ignore_ascii_case(name));
            if !kept {
                left_out.push(format!("{}/{}", Half::Tools.dir(), file.path));
            }
            kept
        });
    }

    /// DEPLOY-READ (the coordinator's ruling of 12-20): how many files the two manifests list,
    /// neither manifest itself counted.
    pub(crate) fn listed_files(&self) -> usize {
        self.runtime.files.len() + self.tools.files.len()
    }
}

/// Why a build folder does not verify.
pub(crate) enum BuildProblem {
    /// A manifest cannot be read (the half and the OS's or the parser's failure), or it lists
    /// a path that leaves its folder or repeats (no cause).
    Manifest(Half, Option<Outcome>),
    /// The two manifests name different commits, or a commit that is not 40 hex digits.
    Commits,
    /// Listed files that differ.
    Files(Vec<FileProblem>),
}

/// DEPLOY-READ (the coordinator's ruling of 12-20): reads both manifests of the build below `base`
/// and checks them as [`verify_build`] does (each readable, its paths below its folder and listed
/// once, both naming one 40-hex commit) without reading any listed file: what `install status`
/// reads of the live build for its rollback window.
pub(crate) fn read_build(base: &Path) -> Result<Build, BuildProblem> {
    let read = |half: Half| -> Result<BuildManifest, BuildProblem> {
        let manifest = read_manifest(&base.join(half.dir()))
            .map_err(|cause| BuildProblem::Manifest(half, Some(cause)))?;
        if manifest.paths_valid() {
            Ok(manifest)
        } else {
            Err(BuildProblem::Manifest(half, None))
        }
    };
    let runtime = read(Half::Runtime)?;
    let tools = read(Half::Tools)?;
    if runtime.commit_sha != tools.commit_sha || !files::is_commit(&runtime.commit_sha) {
        return Err(BuildProblem::Commits);
    }
    Ok(Build {
        commit: runtime.commit_sha.clone(),
        runtime,
        tools,
        left_out: Vec::new(),
    })
}

/// Reads both manifests of the build below `base` and checks every listed file.
pub(crate) fn verify_build(base: &Path) -> Result<Build, BuildProblem> {
    verify_build_without(base, &[])
}

/// MCP-OPTIONAL: [`verify_build`] of the build below `base` on a root that does without the parts
/// `without`: their files are not looked at, there or not, and the build answered leaves them out
/// ([`Build::leave_out`]). Everything else is checked as ever.
pub(crate) fn verify_build_without(
    base: &Path,
    without: &[OptionalPart],
) -> Result<Build, BuildProblem> {
    let mut build = read_build(base)?;
    build.leave_out(without);
    let mut problems = file_problems(&base.join(Half::Runtime.dir()), &build.runtime);
    problems.extend(file_problems(&base.join(Half::Tools.dir()), &build.tools));
    if !problems.is_empty() {
        return Err(BuildProblem::Files(problems));
    }
    Ok(build)
}
