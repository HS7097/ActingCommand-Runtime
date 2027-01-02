// SPDX-License-Identifier: AGPL-3.0-only

//! Why the tool refuses a state root, and why it ends without a result. Each kind is a variant;
//! the text is made where it is printed.

use crate::copy_guard::{MARKER_FILE, MARKER_SENTENCE};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{IdentifierIssuanceError, SanitizationError};
use actingcommand_host_metrics::CapacityUnavailable;
use actingcommand_ledger::GlobalLedgerError;
use actingcommand_runtime_config::ConfigFailure;
use actingcommand_runtime_database::RuntimeDatabaseError;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

/// The program's exit code when it is refused, or its command line is wrong.
pub const REFUSED: u8 = 2;

/// Why a directory is not one the tool writes to. Nothing in it has been written then.
#[derive(Debug)]
pub enum Refusal {
    /// It is missing, a file or a link.
    NotADirectory { path: PathBuf },
    /// Nobody marked it as a copy.
    MarkerMissing { expected: String },
    /// The marker is not its two lines.
    MarkerInvalid { expected: String },
    /// The marker was written for another directory: this one was copied or moved since.
    MarkerOfAnotherDirectory { named: String, expected: String },
    /// An installation uses it, or it lies in one.
    Installation { path: PathBuf },
    /// A Runtime holds its owner journal, or the journal's last owner still runs.
    OwnerLive { path: PathBuf, pid: Option<u32> },
    /// The owner journal does not say who owned it last.
    OwnerUnreadable { path: PathBuf },
    /// A file every state root has is missing.
    MaterialMissing { path: PathBuf },
    /// A file the ledger's writer opens is a link, lies behind one, or is no file at all.
    LinkedElsewhere { path: PathBuf },
    /// Such a file has other names on its volume: it is another directory's file as well.
    HardLinked { path: PathBuf, names: u64 },
    /// The output directory lies inside the copy.
    OutputInside { path: PathBuf },
    /// The output directory is, or lies in, a directory that `sign` makes a state root or an
    /// installation.
    OutputInStateRoot { path: PathBuf, sign: PathBuf },
    /// Something could not be looked at, so nothing is known.
    Unreadable { path: PathBuf, error: io::Error },
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADirectory { path } => {
                write!(formatter, "{} is no directory of its own", path.display())
            }
            Self::MarkerMissing { expected } => write!(
                formatter,
                "the state root has no marker, so it is not taken for a copy. Only if {expected} is \
                 an isolated copy, write {MARKER_FILE} into it by hand, as UTF-8 text of these two \
                 lines:\n{MARKER_SENTENCE}\n{expected}"
            ),
            Self::MarkerInvalid { expected } => write!(
                formatter,
                "{MARKER_FILE} is not UTF-8 text of these two lines:\n{MARKER_SENTENCE}\n{expected}"
            ),
            Self::MarkerOfAnotherDirectory { named, expected } => write!(
                formatter,
                "{MARKER_FILE} was written for {named}, and this directory is {expected}"
            ),
            Self::Installation { path } => write!(
                formatter,
                "{} belongs to an installation, so this is not taken for a copy",
                path.display()
            ),
            Self::OwnerLive { path, pid } => {
                write!(
                    formatter,
                    "a Runtime owns this state root ({}",
                    path.display()
                )?;
                match pid {
                    Some(pid) => write!(formatter, " names process {pid})"),
                    None => write!(formatter, " is locked)"),
                }
            }
            Self::OwnerUnreadable { path } => write!(
                formatter,
                "{} does not say who owned this state root last",
                path.display()
            ),
            Self::MaterialMissing { path } => {
                write!(formatter, "the copy is not whole: no {}", path.display())
            }
            Self::LinkedElsewhere { path } => write!(
                formatter,
                "{} is a link, or lies behind one: it is no file of the copy's own",
                path.display()
            ),
            Self::HardLinked { path, names } => write!(
                formatter,
                "{} has {names} names (hard links): what is written to it is written to the file of \
                 another directory too, which may be a state root in use. The copy needs a file of \
                 its own",
                path.display()
            ),
            Self::OutputInside { path } => write!(
                formatter,
                "the output directory {} lies inside the copy",
                path.display()
            ),
            Self::OutputInStateRoot { path, sign } => write!(
                formatter,
                "the output directory {} lies in a state root or an installation: {} is there",
                path.display(),
                sign.display()
            ),
            Self::Unreadable { path, error } => {
                write!(formatter, "{} cannot be read: {error}", path.display())
            }
        }
    }
}

/// Why the tool ended without a result.
#[derive(Debug)]
pub enum StressError {
    /// The command line is not one the tool takes.
    Usage(String),
    /// Refused before anything was written.
    Refused(Refusal),
    /// The copy was no longer one once the ledger's lock was held. No file of it was written; the
    /// output directory holds the curve begun before.
    RefusedAtTheLock(Refusal),
    /// A file of the output directory, or the tool's own program, could not be used.
    File {
        path: PathBuf,
        error: io::Error,
    },
    /// The output directory holds the curve of a run with other settings.
    OtherRun {
        path: PathBuf,
    },
    /// A line of the curve, counted from 1, is none of this tool's.
    Curve {
        path: PathBuf,
        line: usize,
    },
    Encode(serde_json::Error),
    Setting(Box<ConfigFailure>),
    /// The defaults file the program embeds does not parse.
    Defaults,
    /// No record of the mix can have the mean size asked for.
    RecordBytes {
        asked: u64,
        least: u64,
        most: u64,
    },
    Identifier(IdentifierIssuanceError),
    Draft(SanitizationError),
    Ledger(GlobalLedgerError),
    /// The copy's ledger is not in the storage format a Runtime of this build starts on.
    NotFormal,
    /// The copy was taken while the Runtime removed a stored frame: its ledger takes no record
    /// until that removal is settled, which this tool does not do.
    RemovalPending,
    /// The operating system did not give the memory or the read and write counters.
    Counters(Code),
    CountersSystem(io::Error),
    /// The operating system did not give the free space of the copy's volume.
    FreeDisk(CapacityUnavailable),
    /// The ledger ends before a record that the curve says was committed.
    RecordsMissing {
        seen: u64,
        head: u64,
    },
    /// A thread of the tool did not start.
    Thread(io::Error),
    /// A thread of the tool ended without an answer.
    ThreadEnded,
    /// The process that started this segment did not take what it printed.
    Output(io::Error),
    /// Records the writer had not written this long after the last was sent.
    Unconfirmed {
        records: usize,
        waited_ms: u64,
    },
    /// The process that started this segment is gone.
    ParentGone,
    /// A segment ended on its own without finishing; it said why.
    Segment(ExitStatus),
}

impl fmt::Display for StressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(text) => formatter.write_str(text),
            Self::Refused(refusal) => write!(formatter, "refused, nothing written: {refusal}"),
            Self::RefusedAtTheLock(refusal) => write!(
                formatter,
                "refused once the ledger's lock was held, no file of the state root written: \
                 {refusal}"
            ),
            Self::File { path, error } => write!(formatter, "{}: {error}", path.display()),
            Self::OtherRun { path } => write!(
                formatter,
                "{} is the curve of a run with other settings; name another output directory",
                path.display()
            ),
            Self::Curve { path, line } => write!(
                formatter,
                "line {line} of {} is no line of a curve",
                path.display()
            ),
            Self::Encode(error) => write!(formatter, "a record or line does not encode: {error}"),
            Self::Setting(failure) => write!(
                formatter,
                "the setting {} is refused: {}",
                failure.config_key(),
                failure
                    .problem()
                    .map_or_else(|| "unknown".to_owned(), |problem| format!("{problem:?}"))
            ),
            Self::Defaults => formatter.write_str("the embedded defaults file does not parse"),
            Self::RecordBytes { asked, least, most } => write!(
                formatter,
                "no record of the mix has {asked} bytes in the mean; it takes {least} to {most}"
            ),
            Self::Identifier(error) => write!(formatter, "{error}"),
            Self::Draft(error) => write!(formatter, "{error}"),
            Self::Ledger(error) => {
                write!(formatter, "{error}")?;
                match error.detail() {
                    Some(detail) => write!(formatter, " ({detail})"),
                    None => Ok(()),
                }
            }
            Self::NotFormal => formatter.write_str(
                "the copy's ledger is not in the storage format a Runtime of this build starts on",
            ),
            Self::RemovalPending => formatter.write_str(
                "the copy was taken while the Runtime removed a stored frame: its ledger holds a \
                 removal that is not settled and takes no record until it is. This tool does not \
                 settle it, so this copy cannot be used; take another one",
            ),
            Self::Counters(code) => write!(formatter, "the memory counters: {code}"),
            Self::CountersSystem(error) => {
                write!(formatter, "the read and write counters: {error}")
            }
            Self::FreeDisk(unavailable) => write!(
                formatter,
                "the free space of the copy's volume: {}",
                unavailable.detail
            ),
            Self::RecordsMissing { seen, head } => write!(
                formatter,
                "the ledger ends at record {head}, and the curve saw record {seen} committed"
            ),
            Self::Thread(error) => write!(formatter, "a thread did not start: {error}"),
            Self::ThreadEnded => formatter.write_str("a thread ended without an answer"),
            Self::Output(error) => write!(formatter, "the standard output: {error}"),
            Self::Unconfirmed { records, waited_ms } => write!(
                formatter,
                "{records} records were not written {waited_ms} ms after the last one was sent"
            ),
            Self::ParentGone => formatter.write_str("the process that started this segment ended"),
            Self::Segment(status) => write!(formatter, "a segment ended early: {status}"),
        }
    }
}

impl StressError {
    /// Whether the tool was asked for something it does not do, as against having failed at it: in
    /// this process, or in the segment it started.
    pub fn is_refusal(&self) -> bool {
        match self {
            Self::Usage(_)
            | Self::Refused(_)
            | Self::RefusedAtTheLock(_)
            | Self::OtherRun { .. }
            | Self::Setting(_)
            | Self::RecordBytes { .. } => true,
            Self::Segment(status) => status.code() == Some(i32::from(REFUSED)),
            _ => false,
        }
    }
}

impl std::error::Error for StressError {}

impl From<Refusal> for StressError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<serde_json::Error> for StressError {
    fn from(error: serde_json::Error) -> Self {
        Self::Encode(error)
    }
}

impl From<ConfigFailure> for StressError {
    fn from(failure: ConfigFailure) -> Self {
        Self::Setting(Box::new(failure))
    }
}

impl From<IdentifierIssuanceError> for StressError {
    fn from(error: IdentifierIssuanceError) -> Self {
        Self::Identifier(error)
    }
}

impl From<SanitizationError> for StressError {
    fn from(error: SanitizationError) -> Self {
        Self::Draft(error)
    }
}

impl From<GlobalLedgerError> for StressError {
    fn from(error: GlobalLedgerError) -> Self {
        Self::Ledger(error)
    }
}

impl From<RuntimeDatabaseError> for StressError {
    fn from(error: RuntimeDatabaseError) -> Self {
        Self::Ledger(error.into())
    }
}
