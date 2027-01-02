// SPDX-License-Identifier: AGPL-3.0-only

//! The installer's post-start checks (Workflow #421 INST-2; #421 deploy design §4): each
//! `{id, result: pass | fail | not_evaluated, fail_class, values}`, judged against S0, the
//! configuration and the install state, never against per-release expectations. The Runtime's
//! own report of its start (`StartReport`) is read when the started build knows it; a build
//! that does not (a rollback target before INST-2) is checked from its status, its
//! configuration facts and its start log's `OUTCOME actingd:` lines, and what they cannot show
//! is `not_evaluated`. A failed fail-class check is what an automatic rollback acts on;
//! `not_evaluated` never is. Fix round 1 (review S2 H2): a Runtime that is gone at check time
//! fails `ready` (the owner the start made ready must still answer), and a `StartReport` read
//! that fails for any other reason than an older build fails the fail-class checks it feeds;
//! (review S2 H1) `config` is judged against the file as it was when the operation began, so an
//! edit after the adopt is no failure. Workflow #454 (register §1.348): `no_seeding` also passes
//! the seeding of a start whose S0 Runtime was in its root's first epoch (it wrote no seeding
//! marker, so this start seeds by design), as the close recorded it in its step's evidence from
//! that Runtime's `config.start` fact, and `bindings` judges the configuration the restarted
//! Runtime was given, the root's file as the checks read it. Since 0.12.200 a start goes on without
//! the emulator of an entry its discovery refuses for itself alone (`contracts/provider-startup.md`,
//! "An entry the discovery does not resolve"), and such an instance is registered all the same, so
//! `bindings` passes it; the row `emulators` ([`emulators_row`]) names it, from the start's log.
//!
//! | id | judged | fail-class |
//! |---|---|---|
//! | `ready` | the start reached readiness, and its owner still answers | yes |
//! | `open` | the open's phases within the deadline, no `ledger_open_slow` | no |
//! | `no_seeding` | a root that ran before loaded its tagged state, not seeded again (seeding passes after a first epoch) | yes |
//! | `bindings` | every instance of the configuration the start was given bound | yes |
//! | `emulators` | of the start of a file the operation put in place (`config_replace`): no instance without an emulator but those the start it closed had left so already and whose entry looks for its emulator as before; of every other start nothing, the row only names them | yes |
//! | `packs` | every pack of the register registered, with its count | yes |
//! | `pauses` | S0's pauses plus the hold on every instance it took (and, Workflow #453 S3, `instance.added` on an instance whose entry declares `start_paused`, as its `start_paused`; DECOUPLE B-1, without a takeover's hold that is gone, named in its `takeovers_gone`, and with a new takeover's where nothing else was expected, named in its `takeovers_new`; since 0.12.197, without the Runtime's own pause `takeover.running_out` that is gone, named in its `run_outs_gone`, and with that pause in the place of a takeover's hold handed back, named in its `takeovers_handed_over`) | yes |
//! | `instructions` | S0's run-time instructions, none dropped or superseded (one kept over a changed default passes, named) | yes |
//! | `no_dispatch` | no dispatch on a held instance since the start | yes |
//! | `new_keys` | each key the update adds `default`, or `explicit` where the file names it | yes |
//! | `config` | the configuration's SHA-256 is the one the operation began with | yes |
//! | `indexes` | the open noted no incomplete derived index | no |
//! | `one_way` | the one-way watch (INST S6, a later slice) | no |

use super::config_swap;
use super::files;
use super::hold;
use super::host::Host;
use super::journal::{Journal, S0};
use super::runtime::{ConfigSeen, RuntimeSeen};
use super::state::{InstallState, Paths};
use actingcommand_contract::outcome::{Category, IoOp, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    INSTANCE_ADDED_PAUSE_REASON, SchedulingPauseReason, TAKEOVER_RUNNING_OUT_PAUSE_REASON,
};
use actingcommand_lab_ops::takeover::TakeoverId;
use actingcommand_runtime_config::{START_PAUSED, instance_key};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

/// How much of a start log's beginning the open's lines are read from.
const LOG_HEAD_BYTES: u64 = 4 * 1024 * 1024;
const DAEMON_LINE: &str = "OUTCOME actingd: ";
const PHASES: [&str; 8] = [
    "sql_read_ms",
    "verify_ms",
    "material_ms",
    "restore_ms",
    "meta_ms",
    "tail_ms",
    "index_ms",
    "import_ms",
];

/// The row that compares the run-time instructions of before with those in effect after, of a start
/// and (Workflow #513 B1-4 fix round 1) of a file applied without one.
pub(crate) const INSTRUCTIONS: &str = "instructions";

/// DECOUPLE B-1: the member of the row `pauses` that names the takeovers' holds S0 recorded and the
/// started Runtime shows no more, `[{alias, reason, expires_at_unix_ms, expired}]`; absent when none.
const TAKEOVERS_GONE: &str = "takeovers_gone";
/// DECOUPLE B-1 fix round 1: the member of the row `pauses` that names the takeovers' holds the
/// started Runtime shows on an instance nothing else was expected of, `[{alias, reason,
/// expires_at_unix_ms}]`; absent when none.
const TAKEOVERS_NEW: &str = "takeovers_new";
/// DECOUPLE B-1 fix round 1: the member at the top of the answer of `deploy` (and `rollback`) that
/// repeats the holds [`TAKEOVERS_GONE`] names that ended before their deadline
/// ([`takeovers_gone_early`]); absent when none.
pub(crate) const TAKEOVERS_GONE_EARLY: &str = "takeovers_gone_early";

/// Since 0.12.197: the member of the row `pauses` that names the Runtime's own pauses
/// `takeover.running_out` S0 recorded and the started Runtime shows no more, `[{alias,
/// expires_at_unix_ms, expired}]`; absent when none.
const RUN_OUTS_GONE: &str = "run_outs_gone";
/// Since 0.12.197: the member of the row `pauses` that names the takeovers' holds S0 recorded in
/// whose place the started Runtime shows its own pause `takeover.running_out`, `[{alias, reason,
/// expires_at_unix_ms}]`, each the takeover's; absent when none.
const TAKEOVERS_HANDED_OVER: &str = "takeovers_handed_over";

/// Since 0.12.200: the row that names the instances the start left without an emulator
/// ([`emulators_row`]).
const EMULATORS: &str = "emulators";
/// Since 0.12.200: the member of the row [`EMULATORS`] that lists them, `[{alias, outcome}]`,
/// `outcome` the refusal of the entry as the start's log gives it.
const UNRESOLVED: &str = "unresolved";
/// Since 0.12.200: the member at the top of the answer of every operation whose start left instances
/// without an emulator: their aliases ([`emulators_unresolved`]); absent when none.
pub(crate) const EMULATORS_UNRESOLVED: &str = "emulators_unresolved";

/// A takeover's hold as the row `pauses` names it: the instance, the hold's reason (the takeover
/// id) and its deadline; of one that is gone, whether that deadline had come when the row was
/// judged.
#[derive(Serialize)]
struct TakeoverRecord<'a> {
    alias: &'a str,
    reason: &'a SchedulingPauseReason,
    expires_at_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    expired: Option<bool>,
}

/// The record of the hold of `takeover` on `alias`.
fn takeover_value(alias: &str, takeover: &TakeoverId, expired: Option<bool>) -> Value {
    hold::record_value(TakeoverRecord {
        alias,
        reason: takeover.hold_reason(),
        expires_at_unix_ms: takeover.deadline(),
        expired,
    })
}

/// DECOUPLE B-1 fix round 1: the takeovers' holds the row `pauses` of `post_check` names as gone
/// before their deadline, as it names them; `post_check` is the evidence of a step of these checks
/// (`{commit, checks, failed}`) or its rows alone, as an answer carries either.
pub(crate) fn takeovers_gone_early(post_check: &Value) -> Vec<Value> {
    post_check
        .get("checks")
        .unwrap_or(post_check)
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"].as_str() == Some("pauses"))
        .filter_map(|row| row["values"][TAKEOVERS_GONE].as_array())
        .flatten()
        .filter(|gone| gone["expired"].as_bool() == Some(false))
        .cloned()
        .collect()
}

/// Since 0.12.200: the aliases of the instances the row `emulators` of `post_check` names, in alias
/// order; `post_check` as [`takeovers_gone_early`] takes it.
pub(crate) fn emulators_unresolved(post_check: &Value) -> Vec<String> {
    post_check
        .get("checks")
        .unwrap_or(post_check)
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"].as_str() == Some(EMULATORS))
        .filter_map(|row| row["values"][UNRESOLVED].as_array())
        .flatten()
        .filter_map(|unresolved| unresolved["alias"].as_str().map(str::to_owned))
        .collect()
}

/// A check's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckResult {
    Pass,
    Fail,
    NotEvaluated,
}

/// One post-start check.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct CheckRow {
    pub(crate) id: &'static str,
    pub(crate) result: CheckResult,
    pub(crate) fail_class: bool,
    pub(crate) values: Value,
}

impl CheckRow {
    /// Whether this check failed and is of the class an automatic rollback acts on.
    pub(crate) fn fails_class(&self) -> bool {
        self.fail_class && self.result == CheckResult::Fail
    }
}

fn check(id: &'static str, fail_class: bool, result: CheckResult, values: Value) -> CheckRow {
    CheckRow {
        id,
        result,
        fail_class,
        values,
    }
}

fn verdict(passes: bool) -> CheckResult {
    if passes {
        CheckResult::Pass
    } else {
        CheckResult::Fail
    }
}

/// Since 0.12.200: what the row [`EMULATORS`] holds the instances the start left without an emulator
/// against.
#[derive(Debug, Clone, Copy)]
pub(crate) enum EmulatorsBefore<'a> {
    /// Nothing: the start is not that of a file the operation put in place, so what it left out is
    /// no fault of the operation's.
    NotJudged,
    /// The start the operation closed before it put its file in place.
    ClosedStart {
        /// That start's log, as the operation's close recorded it; `None` when it recorded none.
        log: Option<&'a Path>,
        /// The operation's root and journal, by which the entries it changed are known
        /// ([`config_swap::entries_changed`]).
        paths: &'a Paths,
        journal: &'a Journal,
    },
}

/// What the checks judge against.
pub(crate) struct CheckInputs<'a> {
    /// The start's own readiness (`ready_ms`); `None` when it did not reach it.
    pub(crate) ready: Option<u64>,
    /// The owner epoch the start made ready, which must still answer.
    pub(crate) started_epoch: Option<&'a str>,
    /// The start's log.
    pub(crate) log: &'a Path,
    /// FACT-PREFIX: the install root, whose Runtime's manifest says how its facts are read.
    pub(crate) root: &'a Path,
    /// S0 of the operation that stopped this Runtime, when there is one.
    pub(crate) s0: Option<&'a S0>,
    /// Workflow #454 (register §1.348): the Runtime S0 closed was in its root's first epoch, as
    /// the close recorded it in its step's evidence (`first_epoch`); `false` without it.
    pub(crate) first_epoch: bool,
    /// The hold: its reason and the instances it took.
    pub(crate) hold: Option<&'a hold::PauseIntent>,
    /// The root's configuration document (Workflow #454: the one the start was given, see
    /// [`given_config`]) and the SHA-256 of the live file (`sha256:<hex>`).
    pub(crate) config: &'a Value,
    pub(crate) config_sha256: &'a str,
    /// The SHA-256 of the configuration file when the operation began (its journal's inputs).
    pub(crate) begun_config_sha256: Option<&'a str>,
    pub(crate) state: &'a InstallState,
    /// The configuration keys the update adds (absent from the previous defaults).
    pub(crate) added_keys: &'a [String],
    /// Since 0.12.200: what the row `emulators` is judged against.
    pub(crate) emulators: EmulatorsBefore<'a>,
}

/// The open as a start log's daemon lines report it: the sum of its phases, its deadline,
/// whether `ledger_open_slow` followed, whether it carried a note (the derived frame index).
struct LoggedOpen {
    sum_ms: u64,
    deadline_ms: Option<u64>,
    slow: bool,
    noted: bool,
}

/// The outcome of one line of a start log, when it is a daemon line (`OUTCOME actingd:`).
fn daemon_outcome(line: &[u8]) -> Option<Outcome> {
    let line = String::from_utf8_lossy(line);
    let envelope = line.trim().strip_prefix(DAEMON_LINE)?;
    serde_json::from_str::<OutcomeEnvelope>(envelope)
        .ok()
        .map(OutcomeEnvelope::into_outcome)
}

fn logged_open(log: &Path) -> Option<LoggedOpen> {
    let file = std::fs::File::open(log).ok()?;
    let mut reader = BufReader::new(file.take(LOG_HEAD_BYTES));
    let mut open: Option<LoggedOpen> = None;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Some(outcome) = daemon_outcome(&bytes) else {
            continue;
        };
        // The open's warning that it took long (`ledger_open_slow`, the Runtime host's): a
        // warning with the open's elapsed time, its deadline and its event count.
        let slow_warning = outcome.category() == Category::Warning
            && ["elapsed_ms", "timeout_ms", "event_count"]
                .iter()
                .all(|key| outcome.value(key).is_some());
        if slow_warning {
            if let Some(open) = open.as_mut() {
                open.slow = true;
            }
            continue;
        }
        let phases = PHASES
            .iter()
            .map(|key| outcome.value(key).and_then(Value::as_u64))
            .collect::<Vec<_>>();
        if open.is_none() && phases[..4].iter().all(Option::is_some) {
            open = Some(LoggedOpen {
                sum_ms: phases.into_iter().flatten().fold(0, u64::saturating_add),
                deadline_ms: outcome.value("timeout_ms").and_then(Value::as_u64),
                slow: false,
                noted: !outcome.causes().is_empty(),
            });
        }
    }
    open
}

/// Since 0.12.200: whether `outcome`, a daemon line of a Runtime's log, is its start's discovery
/// refusing one entry, whose instance alone it leaves without an emulator
/// (`contracts/provider-startup.md`, "An entry the discovery does not resolve"), or the Runtime holding
/// one because another emulator is under its number ("The emulator under a number"). The three codes of
/// the first are actingd's and the one of the second is the Runtime host's, neither of which this crate
/// depends on, so this one function spells them (the outcome guard's standing entry of it); a later form
/// of the Runtime's own start report that names such instances takes its place.
fn names_unresolved_emulator(outcome: &Outcome) -> bool {
    matches!(
        outcome.code().as_str(),
        "instance_discovery_no_match"
            | "instance_discovery_ambiguous"
            | "instance_discovery_conflict"
            | "emulator_name_mismatch"
    )
}

/// Since 0.12.200: how much of a Runtime's log [`logged_discovery`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogRead {
    /// Its start, up to the open's line: what the log says after it is no part of the start.
    Start,
    /// All of it: an instance held while the Runtime ran was so before the operation closed it.
    Run,
}

/// Since 0.12.200: what a start's log says of the entries its discovery refused.
struct LoggedDiscovery {
    /// Each instance left without an emulator, by alias, with the refusal of its entry.
    unresolved: BTreeMap<String, Outcome>,
    /// Whether the open's line was read too: actingd writes it once its start is over, after every
    /// refusal, so none is missing above.
    complete: bool,
}

/// Since 0.12.200: [`LoggedDiscovery`] of the start whose log is `log`, of which `read` is read.
fn logged_discovery(log: &Path, read: LogRead) -> std::io::Result<LoggedDiscovery> {
    let file = std::fs::File::open(log)?;
    // A hold in the stopped Runtime may be hours after its open. Stream to the captured
    // end of that file, keeping the same bound on any one line.
    let limit = match read {
        LogRead::Start => LOG_HEAD_BYTES,
        LogRead::Run => file.metadata()?.len(),
    };
    let mut reader = BufReader::new(file.take(limit));
    let mut discovery = LoggedDiscovery {
        unresolved: BTreeMap::new(),
        complete: false,
    };
    let mut bytes = Vec::new();
    while read == LogRead::Run || !discovery.complete {
        bytes.clear();
        if reader
            .by_ref()
            .take(LOG_HEAD_BYTES + 1)
            .read_until(b'\n', &mut bytes)?
            == 0
        {
            break;
        }
        if bytes.len() as u64 > LOG_HEAD_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "daemon log line exceeds the discovery read bound",
            ));
        }
        let Some(outcome) = daemon_outcome(&bytes) else {
            continue;
        };
        discovery.complete |= PHASES[..4]
            .iter()
            .all(|key| outcome.value(key).is_some_and(Value::is_u64));
        if names_unresolved_emulator(&outcome)
            && let Some(alias) = outcome.value("alias").and_then(Value::as_str)
        {
            let alias = alias.to_owned();
            discovery.unresolved.insert(alias, outcome);
        }
    }
    Ok(discovery)
}

/// Since 0.12.200 (`contracts/install-cli.md`, "An instance the start left without an emulator"; the
/// coordinator's ruling of 12-28): the row `emulators`, from the start's own log: every instance the
/// start left without an emulator, each with the refusal of its entry (`unresolved`), one held because
/// another emulator is under its number among them (the closed start's Runtime may have held it only
/// while it ran, so of that one the whole log is read). Of the start of
/// a file the operation put in place, one the start it closed had not left so (`new`) is the
/// operation's fault and fails the row, and so does one that start had left so already whose entry
/// the operation added or changed in a member a start finds the emulator by (`changed`,
/// [`config_swap::entries_changed`]), which did not mend it; any other that start had left so already
/// is not, whatever else of its entry changed, and passes. Of every other start (an
/// update's, a rollback's, `install start`'s, a return's to the file of before) the row passes and
/// only names them. A start log that cannot be read, or, with an instance to judge, no log of the
/// closed start read up to its open, or, with one it had left so, a configuration to compare that is
/// not there as the operation recorded it, shows nothing to judge by: `not_evaluated`, `why` saying
/// which. An instance in `new` fails the row all the same without those configurations, which say
/// nothing of it.
fn emulators_row(inputs: &CheckInputs<'_>) -> CheckRow {
    let started = match logged_discovery(inputs.log, LogRead::Start) {
        Ok(started) => started,
        Err(error) => {
            let unread = files::os_failure(inputs.log, &error, IoOp::Read);
            return check(
                EMULATORS,
                true,
                CheckResult::NotEvaluated,
                json!({"why": "start_log_unread", "start_log": crate::cli_line::warning(&unread)}),
            );
        }
    };
    let mut values = json!({});
    values[UNRESOLVED] = started
        .unresolved
        .iter()
        .map(|(alias, refusal)| {
            let mut named = crate::cli_line::warning(refusal);
            named["alias"] = json!(alias);
            named
        })
        .collect();
    let result = match inputs.emulators {
        _ if started.unresolved.is_empty() => CheckResult::Pass,
        EmulatorsBefore::NotJudged => CheckResult::Pass,
        EmulatorsBefore::ClosedStart {
            log,
            paths,
            journal,
        } => match log.map(|log| logged_discovery(log, LogRead::Run)) {
            Some(Ok(before)) if before.complete => {
                let (known, new) = started
                    .unresolved
                    .keys()
                    .map(String::as_str)
                    .partition::<Vec<_>, _>(|alias| before.unresolved.contains_key(*alias));
                values["new"] = json!(new);
                // The files are read only for an instance they decide of.
                let changed = if known.is_empty() {
                    Ok(known)
                } else {
                    config_swap::entries_changed(paths, journal, known)
                };
                match changed {
                    Ok(changed) => {
                        values["changed"] = json!(changed);
                        verdict(new.is_empty() && changed.is_empty())
                    }
                    Err(unread) => {
                        values["why"] = json!(format!("{}_unread", unread.config));
                        values[unread.config] = crate::cli_line::warning(&unread.outcome);
                        if new.is_empty() {
                            CheckResult::NotEvaluated
                        } else {
                            CheckResult::Fail
                        }
                    }
                }
            }
            unread => {
                values["why"] = json!("closed_start_log_unread");
                if let (Some(log), Some(Err(error))) = (log, unread) {
                    let failure = files::os_failure(log, &error, IoOp::Read);
                    values["closed_start_log"] = crate::cli_line::warning(&failure);
                }
                CheckResult::NotEvaluated
            }
        },
    };
    check(EMULATORS, true, result, values)
}

/// The configured instance aliases.
fn configured_aliases(config: &Value) -> BTreeSet<String> {
    config
        .get("instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|instance| instance.get("alias")?.as_str().map(str::to_owned))
        .collect()
}

/// Workflow #453 S3: the aliases of the configured instances whose entry declares `start_paused:
/// true`.
fn start_paused_aliases(config: &Value) -> BTreeSet<String> {
    config
        .get("instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|instance| instance.get(START_PAUSED).and_then(Value::as_bool) == Some(true))
        .filter_map(|instance| instance.get("alias")?.as_str().map(str::to_owned))
        .collect()
}

/// Every check, in table order, for the Runtime of `state_root` the start just made ready.
pub(crate) fn evaluate(
    host: &dyn Host,
    state_root: &Path,
    inputs: &CheckInputs<'_>,
) -> Vec<CheckRow> {
    let runtime = host.runtime();
    let seen: Result<Option<RuntimeSeen>, String> = runtime
        .status(state_root)
        .map_err(|failure| failure.code().as_str().to_owned());
    let config_seen: Result<ConfigSeen, String> = runtime
        .config(state_root, inputs.root)
        .map_err(|failure| failure.code().as_str().to_owned());
    // The report of the start: `None` from a build that does not know the read (its client
    // answered `runtime_operation_unsupported`); any other failure is kept (review S2 H2).
    let report_read: Result<Option<Value>, Outcome> = runtime.start_report(state_root);
    let report: Option<Value> = report_read.as_ref().ok().cloned().flatten();
    let report_failed = report_read
        .as_ref()
        .err()
        .map(|failure| json!({"start_report": crate::cli_line::warning(failure)}));
    let mut rows = Vec::new();
    let unread = |id: &'static str, fail_class: bool, why: &str| {
        check(
            id,
            fail_class,
            CheckResult::NotEvaluated,
            json!({"why": why}),
        )
    };
    // A fail-class check the report feeds, when the read failed: failed (never a vacuous pass).
    let report_unread = |id: &'static str| {
        report_failed
            .as_ref()
            .map(|values| check(id, true, CheckResult::Fail, values.clone()))
    };

    // ready: the start reached readiness and the owner it made ready still answers (a Runtime
    // that died after readiness fails here, review S2 H2).
    rows.push(match (inputs.ready, &seen) {
        (None, _) => check("ready", true, CheckResult::Fail, json!({"ready": false})),
        (Some(ready_ms), Ok(Some(seen)))
            if inputs
                .started_epoch
                .is_none_or(|epoch| epoch == seen.owner_epoch) =>
        {
            let mut values = json!({"ready_ms": ready_ms, "owner_epoch": seen.owner_epoch});
            // Since 0.12.205: how long each stage and each instance's self-check took, where the
            // Runtime says it (`runtime-client` 56). Shown, never judged.
            if let Some(timings) = report.as_ref().and_then(|report| report.get("timings")) {
                values["timings"] = timings.clone();
            }
            check("ready", true, CheckResult::Pass, values)
        }
        (Some(ready_ms), Ok(Some(seen))) => check(
            "ready",
            true,
            CheckResult::Fail,
            json!({"ready_ms": ready_ms, "runtime": "restarted",
                "started_epoch": inputs.started_epoch, "owner_epoch": seen.owner_epoch}),
        ),
        (Some(ready_ms), Ok(None)) => check(
            "ready",
            true,
            CheckResult::Fail,
            json!({"ready_ms": ready_ms, "runtime": "gone"}),
        ),
        (Some(ready_ms), Err(why)) => check(
            "ready",
            true,
            CheckResult::Fail,
            json!({"ready_ms": ready_ms, "runtime": "status_unreadable", "why": why}),
        ),
    });

    // open
    rows.push(match &report {
        Some(report) => {
            let open = &report["open"];
            let sum = open["sum_ms"].as_u64().unwrap_or(u64::MAX);
            let deadline = open["deadline_ms"].as_u64().unwrap_or(0);
            let slow = open["slow"].as_bool().unwrap_or(true);
            check(
                "open",
                false,
                verdict(sum <= deadline && !slow),
                json!({"source": "start_report", "phases": open["phases"], "sum_ms": sum,
                    "deadline_ms": deadline, "slow": slow, "owner_read_full": open["owner_read_full"]}),
            )
        }
        None => match logged_open(inputs.log) {
            Some(open) => check(
                "open",
                false,
                verdict(
                    open.deadline_ms.is_some_and(|deadline| open.sum_ms <= deadline) && !open.slow,
                ),
                json!({"source": "start_log", "sum_ms": open.sum_ms,
                    "deadline_ms": open.deadline_ms, "slow": open.slow}),
            ),
            None => unread("open", false, "no_open_line"),
        },
    });

    // no_seeding: a root that ran before (an S0) loads the tagged state it seeded. Workflow #454
    // (register §1.348): unless the Runtime S0 closed was in its root's first epoch, which wrote no
    // seeding marker (`first_epoch`, as the close recorded it): then this start seeds by design
    // (LN-4), and `seed` passes as `load` does, the row naming `first_epoch`.
    rows.push(match (&report, inputs.s0) {
        (Some(report), Some(_)) if inputs.first_epoch => {
            let state = report["tagged_state"].as_str().unwrap_or("unknown");
            check(
                "no_seeding",
                true,
                verdict(state == "load" || state == "seed"),
                json!({"tagged_state": state, "first_epoch": true}),
            )
        }
        (Some(report), Some(_)) => {
            let state = report["tagged_state"].as_str().unwrap_or("unknown");
            check(
                "no_seeding",
                true,
                verdict(state == "load"),
                json!({"tagged_state": state}),
            )
        }
        (Some(report), None) => check(
            "no_seeding",
            true,
            CheckResult::Pass,
            json!({"tagged_state": report["tagged_state"], "earlier_runtime": false}),
        ),
        (None, _) => report_unread("no_seeding")
            .unwrap_or_else(|| unread("no_seeding", true, "start_report_unavailable")),
    });

    // bindings
    let configured = configured_aliases(inputs.config);
    let bound = match (&report, &seen) {
        (Some(report), _) => Some(
            report["instances_bound"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<BTreeSet<_>>(),
        ),
        (None, Ok(Some(seen))) if report_failed.is_none() => Some(
            seen.instances
                .iter()
                .map(|instance| instance.alias.clone())
                .collect::<BTreeSet<_>>(),
        ),
        _ => None,
    };
    rows.push(match bound {
        Some(bound) => {
            let missing = configured.difference(&bound).cloned().collect::<Vec<_>>();
            check(
                "bindings",
                true,
                verdict(missing.is_empty()),
                json!({"configured": configured, "missing": missing}),
            )
        }
        None => report_unread("bindings")
            .unwrap_or_else(|| unread("bindings", true, "status_unreadable")),
    });

    // emulators
    rows.push(emulators_row(inputs));

    // packs
    rows.push(match &report {
        Some(report) => {
            let registered = report["standard_packs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    Some((
                        row["game"].as_str()?.to_owned(),
                        row["pack_count"].as_u64()?,
                    ))
                })
                .collect::<BTreeMap<_, _>>();
            let missing = inputs
                .state
                .packs
                .iter()
                .filter(|pack| registered.get(&pack.game).is_none_or(|count| *count == 0))
                .map(|pack| pack.game.clone())
                .collect::<Vec<_>>();
            check(
                "packs",
                true,
                verdict(missing.is_empty()),
                json!({"registered": registered, "missing": missing}),
            )
        }
        None => report_unread("packs")
            .unwrap_or_else(|| unread("packs", true, "start_report_unavailable")),
    });

    // pauses
    rows.push(match (inputs.s0.and_then(|s0| s0.pauses.as_ref()), &seen) {
        (Some(pauses), Ok(Some(seen))) => {
            let mut expected = hold::pause_reasons_of(pauses);
            if let Some(hold) = inputs.hold {
                for alias in &hold.instances {
                    expected.insert(alias.clone(), hold.reason.as_str().to_owned());
                }
            }
            // Workflow #515 CATALOG-PREFLIGHT: an instance the configuration the start was given
            // no longer has (a `config replace` that removed it) and that the started Runtime
            // does not run is gone, so neither its pause S0 saw nor the hold's is expected after
            // the start.
            let running = seen
                .instances
                .iter()
                .map(|instance| instance.alias.as_str())
                .collect::<BTreeSet<_>>();
            expected
                .retain(|alias, _| configured.contains(alias) || running.contains(alias.as_str()));
            let actual = seen
                .instances
                .iter()
                .filter_map(|instance| {
                    Some((
                        instance.alias.clone(),
                        instance.pause.as_ref()?.reason.as_str().to_owned(),
                    ))
                })
                .collect::<BTreeMap<_, _>>();
            // Since 0.12.197 (the coordinator's ruling of 12-28): the Runtime's own pause under
            // which a battle handed back runs out ends by itself, by its nature: once the battle
            // is seen over, at its deadline, or, that deadline come while no Runtime ran, by not
            // being restored. One S0 recorded that a registered instance shows no more is not
            // expected, and the row names it in `run_outs_gone`; one still there is expected as
            // every other pause S0 recorded. Whatever the instance shows in its place is judged
            // below as on an instance S0 recorded no pause of, and so is every other pause as
            // before.
            let run_outs_gone = hold::run_outs_of(pauses)
                .into_iter()
                .filter(|(alias, _)| {
                    let shown = |pauses: &BTreeMap<String, String>| {
                        pauses.get(alias).map(String::as_str)
                            == Some(TAKEOVER_RUNNING_OUT_PAUSE_REASON)
                    };
                    running.contains(alias.as_str()) && shown(&expected) && !shown(&actual)
                })
                .collect::<Vec<_>>();
            for (alias, _) in &run_outs_gone {
                expected.remove(alias);
            }
            // Since 0.12.197 (the coordinator's second ruling of 12-28): and that pause is what a
            // takeover's hold lawfully becomes when its agent hands it back with its battle still
            // on, on every instance of the device it held. Where S0 recorded exactly a takeover's
            // hold and the instance shows that pause now, that pause is expected, and the row names
            // the takeover's hold in `takeovers_handed_over`. In the place of any other pause, a
            // person's among them, it is that pause lost, judged below as before.
            let takeovers_handed_over = hold::takeovers_of(pauses)
                .into_iter()
                .filter(|(alias, takeover)| {
                    expected.get(alias).map(String::as_str) == Some(takeover.hold_reason().as_str())
                        && seen
                            .instance(alias)
                            .and_then(|instance| instance.pause.as_ref())
                            .is_some_and(hold::runs_out)
                })
                .collect::<Vec<_>>();
            for (alias, _) in &takeovers_handed_over {
                expected.insert(alias.clone(), TAKEOVER_RUNNING_OUT_PAUSE_REASON.to_owned());
            }
            // Workflow #453 S3 (ruling 5): the Runtime's own hold at a first start
            // (scheduling-pause.md, "Pauses held at a first start"), an instance pause
            // `instance.added` on an instance that S0 and the hold expect unpaused and whose entry of
            // the configuration the start was given declares `start_paused: true`, is expected; the
            // row names those instances in `start_paused` (absent when none).
            let start_paused = start_paused_aliases(inputs.config)
                .into_iter()
                .filter(|alias| {
                    !expected.contains_key(alias)
                        && actual.get(alias).map(String::as_str)
                            == Some(INSTANCE_ADDED_PAUSE_REASON)
                })
                .collect::<Vec<_>>();
            // DECOUPLE B-1 (since 0.12.190; the coordinator's ruling 5 of 12-26): a takeover's hold
            // S0 recorded that a registered instance shows no more is no failure: its deadline came
            // while the Runtime was down or after its start, or its agent handed it back since the
            // start came ready. Fix round 1 (the coordinator's ruling after the review): nor is a
            // takeover's hold more than expected, an agent having taken the instance over since,
            // but only where nothing else was expected: neither S0 nor the hold expects a pause of
            // the instance, or what is expected is exactly a takeover's hold S0 recorded, now gone.
            // A person's, a recording's or the operation's own pause that is now a takeover's is
            // that pause lost. The row names the first in `takeovers_gone` and the second in
            // `takeovers_new` (each absent when none). Every other pause that is missing, changed or
            // more than expected fails the row as before.
            let recorded = hold::takeovers_of(pauses);
            let expects_takeover = |alias: &String| {
                recorded.get(alias).is_some_and(|takeover| {
                    expected.get(alias).map(String::as_str) == Some(takeover.hold_reason().as_str())
                })
            };
            let takeovers_new = seen
                .instances
                .iter()
                .filter_map(|instance| {
                    let takeover = hold::takeover_of(instance.pause.as_ref()?)?;
                    let alias = &instance.alias;
                    let new = expected.get(alias).is_none_or(|wanted| {
                        wanted.as_str() != takeover.hold_reason().as_str()
                            && expects_takeover(alias)
                    });
                    new.then(|| (alias.clone(), takeover))
                })
                .collect::<BTreeMap<_, _>>();
            let takeovers_gone = recorded
                .iter()
                .filter(|&(alias, _)| {
                    running.contains(alias.as_str())
                        && expects_takeover(alias)
                        && (!actual.contains_key(alias) || takeovers_new.contains_key(alias))
                })
                .collect::<Vec<_>>();
            let mut judged = expected.clone();
            for alias in &start_paused {
                judged.insert(alias.clone(), INSTANCE_ADDED_PAUSE_REASON.to_owned());
            }
            for &(alias, _) in &takeovers_gone {
                judged.remove(alias);
            }
            for (alias, takeover) in &takeovers_new {
                judged.insert(alias.clone(), takeover.hold_reason().as_str().to_owned());
            }
            let global_expected = pauses["global"]["reason"].as_str().map(str::to_owned);
            let global_actual = seen
                .global_pause
                .as_ref()
                .map(|pause| pause.reason.as_str().to_owned());
            let mut values = json!({"expected": expected, "actual": actual,
                "global_expected": global_expected, "global_actual": global_actual});
            if !start_paused.is_empty() {
                values[START_PAUSED] = json!(start_paused);
            }
            if !takeovers_gone.is_empty() {
                // Whether each deadline had come, on this machine's clock, which is the Runtime's.
                let now = host.now_unix_ms();
                values[TAKEOVERS_GONE] = takeovers_gone
                    .iter()
                    .map(|&(alias, takeover)| {
                        takeover_value(alias, takeover, Some(takeover.deadline() <= now))
                    })
                    .collect();
            }
            if !takeovers_new.is_empty() {
                values[TAKEOVERS_NEW] = takeovers_new
                    .iter()
                    .map(|(alias, takeover)| takeover_value(alias, takeover, None))
                    .collect();
            }
            if !run_outs_gone.is_empty() {
                let now = host.now_unix_ms();
                values[RUN_OUTS_GONE] = run_outs_gone
                    .iter()
                    .map(|(alias, deadline)| {
                        json!({"alias": alias, "expires_at_unix_ms": deadline,
                            "expired": *deadline <= now})
                    })
                    .collect();
            }
            if !takeovers_handed_over.is_empty() {
                values[TAKEOVERS_HANDED_OVER] = takeovers_handed_over
                    .iter()
                    .map(|(alias, takeover)| takeover_value(alias, takeover, None))
                    .collect();
            }
            check(
                "pauses",
                true,
                verdict(judged == actual && global_expected == global_actual),
                values,
            )
        }
        (None, _) => unread("pauses", true, "no_s0"),
        (Some(_), _) => unread("pauses", true, "status_unreadable"),
    });

    // instructions
    rows.push(
        match (
            inputs.s0.and_then(|s0| s0.instructions.as_ref()),
            &config_seen,
        ) {
            (Some(_), Ok(_)) if report_failed.is_some() => {
                report_unread("instructions").unwrap_or_else(|| unread("instructions", true, ""))
            }
            (Some(recorded), Ok(config)) => {
                let listed = |member: &str| {
                    report
                        .as_ref()
                        .and_then(|report| report[member].as_array().cloned())
                        .unwrap_or_default()
                };
                // #421 S2-IF: only a key not restored (dropped or superseded) or a mismatch
                // fails; a key restored over a default that changed passes, named.
                let expected = hold::instructions_of(recorded);
                let mut row = instructions_row(
                    expected == config.instructions,
                    &expected,
                    &config.instructions,
                    listed("instructions_dropped"),
                );
                row.values["base_changed"] = Value::Array(listed("instructions_base_changed"));
                row
            }
            (None, _) => unread("instructions", true, "no_s0"),
            (Some(_), Err(code)) => unread("instructions", true, code.as_str()),
        },
    );

    // no_dispatch
    let held = inputs
        .hold
        .map(|hold| hold.instances.clone())
        .unwrap_or_default();
    rows.push(match (&report, &seen) {
        (Some(report), _) => {
            let dispatched = report["dispatches_since_start"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let alias = row["instance_alias"].as_str()?;
                    (held.iter().any(|known| known == alias) && row["count"].as_u64()? > 0)
                        .then(|| alias.to_owned())
                })
                .collect::<Vec<_>>();
            check(
                "no_dispatch",
                true,
                verdict(dispatched.is_empty()),
                json!({"source": "start_report", "dispatched": dispatched}),
            )
        }
        (None, _) if report_failed.is_some() => {
            report_unread("no_dispatch").unwrap_or_else(|| unread("no_dispatch", true, ""))
        }
        (None, Ok(Some(seen))) => {
            let busy = seen
                .instances
                .iter()
                .filter(|instance| held.contains(&instance.alias) && instance.lease_active)
                .map(|instance| instance.alias.clone())
                .collect::<Vec<_>>();
            check(
                "no_dispatch",
                true,
                verdict(busy.is_empty()),
                json!({"source": "status", "lease_active": busy}),
            )
        }
        (None, _) => unread("no_dispatch", true, "status_unreadable"),
    });

    // new_keys
    rows.push(match &config_seen {
        Ok(config) => {
            let mut wrong = Vec::new();
            let mut unseen = Vec::new();
            for key in inputs.added_keys {
                let named = actingcommand_runtime_config::member(inputs.config, key)
                    .is_some_and(|value| !value.is_null());
                let wanted = if named { "explicit" } else { "default" };
                match config.sources.get(key) {
                    Some(source) if source == wanted => {}
                    Some(source) => {
                        wrong.push(json!({"key": key, "wanted": wanted, "source": source}))
                    }
                    None => unseen.push(key.clone()),
                }
            }
            let result = if !wrong.is_empty() {
                CheckResult::Fail
            } else if !unseen.is_empty() && unseen.len() == inputs.added_keys.len() {
                CheckResult::NotEvaluated
            } else {
                CheckResult::Pass
            };
            check(
                "new_keys",
                true,
                result,
                json!({"keys": inputs.added_keys, "wrong": wrong, "unseen": unseen}),
            )
        }
        Err(code) => unread("new_keys", true, code.as_str()),
    });

    // config: the file as it was when the operation began (review S2 H1: an edit after the
    // adopt, a catalog switch or `install.hold_after_start`, is no failure; a change during the
    // operation is). A `state.json` hash that differs is reported beside it, never failed.
    let committed = inputs.state.config_sha256.as_deref();
    rows.push(match inputs.begun_config_sha256 {
        Some(begun) => check(
            "config",
            true,
            verdict(begun == inputs.config_sha256),
            json!({"at_begin": begun, "live": inputs.config_sha256, "committed": committed,
                "committed_differs": committed.is_some_and(|committed| committed != inputs.config_sha256)}),
        ),
        None => unread("config", true, "no_begin_hash"),
    });

    // indexes
    rows.push(match &report {
        Some(report) => {
            let note = report["open"]["index_note"].clone();
            check(
                "indexes",
                false,
                verdict(note.is_null()),
                json!({"source": "start_report", "index_note": note}),
            )
        }
        None => match logged_open(inputs.log) {
            Some(open) => check(
                "indexes",
                false,
                verdict(!open.noted),
                json!({"source": "start_log", "noted": open.noted}),
            ),
            None => unread("indexes", false, "no_open_line"),
        },
    });

    // one_way: the one-way watch is a later slice (S6).
    rows.push(unread("one_way", false, "watch_not_in_this_build"));
    rows
}

/// The row `instructions`: the run-time instructions recorded before the configuration changed
/// (`expected`, in key order) and those in effect after it (`actual`): it passes when they are as
/// they must be (`kept`) and no key is among `dropped`, those the Runtime did not restore over the
/// new file.
fn instructions_row(
    kept: bool,
    expected: &[(String, String)],
    actual: &[(String, String)],
    dropped: Vec<Value>,
) -> CheckRow {
    check(
        INSTRUCTIONS,
        true,
        verdict(kept && dropped.is_empty()),
        json!({"expected": hold::instructions_value(expected),
            "actual": hold::instructions_value(actual),
            "dropped": dropped}),
    )
}

/// Workflow #513 B1-4 fix round 1 (`contracts/install-cli.md`, "Replacing the configuration without a
/// restart"): the row `instructions` of a file a running Runtime applied without a restart. Fix round
/// 2: only the instructions on the changed instance's own keys (`instance_id`, as the configuration
/// keys spell it) are compared, the ones the file can drop or supersede: the Runtime refuses a file
/// that would do so to any other (`other_instances_affected`), and while it runs anyone may set or
/// clear one of another instance between the two reads. Each such instruction of `recorded` (read
/// just before the apply was sent, as S0 records them) must be in effect after it (`actual`) with its
/// value; one set on the instance meanwhile is no fault of the file's. No start reports the keys it
/// did not restore, so `dropped` are those of the recorded ones that no instruction in effect names:
/// dropped, or superseded by the file. With no `instance_id` every recorded instruction is compared
/// so. `None` when nothing was recorded.
pub(crate) fn instructions_after_apply(
    recorded: Option<&Value>,
    actual: &[(String, String)],
    instance_id: Option<&str>,
) -> Option<CheckRow> {
    let own = instance_id.map(|id| instance_key(id, ""));
    let of_the_change = |instructions: &[(String, String)]| {
        instructions
            .iter()
            .filter(|(key, _)| own.as_ref().is_none_or(|own| key.starts_with(own.as_str())))
            .cloned()
            .collect::<Vec<_>>()
    };
    let expected = of_the_change(&hold::instructions_of(recorded?));
    let actual = of_the_change(actual);
    let kept = expected
        .iter()
        .all(|instruction| actual.contains(instruction));
    let dropped = expected
        .iter()
        .filter(|(key, _)| !actual.iter().any(|(kept, _)| kept == key))
        .map(|(key, _)| Value::String(key.clone()))
        .collect();
    Some(instructions_row(kept, &expected, &actual, dropped))
}

/// The ids of the failed fail-class checks.
pub(crate) fn failed(rows: &[CheckRow]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.fails_class())
        .map(|row| row.id.to_owned())
        .collect()
}

/// How many checks did not pass (a mismatch the caveat `post_check_mismatch` counts).
pub(crate) fn mismatched(rows: &[CheckRow]) -> usize {
    rows.iter()
        .filter(|row| row.result == CheckResult::Fail)
        .count()
}

/// The rows as the journal and the result list them.
pub(crate) fn values(rows: &[CheckRow]) -> Vec<Value> {
    rows.iter()
        .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
        .collect()
}

/// The keys an update adds: those of the plan's defaults diff the live build's defaults lack.
pub(crate) fn added_keys(plan: Option<&Value>) -> Vec<String> {
    plan.and_then(|plan| plan.get("defaults_diff"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("live").is_none_or(Value::is_null))
        .filter_map(|row| row.get("key")?.as_str().map(str::to_owned))
        .collect()
}

/// The SHA-256 of the root's configuration file as `state.json` spells it.
pub(crate) fn config_sha256(path: &Path) -> String {
    files::read_all(path)
        .map(|bytes| format!("sha256:{}", files::sha256_bytes(&bytes)))
        .unwrap_or_default()
}

/// Workflow #454 (review of #1679): the configuration the restarted Runtime was given, the root's
/// file at `path` as the checks read it: after the swap of `config replace`, `config restore` or
/// `instance add` the new file, which `loaded` (read when the command began) is not. A file that
/// cannot be read or parsed now is judged as `loaded` holds it; its SHA-256 then is not the one the
/// operation began with, which fails `config`.
pub(crate) fn given_config(path: &Path, loaded: &Value) -> Value {
    files::read_all(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(files::without_bom(&bytes)).ok())
        .unwrap_or_else(|| loaded.clone())
}

/// Workflow #454 (register §1.348): whether what a running Runtime's own start found (its
/// `config.start` fact's row, `runtime::ConfigSeen::start`) says its epoch is the root's first,
/// the epoch `epoch` (S0's) only: the start found no earlier start (`first_start`) and seeded
/// (`tagged_state` `seed`), so it wrote no seeding marker and the root's next start seeds by design
/// (LN-4). A row that says otherwise (a later start), lacks a member, or is of another epoch (one
/// an earlier start left, under a build that does not record it again) is no first epoch.
pub(crate) fn first_epoch_of(report: &Value, epoch: Option<&str>) -> bool {
    epoch.is_some_and(|epoch| report["owner_epoch"].as_str() == Some(epoch))
        && report["first_start"].as_bool() == Some(true)
        && report["tagged_state"].as_str() == Some("seed")
}
