// SPDX-License-Identifier: AGPL-3.0-only

//! The command line.

use crate::copy_guard::{MarkedCopy, plain};
use crate::error::StressError;
use crate::summary::Limits;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const USAGE: &str = "\
ledger-stress run --state-root <copy> --out <directory> --records-per-second <n[.nnn]>
                  --record-bytes <mean> --seconds <of writing>
                  --stop-below-available-memory-bytes <n> --stop-below-free-disk-bytes <n>
                  [more] [limits]
ledger-stress summary --out <directory> [limits]

run     opens the ledger's writer on a marked copy of a state root, writes synthetic records at the
        rate given while the background check goes its way, and appends a line a second to
        <out>/curve.jsonl; at the end it writes <out>/summary.md. Given again with the same settings
        it goes on where the curve ends. It refuses a directory without a marker, with a live owner,
        with an installation or with a hard-linked file, and then has written nothing.
summary judges a curve once more, by other limits.

        --out lies in no state root, neither the copy nor another.
        --record-bytes is the mean of the seven records of a screenshot; those of the steps and runs
        between them are smaller. Every other value of the ledger is the shipped default.
        --stop-below-... are the brakes, looked at once a second: below one of them, the machine's
        available memory or the free space of the copy's volume, nothing more is written, the ledger
        is closed and the run ends, which its summary says. An open or a close under way is not cut
        short.
        --stop-below-free-disk-bytes has to lie above the longest the write-ahead log can get, with
        some to spare: the close copies what the log holds into the database, which grows by the
        log's length at most. The longest is about the limit the check keeps, the key
        ledger_observer.scrub_whole_file_check_wal_limit_bytes (16 GiB as shipped), or the log the
        copy came with if that is longer; to spare is what is still written until the log is copied
        back and the run has stopped. Take the longest and a quarter more, 20 GiB as shipped, and
        more than that once the \"log, most\" of a run's summary comes near it.

more:   --snapshot-bytes <n>              a whole fact store of this size, sealed again and again
        --snapshot-every-seconds <n>      60 unless given
        --kill-at <point>[,<point>...]    end the process there and start it cold, each point once
                                          and in this order: <seconds of writing since the open>,
                                          rows, whole-file, wal:<bytes>
        --set <ledger_observer key>=<JSON value>   a configuration key, within its own range
limits: --min-available-memory-bytes <n>  --max-wal-bytes <n>  --max-latency-ms <n>
        --max-open-ms <n>  --max-whole-file-read-bytes-per-second <n>
        --table-checked <table>           the check read it to its end, sound, at least once

exit:   0 within every limit, 1 failed, 2 refused or a wrong command line, 3 a limit was crossed,
        what it limits was never measured, or a brake stopped the run
";

const DEFAULT_SNAPSHOT_EVERY_SECONDS: u64 = 60;

/// Where a process is ended, to be started cold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KillPoint {
    /// After so many seconds of writing since its open.
    Seconds(u64),
    /// While the check reads record by record.
    Rows,
    /// While the check reads a table of the whole file.
    WholeFile,
    /// Once the write-ahead log's file has this length.
    WalBytes(u64),
}

/// What a brake watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brake {
    /// The machine's available memory.
    AvailableMemory,
    /// The free space of the copy's volume.
    FreeDisk,
}

impl Brake {
    pub fn text(self) -> &'static str {
        match self {
            Self::AvailableMemory => "available memory",
            Self::FreeDisk => "free disk",
        }
    }

    /// How to choose its line, to follow what is said of the one given; nothing for the memory's.
    pub fn advice(self) -> &'static str {
        match self {
            Self::AvailableMemory => "",
            Self::FreeDisk => {
                ". This line has to lie above the longest the write-ahead log can get, with some to \
                 spare, for the close copies the log into the database: take \
                 ledger_observer.scrub_whole_file_check_wal_limit_bytes (16 GiB as shipped) and a \
                 quarter more"
            }
        }
    }
}

/// The least a run leaves the machine: below one of them it stops writing and ends. A run has to
/// name both, and may go on later with others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brakes {
    pub available_memory_bytes: u64,
    pub free_disk_bytes: u64,
}

/// What a run writes and how: the same in all its segments, and kept in its curve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub state_root: String,
    /// Records of the mix in 1,000 seconds.
    pub records_per_1000_s: u64,
    pub record_bytes: u64,
    /// Seconds of writing in all segments together.
    pub seconds: u64,
    pub snapshot_bytes: u64,
    pub snapshot_every_seconds: u64,
    pub kill_at: Vec<KillPoint>,
    pub settings: BTreeMap<String, Value>,
}

/// `run`'s arguments.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub state_root: PathBuf,
    pub out: PathBuf,
    pub limits: Limits,
    pub brakes: Brakes,
    /// Its `state_root` is empty until the copy is resolved ([`Self::load`]).
    load: Load,
}

impl RunOptions {
    pub fn load(&self, copy: &MarkedCopy) -> Load {
        Load {
            state_root: plain(copy.root()),
            ..self.load.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    Help,
    Run(RunOptions),
    /// One process of a run, which `run` starts.
    Segment(RunOptions),
    Summary {
        out: PathBuf,
        limits: Limits,
    },
}

fn usage(text: impl Into<String>) -> StressError {
    StressError::Usage(text.into())
}

/// The command `arguments` name, the program's own name left out.
pub fn parse(arguments: &[String]) -> Result<Command, StressError> {
    let Some((command, rest)) = arguments.split_first() else {
        return Err(usage("a command is missing; see --help"));
    };
    match command.as_str() {
        "--help" | "-h" | "help" => Ok(Command::Help),
        "run" => parse_run(rest).map(Command::Run),
        "segment" => parse_run(rest).map(Command::Segment),
        "summary" => {
            let mut given = Given::read(rest)?;
            let out = given.required("--out")?.into();
            let limits = given.limits()?;
            given.nothing_else()?;
            Ok(Command::Summary { out, limits })
        }
        other => Err(usage(format!("{other} is no command; see --help"))),
    }
}

fn parse_run(arguments: &[String]) -> Result<RunOptions, StressError> {
    let mut given = Given::read(arguments)?;
    let options = RunOptions {
        state_root: given.required("--state-root")?.into(),
        out: given.required("--out")?.into(),
        limits: given.limits()?,
        brakes: Brakes {
            available_memory_bytes: given.brake(
                Brake::AvailableMemory,
                "--stop-below-available-memory-bytes",
            )?,
            free_disk_bytes: given.brake(Brake::FreeDisk, "--stop-below-free-disk-bytes")?,
        },
        load: Load {
            state_root: String::new(),
            records_per_1000_s: thousandths(&given.required("--records-per-second")?)?,
            record_bytes: above_zero("--record-bytes", &given.required("--record-bytes")?)?,
            seconds: above_zero("--seconds", &given.required("--seconds")?)?,
            snapshot_bytes: match given.optional("--snapshot-bytes")? {
                Some(text) => number("--snapshot-bytes", &text)?,
                None => 0,
            },
            snapshot_every_seconds: match given.optional("--snapshot-every-seconds")? {
                Some(text) => above_zero("--snapshot-every-seconds", &text)?,
                None => DEFAULT_SNAPSHOT_EVERY_SECONDS,
            },
            kill_at: match given.optional("--kill-at")? {
                Some(text) => text.split(',').map(kill_point).collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
            settings: given
                .all("--set")
                .iter()
                .map(|text| setting(text))
                .collect::<Result<_, _>>()?,
        },
    };
    given.nothing_else()?;
    Ok(options)
}

/// The arguments by name; each but `--set` and `--table-checked` once.
struct Given {
    values: BTreeMap<String, Vec<String>>,
}

impl Given {
    fn read(arguments: &[String]) -> Result<Self, StressError> {
        let mut values = BTreeMap::<String, Vec<String>>::new();
        for pair in arguments.chunks(2) {
            match pair {
                [name, value] if name.starts_with("--") => {
                    values.entry(name.clone()).or_default().push(value.clone());
                }
                [name, ..] => return Err(usage(format!("{name} has no value or no name"))),
                [] => {}
            }
        }
        Ok(Self { values })
    }

    fn all(&mut self, name: &str) -> Vec<String> {
        self.values.remove(name).unwrap_or_default()
    }

    fn optional(&mut self, name: &str) -> Result<Option<String>, StressError> {
        let mut values = self.all(name);
        if values.len() > 1 {
            return Err(usage(format!("{name} is given twice")));
        }
        Ok(values.pop())
    }

    fn required(&mut self, name: &str) -> Result<String, StressError> {
        self.optional(name)?
            .ok_or_else(|| usage(format!("{name} is missing")))
    }

    /// A brake cannot be left out, nor be put where nothing pulls it.
    fn brake(&mut self, brake: Brake, name: &str) -> Result<u64, StressError> {
        self.required(name)
            .and_then(|text| above_zero(name, &text))
            .map_err(|error| match error {
                StressError::Usage(text) => usage(format!("{text}{}", brake.advice())),
                other => other,
            })
    }

    fn limit(&mut self, name: &str) -> Result<Option<u64>, StressError> {
        self.optional(name)?
            .map(|text| number(name, &text))
            .transpose()
    }

    fn limits(&mut self) -> Result<Limits, StressError> {
        Ok(Limits {
            min_available_memory_bytes: self.limit("--min-available-memory-bytes")?,
            max_wal_bytes: self.limit("--max-wal-bytes")?,
            max_latency_ms: self.limit("--max-latency-ms")?,
            max_open_ms: self.limit("--max-open-ms")?,
            max_whole_file_read_bytes_per_second: self
                .limit("--max-whole-file-read-bytes-per-second")?,
            tables_checked: self.all("--table-checked"),
        })
    }

    fn nothing_else(self) -> Result<(), StressError> {
        match self.values.keys().next() {
            None => Ok(()),
            Some(name) => Err(usage(format!("{name} is no argument of this command"))),
        }
    }
}

fn number(name: &str, text: &str) -> Result<u64, StressError> {
    text.parse()
        .map_err(|_| usage(format!("{name} takes a whole number, not {text}")))
}

fn above_zero(name: &str, text: &str) -> Result<u64, StressError> {
    match number(name, text)? {
        0 => Err(usage(format!("{name} takes a number above 0"))),
        number => Ok(number),
    }
}

/// `text`, a number above 0 with at most three decimals, in thousandths.
fn thousandths(text: &str) -> Result<u64, StressError> {
    let refused = || {
        usage(format!(
            "--records-per-second takes a number above 0 with at most three decimals, not {text}"
        ))
    };
    let (whole, decimals) = text.split_once('.').unwrap_or((text, "0"));
    if decimals.is_empty()
        || decimals.len() > 3
        || !decimals.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(refused());
    }
    let whole = whole.parse::<u64>().map_err(|_| refused())?;
    let decimals = format!("{decimals:0<3}")
        .parse::<u64>()
        .map_err(|_| refused())?;
    whole
        .checked_mul(1_000)
        .and_then(|whole| whole.checked_add(decimals))
        .filter(|thousandths| *thousandths > 0)
        .ok_or_else(refused)
}

fn kill_point(text: &str) -> Result<KillPoint, StressError> {
    match text {
        "rows" => Ok(KillPoint::Rows),
        "whole-file" => Ok(KillPoint::WholeFile),
        _ => match text.strip_prefix("wal:") {
            Some(bytes) => above_zero("--kill-at wal:", bytes).map(KillPoint::WalBytes),
            None => above_zero("--kill-at", text).map(KillPoint::Seconds),
        },
    }
}

fn setting(text: &str) -> Result<(String, Value), StressError> {
    let (key, value) = text
        .split_once('=')
        .ok_or_else(|| usage(format!("--set takes <key>=<JSON value>, not {text}")))?;
    let value = serde_json::from_str(value)
        .map_err(|_| usage(format!("--set {key}: {value} is no JSON value")))?;
    Ok((key.to_owned(), value))
}
