// SPDX-License-Identifier: AGPL-3.0-only

//! Read-only observation for one tick: the installation (a single-location root, Workflow #390
//! WD-1), its configuration's state root, the owner lock and journal,
//! runtime-info, the logs' terminal outcomes, the installer's writer lock and
//! the Runtime processes under the root. Nothing here writes, and the owner journal is never
//! locked.

use super::decide::{
    Journal, LiveOwner, Observed, OwnerLock, OwnerRecord, RuntimeProcess, Terminal,
};
use super::state::WatchdogState;
use super::{io_failure, json_failure, powershell};
use crate::codes::{ActingctlCode, InstallLocation};
use crate::packs::ROOT_CONFIG_FILE;
use crate::process_probe::NamedProcess;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome, OutcomeEnvelope, RawSource};
use actingcommand_contract::{
    ChannelVia, EventActor, EventSource, OWNER_JOURNAL_LIMIT, RUNTIME_INFO_FILE, RequestId,
    RuntimeChannel,
};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::{front, locate};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_config::adb_gate::AdbGateConfig;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The journal the Runtime owner guard appends to (runtime-host `OWNER_FILE_NAME`).
const OWNER_JOURNAL_FILE: &str = "owner.lock";
const OWNER_SCHEMA_V1: &str = "actingcommand.runtime-owner.v1";
const OWNER_SCHEMA_V2: &str = "actingcommand.runtime-owner.v2";
const OWNER_CHECKPOINT_SCHEMA: &str = "actingcommand.runtime-owner-checkpoint.v1";
/// The installer holds this file exclusively for every installation or configuration write.
const WRITER_LOCK: &str = "install/writer.lock";
/// The tail of a candidate log that is searched for its terminal outcome.
const LOG_TAIL_BYTES: u64 = 64 * 1024;
/// Workflow #381 A R5b: how many owners before the last one a formal close without a log looks
/// back over (an installer's chained installs leave a few maintenance owners in between).
const LOOKBACK_OWNERS: usize = 16;
const MAX_RUNTIME_INFO_BYTES: u64 = 64 * 1024;
pub const RUNTIME_IMAGE: &str = "actingcommand-actingd.exe";
const HEALTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Workflow #390 WD-1: the file in `<root>\runtime` that marks an executable root
/// (`packs::executable_install_root`).
const BUILD_MANIFEST: &str = "BUILD-MANIFEST.json";
/// The bound of the root's configuration.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// The installation this tick supervises: a single-location root, whose
/// `<root>\runtime\BUILD-MANIFEST.json` is a file and whose configuration is
/// `<root>\actingd.config.json` (Workflow #390 WD-1). Since 0.12.200 there is no other
/// (`contracts/install-cli.md`, "A root of the A/B layout").
pub struct Installation {
    pub root: PathBuf,
    /// The ordinary spelling handed to children, cmd, WMI and the task (review L7).
    pub root_plain: PathBuf,
    pub config_plain: PathBuf,
    pub state_root: PathBuf,
    /// #411 A66: the start window of the configuration (`watchdog.start_window_ms`).
    pub start_window_ms: u64,
    /// Since 0.12.196: the port of the adb server (`adb_gate.server_port`). A tick looks after the adb
    /// gate while it is not adb's own; since 0.12.197: and has it judge by the section's rules while no
    /// Runtime runs, which tells it the ones in effect itself.
    pub adb_gate: AdbGateConfig,
}

impl Installation {
    /// Workflow #390 WD-1: the single-location root at `root_argument`; a root without
    /// `<root>\runtime\BUILD-MANIFEST.json` is `watchdog_layout_unknown`. Since 0.12.200 an A/B
    /// installation, of this process or of the root (its `install\active.json` is there, whatever it
    /// holds), is refused as the installer refuses it: `install_command_refused`,
    /// `layout_ab_unsupported`.
    pub fn resolve(root_argument: &Path) -> Result<Self, Outcome> {
        let root = canonical_root(root_argument)?;
        locate::refuse_ab_process(InstallLocation::Start)?;
        locate::refuse_ab_root(InstallLocation::Start, &plain_path(&root))?;
        if !root.join("runtime").join(BUILD_MANIFEST).is_file() {
            return Err(Outcome::new(ActingctlCode::WatchdogLayoutUnknown).path(plain_path(&root)));
        }
        let config_plain = plain_path(&root.join(ROOT_CONFIG_FILE));
        let bytes = root_config_bytes(&root.join(ROOT_CONFIG_FILE), &config_plain)?;
        let (state_root, start_window_ms) = configured(&bytes, &config_plain)?;
        Ok(Self {
            state_root,
            start_window_ms,
            adb_gate: adb_gate(&bytes, &config_plain)?,
            root_plain: plain_path(&root),
            config_plain,
            root,
        })
    }

    // Workflow #389 MCP-10: the fixed entry is `start::Target::entry`, shared with `actingctl start`.

    /// Review M3: `install\active.json` looked for again under the shared writer lock, so it cannot
    /// appear before the fixed entry starts. Workflow #390 WD-1: one that appeared, whatever it holds,
    /// is a changed selection, for which the tick steps aside.
    pub fn selection_unchanged(&self) -> Result<bool, Outcome> {
        // Whether install\active.json is there cannot be told before the start.
        actingcommand_contract::install_selection_file(&self.root)
            .map(|selection| selection.is_none())
            .map_err(|error| Outcome::new(error.code()))
    }
}

fn canonical_root(root_argument: &Path) -> Result<PathBuf, Outcome> {
    fs::canonicalize(root_argument).map_err(|error| {
        io_failure(
            ActingctlCode::WatchdogRootUnavailable,
            root_argument,
            &error,
            IoOp::Canonicalize,
        )
    })
}

/// A single-location root's configuration: one that cannot be opened or read, or is larger than
/// the bound, is `watchdog_config_unreadable` (`path`, and `limit_bytes` when larger).
fn root_config_bytes(path: &Path, config_plain: &Path) -> Result<Vec<u8>, Outcome> {
    let unreadable = |error: &std::io::Error, op: IoOp| {
        io_failure(
            ActingctlCode::WatchdogConfigUnreadable,
            config_plain,
            error,
            op,
        )
    };
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| unreadable(&error, IoOp::Open))?
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error, IoOp::Read))?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(Outcome::new(ActingctlCode::WatchdogConfigUnreadable)
            .path(config_plain)
            .limit_bytes(MAX_CONFIG_BYTES));
    }
    Ok(bytes)
}

/// A configuration's `state_root` and its start window in milliseconds: a document that is not
/// JSON is `watchdog_config_unreadable`, one without an absolute `state_root`
/// `watchdog_state_root_invalid`, each with its `path`. #411 A66: the start window is its
/// `watchdog.start_window_ms`, else the defaults file's; a value outside its type or range is
/// the configuration's own refusal, `config_value_invalid` with the key.
pub fn configured(bytes: &[u8], config: &Path) -> Result<(PathBuf, u64), Outcome> {
    let document = document_of(bytes, config)?;
    // The config's state_root must be an absolute path.
    let state_root = document
        .get("state_root")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| Outcome::new(ActingctlCode::WatchdogStateRootInvalid).path(config))?;
    let start_window_ms = actingcommand_runtime_config::watchdog::start_window_ms(&document)
        .map_err(|failure| failure.outcome())?;
    Ok((state_root, start_window_ms))
}

fn document_of(bytes: &[u8], config: &Path) -> Result<Value, Outcome> {
    serde_json::from_slice(bytes).map_err(|error| {
        Outcome::new(ActingctlCode::WatchdogConfigUnreadable)
            .path(config)
            .caused_by(json_failure(&error))
    })
}

/// Since 0.12.196: a configuration's `adb_gate` section, what it does not name the defaults file's; a
/// value that is none of its key's is the configuration's own refusal, `config_value_invalid` with the
/// key.
fn adb_gate(bytes: &[u8], config: &Path) -> Result<AdbGateConfig, Outcome> {
    actingcommand_runtime_config::adb_gate::of_file(&document_of(bytes, config)?)
        .map_err(|failure| failure.outcome())
}

/// The canonical installation root carries the Windows verbatim prefix; cmd, WMI, the task
/// definition and child working directories take the ordinary spelling of the same path.
pub fn plain_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else if let Some(drive) = text
        .strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
    {
        PathBuf::from(drive)
    } else {
        path.to_path_buf()
    }
}

pub fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// L and J. A read refused by the owner's lock (os error 33, WouldBlock elsewhere) is Locked;
/// only complete lines count, so a torn tail of an append in progress is ignored.
pub fn owner_journal(state_root: &Path) -> Result<(OwnerLock, Journal), Outcome> {
    read_owner_journal(state_root).map(|(lock, journal, _)| (lock, journal))
}

/// L and J, with the bytes of an unlocked journal (R5b looks back in them). An unreadable
/// journal is `watchdog_journal_unreadable` (`path`); an unrecognised last record carries
/// `watchdog_journal_unrecognised` with the journal's `path`.
fn read_owner_journal(state_root: &Path) -> Result<(OwnerLock, Journal, Vec<u8>), Outcome> {
    let path = state_root.join(OWNER_JOURNAL_FILE);
    let unreadable = |error: &std::io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogJournalUnreadable, &path, error, op)
    };
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok((OwnerLock::Missing, Journal::Absent, Vec::new()));
        }
        Err(error) => return Err(unreadable(&error, IoOp::Open)),
    };
    let modified_unix_ms = file
        .metadata()
        .and_then(|metadata| metadata.modified())
        .map(unix_ms)
        .map_err(|error| unreadable(&error, IoOp::Metadata))?;
    let mut bytes = Vec::new();
    match file.take(OWNER_JOURNAL_LIMIT + 1).read_to_end(&mut bytes) {
        Err(error) if error.kind() == ErrorKind::WouldBlock || error.raw_os_error() == Some(33) => {
            return Ok((OwnerLock::Locked, Journal::Absent, Vec::new()));
        }
        Err(error) => return Err(unreadable(&error, IoOp::Read)),
        Ok(_) if bytes.len() as u64 > OWNER_JOURNAL_LIMIT => {
            return Err(Outcome::new(ActingctlCode::WatchdogJournalUnreadable)
                .path(&path)
                .limit_bytes(OWNER_JOURNAL_LIMIT));
        }
        Ok(_) => {}
    }
    let journal = match parse_journal(&bytes, modified_unix_ms) {
        Journal::Unrecognised { failure } => Journal::Unrecognised {
            failure: failure.path(&path),
        },
        journal => journal,
    };
    Ok((OwnerLock::Unlocked, journal, bytes))
}

pub fn parse_journal(bytes: &[u8], modified_unix_ms: u64) -> Journal {
    let complete = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |end| end + 1);
    let text = match std::str::from_utf8(&bytes[..complete]) {
        Ok(text) => text,
        Err(error) => return unrecognised(not_utf8(&error)),
    };
    let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) else {
        return Journal::Absent;
    };
    let record = serde_json::from_str::<Value>(line)
        .map_err(|error| journal_unrecognised().caused_by(json_failure(&error)))
        .and_then(|value| owner_line(&value));
    match record {
        Ok(record) => Journal::Record {
            record,
            modified_unix_ms,
        },
        Err(failure) => unrecognised(failure),
    }
}

/// The journal's owner records, oldest first: a checkpoint's `last_record` and the physical
/// records. A complete line that is no owner record is `watchdog_journal_unrecognised`.
fn owner_lines(bytes: &[u8]) -> Result<Vec<OwnerRecord>, Outcome> {
    let complete = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |end| end + 1);
    let text = std::str::from_utf8(&bytes[..complete]).map_err(|error| not_utf8(&error))?;
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let value: Value = serde_json::from_str(line)
                .map_err(|error| journal_unrecognised().caused_by(json_failure(&error)))?;
            owner_line(&value)
        })
        .collect()
}

/// Workflow #381 A R5b: each owner's last record, oldest first: one entry per run of
/// consecutive records of one epoch ([`owner_lines`]).
fn owner_blocks(bytes: &[u8]) -> Result<Vec<OwnerRecord>, Outcome> {
    let mut owners: Vec<OwnerRecord> = Vec::new();
    for record in owner_lines(bytes)? {
        match owners.last_mut() {
            Some(last) if last.owner_epoch == record.owner_epoch => *last = record,
            _ => owners.push(record),
        }
    }
    Ok(owners)
}

/// What became of the starts made on a state root since ([`starts_since`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Starts {
    /// None took the state root: nobody did, or offline commands alone.
    None,
    /// At least one took the state root, and nothing says that any was ready.
    Unready,
    /// A Runtime was ready: it ran.
    Ready,
}

/// Since 0.12.205 (`contracts/install-cli.md`, "Settling a change whose Runtime is gone"): what became
/// of the starts made on `state_root` after the owner `owner_epoch`, which is gone: those of the owners
/// the journal holds after that one ([`owners_after`]).
///
/// The journal does not say which of them ran: `ledger-maintenance` and `claim-state-root` open an epoch
/// of their own with no Runtime, one ended half way leaves it open, and a start that took the state root
/// and failed before it was ready leaves the records one that ran leaves. A start's log does, by the
/// line actingd writes once it is ready ([`start_logged`]), with the owner's process id and in a log
/// written since that owner opened. An owner without such a log did not run; that it was a start all the
/// same is said by its records, or by the line a start writes once it holds the state root. One that
/// holds the lock now counts as ready unread: nothing is to be moved under it.
///
/// A log that cannot be read is the failure, unless another one says that a Runtime ran.
pub fn starts_since(
    state_root: &Path,
    log_directories: &[PathBuf],
    owner_epoch: &str,
) -> Result<Starts, Outcome> {
    let (lock, _, bytes) = read_owner_journal(state_root)?;
    if lock == OwnerLock::Locked {
        return Ok(Starts::Ready);
    }
    let owners = owners_after(&bytes, owner_epoch)
        .map_err(|failure| failure.path(state_root.join(OWNER_JOURNAL_FILE)))?;
    if owners.is_empty() {
        return Ok(Starts::None);
    }
    let mut starts = if owners.iter().any(|owner| owner.a_start) {
        Starts::Unready
    } else {
        Starts::None
    };
    let mut unread = None;
    for (path, modified) in candidate_logs(log_directories, &FileTimes)? {
        let pids = owners
            .iter()
            .filter(|owner| owner.started_at_unix_ms <= modified)
            .map(|owner| owner.pid)
            .collect::<Vec<_>>();
        // The candidate logs come newest first.
        if pids.is_empty() {
            break;
        }
        match start_logged(&path, &pids) {
            Ok(Starts::Ready) => return Ok(Starts::Ready),
            Ok(Starts::Unready) => starts = Starts::Unready,
            Ok(Starts::None) => {}
            Err(failure) => unread = unread.or(Some(failure)),
        }
    }
    unread.map_or(Ok(starts), Err)
}

/// An owner after the one asked about ([`owners_after`]).
struct LaterOwner {
    started_at_unix_ms: u64,
    pid: u32,
    /// Whether it wrote more than its opening and its close, as no offline command does.
    a_start: bool,
}

/// The owners the journal holds after the last record of `owner_epoch`. Of a journal that does not hold
/// that one, begun anew since, every owner.
fn owners_after(bytes: &[u8], owner_epoch: &str) -> Result<Vec<LaterOwner>, Outcome> {
    let records = owner_lines(bytes)?;
    let asked = records
        .iter()
        .rposition(|record| record.owner_epoch == owner_epoch);
    let (mut owners, later) = match asked {
        Some(last) => (Vec::new(), last + 1),
        None => (folded_after(bytes, owner_epoch)?, 0),
    };
    owners.extend(
        records[later..]
            .chunk_by(|one, next| one.owner_epoch == next.owner_epoch)
            .map(|owner| LaterOwner {
                started_at_unix_ms: owner[0].started_at_unix_ms,
                pid: owner[0].pid,
                a_start: match owner {
                    [_] => false,
                    [_, second] => second.active,
                    _ => true,
                },
            }),
    );
    Ok(owners)
}

/// [`owners_after`] among the owners whose records a later one folded into the checkpoint, which keeps a
/// summary of each (`contracts/owner-journal.md`, "Checkpoint"): without them a Runtime that ran for
/// days is not seen once a start after it folds the journal and fails. Empty without a checkpoint.
fn folded_after(bytes: &[u8], owner_epoch: &str) -> Result<Vec<LaterOwner>, Outcome> {
    let first = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let Some(checkpoint) = serde_json::from_slice::<Value>(first)
        .ok()
        .filter(|line| line["schema_version"] == OWNER_CHECKPOINT_SCHEMA)
    else {
        return Ok(Vec::new());
    };
    let epochs = checkpoint["epochs"]
        .as_array()
        .ok_or_else(journal_unrecognised)?;
    let asked = epochs
        .iter()
        .find(|epoch| epoch_text(&epoch["owner_epoch"]).as_deref() == Some(owner_epoch));
    let number =
        |epoch: &Value, member: &str| epoch[member].as_u64().ok_or_else(journal_unrecognised);
    let asked = asked
        .map(|epoch| number(epoch, "final_revision"))
        .transpose()?;
    let mut owners = Vec::new();
    for epoch in epochs {
        let pid = u32::try_from(number(epoch, "pid")?).map_err(|_| journal_unrecognised())?;
        // Any revision is past `None`, a checkpoint that does not name the one asked about.
        let first = number(epoch, "first_revision")?;
        if Some(first) > asked {
            let after_opening = number(epoch, "final_revision")?.saturating_sub(first);
            let open = epoch["last_active"]
                .as_bool()
                .ok_or_else(journal_unrecognised)?;
            owners.push(LaterOwner {
                started_at_unix_ms: number(epoch, "started_at_unix_ms")?,
                pid,
                a_start: after_opening > 1 || (after_opening == 1 && open),
            });
        }
    }
    Ok(owners)
}

/// The line, up to its values, a start writes on stdout once it holds the state root and before any
/// device opens (`contracts/nemu-owned-resource-close.md`).
const STATE_ROOT_TAKEN_LINE: &str = "actingd vendor_output ";

/// What the start's log at `path` says of its start: ready when it holds the ready line of a process of
/// `pids`, and one that took the state root when it holds that line alone. A start writes the ready line
/// once, before all a Runtime writes while it runs, so the log is read from its beginning up to it. An
/// unreadable log is `watchdog_log_unreadable` (`path`).
fn start_logged(path: &Path, pids: &[u32]) -> Result<Starts, Outcome> {
    let unreadable = |error: &std::io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogLogUnreadable, path, error, op)
    };
    let file = File::open(path).map_err(|error| unreadable(&error, IoOp::Open))?;
    let mut log = BufReader::new(file);
    let mut line = Vec::new();
    let mut said = Starts::None;
    loop {
        line.clear();
        let read = log
            .read_until(b'\n', &mut line)
            .map_err(|error| unreadable(&error, IoOp::Read))?;
        if read == 0 {
            return Ok(said);
        }
        let line = String::from_utf8_lossy(&line);
        if ready_pid(&line).is_some_and(|pid| pids.contains(&pid)) {
            return Ok(Starts::Ready);
        }
        if line.starts_with(STATE_ROOT_TAKEN_LINE) {
            said = Starts::Unready;
        }
    }
}

/// The process id a log's line says is ready; `None` of any other line.
fn ready_pid(line: &str) -> Option<u32> {
    let envelope = line.trim().strip_prefix("OUTCOME actingd: ")?;
    let outcome = serde_json::from_str::<OutcomeEnvelope>(envelope)
        .ok()?
        .into_outcome();
    if !names_ready(&outcome) {
        return None;
    }
    let pid = outcome.value("pid").and_then(Value::as_u64)?;
    u32::try_from(pid).ok()
}

/// Whether `outcome` is the daemon line of a Runtime that is ready: actingd writes it after the policy's
/// first cycle, past everything a start can still fail on. Its code is actingd's, which this crate does
/// not depend on, so this one function spells it (the outcome guard's standing entry of it).
fn names_ready(outcome: &Outcome) -> bool {
    outcome.code().as_str() == "runtime_ready"
}

fn journal_unrecognised() -> Outcome {
    Outcome::new(ActingctlCode::WatchdogJournalUnrecognised)
}

/// A journal that is not UTF-8: the decoder's message as `foreign_data_error`.
fn not_utf8(error: &std::str::Utf8Error) -> Outcome {
    journal_unrecognised().caused_by(
        Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Other)
            .raw_text(error.to_string()),
    )
}

/// The owner record of one journal line: a v1 or v2 record, or a checkpoint's `last_record`.
/// Another schema is unrecognised with its `declared_schema`; a line without one, or a record
/// that lacks a required field, is unrecognised.
fn owner_line(value: &Value) -> Result<OwnerRecord, Outcome> {
    let value = match value["schema_version"].as_str() {
        Some(OWNER_SCHEMA_V1 | OWNER_SCHEMA_V2) => value,
        Some(OWNER_CHECKPOINT_SCHEMA) => &value["last_record"],
        Some(other) => return Err(journal_unrecognised().declared_schema(other)),
        None => return Err(journal_unrecognised()),
    };
    owner_record(value).ok_or_else(journal_unrecognised)
}

/// Workflow #381 A R5b: among the `LOOKBACK_OWNERS` owners before the last one, the newest whose
/// epoch a candidate log covers (modified from its start to its close plus the clock slack; an
/// owner without a close ends where the next one starts), and the terminal outcome of the
/// newest such log, if it holds one (Workflow #378 A6a: it was the FATAL line). `logs` are the
/// candidate logs, newest first.
fn earlier_owner_terminal(
    logs: &[(PathBuf, u64)],
    owners: &[OwnerRecord],
    root: Option<&Path>,
) -> Result<Option<Terminal>, Outcome> {
    let Some((last, earlier)) = owners.split_last() else {
        return Ok(None);
    };
    let mut next_started = last.started_at_unix_ms;
    for owner in earlier.iter().rev().take(LOOKBACK_OWNERS) {
        let end = owner
            .closed_at_unix_ms
            .unwrap_or(next_started)
            .saturating_add(super::decide::CLOCK_SLACK_MS);
        // The candidate logs come newest first.
        if let Some((path, _)) = logs
            .iter()
            .find(|(_, modified)| *modified >= owner.started_at_unix_ms && *modified <= end)
        {
            let tail = read_tail(path)?;
            return Ok(terminal_outcome(&tail, root).map(|outcome| Terminal {
                log: plain_path(path).display().to_string(),
                outcome,
            }));
        }
        next_started = owner.started_at_unix_ms;
    }
    Ok(None)
}

fn unrecognised(failure: Outcome) -> Journal {
    Journal::Unrecognised { failure }
}

fn owner_record(value: &Value) -> Option<OwnerRecord> {
    let schema_version = value["schema_version"].as_str()?;
    if !matches!(schema_version, OWNER_SCHEMA_V1 | OWNER_SCHEMA_V2) {
        return None;
    }
    Some(OwnerRecord {
        schema_version: schema_version.to_owned(),
        owner_epoch: epoch_text(&value["owner_epoch"])?,
        pid: u32::try_from(value["pid"].as_u64()?).ok()?,
        started_at_unix_ms: value["started_at_unix_ms"].as_u64()?,
        active: value["active"].as_bool()?,
        closed_at_unix_ms: value["closed_at_unix_ms"].as_u64(),
        resource_disposition: value["resource_disposition"].as_str().map(str::to_owned),
    })
}

fn epoch_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

/// L, J and F of one state root, the owner observation the decision rows read; `live` is left to
/// the caller. F, the terminal outcome, is searched only for an unlocked journal with a record,
/// among the logs in `log_directories` (Workflow #381 A: a state root a test wrote is read the
/// same way, I7). `root` is the supervised installation: a terminal outcome that names another
/// installation's `install_root` is not this root's (Workflow #378 A6a, model section 8.2 N4).
/// `start_window_ms` is the installation's start window (#411 A66), which bounds the open start
/// an answering owner may belong to. The candidate logs' times are read from the files
/// themselves ([`FileTimes`], WD-MT).
pub fn observe_owner(
    state_root: &Path,
    log_directories: &[PathBuf],
    root: Option<&Path>,
    start_window_ms: u64,
) -> Result<Observed, Outcome> {
    observe_owner_with(
        state_root,
        log_directories,
        root,
        start_window_ms,
        &FileTimes,
    )
}

/// [`observe_owner`] with the seam the candidate logs' modification times are read through
/// (WD-MT, Workflow #421). The logs are listed once, for an unlocked journal with a record: F,
/// the close's log evidence and R5b all read that one list. (`status` lists them once more, the
/// same way, after it decides a formal close: [`close_logged`].)
pub fn observe_owner_with(
    state_root: &Path,
    log_directories: &[PathBuf],
    root: Option<&Path>,
    start_window_ms: u64,
    times: &dyn LogTimes,
) -> Result<Observed, Outcome> {
    let (lock, journal, bytes) = read_owner_journal(state_root)?;
    let logs = match (&lock, &journal) {
        (OwnerLock::Unlocked, Journal::Record { .. }) => candidate_logs(log_directories, times)?,
        _ => Vec::new(),
    };
    let terminal = match (&lock, &journal) {
        (
            OwnerLock::Unlocked,
            Journal::Record {
                modified_unix_ms, ..
            },
        ) => newest_terminal(
            &logs,
            modified_unix_ms.saturating_sub(super::decide::CLOCK_SLACK_MS),
            root,
        )?,
        _ => None,
    };
    // R5b: a formal close that no log covers looks back to the owners before it.
    let earlier_terminal = match (&lock, &journal) {
        (OwnerLock::Unlocked, Journal::Record { record, .. })
            if terminal.is_none() && !record.active =>
        {
            let logged = match record.closed_at_unix_ms {
                Some(closed_at) => logged_during(&logs, record.started_at_unix_ms, closed_at),
                None => false,
            };
            if logged {
                None
            } else {
                let owners = owner_blocks(&bytes)
                    .map_err(|failure| failure.path(state_root.join(OWNER_JOURNAL_FILE)))?;
                earlier_owner_terminal(&logs, &owners, root)?
            }
        }
        _ => None,
    };
    Ok(Observed {
        lock,
        live: None,
        journal,
        terminal,
        earlier_terminal,
        start_window_ms,
    })
}

/// I, parsed tolerantly for reporting; `None` when absent or unreadable.
pub fn runtime_info(state_root: &Path) -> Option<Value> {
    let mut bytes = Vec::new();
    File::open(state_root.join(RUNTIME_INFO_FILE))
        .ok()?
        .take(MAX_RUNTIME_INFO_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    Some(serde_json::json!({
        "pid": value["pid"],
        "owner_epoch": value["owner_epoch"],
        "started_at_unix_ms": value["started_at_unix_ms"],
    }))
}

/// Review M1: alive means the owner named by runtime-info answers a health request; an owner
/// that does not is the client's failure (`RuntimeClientError::outcome`). Workflow #434
/// LAB-6S2-B1: the probe sends `Health` and `BindChannel` only, with the CLI's envelope, and
/// declares `initiator`, the word of the program that probes ([`probe_config`]).
pub fn live_owner(
    state_root: &Path,
    timeout: Option<Duration>,
    initiator: Option<Initiator>,
) -> Result<LiveOwner, Outcome> {
    let client = RuntimeClient::connect(probe_config(state_root, timeout, initiator))
        .map_err(|error| error.outcome())?;
    let info = client.runtime_info();
    Ok(LiveOwner {
        pid: info.pid(),
        owner_epoch: epoch_text(&serde_json::to_value(info.owner_epoch()).unwrap_or_default())
            .unwrap_or_default(),
        started_at_unix_ms: info.started_at_unix_ms(),
    })
}

/// Workflow #434 LAB-6S2-B1: the configuration of the probe's connection to the Runtime of
/// `state_root`, waiting at most `timeout` (the probe's own bound without one). It keeps the
/// envelope (Cli, Cli) it sent on 0.12.58 and binds as `lab_ops::front::cli_envelope` says: the
/// Lab channel with `initiator` (`Lab-看门狗` for actingwatch, the word of the Lab program that
/// reads the watchdog's status), or, without a word, the CLI channel as on 0.12.58 (actingctl's
/// `watchdog`, `start`, `restart`, `install` and `overview`, until LAB-6S2-B2, since which they
/// declare actingctl's `Lab-CLI`, and today's MCP server's overview `Lab-MCP`).
pub fn probe_config(
    state_root: &Path,
    timeout: Option<Duration>,
    initiator: Option<Initiator>,
) -> RuntimeClientConfig {
    front::cli_envelope(state_root, initiator).with_io_timeout(timeout.unwrap_or(HEALTH_TIMEOUT))
}

/// WD-MT (Workflow #421, INV-1119): where a candidate log's modification time is read. A
/// directory listing's own entry data (`DirEntry::metadata`; on Windows what FindNextFile
/// returns) is the directory entry, which NTFS does not refresh as the file is written: it
/// catches up when the last handle to the writing file object closes, or when any other process
/// opens and closes the file. On 2026-10-29 an adb server that had inherited actingd's stdout
/// and stderr kept the err log open, its entry stayed at the log's creation time, and a stop
/// that ended in an error was read as a formal close for 35 minutes. The time is therefore read
/// from the file itself, not from the directory listing.
pub trait LogTimes {
    /// The modification time of the file at `path`, read from the file; `Ok(None)` when no
    /// regular file is there (it went away after the listing, or it is a directory).
    fn modified_unix_ms(&self, path: &Path) -> std::io::Result<Option<u64>>;
}

/// The file system: `fs::metadata` opens the file without data access (so no sharing mode of
/// the writer refuses it) and reads its time and size through that handle, the values every
/// open handle of the file shares. Only when that open is refused as access denied (an access
/// control list that denies reading the file's attributes) does Rust's std fall back to the
/// directory entry's data.
pub struct FileTimes;

impl LogTimes for FileTimes {
    fn modified_unix_ms(&self, path: &Path) -> std::io::Result<Option<u64>> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => {
                Ok(Some(metadata.modified().map(unix_ms).unwrap_or(0)))
            }
            Ok(_) => Ok(None),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// The logs a terminal outcome is searched in: `actingd-*.log` in the given directories (the root for
/// acsetup, a logon script and an operator's restart script; `<root>\watchdog` for the
/// watchdog's own starts; the console's log directory), newest first by the time `times` reads
/// from each file (WD-MT). A log whose time cannot be read is `watchdog_log_unreadable`
/// (`path`).
fn candidate_logs(
    directories: &[PathBuf],
    times: &dyn LogTimes,
) -> Result<Vec<(PathBuf, u64)>, Outcome> {
    let mut logs = Vec::new();
    for directory in directories {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(io_failure(
                    ActingctlCode::WatchdogLogDirectoryUnreadable,
                    directory,
                    &error,
                    IoOp::ReadDir,
                ));
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(name.starts_with("actingd-") && name.ends_with(".log")) {
                continue;
            }
            let path = entry.path();
            let modified = times.modified_unix_ms(&path).map_err(|error| {
                io_failure(
                    ActingctlCode::WatchdogLogUnreadable,
                    &path,
                    &error,
                    IoOp::Metadata,
                )
            })?;
            if let Some(modified) = modified {
                logs.push((path, modified));
            }
        }
    }
    logs.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    Ok(logs)
}

/// F: the terminal outcome of the newest candidate log modified at or after `since_unix_ms`
/// that holds one of this root (Workflow #378 A6a, model section 7.5: it was the newest FATAL
/// line; a lost start race, `owner_conflict`, is an error terminal like any other).
pub fn terminal_after(
    directories: &[PathBuf],
    since_unix_ms: u64,
    root: Option<&Path>,
) -> Result<Option<Terminal>, Outcome> {
    newest_terminal(
        &candidate_logs(directories, &FileTimes)?,
        since_unix_ms,
        root,
    )
}

/// [`terminal_after`] among listed candidate logs, newest first.
fn newest_terminal(
    logs: &[(PathBuf, u64)],
    since_unix_ms: u64,
    root: Option<&Path>,
) -> Result<Option<Terminal>, Outcome> {
    for (path, modified) in logs {
        if *modified < since_unix_ms {
            break;
        }
        let tail = read_tail(path)?;
        if let Some(outcome) = terminal_outcome(&tail, root) {
            return Ok(Some(Terminal {
                log: plain_path(path).display().to_string(),
                outcome,
            }));
        }
    }
    Ok(None)
}

/// Workflow #378 A6a (model sections 2.4, 7.5): the terminal outcome of each start that counts
/// against the budget, oldest first, read from the log the watchdog gave it; `None` for a start
/// whose log is gone, unreadable or holds no terminal outcome.
pub fn start_terminals(state: &WatchdogState, now_unix_ms: u64) -> Vec<Option<Outcome>> {
    super::decide::budget_starts(state, now_unix_ms)
        .into_iter()
        .map(|start| {
            read_tail(Path::new(&start.log))
                .ok()
                .and_then(|tail| terminal_outcome(&tail, None))
        })
        .collect()
}

/// Review M2 (ii): a formal close is `logged` when some candidate log was written during the
/// closed epoch (actingd prints its ready line after it takes the owner lock).
pub fn close_logged(
    directories: &[PathBuf],
    started_at_unix_ms: u64,
    closed_at_unix_ms: u64,
) -> Result<bool, Outcome> {
    Ok(logged_during(
        &candidate_logs(directories, &FileTimes)?,
        started_at_unix_ms,
        closed_at_unix_ms,
    ))
}

/// [`close_logged`] among listed candidate logs.
fn logged_during(logs: &[(PathBuf, u64)], started_at_unix_ms: u64, closed_at_unix_ms: u64) -> bool {
    logs.iter().any(|(_, modified)| {
        *modified >= started_at_unix_ms
            && *modified <= closed_at_unix_ms.saturating_add(super::decide::CLOCK_SLACK_MS)
    })
}

/// A log's tail; an unreadable log is `watchdog_log_unreadable` (`path`).
fn read_tail(path: &Path) -> Result<String, Outcome> {
    let unreadable = |error: &std::io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogLogUnreadable, path, error, op)
    };
    let mut file = File::open(path).map_err(|error| unreadable(&error, IoOp::Open))?;
    let length = file
        .metadata()
        .map_err(|error| unreadable(&error, IoOp::Metadata))?
        .len();
    file.seek(SeekFrom::Start(length.saturating_sub(LOG_TAIL_BYTES)))
        .map_err(|error| unreadable(&error, IoOp::Seek))?;
    let mut bytes = Vec::new();
    file.take(LOG_TAIL_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error, IoOp::Read))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Workflow #378 A6a (model section 7.5): a log tail's terminal outcome, its last `OUTCOME
/// actingd:` or `OUTCOME acforward:` line that holds an envelope, as received. With `root`, an
/// outcome naming another installation's `install_root` (a fallback-log line of another root's
/// start, N4) is not this root's terminal outcome; a line without `install_root` is every
/// root's.
pub fn terminal_outcome(tail: &str, root: Option<&Path>) -> Option<Outcome> {
    let outcome = tail.lines().rev().find_map(|line| {
        let line = line.trim();
        let envelope = line
            .strip_prefix("OUTCOME actingd: ")
            .or_else(|| line.strip_prefix("OUTCOME acforward: "))?;
        serde_json::from_str::<OutcomeEnvelope>(envelope)
            .ok()
            .map(OutcomeEnvelope::into_outcome)
    })?;
    match root {
        Some(root) if names_other_root(&outcome, root) => None,
        _ => Some(outcome),
    }
}

/// Whether `outcome` is the report line an accepted shutdown request leaves in the daemon log,
/// before `runtime_stopped` (`contracts/runtime-interface.md`, "Who asked for an accepted
/// shutdown"). Its code is the runtime host's, which this crate does not depend on outside its
/// tests, so this one function spells it (the outcome guard's standing entry of it).
fn names_shutdown_accepted(outcome: &Outcome) -> bool {
    outcome.code().as_str() == "runtime_shutdown_accepted"
}

/// Who asked for an accepted shutdown and when, as its `runtime_shutdown_accepted` line says:
/// `requested_at_unix_ms` is the line's `at_unix_ms`; the words are the line's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownRequest {
    pub requested_at_unix_ms: u64,
    pub request_id: String,
    pub source: String,
    pub actor: String,
    pub channel: Option<String>,
    pub via: Option<String>,
}

/// What a log tail says of the last accepted shutdown request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShutdownLine {
    /// No `runtime_shutdown_accepted` line that holds an outcome envelope.
    Absent,
    Read(ShutdownRequest),
    /// The last one lacks the value `name`, or holds there no word of that value's vocabulary
    /// (for `request_id` no request id, for `at_unix_ms` no time).
    Unrecognised {
        name: &'static str,
    },
}

/// The last `runtime_shutdown_accepted` line of the log at `log`, read as F reads its terminal
/// outcome: its last 64 KiB, an `OUTCOME actingd:` line that holds no envelope passed over. An
/// unreadable log is `watchdog_log_unreadable` (`path`).
pub fn shutdown_accepted(log: &Path) -> Result<ShutdownLine, Outcome> {
    Ok(shutdown_line(&read_tail(log)?))
}

/// [`shutdown_accepted`] of a log tail.
pub fn shutdown_line(tail: &str) -> ShutdownLine {
    let Some(outcome) = tail.lines().rev().find_map(|line| {
        let envelope = line.trim().strip_prefix("OUTCOME actingd: ")?;
        serde_json::from_str::<OutcomeEnvelope>(envelope)
            .ok()
            .map(OutcomeEnvelope::into_outcome)
            .filter(names_shutdown_accepted)
    }) else {
        return ShutdownLine::Absent;
    };
    match shutdown_request(&outcome) {
        Ok(request) => ShutdownLine::Read(request),
        Err(UnreadValue(name)) => ShutdownLine::Unrecognised { name },
    }
}

/// The name of the value a `runtime_shutdown_accepted` line lacks or holds no word of its
/// vocabulary in ([`ShutdownLine::Unrecognised`]).
struct UnreadValue(&'static str);

/// The request a `runtime_shutdown_accepted` line names, or the name of a value it lacks or
/// cannot be read. `channel` and `via` may be absent; `source`, `actor`, `request_id` and
/// `at_unix_ms` may not.
fn shutdown_request(outcome: &Outcome) -> Result<ShutdownRequest, UnreadValue> {
    Ok(ShutdownRequest {
        source: word::<EventSource>(outcome, "source")?.ok_or(UnreadValue("source"))?,
        actor: word::<EventActor>(outcome, "actor")?.ok_or(UnreadValue("actor"))?,
        channel: word::<RuntimeChannel>(outcome, "channel")?,
        via: word::<ChannelVia>(outcome, "via")?,
        request_id: word::<RequestId>(outcome, "request_id")?.ok_or(UnreadValue("request_id"))?,
        requested_at_unix_ms: outcome
            .value("at_unix_ms")
            .and_then(Value::as_u64)
            .ok_or(UnreadValue("at_unix_ms"))?,
    })
}

/// The value `name` of `outcome` as its text when it reads as a `T` (a word of the vocabulary
/// `T` spells, or a request id): `Ok(None)` without the value, `Err` naming `name` with any other
/// value.
fn word<T: serde::de::DeserializeOwned>(
    outcome: &Outcome,
    name: &'static str,
) -> Result<Option<String>, UnreadValue> {
    let Some(value) = outcome.value(name) else {
        return Ok(None);
    };
    match (value.as_str(), serde_json::from_value::<T>(value.clone())) {
        (Some(text), Ok(_)) => Ok(Some(text.to_owned())),
        _ => Err(UnreadValue(name)),
    }
}

/// Whether an outcome names an `install_root` other than `root` (compared as canonical paths
/// when the named one exists, else as plain paths ignoring case).
fn names_other_root(outcome: &Outcome, root: &Path) -> bool {
    let Some(named) = outcome
        .value("install_root")
        .and_then(Value::as_str)
        .map(Path::new)
    else {
        return false;
    };
    let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let same = fs::canonicalize(named).is_ok_and(|named| named == canonical)
        || plain_path(named)
            .to_string_lossy()
            .eq_ignore_ascii_case(&plain_path(&canonical).to_string_lossy());
    !same
}

/// W, probed only when a start is considered. A free lock is returned held shared, so acsetup
/// cannot begin until this tick ends (review L4); a missing file means acsetup never ran.
pub enum WriterProbe {
    Free(Option<File>),
    Busy,
}

pub fn writer_lock(root: &Path) -> Result<WriterProbe, Outcome> {
    let path = root.join(WRITER_LOCK);
    let failed = |error: &std::io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogWriterLockFailed, &path, error, op)
    };
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(WriterProbe::Free(None)),
        Err(error) => return Err(failed(&error, IoOp::Open)),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(WriterProbe::Free(Some(file))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(WriterProbe::Busy),
        Err(std::fs::TryLockError::Error(error)) => Err(failed(&error, IoOp::Lock)),
    }
}

/// The console starts actingd with its log in `%LOCALAPPDATA%\ActingCommand\logs`; the task runs
/// as the same user.
pub fn console_log_directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|directory| !directory.is_empty())
        .map(|directory| PathBuf::from(directory).join("ActingCommand").join("logs"))
}

/// What the start rows read from the machine in one hidden PowerShell: P (review H2), the
/// processes named `actingcommand-actingd.exe` whose executable is under the root or whose
/// path cannot be read, and the last boot time (for the gap grace).
pub struct HostProbe {
    pub processes: Vec<RuntimeProcess>,
    pub boot_unix_ms: Option<u64>,
}

/// #503 HALT-1 (`contracts/runtime-watchdog.md`, "Observation" item 5): P read the first way
/// (the CIM query, `cim_host_probe`) and, when that fails or times out, the second way, which
/// uses no WMI: the operating system's process list (`process_probe::processes_named`). The tick
/// is `process_probe_failed` only when both fail.
pub fn host_probe(root_plain: &Path) -> Result<HostProbe, Outcome> {
    probe_with_second_way(
        cim_host_probe(root_plain),
        || crate::process_probe::processes_named(RUNTIME_IMAGE),
        root_plain,
    )
}

/// #503 HALT-1: `first`, the CIM query's answer, and when it failed the process list `second`
/// gives, as P. A listed process whose image path is under the root, or whose path cannot be read,
/// is a Runtime process of this root (no start beside it); one under another root is not. The
/// second way reads no boot time, so its answer has none (the gap grace then opens on the gap
/// alone). When both fail, the first way's failure is the answer, with the second's as its
/// `secondary` link.
pub fn probe_with_second_way(
    first: Result<HostProbe, Outcome>,
    second: impl FnOnce() -> Result<Vec<NamedProcess>, Outcome>,
    root_plain: &Path,
) -> Result<HostProbe, Outcome> {
    let failure = match first {
        Ok(probe) => return Ok(probe),
        Err(failure) => failure,
    };
    match second() {
        Ok(listed) => Ok(HostProbe {
            processes: listed
                .into_iter()
                .filter(|process| {
                    process
                        .image_path
                        .as_deref()
                        .is_none_or(|path| under_root(path, root_plain))
                })
                .map(|process| RuntimeProcess {
                    pid: process.pid,
                    path: process.image_path,
                })
                .collect(),
            boot_unix_ms: None,
        }),
        Err(second_failure) => Err(failure.link(CauseRelation::Secondary, second_failure)),
    }
}

/// Whether the executable `path` lies under `root_plain`, compared case-insensitively.
fn under_root(path: &str, root_plain: &Path) -> bool {
    let prefix = format!(
        "{}\\",
        root_plain
            .display()
            .to_string()
            .trim_end_matches('\\')
            .to_lowercase()
    );
    path.to_lowercase().starts_with(&prefix)
}

/// P the first way, the CIM query in a hidden Windows PowerShell. Every failure is
/// `process_probe_failed`: caused by PowerShell's failure, or by `foreign_data_error` when its
/// output is not JSON; output without `boot_unix_ms`, or a process row without a pid, is the code
/// alone.
fn cim_host_probe(root_plain: &Path) -> Result<HostProbe, Outcome> {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
        $ProgressPreference = 'SilentlyContinue'\n\
        $found = @(Get-CimInstance -ClassName Win32_Process -Filter \"Name='actingcommand-actingd.exe'\" | ForEach-Object { [pscustomobject]@{ pid = [uint32]$_.ProcessId; path = $_.ExecutablePath } })\n\
        $boot = ([DateTimeOffset](Get-CimInstance -ClassName Win32_OperatingSystem).LastBootUpTime).ToUnixTimeMilliseconds()\n\
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
        [Console]::Out.Write((ConvertTo-Json -InputObject ([pscustomobject]@{ boot_unix_ms = $boot; processes = $found }) -Compress -Depth 4))\n";
    let output = powershell::run(
        SCRIPT,
        &[],
        Duration::from_secs(60),
        ActingctlCode::ProcessProbeFailed,
    )?;
    parse_host_probe(&output, root_plain)
}

pub fn parse_host_probe(output: &str, root_plain: &Path) -> Result<HostProbe, Outcome> {
    let value: Value = serde_json::from_str(output.trim()).map_err(|error| {
        Outcome::new(ActingctlCode::ProcessProbeFailed).caused_by(json_failure(&error))
    })?;
    let boot_unix_ms = value["boot_unix_ms"]
        .as_u64()
        .ok_or_else(|| Outcome::new(ActingctlCode::ProcessProbeFailed))?;
    Ok(HostProbe {
        processes: parse_processes(&value["processes"], root_plain)?,
        boot_unix_ms: Some(boot_unix_ms),
    })
}

pub fn parse_processes(value: &Value, root_plain: &Path) -> Result<Vec<RuntimeProcess>, Outcome> {
    let rows = match value {
        Value::Array(rows) => rows.clone(),
        Value::Null => Vec::new(),
        row => vec![row.clone()],
    };
    rows.iter()
        .filter_map(|row| {
            let pid = row["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
            let path = row["path"].as_str().map(str::to_owned);
            match (pid, path) {
                (None, _) => Some(Err(Outcome::new(ActingctlCode::ProcessProbeFailed))),
                (Some(pid), None) => Some(Ok(RuntimeProcess { pid, path: None })),
                (Some(pid), Some(path)) => {
                    under_root(&path, root_plain).then_some(Ok(RuntimeProcess {
                        pid,
                        path: Some(path),
                    }))
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = r#"{"schema_version":"actingcommand.runtime-owner.v1","revision":1,"owner_epoch":"epoch_one","pid":10,"started_at_unix_ms":100,"active":false,"active_instances":[],"closed_at_unix_ms":200}"#;
    const V2: &str = r#"{"schema_version":"actingcommand.runtime-owner.v2","revision":2,"owner_epoch":"epoch_two","pid":11,"started_at_unix_ms":300,"active":true,"active_instances":[],"closed_at_unix_ms":null,"resource_disposition":"in_use"}"#;

    fn record(journal: &Journal) -> &OwnerRecord {
        match journal {
            Journal::Record { record, .. } => record,
            other => panic!("expected a record, got {other:?}"),
        }
    }

    #[test]
    fn journals_of_every_shape_give_their_last_record() {
        // v1 only.
        let journal = parse_journal(format!("{V1}\n").as_bytes(), 5);
        let last = record(&journal);
        assert_eq!(
            (
                last.owner_epoch.as_str(),
                last.active,
                last.closed_at_unix_ms
            ),
            ("epoch_one", false, Some(200))
        );
        assert_eq!(last.resource_disposition, None);
        // v1 then v2.
        let journal = parse_journal(format!("{V1}\n{V2}\n").as_bytes(), 5);
        let last = record(&journal);
        assert_eq!((last.pid, last.active), (11, true));
        assert_eq!(last.resource_disposition.as_deref(), Some("in_use"));
        // A checkpoint first, alone: its `last_record`.
        let checkpoint = format!(
            r#"{{"schema_version":"actingcommand.runtime-owner-checkpoint.v1","predecessor_bytes":1,"predecessor_sha256":"{}","last_record":{V2},"epochs":[],"prefixes":[]}}"#,
            "0".repeat(64)
        );
        let journal = parse_journal(format!("{checkpoint}\n").as_bytes(), 5);
        assert_eq!(record(&journal).owner_epoch, "epoch_two");
        // A checkpoint followed by records: the physical last record.
        let journal = parse_journal(format!("{checkpoint}\n{V1}\n").as_bytes(), 5);
        assert_eq!(record(&journal).owner_epoch, "epoch_one");
        // A torn tail is ignored; a torn only line is no record yet.
        let journal = parse_journal(format!("{V1}\n{{\"schema_ver").as_bytes(), 5);
        assert_eq!(record(&journal).owner_epoch, "epoch_one");
        assert_eq!(parse_journal(b"{\"schema", 5), Journal::Absent);
        assert_eq!(parse_journal(b"", 5), Journal::Absent);
        // An unknown schema is unrecognised.
        let journal = parse_journal(
            b"{\"schema_version\":\"actingcommand.runtime-owner.v9\"}\n",
            5,
        );
        assert!(matches!(journal, Journal::Unrecognised { .. }));
    }

    /// Workflow #389 TU-44 (unified interface model v2.2.3, section 8.2; section 3.6): the
    /// watchdog reads a close that carries the upgrade-state marker as usual, as the last
    /// record and as a checkpoint's `last_record`, with the owner record schema still v2.
    #[test]
    fn tu44_the_watchdog_reads_a_close_with_the_upgrade_state_marker_as_usual() {
        const STARTED: &str = r#"{"schema_version":"actingcommand.runtime-owner.v2","revision":3,"owner_epoch":"epoch_three","pid":12,"started_at_unix_ms":400,"active":true,"active_instances":[],"closed_at_unix_ms":null,"resource_disposition":"none"}"#;
        const CLOSED: &str = r#"{"schema_version":"actingcommand.runtime-owner.v2","revision":4,"owner_epoch":"epoch_three","pid":12,"started_at_unix_ms":400,"active":false,"active_instances":[],"closed_at_unix_ms":500,"resource_disposition":"none"}"#;
        const MARKED: &str = r#"{"schema_version":"actingcommand.runtime-owner.v2","revision":4,"owner_epoch":"epoch_three","pid":12,"started_at_unix_ms":400,"active":false,"active_instances":[],"closed_at_unix_ms":500,"resource_disposition":"none","closed_by":"upgrade_state"}"#;
        const NEXT: &str = r#"{"schema_version":"actingcommand.runtime-owner.v2","revision":5,"owner_epoch":"epoch_four","pid":13,"started_at_unix_ms":600,"active":true,"active_instances":[],"closed_at_unix_ms":null,"resource_disposition":"none"}"#;
        let checkpoint = |last_record: &str| {
            format!(
                r#"{{"schema_version":"actingcommand.runtime-owner-checkpoint.v1","predecessor_bytes":1,"predecessor_sha256":"{}","last_record":{last_record},"epochs":[],"prefixes":[]}}"#,
                "0".repeat(64)
            )
        };
        let closed = OwnerRecord {
            schema_version: "actingcommand.runtime-owner.v2".to_owned(),
            owner_epoch: "epoch_three".to_owned(),
            pid: 12,
            started_at_unix_ms: 400,
            active: false,
            closed_at_unix_ms: Some(500),
            resource_disposition: Some("none".to_owned()),
        };

        // The upgrade state's close is the last record.
        let marked = format!("{STARTED}\n{MARKED}\n");
        let unmarked = format!("{STARTED}\n{CLOSED}\n");
        let journal = parse_journal(marked.as_bytes(), 5);
        assert_eq!(record(&journal), &closed);
        assert_eq!(journal, parse_journal(unmarked.as_bytes(), 5));
        assert_eq!(owner_blocks(marked.as_bytes()), Ok(vec![closed.clone()]));

        // The next owner folded it into its checkpoint's `last_record`.
        let marked = format!("{}\n{NEXT}\n", checkpoint(MARKED));
        let unmarked = format!("{}\n{NEXT}\n", checkpoint(CLOSED));
        let owners = owner_blocks(marked.as_bytes()).expect("owners of a folded journal");
        assert_eq!(owners.first(), Some(&closed));
        assert_eq!(
            Ok(owners),
            owner_blocks(unmarked.as_bytes()),
            "the marker changes nothing the watchdog reads"
        );
    }

    // Workflow #378 A6a (model sections 7.5, 8.2 N4; apps gates 23, 48): a log tail's terminal
    // outcome is its last `OUTCOME actingd:` or `OUTCOME acforward:` line that holds an envelope;
    // an outcome naming another installation's `install_root` is not this root's, and one without
    // `install_root` is every root's.
    #[test]
    fn a6a_the_terminal_outcome_is_the_last_outcome_line_of_this_root() {
        let temp = tempfile::TempDir::new().expect("tempdir");
        let root = temp.path().join("root-a");
        let other = temp.path().join("root-b");
        fs::create_dir_all(&root).expect("root a");
        fs::create_dir_all(&other).expect("root b");
        let line = |program: &str, code: &str, category: &str, install_root: Option<&Path>| {
            let mut values = serde_json::json!({});
            if let Some(install_root) = install_root {
                values["install_root"] = serde_json::json!(install_root.display().to_string());
            }
            let envelope = serde_json::json!({
                "schema_version": "actingcommand.outcome.v1",
                "code": code,
                "category": category,
                "values": values,
            });
            format!("OUTCOME {program}: {envelope}")
        };
        let code = |outcome: Option<Outcome>| outcome.map(|outcome| outcome.code().clone());
        // The last envelope counts; a line still being written does not.
        let tail = format!(
            "{}\nERROR actingd: usage_invalid\n{}\nOUTCOME actingd: {{\"code\":\n",
            line("actingd", "runtime_stopped", "info", None),
            line("actingd", "usage_invalid", "error", None),
        );
        assert_eq!(
            code(terminal_outcome(&tail, Some(root.as_path())))
                .as_ref()
                .map(|code| code.as_str()),
            Some("usage_invalid")
        );
        // acforward's lines count as actingd's do.
        let forward = line("acforward", "acforward_runtime_missing", "fatal", None);
        assert_eq!(
            terminal_outcome(&forward, None).map(|outcome| outcome.category()),
            Some(actingcommand_contract::outcome::Category::Fatal)
        );
        // A fallback-log line of another root's refusal is not this root's terminal outcome;
        // one naming this root, or no root, is.
        let named =
            |install_root: &Path| line("actingd", "usage_invalid", "error", Some(install_root));
        assert_eq!(terminal_outcome(&named(&other), Some(root.as_path())), None);
        assert!(terminal_outcome(&named(&root), Some(root.as_path())).is_some());
        assert!(terminal_outcome(&named(&other), None).is_some());
        // No OUTCOME line, or only a FATAL line, is no terminal outcome.
        assert_eq!(
            terminal_outcome("FATAL actingd: usage_invalid\n", None),
            None
        );
    }

    #[test]
    fn processes_count_under_the_root_or_without_a_path() {
        let root = Path::new(r"C:\Install");
        let probe = |text: &str| parse_host_probe(text, root);
        let empty = probe(r#"{"boot_unix_ms":5,"processes":[]}"#).expect("empty");
        assert_eq!((empty.processes, empty.boot_unix_ms), (Vec::new(), Some(5)));
        let rows = r#"{"boot_unix_ms":5,"processes":[{"pid":1,"path":"c:\\install\\A\\runtime\\actingcommand-actingd.exe"},{"pid":2,"path":"C:\\Installer\\runtime\\actingcommand-actingd.exe"},{"pid":3,"path":null}]}"#;
        let found = probe(rows).expect("rows").processes;
        assert_eq!(
            found.iter().map(|process| process.pid).collect::<Vec<_>>(),
            [1, 3]
        );
        let single = r#"{"boot_unix_ms":5,"processes":{"pid":4,"path":"C:\\Install\\runtime\\actingcommand-actingd.exe"}}"#;
        assert_eq!(probe(single).expect("row").processes.len(), 1);
        assert!(probe("not json").is_err());
        assert!(probe(r#"{"processes":[]}"#).is_err());
    }

    #[test]
    fn verbatim_paths_become_plain() {
        assert_eq!(
            plain_path(Path::new(r"\\?\F:\Install")),
            PathBuf::from(r"F:\Install")
        );
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\server\share")
        );
    }
}
