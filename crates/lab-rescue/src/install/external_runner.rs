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
//! - **`in_effect`** ([`InEffect`]): whether that file is the one the running Runtime uses, its
//!   SHA-256 against the `config_sha256` of `config.selection`; a word for each case, never left
//!   out.
//! - **The list** adds, from a running Runtime, the newest run each runner took part in
//!   (`super::runtime::ExternalRunsSeen`, a bounded read of its newest runs).
//! - **The check** is the module's own: it reads each program and file by the code the host's
//!   recheck runs before each start of a program (`ExternalRunner::failing_files`) and lists every
//!   file with its state, not only the first that does not pass.
//!
//! What the Runtime could not be asked is a warning of the answer (`warnings`), never its refusal.

use super::files;
use super::runtime::ExternalRunsSeen;
use crate::cli_line::{self, Exit};
use crate::codes::{InstallLocation, InstallRefusal};
use crate::rescue::Context;
use actingcommand_contract::outcome::{CauseRelation, Detail, FileState, Outcome};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::{
    EXTERNAL_RUNNERS, ExternalRunner, ExternalRunners, RunnerRefusal,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The two rows.
pub(crate) const LIST_ROW: &str = "external-runner";
pub(crate) const CHECK_ROW: &str = "external-runner check";
/// The rows' parameter that names a candidate configuration.
pub(crate) const CONFIG: &str = "config";
/// The check's parameter that names one runner.
const RUNNER: &str = "runner";
/// How far back the newest run of each runner is looked for: a week.
const RUNS_WINDOW_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

/// Whether the file read is the configuration the running Runtime uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InEffect {
    /// The running Runtime uses this file as it is now.
    Yes,
    /// The running Runtime uses another file, or this one as it was before a change.
    No,
    /// No Runtime runs; its next start reads the root's file.
    RuntimeStopped,
    /// A Runtime runs and what it uses could not be read (the answer's `warnings` say why), or it
    /// records none.
    Unknown,
    /// The file is a candidate named by `--config`; no Runtime was asked.
    NotApplicable,
}

impl InEffect {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::RuntimeStopped => "runtime_stopped",
            Self::Unknown => "unknown",
            Self::NotApplicable => "not_applicable",
        }
    }
}

/// A configuration file as it is now, and the external runners it registers.
struct Registered {
    path: PathBuf,
    /// `sha256:<hex>`, as `config.selection` spells it.
    sha256: String,
    runners: ExternalRunners,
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
        let document = serde_json::from_slice::<Value>(files::without_bom(&bytes))
            .map_err(|error| refused(files::json_failure(&error)))?;
        let runners = match document.get(EXTERNAL_RUNNERS) {
            None | Some(Value::Null) => ExternalRunners::default(),
            Some(section) => ExternalRunners::parse(section)
                .map_err(|failure| refused(failure.outcome()).config_key(EXTERNAL_RUNNERS))?,
        };
        Ok(Self {
            path: path.to_path_buf(),
            sha256: format!("sha256:{}", files::sha256_bytes(&bytes)),
            runners,
        })
    }

    /// The members both rows answer: the file, its hash and whether it is in effect.
    fn members(&self, in_effect: InEffect) -> Map<String, Value> {
        let mut members = Map::new();
        members.insert(
            CONFIG.to_owned(),
            json!({
                "path": files::plain(&self.path),
                "sha256": self.sha256,
                "in_effect": in_effect.as_str(),
            }),
        );
        members
    }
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

/// Whether the file whose hash is `sha256` is the one the Runtime of `context`'s root uses, and
/// whether that Runtime answered; what could not be read goes to `warnings`. Without a context
/// nothing is asked.
fn read_in_effect(
    context: Option<&Context<'_>>,
    sha256: &str,
    warnings: &mut Vec<Outcome>,
) -> (InEffect, bool) {
    let Some(context) = context else {
        return (InEffect::NotApplicable, false);
    };
    let (runtime, location) = (context.host.runtime(), context.location);
    match runtime.status(&location.state_root) {
        Ok(None) => return (InEffect::RuntimeStopped, false),
        Ok(Some(_)) => {}
        Err(unread) => {
            warnings.push(unread);
            return (InEffect::Unknown, false);
        }
    }
    let in_effect = match runtime.config(&location.state_root, &location.root) {
        Ok(seen) => match seen.selection {
            Some(selection) if selection == sha256 => InEffect::Yes,
            Some(_) => InEffect::No,
            None => InEffect::Unknown,
        },
        Err(unread) => {
            warnings.push(unread);
            InEffect::Unknown
        }
    };
    (in_effect, true)
}

/// `answer` with `warnings` as its member of that name, when there is one.
fn with_warnings(answer: &mut Map<String, Value>, warnings: &[Outcome]) {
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
    let (in_effect, answers) = read_in_effect(context, &registered.sha256, &mut warnings);
    let runners = registered.runners.runners();
    // The newest runs are asked only of a Runtime that answered, and only for a registered runner.
    let asked = context.filter(|_| answers && !runners.is_empty());
    let runs = asked.and_then(|context| {
        let ids = runners
            .iter()
            .map(|runner| runner.id.clone())
            .collect::<BTreeSet<_>>();
        let since = context.host.now_unix_ms().saturating_sub(RUNS_WINDOW_MS);
        context
            .host
            .runtime()
            .external_runs(&context.location.state_root, &ids, since)
            .map_err(|unread| warnings.push(unread))
            .ok()
    });
    let rows = runners
        .iter()
        .map(|runner| listed(runner, in_effect, runs.as_ref()))
        .collect::<Vec<_>>();
    let mut members = registered.members(in_effect);
    members.insert("runners".to_owned(), Value::Array(rows));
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
fn listed(runner: &ExternalRunner, in_effect: InEffect, runs: Option<&ExternalRunsSeen>) -> Value {
    json!({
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
    })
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
                .ok_or_else(|| not_registered(&registered, id))?,
        ],
    };
    let mut warnings = Vec::new();
    let (in_effect, _) = read_in_effect(context, &registered.sha256, &mut warnings);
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
    in_effect: InEffect,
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

/// `runner_not_registered`: the file registers no runner named `id` (named only when it is of an
/// identifier's form, the one a value of its key takes).
fn not_registered(registered: &Registered, id: &str) -> Outcome {
    let refused = super::refusal(
        InstallLocation::ExternalRunnerCheck,
        InstallRefusal::RunnerNotRegistered,
    )
    .path(&registered.path);
    if actingcommand_contract::external_runner_id_valid(id) {
        refused.external_runner(id)
    } else {
        refused
    }
}
