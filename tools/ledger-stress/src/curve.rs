// SPDX-License-Identifier: AGPL-3.0-only

//! The curve of a run: a file of JSON lines in the output directory, the only thing the next process
//! of the run and the summary know of the ones before.

use crate::error::StressError;
use crate::options::{Brake, KillPoint, Load};
use actingcommand_contract::LedgerCheckPhase;
use actingcommand_contract::outcome::Outcome;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const CURVE_FILE: &str = "curve.jsonl";

/// What the ledger was at when a second ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The writer is being opened.
    Opening,
    /// The background check has not read the ledger's head yet.
    Starting,
    /// It looks for where the one before this open stood.
    Searching,
    /// It reads record by record.
    Rows,
    /// It checks the whole file, table by table.
    WholeFile,
    /// It waits for its next pass.
    Waiting,
    /// The writer is being closed.
    Closing,
}

impl Step {
    pub fn text(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Starting => "check not started",
            Self::Searching => "check looks back",
            Self::Rows => "check reads records",
            Self::WholeFile => "check reads tables",
            Self::Waiting => "check waits",
            Self::Closing => "closing",
        }
    }
}

impl From<LedgerCheckPhase> for Step {
    fn from(phase: LedgerCheckPhase) -> Self {
        match phase {
            LedgerCheckPhase::Searching => Self::Searching,
            LedgerCheckPhase::Rows => Self::Rows,
            LedgerCheckPhase::WholeFile => Self::WholeFile,
            LedgerCheckPhase::Waiting => Self::Waiting,
        }
    }
}

/// Where a line stands: the process of the run, from 1, the second of the run, and the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct At {
    pub process: u64,
    /// Seconds of the processes before and of this one, the time between two of them left out.
    pub second: u64,
    pub unix_ms: u64,
}

/// A second of the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub at: At,
    pub step: Step,
    /// The table the check reads, in the step [`Step::WholeFile`]; absent until it has begun one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub check_rows: u64,
    pub check_rows_total: u64,
    pub available_memory_bytes: u64,
    /// The free space of the copy's volume.
    pub free_disk_bytes: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    /// The time since the line before of this process, and what the process read and wrote in it.
    pub elapsed_ms: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    /// The length of the write-ahead log's file.
    pub wal_bytes: u64,
    /// The newest record the writer has committed.
    pub head: u64,
    /// The time this process has written in, and what it has sent and seen committed, all in all.
    pub writing_ms: u64,
    pub sent: u64,
    pub sent_bytes: u64,
    pub committed: u64,
    /// The slowest append since the line before, one not answered yet with its age.
    pub latency_ms: u64,
}

/// A table the check found sound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckedTable {
    pub table: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum Line {
    /// A process of the run began.
    Start {
        at: At,
        pid: u32,
        load: Box<Load>,
        database_bytes: u64,
        wal_bytes: u64,
    },
    /// Its writer is open.
    Opened {
        at: At,
        open_ms: u64,
        head: u64,
    },
    Sample(Box<Sample>),
    /// The ledger said something, as it would to the Runtime.
    Report {
        at: At,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<Outcome>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked: Option<CheckedTable>,
    },
    /// The process asked to be ended at this point.
    Kill {
        at: At,
        point: KillPoint,
    },
    /// A brake stopped the process: from here on it sends no record, and ends.
    Stopped {
        at: At,
        brake: Brake,
        /// The brake's line, and what was there instead.
        least: u64,
        measured: u64,
    },
    /// The writer, if one was opened, is closed and the process ends by itself.
    End {
        at: At,
        writing_ms: u64,
        /// Every record it sent, those after its last sample included.
        sent: u64,
    },
}

impl Line {
    fn at(&self) -> At {
        match self {
            Self::Start { at, .. }
            | Self::Opened { at, .. }
            | Self::Report { at, .. }
            | Self::Kill { at, .. }
            | Self::Stopped { at, .. }
            | Self::End { at, .. } => *at,
            Self::Sample(sample) => sample.at,
        }
    }
}

/// The lines of a run so far.
#[derive(Debug, Default)]
pub struct Curve {
    pub lines: Vec<Line>,
    /// Lines a process did not get to end.
    pub torn: u64,
}

impl Curve {
    /// The curve at `path`, empty when there is none. A line that does not parse is one its process
    /// did not get to end only where that process's lines end.
    pub fn read(path: &Path) -> Result<Self, StressError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(file(path, error)),
        };
        let mut curve = Self::default();
        let mut unread = None;
        for (index, text) in bytes.split(|byte| *byte == b'\n').enumerate() {
            if text.is_empty() {
                continue;
            }
            let line = serde_json::from_slice::<Line>(text).ok();
            if let Some(at) = unread.take() {
                if !matches!(line, Some(Line::Start { .. })) {
                    return Err(StressError::Curve {
                        path: path.to_path_buf(),
                        line: at,
                    });
                }
                curve.torn += 1;
            }
            match line {
                Some(line) => curve.lines.push(line),
                None => unread = Some(index + 1),
            }
        }
        curve.torn += u64::from(unread.is_some());
        Ok(curve)
    }

    pub fn samples(&self) -> impl Iterator<Item = &Sample> {
        self.lines.iter().filter_map(|line| match line {
            Line::Sample(sample) => Some(&**sample),
            _ => None,
        })
    }

    /// What the run was started with.
    pub fn load(&self) -> Option<&Load> {
        self.lines.iter().find_map(|line| match line {
            Line::Start { load, .. } => Some(&**load),
            _ => None,
        })
    }

    pub fn progress(&self) -> Progress {
        let mut progress = Progress::default();
        let mut of_process = 0;
        for line in &self.lines {
            let at = line.at();
            progress.second = progress.second.max(at.second);
            match line {
                Line::Start { at, .. } => {
                    progress.processes = at.process;
                    progress.written_ms += std::mem::take(&mut of_process);
                    progress.stopped = false;
                }
                Line::Opened { head, .. } => progress.head = progress.head.max(*head),
                Line::Sample(sample) => {
                    of_process = sample.writing_ms;
                    progress.head = progress.head.max(sample.head);
                }
                Line::Kill { .. } => progress.kills += 1,
                Line::Stopped { .. } => progress.stopped = true,
                Line::End { writing_ms, .. } => of_process = *writing_ms,
                Line::Report { .. } => {}
            }
        }
        progress.written_ms += of_process;
        progress.ended = matches!(self.lines.last(), Some(Line::End { .. }));
        progress
    }
}

/// How far a run has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub processes: u64,
    pub second: u64,
    pub written_ms: u64,
    /// The points of `--kill-at` that were reached.
    pub kills: usize,
    /// The newest record a process saw committed.
    pub head: u64,
    /// The last process ended by itself.
    pub ended: bool,
    /// A brake stopped the last process.
    pub stopped: bool,
}

impl Progress {
    /// Whether a run of `load` is done.
    pub fn is_done(&self, load: &Load) -> bool {
        self.ended && self.written_ms >= load.seconds.saturating_mul(1_000)
    }
}

/// The curve as a process of the run adds to it: each line written at once and whole.
pub struct CurveWriter {
    path: PathBuf,
    file: File,
}

impl CurveWriter {
    pub fn open(path: &Path) -> Result<Self, StressError> {
        let begun = || -> io::Result<File> {
            let mut file = OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .open(path)?;
            if file.metadata()?.len() > 0 {
                let mut last = [0];
                file.seek(SeekFrom::End(-1))?;
                file.read_exact(&mut last)?;
                if last != *b"\n" {
                    file.write_all(b"\n")?;
                }
            }
            Ok(file)
        };
        Ok(Self {
            file: begun().map_err(|error| file(path, error))?,
            path: path.to_path_buf(),
        })
    }

    pub fn write(&mut self, line: &Line) -> Result<(), StressError> {
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');
        self.file
            .write_all(&bytes)
            .map_err(|error| file(&self.path, error))
    }
}

fn file(path: &Path, error: io::Error) -> StressError {
    StressError::File {
        path: path.to_path_buf(),
        error,
    }
}
