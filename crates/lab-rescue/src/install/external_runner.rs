// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E2 (`contracts/install-cli.md`, "The external runners of a configuration";
//! `contracts/runtime-config.md`, "External runners"): the rescue rows `external-runner` and
//! `external-runner check [<runner>]`, read only, whether or not a Runtime runs.
//!
//! - **Which configuration.** The root's own file as it is now, or, with `--config <file>`, a
//!   candidate that is not swapped in (as `devices bind --config`): then no root is needed and no
//!   Runtime is asked ([`against_candidate`]). The section is read as a start reads it
//!   (`ExternalRunners::parse`); a file that cannot be read or whose section a start would refuse is
//!   `config_unreadable` with that refusal as its cause. A file that registers no runner answers an
//!   empty list.
//! - **`in_effect`** ([`ConfigInEffect`]): whether that file is the one the running Runtime uses,
//!   its SHA-256 against the `config_sha256` of `config.selection`; a word for each case, never
//!   left out.
//! - **The list** adds, from a running Runtime, the newest run each runner took part in
//!   (`super::runtime::ExternalRunsSeen`, a bounded read of its newest runs).
//! - **The check** is the module's own: it reads each program and file by the code the host's
//!   recheck runs before each start of a program (`ExternalRunner::failing_files`) and lists every
//!   file with its state, not only the first that does not pass.
//!
//! What the Runtime could not be asked is a warning of the answer (`warnings`), never its refusal.
//!
//! External runners L1 (`contracts/runtime-config.md`, *One copy, one application*): a row of the list
//! says what packages name the runner by, the program's own folder and the application it is attached
//! to ([`attachment`]); `instances` says it from the applications' side, each one the file configures
//! with the runners it may use, none among them; and the newest run of a runner is one of its kind on
//! its own application (`super::runtime::RunsOf`).
//!
//! External runners E3: a runner whose entry writes `label` or `describe` shows them ([`shown`]):
//! the name a person gave it, and the program's own name and version, read now from the file
//! `describe` names; what cannot be read is said there and is no mistake. The rows that change an
//! entry are `super::runner_edit`'s, which reads the section through this module.

use super::files;
use super::runtime::{ExternalRunsSeen, RunsOf};
use crate::cli_line::{self, Exit};
use crate::codes::{ConfigInEffect, InstallLocation, InstallRefusal};
use crate::rescue::Context;
use actingcommand_contract::InstanceId;
use actingcommand_contract::outcome::{CauseRelation, Detail, FileState, Outcome};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::{
    EXTERNAL_RUNNERS, ExternalRunner, ExternalRunners, RunnerRefusal,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The two rows.
pub(crate) const LIST_ROW: &str = "external-runner";
pub(crate) const CHECK_ROW: &str = "external-runner check";
/// The rows' parameter that names a candidate configuration.
pub(crate) const CONFIG: &str = "config";
/// The check's parameter that names one runner.
const RUNNER: &str = "runner";
/// External runners E3: the longest name or version shown of a program, in bytes.
const MAX_SHOWN_BYTES: usize = 256;
/// How far back the newest run of each runner is looked for: a week.
const RUNS_WINDOW_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

/// A configuration file as it is now, and the external runners it registers.
struct Registered {
    path: PathBuf,
    /// `sha256:<hex>`, as `config.selection` spells it.
    sha256: String,
    runners: ExternalRunners,
    /// External runners L1: the applications it configures.
    applications: Vec<Application>,
}

impl Registered {
    /// The file at `path`, for the row `operation`.
    fn read(path: &Path, operation: InstallLocation) -> Result<Self, Outcome> {
        let refused = |cause: Outcome| {
            super::refusal(operation, InstallRefusal::ConfigUnreadable)
                .path(path)
                .caused_by(cause)
        };
        let bytes = files::read_all(path).map_err(refused)?;
        let (document, runners) = decode(path, &bytes, operation)?;
        Ok(Self {
            path: path.to_path_buf(),
            sha256: format!("sha256:{}", files::sha256_bytes(&bytes)),
            runners,
            applications: applications(&document),
        })
    }

    /// External runners L1: whose newest runs the list asks for, by the runner's identifier: those of
    /// its kind on its own application; of one attached to none, on any. A runner whose application
    /// has no id in the file is not asked for: nothing would tell its runs from another's.
    fn runs_asked(&self) -> BTreeMap<String, RunsOf> {
        self.runners
            .runners()
            .iter()
            .filter_map(|runner| {
                let instance_id = match runner.instance.as_deref() {
                    None => None,
                    Some(alias) => Some(
                        self.applications
                            .iter()
                            .find(|application| application.alias == alias)?
                            .instance_id?,
                    ),
                };
                let kind = runner.kind.clone();
                Some((runner.id.clone(), RunsOf { kind, instance_id }))
            })
            .collect()
    }

    /// External runners L1: the list from the applications' side: a row `{instance, runners}` for each
    /// one the file configures, in its order, `runners` each `{runner, kind}` it may use, in
    /// identifier order, none for an application nothing is attached to.
    fn by_application(&self) -> Value {
        self.applications
            .iter()
            .map(|application| {
                let runners = self
                    .runners
                    .attached_to(&application.alias)
                    .map(|runner| json!({"runner": runner.id, "kind": runner.kind}))
                    .collect::<Vec<_>>();
                json!({"instance": application.alias, "runners": runners})
            })
            .collect()
    }

    /// The members both rows answer: the file, its hash and whether it is in effect.
    fn members(&self, in_effect: ConfigInEffect) -> Map<String, Value> {
        let mut members = Map::new();
        members.insert(
            CONFIG.to_owned(),
            file_member(&self.path, &self.sha256, in_effect),
        );
        members
    }
}

/// An answer's member `config`: the file at `path`, its hash and whether it is in effect.
pub(crate) fn file_member(path: &Path, sha256: &str, in_effect: ConfigInEffect) -> Value {
    json!({
        "path": files::plain(path),
        "sha256": sha256,
        "in_effect": in_effect.as_str(),
    })
}

/// The configuration `bytes` of the file at `path`, decoded, and the external runners it registers,
/// for the row `operation`: `config_unreadable` naming the file for one a start would refuse there.
pub(crate) fn decode(
    path: &Path,
    bytes: &[u8],
    operation: InstallLocation,
) -> Result<(Value, ExternalRunners), Outcome> {
    let document = serde_json::from_slice::<Value>(files::without_bom(bytes)).map_err(|error| {
        super::refusal(operation, InstallRefusal::ConfigUnreadable)
            .path(path)
            .caused_by(files::json_failure(&error))
    })?;
    let runners = sections(&document, path, operation)?;
    Ok((document, runners))
}

/// The external runners `document`, the configuration at `path`, registers, as a start reads them.
pub(crate) fn sections(
    document: &Value,
    path: &Path,
    operation: InstallLocation,
) -> Result<ExternalRunners, Outcome> {
    match document.get(EXTERNAL_RUNNERS) {
        None | Some(Value::Null) => Ok(ExternalRunners::default()),
        Some(section) => ExternalRunners::parse(section).map_err(|failure| {
            super::refusal(operation, InstallRefusal::ConfigUnreadable)
                .path(path)
                .caused_by(failure.outcome())
                .config_key(EXTERNAL_RUNNERS)
        }),
    }
}

/// External runners L1: one application a configuration names: its alias, and its id when the entry
/// has one.
pub(crate) struct Application {
    pub(crate) alias: String,
    instance_id: Option<InstanceId>,
}

/// External runners L1: the applications `document`, a configuration, names in `instances`, in the
/// file's order; none for one without that list.
pub(crate) fn applications(document: &Value) -> Vec<Application> {
    document
        .get(super::instance_add::INSTANCES_KEY)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Application {
                alias: entry.get("alias")?.as_str()?.to_owned(),
                instance_id: entry
                    .get("instance_id")
                    .and_then(|id| serde_json::from_value(id.clone()).ok()),
            })
        })
        .collect()
}

/// External runners L1: the identifiers of the runners `document`, a configuration, attaches to the
/// application `alias`, in the file's order, by what their entries write alone.
pub(crate) fn attached_to(document: &Value, alias: &str) -> Vec<String> {
    document
        .get(EXTERNAL_RUNNERS)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(id, entry)| {
            actingcommand_contract::external_runner_id_valid(id)
                && entry.get("instance").and_then(Value::as_str) == Some(alias)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// External runners L1: what an answer says of where `runner` belongs: `kind`, what a package's
/// external step names; `home`, the program's own folder; and `instance`, the application it is
/// attached to, the last two `null` for an entry that names none.
pub(crate) fn attachment(runner: &ExternalRunner) -> Map<String, Value> {
    cli_line::members(
        json!({
            "kind": runner.kind,
            "home": runner.home.as_ref().map(|home| home.to_string_lossy()),
            "instance": runner.instance,
        }),
        "attachment",
    )
}

/// External runners E3: what an answer shows a person of `runner`, each only when its entry writes
/// it: `label`, and `describe` `{file, name, version, read}` with the two texts its pointers lead to
/// in the file as it is now (`null` for one that leads to no text or number to show), `read` whether
/// both were found, and the reader's failure as `cause` for a file that does not read as JSON.
pub(crate) fn shown(runner: &ExternalRunner) -> Map<String, Value> {
    let mut shown = Map::new();
    if let Some(label) = &runner.label {
        shown.insert("label".to_owned(), json!(label));
    }
    if let Some(describe) = &runner.describe {
        let read = files::read_json::<Value>(&describe.file);
        let at = |pointer: &str| text_at(read.as_ref().ok()?, pointer);
        let (name, version) = (at(&describe.name), at(&describe.version));
        let mut row = json!({
            "file": describe.file.to_string_lossy(),
            "name": name,
            "version": version,
            "read": name.is_some() && version.is_some(),
        });
        if let Err(cause) = &read {
            let detail = cli_line::detail().unwrap_or(Detail::Full);
            row["cause"] = cli_line::outcome_value(cause, detail);
        }
        shown.insert("describe".to_owned(), row);
    }
    shown
}

/// The text or the number `pointer` leads to in `document`, as it is shown: at most
/// [`MAX_SHOWN_BYTES`] bytes of one line; `None` for one that leads to nothing to show.
pub(crate) fn text_at(document: &Value, pointer: &str) -> Option<String> {
    let text = match document.pointer(pointer)? {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    let shows =
        !text.is_empty() && text.len() <= MAX_SHOWN_BYTES && !text.chars().any(char::is_control);
    shows.then_some(text)
}

/// The row `name` against the candidate configuration `file`: no root and no Runtime is read.
pub(crate) fn against_candidate(name: &str, params: Params<'_>, file: &Path) -> Exit {
    if name == CHECK_ROW {
        return answered(check(file, None, params));
    }
    answered(list(file, None))
}

/// `external-runner` on the root's configuration.
pub(crate) fn list_row(context: &Context<'_>) -> Exit {
    answered(list(&context.location.config, Some(context)))
}

/// `external-runner check [<runner>]` on the root's configuration.
pub(crate) fn check_row(context: &Context<'_>, params: Params<'_>) -> Exit {
    answered(check(&context.location.config, Some(context), params))
}

fn answered(answer: Result<Exit, Outcome>) -> Exit {
    answer.unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// What the Runtime of a root says of the configuration it uses, beside a file.
pub(crate) struct InEffect {
    /// Whether that file is the one it uses.
    pub(crate) file: ConfigInEffect,
    /// Whether a Runtime answered.
    answers: bool,
    /// External runners E3: the section `external_runners` it uses, an empty one when its
    /// configuration has none; `None` when that configuration was not read.
    pub(crate) section: Option<Value>,
}

/// Whether the file whose hash is `sha256` is the one the Runtime of `context`'s root uses, whether
/// that Runtime answered, and the external runners it uses; what could not be read goes to
/// `warnings`. Without a context nothing is asked.
pub(crate) fn read_in_effect(
    context: Option<&Context<'_>>,
    sha256: &str,
    warnings: &mut Vec<Outcome>,
) -> InEffect {
    let unread = |file: ConfigInEffect, answers: bool| InEffect {
        file,
        answers,
        section: None,
    };
    let Some(context) = context else {
        return unread(ConfigInEffect::NotApplicable, false);
    };
    let (runtime, location) = (context.host.runtime(), context.location);
    match runtime.status(&location.state_root) {
        Ok(None) => return unread(ConfigInEffect::RuntimeStopped, false),
        Ok(Some(_)) => {}
        Err(cause) => {
            warnings.push(cause);
            return unread(ConfigInEffect::Unknown, false);
        }
    }
    match runtime.config(&location.state_root, &location.root) {
        Ok(seen) => InEffect {
            file: match seen.selection {
                Some(selection) if selection == sha256 => ConfigInEffect::Yes,
                Some(_) => ConfigInEffect::No,
                None => ConfigInEffect::Unknown,
            },
            answers: true,
            section: Some(seen.external_runners.unwrap_or_else(|| json!({}))),
        },
        Err(cause) => {
            warnings.push(cause);
            unread(ConfigInEffect::Unknown, true)
        }
    }
}

/// `answer` with `warnings` as its member of that name, when there is one.
pub(crate) fn with_warnings(answer: &mut Map<String, Value>, warnings: &[Outcome]) {
    if !warnings.is_empty() {
        answer.insert(
            "warnings".to_owned(),
            warnings.iter().map(cli_line::warning).collect(),
        );
    }
}

/// `external-runner`: a row for each runner the file registers, in identifier order.
fn list(file: &Path, context: Option<&Context<'_>>) -> Result<Exit, Outcome> {
    const LIST: InstallLocation = InstallLocation::ExternalRunner;
    let registered = Registered::read(file, LIST)?;
    let mut warnings = Vec::new();
    let seen = read_in_effect(context, &registered.sha256, &mut warnings);
    let in_effect = seen.file;
    let runners = registered.runners.runners();
    // The newest runs are asked only of a Runtime that answered, and only for a registered runner.
    let asked = context.filter(|_| seen.answers && !runners.is_empty());
    let runs = asked.and_then(|context| {
        let since = context.host.now_unix_ms().saturating_sub(RUNS_WINDOW_MS);
        context
            .host
            .runtime()
            .external_runs(
                &context.location.state_root,
                &registered.runs_asked(),
                since,
            )
            .map_err(|unread| warnings.push(unread))
            .ok()
    });
    let rows = runners
        .iter()
        .map(|runner| listed(runner, in_effect, runs.as_ref()))
        .collect::<Vec<_>>();
    let mut members = registered.members(in_effect);
    members.insert("runners".to_owned(), Value::Array(rows));
    members.insert("instances".to_owned(), registered.by_application());
    members.insert(
        "runs".to_owned(),
        runs.as_ref().map_or(Value::Null, |runs| {
            json!({
                "since_unix_ms": runs.since_unix_ms,
                "examined": runs.examined,
                "complete": runs.complete,
            })
        }),
    );
    with_warnings(&mut members, &warnings);
    Ok(cli_line::success(
        members,
        &super::done(LIST).path(&registered.path),
    ))
}

/// One runner of the list.
fn listed(
    runner: &ExternalRunner,
    in_effect: ConfigInEffect,
    runs: Option<&ExternalRunsSeen>,
) -> Value {
    let mut row = json!({
        "runner": runner.id,
        "in_effect": in_effect.as_str(),
        "program": runner.program.path.to_string_lossy(),
        "program_sha256_written": runner.program.sha256.is_some(),
        "device_access": runner.device_access.as_str(),
        "max_ms": runner.max_ms,
        "files": runner.files.len(),
        "files_sha256_written": runner
            .files
            .iter()
            .filter(|file| file.sha256.is_some())
            .count(),
        "last_run": runs.and_then(|runs| runs.latest.get(&runner.id)),
    });
    // External runners L1: where it belongs. External runners E3: what the entry writes for a person.
    for (name, value) in attachment(runner).into_iter().chain(shown(runner)) {
        row[name.as_str()] = value;
    }
    row
}

/// `external-runner check [<runner>]`: every file of every runner, or of the one named, with its
/// state now.
fn check(file: &Path, context: Option<&Context<'_>>, params: Params<'_>) -> Result<Exit, Outcome> {
    const CHECK: InstallLocation = InstallLocation::ExternalRunnerCheck;
    let registered = Registered::read(file, CHECK)?;
    let runners = match params.get(RUNNER).and_then(Value::as_str) {
        None => registered.runners.runners().iter().collect::<Vec<_>>(),
        Some(id) => vec![
            registered
                .runners
                .get(id)
                .ok_or_else(|| not_registered(CHECK, &registered.path, id))?,
        ],
    };
    let mut warnings = Vec::new();
    let in_effect = read_in_effect(context, &registered.sha256, &mut warnings).file;
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let mut failed = Vec::new();
    let rows = runners
        .iter()
        .map(|runner| {
            let failing = runner.failing_files();
            let row = checked(runner, &failing, in_effect, detail);
            failed.extend(failing.first().map(RunnerRefusal::unavailable_warning));
            row
        })
        .collect::<Vec<_>>();
    let mut members = registered.members(in_effect);
    members.insert("ok".to_owned(), Value::Bool(failed.is_empty()));
    members.insert("runners".to_owned(), Value::Array(rows));
    with_warnings(&mut members, &warnings);
    // The top is the first runner a start of its program would be refused for, as a warning, every
    // other one its note; `install_command_done` when every file passes.
    let mut failed = failed.into_iter();
    let outcome = match failed.next() {
        None => super::done(CHECK).path(&registered.path),
        Some(first) => failed.fold(first.operation(CHECK), |top, other| {
            top.link(CauseRelation::Note, other)
        }),
    };
    Ok(cli_line::success(members, &outcome))
}

/// One runner of the check, with every one of its files: `file` its place (0 the program, n the
/// n-th entry of `files`), its path, whether the configuration writes its SHA-256 (one without it
/// is only found there, never compared) and its state; the operating system's failure behind one
/// that cannot be read as `cause`.
fn checked(
    runner: &ExternalRunner,
    failing: &[RunnerRefusal],
    in_effect: ConfigInEffect,
    detail: Detail,
) -> Value {
    let failing = failing
        .iter()
        .filter_map(|refusal| Some((refusal.file_index()?, refusal)))
        .collect::<BTreeMap<_, _>>();
    let files = std::iter::once(&runner.program)
        .chain(&runner.files)
        .enumerate()
        .map(|(index, file)| {
            let refusal = failing.get(&index);
            let state = refusal
                .and_then(|refusal| refusal.file_state())
                .unwrap_or(FileState::Ok);
            let mut row = json!({
                "file": index,
                "path": file.path.to_string_lossy(),
                "sha256_written": file.sha256.is_some(),
                "state": state.as_str(),
            });
            if let Some(refusal) = refusal {
                let outcome = refusal.outcome();
                if let Some(cause) = outcome.causes().first() {
                    row["cause"] = cli_line::outcome_value(cause.outcome(), detail);
                }
            }
            row
        })
        .collect::<Vec<_>>();
    json!({
        "runner": runner.id,
        "in_effect": in_effect.as_str(),
        "ok": failing.is_empty(),
        "files": files,
    })
}

/// `runner_not_registered` of the row `operation`: the file at `path` registers no runner named `id`
/// (named only when it is of an identifier's form, the one a value of its key takes).
pub(crate) fn not_registered(operation: InstallLocation, path: &Path, id: &str) -> Outcome {
    let refused = super::refusal(operation, InstallRefusal::RunnerNotRegistered).path(path);
    if actingcommand_contract::external_runner_id_valid(id) {
        refused.external_runner(id)
    } else {
        refused
    }
}
