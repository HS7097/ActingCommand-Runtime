// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `vision place --from <dir>` (Workflow #453 S9; `contracts/install-cli.md`,
//! "The Lab's rescue module", `vision place`; `contracts/vision-model-folders.md`, "Placing a
//! vision root from a folder"): the files the configured vision root lacks or holds wrong, taken
//! from a folder a person gives, each verified against the installed build's manifest before
//! anything is written, and placed while the Runtime is stopped. Nothing is fetched and nothing
//! names an address.
//!
//! - **Which files, and where.** The live build's `actingd vision check --config <the root's
//!   configuration> --install-root <root>` (Workflow #453 S7, `super::programs::vision_check`,
//!   within `VISION_CHECK_TIMEOUT_MS` and ended there) resolves the configured vision root and its
//!   provider as a start does, and answers every file of that provider's manifest with its size,
//!   its SHA-256 and its state there; the files whose state is not `ok` are the ones to place. The
//!   module links no vision crate: the manifest is the live build's own. A `directml`
//!   configuration's manifest holds every file of the `cpu` one and DirectML's own, so a
//!   configuration that can fall back to the CPU (`gpu_fallback` `cpu`) gets what both need; one
//!   without a `vision` section, or of `cuda`, has no manifest, and actingd refuses it at its
//!   stage (`vision_root_unresolved`, as the row `vision check` answers it).
//! - **Verify before any write.** `--from` is laid out as a vision root. Each file to place is
//!   read from it, its size and then its SHA-256 compared with its pin; one that is missing or
//!   differs refuses the whole command `vision_source_invalid` with its path before anything is
//!   written. Every file of this build's manifest is pinned, its license files too (Workflow #453
//!   S7); a report that names a file without a size and a SHA-256 is no report the row can place
//!   from (`vision_report_unanswered`), so no file is ever copied unverified. A file below `--from`
//!   that the manifest does not name is neither read nor copied; the answer counts them
//!   (`ignored`).
//! - **Only while stopped.** Under the writer lock, with no operation unfinished, the stopped rule
//!   of the update path (`super::launch::refuse_running`: the state root's owner lock held
//!   `owner_lock_held`, an actingd under the root `runtime_running`, a probe that cannot decide
//!   `processes_unreadable`), each before anything is written. Then the files to place are taken
//!   again from the vision root as it is under the lock, each compared with its pin as actingd
//!   compares it ([`wanted_now`]): another run that placed them while this one waited for the lock
//!   leaves none, and the answer is a complete root's, with no operation whose `undo` could set
//!   aside what the other placed; a file found wrong only then is verified below `--from` first.
//! - **The operation** (`kind` `vision_place`, off watchdog row 7a″'s pass list, so no Runtime
//!   starts on a half-placed vision root): one `vision_file` step per file to place, in the
//!   manifest's order (the file copied from `--from` to `<dst>.new-<ms>.part` and its SHA-256
//!   checked; a file in its place renamed `<dst>.old-<ms>` and kept; the part renamed in and
//!   checked again), then `post_check`, the same `actingd vision check` again: every manifest file
//!   `ok`, every manifest model's identity matching, the same vision root. A failed post-check
//!   ends the command `post_check_failed` with `undo` as its next step.
//! - **A complete root** answers `installation_changed: false` and opens no operation.
//!
//! Its `resume` and its `undo` take the writer lock and apply the stopped rule again
//! (`super::update::resume`, `super::undo`); `undo` sets each placed file aside as
//! `.rolledback-<ms2>` and renames a kept `.old-<ms>` back. Nothing is deleted, and no file the
//! manifest does not name, and no other folder under `models\`, is ever touched.
//!
//! **A configuration without a `vision` section** (since 0.12.205; `vision place --from <dir>
//! --provider cpu|directml [--directml-device <identity>]`): a fresh root's, which the row could not
//! place into, since nothing says where or for which provider.
//!
//! - The files are those of the live build's `actingd vision manifest --provider <provider>`, the
//!   vision root the default one, `<root>\vision`, which the row creates when it is not there; what
//!   it holds already is compared here as actingd's check compares it, and a complete one is left
//!   as it is. Then, in the same operation, the step `vision_config` writes the section
//!   ([`config_step`]): a part beside the live file, passed by the live build's check-config (which
//!   needs the files in place, so it comes after them), a copy of the live file kept as
//!   `actingd.config.json.prev-<ms>`, and the part renamed over the live file in one replacing
//!   rename: the path never goes without a whole file, whatever stops in between.
//! - **`directml` names its adapter**, as the section must. `--directml-device` gives its identity;
//!   without it the one adapter of this machine actingd says a section can name is taken, and with
//!   none or several the row refuses before anything is written, the answer's `adapters` listing
//!   them.
//! - **All or nothing.** A check-config that refuses the section or does not answer, a live file
//!   another hand changed, and a failed check after the placement take back what the operation did,
//!   by itself ([`take_back`]): the file from before over the configuration, every placed file set
//!   aside, the operation ended refused. A step the machine fails leaves the operation unfinished,
//!   the configuration whole, for `op resume` or `undo`, as every other step does.
//! - **Another hand's section keeps its files.** A live file another hand changed once the section was
//!   in, or gave a section before, may name what the operation placed: nothing is taken back then,
//!   nothing moved, and the operation stays unfinished for a person ([`left_to_a_person`]).
//! - With a section already, `--provider` and `--directml-device` only have to agree with it: the
//!   row does what it does without them.

use super::Answer;
use super::config_swap::file_is;
use super::deploy::StepEnd;
use super::files;
use super::host::Host;
use super::journal::{
    self, Journal, Opening, Operation, PlannedStep, Previous, Step, StepKind, StepState,
};
use super::lock::WriterLock;
use super::manifest::Half;
use super::new::DEFAULT_VISION_FOLDER;
use super::plan::{self, Loaded};
use super::programs::{self, Deadline, Unanswered};
use super::state::{CONFIG_FILE, KindLocation, OperationKind, Paths};
use crate::cli_line::{self, Exit};
use crate::codes::{ArgumentProblem, InstallLocation, InstallRefusal};
use crate::rescue::Context;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{
    Category, CauseRelation, FileState, IoOp, Outcome, OutcomeEnvelope, RawSource,
};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::initiator::Initiator;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

/// The command of every outcome here.
const PLACE: InstallLocation = InstallLocation::VisionPlace;
/// The row's parameter, the folder the files are taken from; the journal's input and the
/// answer's member of the same name.
const FROM: &str = "from";
/// Workflow #453 S7 fix 2: the key of an outcome's stage, which actingd's `vision check` names
/// only where it loads, assembles and resolves the vision configuration.
const STAGE: &str = "stage";
/// The journal's inputs and the answer's members: the provider and the vision root actingd's
/// check resolved, and how many files below `--from` the manifest does not name.
const PROVIDER: &str = "provider";
const VISION_ROOT: &str = "vision_root";
const IGNORED: &str = "ignored";
/// The member of a `post_check` intent that marks it as this operation's.
const VISION_CHECK: &str = "vision";
/// The id of the post-check's one row.
const CHECK_ROW: &str = "vision_check";
/// The markers of the names a part an earlier attempt left and a placed file an undo set aside
/// are kept under (`contracts/install-cli.md`, "Layout").
const ABANDONED: &str = "abandoned";
const ROLLED_BACK: &str = "rolledback";
/// Since 0.12.205: the row's parameter that names the adapter of a `directml` section.
const DIRECTML_DEVICE: &str = "directml_device";
const DIRECTML_DEVICE_FLAG: &str = "--directml-device";
/// The two providers a manifest is built for.
const CPU: &str = "cpu";
const DIRECTML: &str = "directml";
/// The configuration's section the row writes, and the members of a manifest report that list this
/// machine's adapters and say why they could not be listed.
const VISION_SECTION: &str = "vision";
const ADAPTERS: &str = "adapters";
const ADAPTERS_FAILURE: &str = "adapters_failure";
/// The member of the evidence of the step whose finding had the operation take back what it did:
/// that finding, recorded before anything is moved, which a resumed operation goes on from.
const TAKEN_BACK: &str = "taken_back";
/// The member of a taken-back answer, and of a step's record, that names what was set aside.
const KEPT: &str = "kept";
/// The chunk a file is hashed in.
const CHUNK_BYTES: usize = 64 * 1024;

/// One file of the manifest as actingd's check answers it.
#[derive(Debug, Clone)]
struct Pinned {
    /// Its place below the vision root, `/`-separated.
    vision_root_path: String,
    size: u64,
    sha256: String,
    license: bool,
    /// What the vision root holds there: `ok`, `missing`, `sha256_mismatch` or `unreadable`.
    state: String,
}

/// What the live build's `actingd vision check` of the root's configuration answered.
struct Checked {
    received: Outcome,
    report: Value,
    provider: String,
    /// The vision root it resolved, as it spells it (canonical).
    vision_root: PathBuf,
    files: Vec<Pinned>,
    /// The manifest's models with whether their folder's identity matches.
    models: Vec<Value>,
}

/// One `vision_file` step's intent: the file's place, where it is copied from, its part, where a
/// file in its place is kept, and its pin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIntent {
    vision_root_path: String,
    /// The file below `--from`.
    source: String,
    dst: String,
    part: String,
    old: String,
    size: u64,
    sha256: String,
    /// Whether the vision root held a file there (of another SHA-256, or one it could not read)
    /// when the operation began.
    replaces: bool,
    license: bool,
}

/// What a placement records before its first step.
struct Placing<'a> {
    checked: &'a Checked,
    /// The folder `--from` names, canonical.
    from: &'a Path,
    ignored: usize,
    wanted: Vec<&'a Pinned>,
    /// Since 0.12.205: the section to write once the files are placed; none for a configuration
    /// that has one.
    config: Option<&'a ConfigChange>,
}

/// Since 0.12.205: what the row was asked.
struct Asked {
    /// `--from` as given.
    from: PathBuf,
    /// `--provider`.
    provider: Option<&'static str>,
    /// `--directml-device`, in lowercase as an identity is written.
    device: Option<String>,
}

/// Since 0.12.205: what a configuration without a `vision` section is to get: the files of the
/// provider's manifest as the default vision root holds them, and the section.
struct Planned {
    checked: Checked,
    section: Value,
}

/// Since 0.12.205: the `vision` section to write, and the SHA-256 (lowercase hex) of the
/// configuration from before and of the one with it.
struct ConfigChange {
    section: Value,
    old_sha256: String,
    sha256: String,
}

/// Since 0.12.205: the `vision_config` step's intent: the section, the part the configuration with
/// it is written to, where the file from before is kept (both file names in the root), and the
/// SHA-256 (lowercase hex) of both. The configuration's own text is in no journal: it holds a salt.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigIntent {
    section: Value,
    part: String,
    old: String,
    old_sha256: String,
    sha256: String,
}

impl Asked {
    /// The row's parameters: `--from`, required; `--provider`, `cpu` or `directml`;
    /// `--directml-device`, only beside `--provider directml`.
    fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        let Some(from) = text(FROM).map(PathBuf::from) else {
            return Err(cli_line::usage_invalid(
                Some("--from"),
                ArgumentProblem::Required,
            ));
        };
        let provider = match text(PROVIDER) {
            None => None,
            Some(CPU) => Some(CPU),
            Some(DIRECTML) => Some(DIRECTML),
            Some(_) => {
                return Err(cli_line::usage_invalid(
                    Some("--provider"),
                    ArgumentProblem::NotRecognised,
                ));
            }
        };
        let device = text(DIRECTML_DEVICE).map(str::to_ascii_lowercase);
        if device.is_some() && provider != Some(DIRECTML) {
            return Err(cli_line::usage_invalid(
                Some(DIRECTML_DEVICE_FLAG),
                ArgumentProblem::Conflicting,
            ));
        }
        Ok(Self {
            from,
            provider,
            device,
        })
    }

    /// Of a configuration that has a `vision` section: a provider or an adapter given that is not
    /// the section's is refused, naming its flag: the row places for the section there is, and
    /// changes none. The answer names the section's `provider`.
    fn agree(&self, checked: &Checked, config: &Value) -> Result<(), Outcome> {
        if self
            .provider
            .is_some_and(|provider| provider != checked.provider)
        {
            return Err(super::unusable("--provider"));
        }
        let configured = config
            .pointer("/vision/directml_device/expected_identity")
            .and_then(Value::as_str);
        if self.device.is_some() && self.device.as_deref() != configured {
            return Err(super::unusable(DIRECTML_DEVICE_FLAG));
        }
        Ok(())
    }
}

/// What an ended `vision_place` operation answers: its members and its outcome.
pub(crate) struct Finished {
    pub(crate) members: Map<String, Value>,
    pub(crate) outcome: Outcome,
}

/// `vision place --from <dir>` (the module's description): the files the configured vision root
/// lacks or holds with another SHA-256, verified below `--from` and placed while the Runtime is
/// stopped, then checked by the live build's `actingd vision check`. Since 0.12.205, with
/// `--provider` and a configuration without a `vision` section: the files of that provider's
/// manifest into the default vision root, then the section, in the one operation.
pub(crate) fn row(context: &Context<'_>, params: Params<'_>) -> Exit {
    let run = || -> Result<Exit, Outcome> {
        let asked = Asked::of(params)?;
        let paths = Paths::resolve(&context.location.root).map_err(|cause| {
            super::refusal(PLACE, InstallRefusal::StateInvalid)
                .path(&context.location.root)
                .caused_by(cause)
        })?;
        let loaded = plan::load(&paths, PLACE)?;
        let from = source_folder(&asked.from)?;
        let unconfigured = without_section(&loaded.config);
        let (checked, section) = match asked.provider.filter(|_| unconfigured) {
            Some(provider) => {
                match planned(context.host, &paths, provider, asked.device.as_deref())? {
                    Ok(planned) => (planned.checked, Some(planned.section)),
                    Err(refused) => return Ok(super::print(refused)),
                }
            }
            None => {
                let checked = match check(context.host, &paths, PLACE) {
                    Ok(checked) => checked,
                    // Without a section nothing says which files: a provider given does.
                    Err(refusal) if unconfigured => {
                        let answer = Answer::new(refusal).with("next", with_provider(&from))?;
                        return Ok(super::print(answer));
                    }
                    Err(refusal) => return Err(refusal),
                };
                if let Err(refusal) = asked.agree(&checked, &loaded.config) {
                    // The provider the section names, which the one given is not.
                    let answer = Answer::new(refusal).with(PROVIDER, &checked.provider)?;
                    return Ok(super::print(answer));
                }
                (checked, None)
            }
        };
        let ignored = count_ignored(&from, &checked.files)?;
        let wanted = checked
            .files
            .iter()
            .filter(|file| file.state != FileState::Ok.as_str())
            .collect::<Vec<_>>();
        let mut members = Map::new();
        members.insert(PROVIDER.to_owned(), json!(checked.provider));
        members.insert(
            VISION_ROOT.to_owned(),
            json!(files::plain(&checked.vision_root)),
        );
        members.insert(FROM.to_owned(), json!(files::plain(&from)));
        members.insert(IGNORED.to_owned(), json!(ignored));
        // A complete root whose section is still to be written opens the operation all the same.
        if wanted.is_empty() && section.is_none() {
            return Ok(complete(members, &checked));
        }
        if let Some(refused) = refuse_source(&from, &wanted, members.clone()) {
            return Ok(refused);
        }
        let _lock = WriterLock::take(&paths, loaded.settings.lock_wait_ms, PLACE)?;
        journal::refuse_unfinished(PLACE, &paths)?;
        super::launch::refuse_running(context.host, &paths, &loaded.state_root, PLACE)?;
        // The files to place again, as the vision root is under the lock: another run that placed
        // them while this one waited leaves none, and this run then opens no operation.
        let now = wanted_now(&checked);
        if now.is_empty() && section.is_none() {
            return Ok(complete(members, &checked));
        }
        let verified_before = wanted
            .iter()
            .map(|file| file.vision_root_path.as_str())
            .collect::<BTreeSet<_>>();
        let unverified = now
            .iter()
            .filter(|file| !verified_before.contains(file.vision_root_path.as_str()))
            .collect::<Vec<_>>();
        if let Some(refused) = refuse_source(&from, &unverified, members) {
            return Ok(refused);
        }
        let config = match section {
            Some(section) => Some(config_change(&paths, &loaded, section)?),
            None => None,
        };
        let operation = open(
            context.host,
            context.initiator,
            &paths,
            &loaded,
            &Placing {
                checked: &checked,
                from: &from,
                ignored,
                wanted: now.iter().collect(),
                config: config.as_ref(),
            },
        )?;
        let answer = super::update::run(operation, &loaded, super::update::Entered::Continued)?;
        Ok(super::print(crate::rescue::module_answer(context, answer)))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// The answer of a complete root: nothing to place, no operation opened, nothing written;
/// `members` with `placed` empty and actingd's report as it read the root before the lock, its
/// outcome the `related` link.
fn complete(mut members: Map<String, Value>, checked: &Checked) -> Exit {
    members.insert("placed".to_owned(), json!([]));
    members.insert("report".to_owned(), checked.report.clone());
    let done = super::done(PLACE)
        .installation_changed(false)
        .link(CauseRelation::Related, checked.received.clone());
    cli_line::success(members, &done)
}

/// The manifest's files the vision root does not hold now, each compared with its pin at its
/// place as actingd's check compares it (its size, then its SHA-256), with that state: what the
/// operation places, taken under the writer lock.
fn wanted_now(checked: &Checked) -> Vec<Pinned> {
    checked
        .files
        .iter()
        .filter_map(|file| {
            let place = files::join_relative(&checked.vision_root, &file.vision_root_path);
            let (state, _) = compare(&place, file.size, &file.sha256);
            (state != FileState::Ok).then(|| Pinned {
                state: state.as_str().to_owned(),
                ..file.clone()
            })
        })
        .collect()
}

/// The folder `--from` names, canonical; one that does not resolve, or is no folder, is
/// `vision_source_invalid` with the path as given.
fn source_folder(given: &Path) -> Result<PathBuf, Outcome> {
    let invalid = || super::refusal(PLACE, InstallRefusal::VisionSourceInvalid).path(given);
    let folder = fs::canonicalize(given).map_err(|error| {
        invalid().caused_by(files::os_failure(given, &error, IoOp::Canonicalize))
    })?;
    if !folder.is_dir() {
        return Err(invalid());
    }
    Ok(folder)
}

/// How many files below `from` the manifest does not name (by their place, in any ASCII case, as
/// Windows names them): neither read nor copied. A folder that cannot be listed is
/// `vision_source_invalid` with the OS failure.
fn count_ignored(from: &Path, pinned: &[Pinned]) -> Result<usize, Outcome> {
    let named = pinned
        .iter()
        .map(|file| file.vision_root_path.to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    let listed = files::list_files(from).map_err(|cause| {
        super::refusal(PLACE, InstallRefusal::VisionSourceInvalid)
            .path(from)
            .caused_by(cause)
    })?;
    Ok(listed
        .iter()
        .filter(|relative| !named.contains(&relative.to_ascii_lowercase()))
        .count())
}

/// Each file to place read below `from` and compared with its pin, before anything is written:
/// the first that is missing, of another size or of another SHA-256, or that cannot be read,
/// refuses the command `vision_source_invalid` with its path (the OS failure as the cause for
/// one that cannot be read), the answer's `source` naming its place, its state and its pin.
/// `None` when every one holds its pin.
fn refuse_source(from: &Path, wanted: &[&Pinned], mut members: Map<String, Value>) -> Option<Exit> {
    for file in wanted {
        let source = files::join_relative(from, &file.vision_root_path);
        let (state, cause) = compare(&source, file.size, &file.sha256);
        if state == FileState::Ok {
            continue;
        }
        let refusal = super::refusal(PLACE, InstallRefusal::VisionSourceInvalid)
            .path(Path::new(&files::plain(&source)));
        let refusal = match cause {
            Some(cause) => refusal.caused_by(cause),
            None => refusal,
        };
        members.insert(
            "source".to_owned(),
            json!({
                "vision_root_path": file.vision_root_path,
                "state": state.as_str(),
                "size": file.size,
                "sha256": file.sha256,
            }),
        );
        return Some(cli_line::receipt(members, &refusal, true));
    }
    None
}

/// The refusal of `command` for a report of actingd's check this row cannot use:
/// `vision_report_unanswered`, `detail` (what is wrong with it) its `foreign_data_error` cause.
fn unusable_report(command: InstallLocation, detail: String) -> Outcome {
    super::refusal(command, InstallRefusal::VisionReportUnanswered).caused_by(
        Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Json)
            .raw_text(detail),
    )
}

/// The live build's `actingd vision check` of the root's configuration, within
/// `programs::VISION_CHECK_TIMEOUT_MS`, read as the row `vision check` reads it (Workflow #453
/// S7): a refusal at a stage is a root not resolved (`vision_root_unresolved`), every other
/// failure `vision_report_unanswered` (its outcome or the child's failure as the cause, or
/// `timeout_ms` for a child ended at its bound). A report whose provider, vision root (an absolute
/// path), files or models cannot be read, or that names a file without a plain place, a size and a
/// SHA-256, is `vision_report_unanswered` too: no file is placed that cannot be verified.
fn check(host: &dyn Host, paths: &Paths, command: InstallLocation) -> Result<Checked, Outcome> {
    let reported = programs::vision_check(
        host,
        &paths.root.join(Half::Runtime.dir()),
        &paths.config(),
        &paths.root,
        &[],
        programs::VISION_CHECK_TIMEOUT_MS,
    )
    .map_err(|unanswered| {
        let refusal = super::refusal(command, InstallRefusal::VisionReportUnanswered);
        match unanswered {
            Unanswered::Failed(cause) => refusal.joined(CauseRelation::CausedBy, cause),
            Unanswered::Ended => refusal.timeout_ms(programs::VISION_CHECK_TIMEOUT_MS),
        }
    })?;
    if !reported.completed() {
        let resolving = reported.received.category() != Category::Success
            && reported.received.value(STAGE).is_some();
        let refusal = if resolving {
            InstallRefusal::VisionRootUnresolved
        } else {
            InstallRefusal::VisionReportUnanswered
        };
        return Err(
            super::refusal(command, refusal).joined(CauseRelation::CausedBy, reported.received)
        );
    }
    let report = reported.report;
    let provider = report[PROVIDER]
        .as_str()
        .ok_or_else(|| unusable_report(command, "the check report names no provider".to_owned()))?
        .to_owned();
    let vision_root = report[VISION_ROOT]
        .as_str()
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| {
            unusable_report(
                command,
                "the check report names no absolute vision root".to_owned(),
            )
        })?;
    let entries = report["files"]
        .as_array()
        .ok_or_else(|| unusable_report(command, "the check report has no list files".to_owned()))?;
    let models = report["models"].as_array().cloned().ok_or_else(|| {
        unusable_report(command, "the check report has no list models".to_owned())
    })?;
    let files = pinned_files(command, entries, None)?;
    Ok(Checked {
        received: reported.received,
        report,
        provider,
        vision_root,
        files,
        models,
    })
}

/// Since 0.12.205: what a configuration without a `vision` section is to get for `provider`, read
/// before anything is written: the live build's `actingd vision manifest --provider <provider>`
/// (for `directml` with `--adapters`), within `programs::VISION_MANIFEST_TIMEOUT_MS`, its files
/// each compared with what the default vision root holds, and the section. A manifest not answered
/// or not readable is `vision_report_unanswered`, as [`check`]'s report is; the inner error is the
/// refusal of a `directml` section whose adapter is not told ([`adapter`]).
fn planned(
    host: &dyn Host,
    paths: &Paths,
    provider: &'static str,
    device: Option<&str>,
) -> Result<Result<Planned, Answer>, Outcome> {
    let runtime = paths.root.join(Half::Runtime.dir());
    let unread = || super::refusal(PLACE, InstallRefusal::VisionReportUnanswered);
    let reported =
        programs::vision_manifest_to_write(host, &runtime, provider).map_err(|unanswered| {
            match unanswered {
                Unanswered::Failed(cause) => unread().joined(CauseRelation::CausedBy, cause),
                Unanswered::Ended => unread().timeout_ms(programs::VISION_MANIFEST_TIMEOUT_MS),
            }
        })?;
    if !reported.completed() {
        return Err(unread().joined(CauseRelation::CausedBy, reported.received));
    }
    let report = reported.report;
    let mut section = json!({"execution_provider": provider});
    if provider == DIRECTML {
        match adapter(&report, device)? {
            Ok(identity) => section["directml_device"] = json!({"expected_identity": identity}),
            Err(untold) => return Ok(Err(untold)),
        }
    }
    let vision_root = default_vision_root(paths)?;
    let entries = report["files"].as_array().ok_or_else(|| {
        unusable_report(PLACE, "the manifest report has no list files".to_owned())
    })?;
    let files = pinned_files(PLACE, entries, Some(&vision_root))?;
    Ok(Ok(Planned {
        checked: Checked {
            received: reported.received,
            report,
            provider: provider.to_owned(),
            vision_root,
            files,
            models: Vec::new(),
        },
        section,
    }))
}

/// Since 0.12.205: the identity of the adapter a `directml` section names: `given` when a section
/// can name it on this machine (`usable` in the manifest report's `adapters`, by the engine's own
/// rule), else the one identity one can. Otherwise the refusal, `actingctl_usage_invalid` of
/// `--directml-device` (`unusable` for the one given, `required` for none), with the report's
/// `adapters` to choose from and, when they could not be listed, that failure as its cause.
fn adapter(report: &Value, given: Option<&str>) -> Result<Result<String, Answer>, Outcome> {
    let listed = report[ADAPTERS].as_array().ok_or_else(|| {
        unusable_report(PLACE, "the manifest report has no list adapters".to_owned())
    })?;
    let usable = listed
        .iter()
        .filter(|adapter| adapter["usable"] == true)
        .filter_map(|adapter| adapter["identity"].as_str())
        .collect::<BTreeSet<_>>();
    let refusal = match given {
        Some(given) if usable.contains(given) => return Ok(Ok(given.to_owned())),
        Some(_) => super::unusable(DIRECTML_DEVICE_FLAG),
        None => match usable.first() {
            Some(only) if usable.len() == 1 => return Ok(Ok((*only).to_owned())),
            _ => cli_line::usage_invalid(Some(DIRECTML_DEVICE_FLAG), ArgumentProblem::Required),
        },
    };
    let refusal = match report.get(ADAPTERS_FAILURE) {
        Some(failure) => refusal.joined(
            CauseRelation::CausedBy,
            serde_json::from_value::<OutcomeEnvelope>(failure.clone())
                .map_err(|error| files::json_failure(&error))?
                .into_outcome(),
        ),
        None => refusal,
    };
    Ok(Err(Answer::new(refusal).with(ADAPTERS, listed)?))
}

/// Since 0.12.205: the vision root a start takes for a section without a `root`, `<root>\vision`,
/// canonical; one that is not there yet by the name it is to get, which the first file placed
/// creates. Anything else there is the operating system's failure.
fn default_vision_root(paths: &Paths) -> Result<PathBuf, Outcome> {
    let root = paths.root.join(DEFAULT_VISION_FOLDER);
    let failed = |error: &io::Error| files::os_failure(&root, error, IoOp::Canonicalize);
    match fs::canonicalize(&root) {
        Ok(found) if found.is_dir() => Ok(found),
        Ok(_) => Err(failed(&io::Error::from(ErrorKind::NotADirectory))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(root),
        Err(error) => Err(failed(&error)),
    }
}

/// The files of a report's list `entries`, each once by its place (in any ASCII case, as Windows
/// names them): a check's, or since 0.12.205 a manifest's, whose states are read in
/// `manifest_root` ([`pinned_file`]).
fn pinned_files(
    command: InstallLocation,
    entries: &[Value],
    manifest_root: Option<&Path>,
) -> Result<Vec<Pinned>, Outcome> {
    let mut places = BTreeSet::new();
    let mut pinned = Vec::new();
    for entry in entries {
        let file = pinned_file(command, entry, manifest_root)?;
        if !places.insert(file.vision_root_path.to_ascii_lowercase()) {
            return Err(unusable_report(
                command,
                format!("the check report names {} twice", file.vision_root_path),
            ));
        }
        pinned.push(file);
    }
    Ok(pinned)
}

/// One file of a check report: its plain place, its pin (`pinned`, a size and a SHA-256) and its
/// state; anything else is [`unusable_report`]. Since 0.12.205: of a manifest's, which states
/// nothing of a root, the state is what `manifest_root` holds there now.
fn pinned_file(
    command: InstallLocation,
    entry: &Value,
    manifest_root: Option<&Path>,
) -> Result<Pinned, Outcome> {
    let place = entry["vision_root_path"]
        .as_str()
        .filter(|place| files::is_plain_relative(place))
        .ok_or_else(|| {
            unusable_report(
                command,
                format!("a manifest file names no plain place below the vision root: {entry}"),
            )
        })?;
    let said = match (manifest_root, entry["state"].as_str()) {
        (None, None) => {
            return Err(unusable_report(command, format!("{place} has no state")));
        }
        (_, said) => said,
    };
    let size = entry["size"].as_u64();
    let sha256 = entry["sha256"]
        .as_str()
        .filter(|sha256| files::is_sha256_hex(sha256));
    let (Some(size), Some(sha256), true) = (size, sha256, entry["pinned"] == true) else {
        return Err(unusable_report(
            command,
            format!("{place} has no pin (a size and a SHA-256): no file is placed unverified"),
        ));
    };
    let state = match manifest_root {
        Some(root) => compare(&files::join_relative(root, place), size, sha256)
            .0
            .as_str(),
        None => said.unwrap_or_default(),
    };
    Ok(Pinned {
        vision_root_path: place.to_owned(),
        size,
        sha256: sha256.to_owned(),
        license: entry["license"] == true,
        state: state.to_owned(),
    })
}

/// The SHA-256 of the file at `path` when it is a regular file of `size` bytes, read at most one
/// byte past `size`; `None` when it is not one (no regular file, another size, or another length
/// while it was read).
fn pinned_digest(path: &Path, size: u64) -> io::Result<Option<String>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() != size {
        return Ok(None);
    }
    let mut bounded = File::open(path)?.take(size.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut hashed = 0_u64;
    loop {
        match bounded.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buffer[..read]);
                hashed = hashed.saturating_add(read as u64);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok((hashed == size).then(|| format!("{:x}", hasher.finalize())))
}

/// How the file at `path` compares with the pin `size` and `sha256`: `ok`; `missing`;
/// `sha256_mismatch` (no regular file, another size or another SHA-256); `unreadable`, with the OS
/// failure.
fn compare(path: &Path, size: u64, sha256: &str) -> (FileState, Option<Outcome>) {
    match pinned_digest(path, size) {
        Ok(Some(digest)) if digest == sha256 => (FileState::Ok, None),
        Ok(_) => (FileState::Sha256Mismatch, None),
        Err(error) if error.kind() == ErrorKind::NotFound => (FileState::Missing, None),
        Err(error) => (
            FileState::Unreadable,
            Some(files::os_failure(path, &error, IoOp::Read)),
        ),
    }
}

/// `Ok` when the file at `path` holds the intent's pin; else `vision_source_invalid` of `command`
/// with `path` (the OS failure as the cause for a file that cannot be read): the copy of a file
/// below `--from`, or the placed file, is not the file that was verified.
fn verified(command: InstallLocation, path: &Path, intent: &FileIntent) -> Result<(), Outcome> {
    match compare(path, intent.size, &intent.sha256) {
        (FileState::Ok, _) => Ok(()),
        (_, cause) => {
            let refusal = super::refusal(command, InstallRefusal::VisionSourceInvalid).path(path);
            Err(match cause {
                Some(cause) => refusal.caused_by(cause),
                None => refusal,
            })
        }
    }
}

/// Copies at most `size` and one byte of the file `source` to `part` (its parent created),
/// flushed to disk; what was copied is checked by its caller.
fn copy_at_most(source: &Path, part: &Path, size: u64) -> Result<(), Outcome> {
    if let Some(parent) = part.parent() {
        files::create_dir_all(parent)?;
    }
    let file = File::open(source).map_err(|error| files::os_failure(source, &error, IoOp::Open))?;
    let mut target =
        File::create(part).map_err(|error| files::os_failure(part, &error, IoOp::Create))?;
    io::copy(&mut file.take(size.saturating_add(1)), &mut target)
        .map_err(|error| files::os_failure(part, &error, IoOp::Write))?;
    target
        .sync_all()
        .map_err(|error| files::os_failure(part, &error, IoOp::Sync))
}

/// Since 0.12.205: the `next` of this row refused without `--provider` on a configuration without a
/// `vision` section: the same row with each provider it can write the section for.
fn with_provider(from: &Path) -> Value {
    let from = files::plain(from);
    let words = |provider: &str| json!(["vision", "place", "--from", from, "--provider", provider]);
    json!({"cpu": words(CPU), "directml": words(DIRECTML)})
}

/// The `next` of an ended placement: its `undo`.
fn undo_next(paths: &Paths, operation_id: &str) -> Value {
    json!({"undo": ["install", "undo", "--root", paths.plain, "--operation", operation_id]})
}

/// Since 0.12.205: the configuration `live` with `section` as its `vision` section, its last member
/// when it had none (in the place of a `null`), every other member as it was, in its order, with
/// the line ends the file had.
fn with_section(live: &[u8], section: &Value) -> Result<Vec<u8>, Outcome> {
    let mut document = serde_json::from_slice::<Value>(files::without_bom(live))
        .map_err(|error| files::json_failure(&error))?;
    let Value::Object(members) = &mut document else {
        return Err(Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Json)
            .raw_text("the configuration is no JSON object"));
    };
    members.insert(VISION_SECTION.to_owned(), section.clone());
    super::instance_add::encoded(&document, live.windows(2).any(|pair| pair == b"\r\n"))
}

/// Since 0.12.205: whether the configuration `config` has no `vision` section; a `null` is none.
fn without_section(config: &Value) -> bool {
    config.get(VISION_SECTION).is_none_or(Value::is_null)
}

/// Since 0.12.205: the change of the live configuration, read again under the writer lock, which
/// must still be the file the command loaded: another hand's change since is `config_base_changed`
/// naming it, before anything is written.
fn config_change(paths: &Paths, loaded: &Loaded, section: Value) -> Result<ConfigChange, Outcome> {
    let path = paths.config();
    let live = files::read_all(&path).map_err(|cause| {
        super::refusal(PLACE, InstallRefusal::ConfigUnreadable)
            .path(&path)
            .caused_by(cause)
    })?;
    let old_sha256 = files::sha256_bytes(&live);
    if loaded.config_sha256 != format!("sha256:{old_sha256}") {
        return Err(super::refusal(PLACE, InstallRefusal::ConfigBaseChanged).path(&path));
    }
    let sha256 = files::sha256_bytes(&with_section(&live, &section)?);
    Ok(ConfigChange {
        section,
        old_sha256,
        sha256,
    })
}

/// Opens the placement's operation (`vision_place`), the caller holding the writer lock and the
/// Runtime stopped: its inputs (the live build, the provider, the vision root, `--from`, the
/// files it ignores, the configuration's SHA-256), no plan, no S0, no guards, one `vision_file`
/// step per file to place and the `post_check`. Since 0.12.205: between them the `vision_config`
/// step, when the section is written.
fn open<'h>(
    host: &'h dyn Host,
    initiator: Initiator,
    paths: &Paths,
    loaded: &Loaded,
    placing: &Placing<'_>,
) -> Result<Operation<'h>, Outcome> {
    let live = loaded.state.live.as_ref().map(|live| live.commit.clone());
    let checked = placing.checked;
    let vision_root = files::plain(&checked.vision_root);
    let mut inputs = json!({
        "commit": live,
        "config_sha256": loaded.config_sha256,
    });
    inputs[PROVIDER] = json!(checked.provider);
    inputs[VISION_ROOT] = json!(vision_root);
    inputs[FROM] = json!(files::plain(placing.from));
    inputs[IGNORED] = json!(placing.ignored);
    let opening = Opening {
        kind: OperationKind::VisionPlace,
        initiator: Some(initiator),
        one_way: false,
        inputs,
        plan_id: None,
        plan: None,
        acknowledged: Vec::new(),
        s0: None,
        previous: Previous { live, state: None },
    };
    Operation::open(host, paths, opening, |ms| {
        let mut steps = placing
            .wanted
            .iter()
            .map(|file| {
                let dst = files::join_relative(&checked.vision_root, &file.vision_root_path);
                let intent = FileIntent {
                    vision_root_path: file.vision_root_path.clone(),
                    source: files::plain(&files::join_relative(
                        placing.from,
                        &file.vision_root_path,
                    )),
                    dst: files::plain(&dst),
                    part: files::plain(&files::with_suffix(&dst, &format!(".new-{ms}.part"))),
                    old: files::plain(&files::with_suffix(&dst, &format!(".old-{ms}"))),
                    size: file.size,
                    sha256: file.sha256.clone(),
                    replaces: file.state != FileState::Missing.as_str(),
                    license: file.license,
                };
                (
                    StepKind::VisionFile,
                    intent.dst.clone(),
                    serde_json::to_value(&intent).unwrap_or(Value::Null),
                )
            })
            .collect::<Vec<PlannedStep>>();
        if let Some(config) = placing.config {
            let intent = ConfigIntent {
                section: config.section.clone(),
                part: format!("{CONFIG_FILE}.new-{ms}.part"),
                old: format!("{CONFIG_FILE}.prev-{ms}"),
                old_sha256: config.old_sha256.clone(),
                sha256: config.sha256.clone(),
            };
            steps.push((
                StepKind::VisionConfig,
                CONFIG_FILE.to_owned(),
                serde_json::to_value(&intent).unwrap_or(Value::Null),
            ));
        }
        let mut intent = Map::new();
        intent.insert(VISION_CHECK.to_owned(), Value::Bool(true));
        steps.push((
            StepKind::PostCheck,
            vision_root.clone(),
            Value::Object(intent),
        ));
        steps
    })
}

/// One `vision_file` step: the file placed, each half done only when it is missing, so a step
/// interrupted anywhere (a crash between the two renames included) is finished. A file in its
/// place that holds the pin is the step done (a resumed step); one that does not, or that cannot
/// be read, is replaced and kept as `<dst>.old-<ms>`. A part an earlier attempt left that is not
/// the file is kept aside as `.abandoned-<ms>` and written again from `--from`; the part and then
/// the placed file are checked against the pin (`vision_source_invalid` with its path otherwise,
/// which the operation's runner makes `install_operation_interrupted`).
pub(crate) fn file_step(operation: &mut Operation<'_>, n: usize) -> Result<StepEnd, Outcome> {
    let intent: FileIntent = operation.intent(n)?;
    let command = operation.journal().kind.location();
    operation.start(n)?;
    let host = operation.host();
    let dst = PathBuf::from(&intent.dst);
    let part = PathBuf::from(&intent.part);
    let old = PathBuf::from(&intent.old);
    // A file in its place that cannot be read is no verified file: it is replaced, and kept.
    let (in_place, _) = compare(&dst, intent.size, &intent.sha256);
    if in_place != FileState::Ok {
        if part.exists() && compare(&part, intent.size, &intent.sha256).0 != FileState::Ok {
            super::undo::set_aside(&part, ABANDONED, host.now_unix_ms())?;
        }
        if !part.exists() {
            copy_at_most(Path::new(&intent.source), &part, intent.size)?;
        }
        verified(command, &part, &intent)?;
        let operation_id = operation.id().to_owned();
        super::update::swap(command, &dst, &part, Some(old.clone()), || {
            host.between_renames(&operation_id, n)
        })?;
        verified(command, &dst, &intent)?;
    }
    let kept = if old.exists() {
        vec![files::plain(&old)]
    } else {
        Vec::new()
    };
    Ok(StepEnd::Done(Some(json!({
        "vision_root_path": intent.vision_root_path,
        "dst": intent.dst,
        "license": intent.license,
        "kept": kept,
    }))))
}

/// `undo` of one `vision_file` step: the placed file set aside as `.rolledback-<ms2>` when it
/// holds the pin, the kept `.old-<ms>` put back in its place, a part left behind set aside as
/// `.abandoned-<ms2>`. The paths it set aside.
pub(crate) fn reverse_file(step: &Step, ms2: u64) -> Result<Vec<String>, Outcome> {
    let intent: FileIntent =
        serde_json::from_value(step.intent.clone()).map_err(|error| files::json_failure(&error))?;
    let dst = PathBuf::from(&intent.dst);
    let old = PathBuf::from(&intent.old);
    let mut kept = Vec::new();
    if compare(&dst, intent.size, &intent.sha256).0 == FileState::Ok {
        kept.extend(super::undo::set_aside(&dst, ROLLED_BACK, ms2)?);
    }
    if old.exists() && !dst.exists() {
        files::rename(&old, &dst)?;
    }
    kept.extend(super::undo::set_aside(
        Path::new(&intent.part),
        ABANDONED,
        ms2,
    )?);
    Ok(kept)
}

/// Since 0.12.205: the three files of a `vision_config` step: the live configuration, the part and
/// the kept version from before. Every one this module makes, and the copy a reversal keeps, has the
/// access the live file had, so that none is open to more than that.
struct ConfigFiles {
    live: PathBuf,
    part: PathBuf,
    old: PathBuf,
}

impl ConfigFiles {
    fn of(paths: &Paths, intent: &ConfigIntent) -> Self {
        Self {
            live: paths.config(),
            part: paths.at(&intent.part),
            old: paths.at(&intent.old),
        }
    }

    /// The live file copied to `copy`, with its own access ([`files::write_like`]): it holds a salt.
    fn keep_live_as(&self, copy: &Path) -> Result<(), Outcome> {
        files::write_like(copy, &files::read_all(&self.live)?, &self.live)
    }

    /// Whether the live file is another hand's (neither version) and may name the files the operation
    /// placed: it was changed after the step put its version in place (the part went in and the
    /// version from before is kept), or it has a `vision` section whoever wrote it, or it cannot be
    /// read to say that it has none.
    fn taken_over(&self, intent: &ConfigIntent) -> bool {
        if file_is(&self.live, Some(&intent.sha256))
            || file_is(&self.live, Some(&intent.old_sha256))
        {
            return false;
        }
        let was_put_in = !self.part.exists() && self.old.exists();
        let names_none =
            files::read_json::<Value>(&self.live).is_ok_and(|live| without_section(&live));
        was_put_in || !names_none
    }
}

/// Since 0.12.205: what the `vision_config` step `n` ends with when the live configuration is neither
/// the version from before nor the operation's own: `config_base_changed` naming it. The operation
/// takes back what it did ([`take_back`]), unless that file may name what it placed
/// ([`ConfigFiles::taken_over`], [`left_to_a_person`]).
fn base_changed(
    operation: &mut Operation<'_>,
    n: usize,
    config: &ConfigFiles,
    intent: &ConfigIntent,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let refusal = super::refusal(command, InstallRefusal::ConfigBaseChanged).path(&config.live);
    if config.taken_over(intent) {
        return Ok(left_to_a_person(operation, refusal, Map::new()));
    }
    take_back(operation, n, Finding::of(refusal))
}

/// Since 0.12.205: `operation` as it is, unfinished, nothing of it taken back, for a person to settle
/// what `refusal` names: `members`, `taken_back` `false`, and `next` naming `op resume`, which looks
/// again.
fn left_to_a_person(
    operation: &Operation<'_>,
    refusal: Outcome,
    mut members: Map<String, Value>,
) -> StepEnd {
    members.insert(TAKEN_BACK.to_owned(), Value::Bool(false));
    members.insert(
        "next".to_owned(),
        json!({"resume": ["op", "resume", operation.id()]}),
    );
    StepEnd::Stays(refusal, members)
}

/// Since 0.12.205: the `vision_config` step (the module's description): the `vision` section
/// written into the configuration once the files are placed, each half done only when it is
/// missing. The live file is the version from before or the operation's own at every moment.
/// What the operation takes back for ([`take_back`]): a live file another hand changed
/// (`config_base_changed`), looked at again after check-config, which takes its time, and right before
/// the rename that replaces it, so that another hand's change is not written over; a check-config that
/// refuses the configuration with the section (`config_refused_by_target`) or does not answer
/// (`check_config_unanswered`). [`base_changed`] says when another hand's file is left, and the
/// operation with it, for a person.
pub(crate) fn config_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
) -> Result<StepEnd, Outcome> {
    let intent: ConfigIntent = operation.intent(n)?;
    let command = operation.journal().kind.location();
    if let Some(finding) = taken_back(operation, n)? {
        return take_back(operation, n, finding);
    }
    operation.start(n)?;
    let host = operation.host();
    let paths = operation.paths().clone();
    let config = ConfigFiles::of(&paths, &intent);
    let broken = |path: &Path| super::refusal(command, InstallRefusal::BuildInvalid).path(path);
    if !file_is(&config.live, Some(&intent.sha256)) {
        if !file_is(&config.live, Some(&intent.old_sha256)) {
            return base_changed(operation, n, &config, &intent);
        }
        if !file_is(&config.part, Some(&intent.sha256)) {
            super::undo::set_aside(&config.part, ABANDONED, host.now_unix_ms())?;
            let live = files::read_all(&config.live)?;
            let written = with_section(&live, &intent.section)?;
            files::write_like(&config.part, &written, &config.live)?;
            if !file_is(&config.part, Some(&intent.sha256)) {
                return Err(broken(&config.part));
            }
        }
        let refused = config_refusal(host, &paths, loaded, command, &config.part);
        if !file_is(&config.live, Some(&intent.old_sha256)) {
            return base_changed(operation, n, &config, &intent);
        }
        if let Some(refusal) = refused {
            return take_back(operation, n, Finding::of(refusal));
        }
        // The version from before is copied aside, never renamed: the live path keeps a whole file
        // until the one rename that replaces it.
        if !file_is(&config.old, Some(&intent.old_sha256)) {
            config.keep_live_as(&config.old)?;
            if !file_is(&config.old, Some(&intent.old_sha256)) {
                return Err(broken(&config.old));
            }
        }
        // A test stops the step here, the copy kept and the live file still the one from before.
        host.between_renames(operation.id(), n)?;
        if !file_is(&config.live, Some(&intent.old_sha256)) {
            return base_changed(operation, n, &config, &intent);
        }
        files::rename(&config.part, &config.live)?;
        if !file_is(&config.live, Some(&intent.sha256)) {
            return Err(broken(&config.live));
        }
    }
    Ok(StepEnd::Done(Some(json!({
        "path": files::plain(&config.live),
        "section": intent.section,
        "config_sha256": format!("sha256:{}", intent.sha256),
        "backup": files::plain(&config.old),
    }))))
}

/// Since 0.12.205: why the live build's check-config does not pass the configuration `part`
/// (`--install-root <root>`, within `install.child.check_config_timeout_ms`): its refusal, or that
/// it did not answer. `None` when it passes.
fn config_refusal(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    command: InstallLocation,
    part: &Path,
) -> Option<Outcome> {
    match programs::check_config(
        host,
        &paths.root.join(Half::Runtime.dir()),
        part,
        Some(&paths.root),
        Deadline::check_config(&loaded.settings),
    ) {
        Ok(checked) if checked.passed() => None,
        Ok(checked) => Some(
            super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                .path(part)
                .joined(CauseRelation::CausedBy, checked.received),
        ),
        Err(failure) => Some(failure.onto(super::refusal(
            command,
            InstallRefusal::CheckConfigUnanswered,
        ))),
    }
}

/// Since 0.12.205: what a step found for which the operation takes back what it did
/// ([`take_back`]): the refusal it ends with and the members of its answer.
struct Finding {
    refusal: Outcome,
    members: Map<String, Value>,
}

impl Finding {
    /// `refusal`, with nothing to add.
    fn of(refusal: Outcome) -> Self {
        Self {
            refusal,
            members: Map::new(),
        }
    }
}

/// Since 0.12.205: what step `n` had the operation take back for, as [`take_back`] recorded it
/// before it moved anything. `None` while it did not.
fn taken_back(operation: &Operation<'_>, n: usize) -> Result<Option<Finding>, Outcome> {
    let Some(record) = operation.journal().steps[n - 1]
        .evidence
        .as_ref()
        .and_then(|evidence| evidence.get(TAKEN_BACK))
    else {
        return Ok(None);
    };
    let refusal = serde_json::from_value::<Outcome>(record["refusal"].clone())
        .map_err(|error| files::json_failure(&error))?;
    let members = record["members"].as_object().cloned().unwrap_or_default();
    Ok(Some(Finding { refusal, members }))
}

/// Since 0.12.205: takes back, by itself, everything an operation that writes the `vision` section
/// did, for what its step `n` found (`finding`): each step started or done reversed from the last,
/// as `undo` reverses it, so that the configuration is the version from before again before the
/// placed files are set aside. The finding is recorded before anything is moved, and step `n` stays
/// started until the write that ends the operation: one stopped on the way goes on from there, and
/// never ends as done. The operation ends refused, its answer `taken_back` `true` with the paths it
/// set aside (`kept`); nothing is deleted, and nothing is left to undo. While the configuration
/// cannot be put back ([`refuse_reversal`], as `undo` is refused), nothing is recorded or moved: the
/// operation stays for a person, its answer saying why and, as the related link, what was found.
fn take_back(
    operation: &mut Operation<'_>,
    n: usize,
    finding: Finding,
) -> Result<StepEnd, Outcome> {
    let Finding {
        refusal,
        mut members,
    } = finding;
    let command = operation.journal().kind.location();
    if let Err(kept_from) = refuse_reversal(operation, command) {
        let kept_from = kept_from.joined(CauseRelation::Related, refusal);
        return Ok(left_to_a_person(operation, kept_from, members));
    }
    let record = json!({"refusal": refusal, "members": members});
    let mut evidence = Map::new();
    evidence.insert(TAKEN_BACK.to_owned(), record);
    operation.progress(n, Value::Object(evidence.clone()))?;
    let host = operation.host();
    let ms = operation.ms();
    let steps = operation.journal().steps.clone();
    let previous = operation.journal().previous.clone();
    let mut own = Vec::new();
    for step in super::undo::reversed_steps(&steps) {
        let aside = super::undo::reverse_step(operation, step, &previous, ms)?;
        if step.n == n {
            own = aside;
            continue;
        }
        let mut undone = Map::new();
        undone.insert(KEPT.to_owned(), json!(aside));
        operation.undone(step.n, Some(Value::Object(undone)))?;
        host.after_undone(operation.id(), step.n)?;
    }
    evidence.insert(KEPT.to_owned(), json!(own));
    operation.undone_with_end(n, Value::Object(evidence));
    // Of every step, the ones an earlier run of this took back among them.
    let kept = operation
        .journal()
        .steps
        .iter()
        .rev()
        .filter(|step| step.state == StepState::Undone)
        .filter_map(|step| step.evidence.as_ref()?.get(KEPT)?.as_array())
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    members.insert(TAKEN_BACK.to_owned(), Value::Bool(true));
    members.insert(KEPT.to_owned(), Value::Array(kept));
    Ok(StepEnd::Ends(refusal, members))
}

/// Since 0.12.205: `undo` of a `vision_config` step: while the live configuration is the
/// operation's own version, a copy of it kept as `actingd.config.json.rolledback-<ms2>` and the
/// version from before renamed over it in one replacing rename; a live file that is not the
/// operation's is left as it is. A part left behind is set aside as `.abandoned-<ms2>`. The paths
/// it kept.
pub(crate) fn reverse_config(
    operation: &Operation<'_>,
    step: &Step,
    ms2: u64,
) -> Result<Vec<String>, Outcome> {
    let intent: ConfigIntent = operation.intent(step.n)?;
    let config = ConfigFiles::of(operation.paths(), &intent);
    let mut kept = Vec::new();
    if file_is(&config.live, Some(&intent.sha256)) {
        if !file_is(&config.old, Some(&intent.old_sha256)) {
            let command = operation.journal().kind.location();
            return Err(super::refusal(command, InstallRefusal::BuildInvalid).path(&config.old));
        }
        let mut ms = ms2;
        let aside = loop {
            let aside = files::with_suffix(&config.live, &format!(".{ROLLED_BACK}-{ms}"));
            // One an interrupted reversal copied whole is that copy.
            if file_is(&aside, Some(&intent.sha256)) {
                break aside;
            }
            if !aside.exists() {
                config.keep_live_as(&aside)?;
                break aside;
            }
            ms += 1;
        };
        kept.push(files::plain(&aside));
        files::rename(&config.old, &config.live)?;
    }
    kept.extend(super::undo::set_aside(&config.part, ABANDONED, ms2)?);
    Ok(kept)
}

/// Since 0.12.205: the `undo` of a `vision_place` `operation` that wrote the `vision` section is
/// refused before anything is moved while the configuration cannot be put back
/// ([`refuse_reversal`]).
pub(crate) fn refuse_undo(operation: &Operation<'_>) -> Result<(), Outcome> {
    refuse_reversal(operation, InstallLocation::Undo)
}

/// Since 0.12.205: the refusal of `command` to reverse the steps of `operation` while the
/// configuration its `vision_config` step began on cannot be put back: another hand's is there, which
/// may name the files that would be set aside (`config_base_changed` naming it;
/// [`ConfigFiles::taken_over`]), or the version from before is no longer kept (`build_invalid` naming
/// the copy).
fn refuse_reversal(operation: &Operation<'_>, command: InstallLocation) -> Result<(), Outcome> {
    for step in super::undo::reversed_steps(&operation.journal().steps) {
        if step.kind != StepKind::VisionConfig {
            continue;
        }
        let intent: ConfigIntent = operation.intent(step.n)?;
        let config = ConfigFiles::of(operation.paths(), &intent);
        if config.taken_over(&intent) {
            return Err(
                super::refusal(command, InstallRefusal::ConfigBaseChanged).path(&config.live)
            );
        }
        if file_is(&config.live, Some(&intent.sha256))
            && !file_is(&config.old, Some(&intent.old_sha256))
        {
            return Err(super::refusal(command, InstallRefusal::BuildInvalid).path(&config.old));
        }
    }
    Ok(())
}

/// Whether a `post_check` step's intent is a placement's of vision files.
pub(crate) fn is_vision_check(intent: &Value) -> bool {
    intent.get(VISION_CHECK).and_then(Value::as_bool) == Some(true)
}

/// The check after the placement: the live build's `actingd vision check` again, one row
/// `vision_check` that passes when every manifest file is `ok`, every manifest model's identity
/// matches and the vision root is the one the operation placed into. A row that fails (or a check
/// that gives no usable report) ends the command `post_check_failed`, the step closed with what it
/// read in the write that ends the operation, the files placed, and `next` naming `undo`. Since
/// 0.12.205: an operation that wrote the `vision` section takes everything back instead
/// ([`take_back`]), the answer's `checks` saying what the check read.
pub(crate) fn check_step(operation: &mut Operation<'_>, n: usize) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    if let Some(finding) = taken_back(operation, n)? {
        return take_back(operation, n, finding);
    }
    let expected = operation
        .journal()
        .inputs
        .get(VISION_ROOT)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    operation.start(n)?;
    let paths = operation.paths().clone();
    let row = match check(operation.host(), &paths, command) {
        Ok(checked) => judged(&checked, &expected),
        Err(refused) => json!({
            "id": CHECK_ROW,
            "result": "fail",
            "values": {"failure": cli_line::warning(&refused)},
        }),
    };
    let failed = if row["result"] == "pass" {
        Vec::new()
    } else {
        vec![CHECK_ROW]
    };
    let evidence = json!({"vision_root": expected, "checks": [row], "failed": failed});
    if failed.is_empty() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    let refusal = super::refusal(command, InstallRefusal::PostCheckFailed).count(failed.len());
    let mut members = Map::new();
    members.insert("checks".to_owned(), evidence.clone());
    if config_written(operation.journal()).is_some() {
        return take_back(operation, n, Finding { refusal, members });
    }
    operation.close_with_end(n, evidence);
    members.insert("next".to_owned(), undo_next(&paths, operation.id()));
    Ok(StepEnd::Ends(refusal, members))
}

/// Since 0.12.205: the `vision_config` step of a placement that writes the section.
fn config_written(journal: &Journal) -> Option<&Step> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::VisionConfig)
}

/// The post-check's row from actingd's report: the files that are not `ok`, the models whose
/// identity does not match, and the vision root against `expected`.
fn judged(checked: &Checked, expected: &str) -> Value {
    let not_ok = checked
        .files
        .iter()
        .filter(|file| file.state != FileState::Ok.as_str())
        .map(|file| json!({"vision_root_path": file.vision_root_path, "state": file.state}))
        .collect::<Vec<_>>();
    let unmatched = checked
        .models
        .iter()
        .filter(|model| model["identity_matches"] != true)
        .map(|model| model["model_ref"].clone())
        .collect::<Vec<_>>();
    let vision_root = files::plain(&checked.vision_root);
    let result = if not_ok.is_empty() && unmatched.is_empty() && vision_root == expected {
        "pass"
    } else {
        "fail"
    };
    json!({
        "id": CHECK_ROW,
        "result": result,
        "values": {
            "provider": checked.provider,
            "vision_root": vision_root,
            "files": checked.files.len(),
            "not_ok": not_ok,
            "models_unmatched": unmatched,
        },
    })
}

/// The answer of a `vision_place` operation whose steps all ran: the provider, the vision root,
/// `--from`, the files it ignored, each file placed (its step's evidence), the post-check, and
/// `next` naming its `undo`; `install_command_done` with the operation's id. Since 0.12.205: and
/// `config`, the section written, the configuration's SHA-256 with it and the copy of the version
/// from before (`backup`), when the operation wrote one.
pub(crate) fn finished(journal: &Journal, paths: &Paths) -> Finished {
    let mut members = Map::new();
    for name in [PROVIDER, VISION_ROOT, FROM, IGNORED] {
        members.insert(
            name.to_owned(),
            journal.inputs.get(name).cloned().unwrap_or(Value::Null),
        );
    }
    members.insert(
        "placed".to_owned(),
        Value::Array(
            journal
                .steps
                .iter()
                .filter(|step| step.kind == StepKind::VisionFile)
                .filter_map(|step| step.evidence.clone())
                .collect(),
        ),
    );
    members.insert(
        "checks".to_owned(),
        journal
            .steps
            .iter()
            .find(|step| step.kind == StepKind::PostCheck)
            .and_then(|step| step.evidence.clone())
            .unwrap_or(Value::Null),
    );
    if let Some(step) = config_written(journal) {
        members.insert(
            "config".to_owned(),
            step.evidence.clone().unwrap_or(Value::Null),
        );
    }
    members.insert("next".to_owned(), undo_next(paths, &journal.operation_id));
    Finished {
        members,
        outcome: super::done(journal.kind.location())
            .install_operation_id(journal.operation_id.clone())
            .installation_changed(true),
    }
}
