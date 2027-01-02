// SPDX-License-Identifier: AGPL-3.0-only

//! The one page a run is read by: which limits were crossed, where, and what each step of the check
//! cost beside the writes. It is made from the curve alone, so it can be made again with other
//! limits. A limit whose quantity was never measured counts as not kept: an absent number proves
//! nothing. A brake that stopped the run is a limit crossed, whatever the limits given, and stays one
//! when the run went on later.

use crate::curve::{CURVE_FILE, Curve, Line, Sample, Step};
use crate::error::StressError;
use crate::options::Brake;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

pub const SUMMARY_FILE: &str = "summary.md";

/// The limits a run is judged by; one not given is not judged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    pub min_available_memory_bytes: Option<u64>,
    pub max_wal_bytes: Option<u64>,
    pub max_latency_ms: Option<u64>,
    pub max_open_ms: Option<u64>,
    /// What the process reads in a second in the mean, while the check reads tables.
    pub max_whole_file_read_bytes_per_second: Option<u64>,
    /// Tables the check has to have found sound.
    pub tables_checked: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Within,
    Crossed,
    NotMeasured,
}

impl fmt::Display for Verdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Within => "within",
            Self::Crossed => "CROSSED",
            Self::NotMeasured => "NOT MEASURED",
        })
    }
}

/// One limit and what the curve says to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub limit: String,
    pub allowed: String,
    pub measured: String,
    pub verdict: Verdict,
    /// The first second it was crossed in, and how many were.
    pub crossed_at: Option<u64>,
    pub crossed_times: u64,
}

#[derive(Debug)]
pub struct Summary {
    pub judged: Vec<Judged>,
    pub text: String,
}

impl Summary {
    /// Whether every limit was kept, no brake was pulled and the run is whole.
    pub fn is_within(&self) -> bool {
        self.judged
            .iter()
            .all(|judged| judged.verdict == Verdict::Within)
    }
}

/// Judges the curve in `out` and writes the page beside it.
pub fn write(out: &Path, limits: &Limits) -> Result<Summary, StressError> {
    let path = out.join(CURVE_FILE);
    let curve = Curve::read(&path)?;
    if curve.load().is_none() {
        return Err(StressError::File {
            path,
            error: std::io::ErrorKind::NotFound.into(),
        });
    }
    let summary = judge(&curve, limits);
    let page = out.join(SUMMARY_FILE);
    fs::write(&page, &summary.text).map_err(|error| StressError::File { path: page, error })?;
    Ok(summary)
}

pub fn judge(curve: &Curve, limits: &Limits) -> Summary {
    let mut judged = run_is_whole(curve);
    let samples = |of: fn(&Sample) -> u64| {
        curve
            .samples()
            .map(|sample| (sample.at.second, of(sample)))
            .collect::<Vec<_>>()
    };
    if let Some(least) = limits.min_available_memory_bytes {
        let values = samples(|sample| sample.available_memory_bytes);
        judged.push(lowest("available memory, bytes", least, &values));
    }
    if let Some(most) = limits.max_wal_bytes {
        let values = samples(|sample| sample.wal_bytes);
        judged.push(highest("write-ahead log, bytes", most, &values));
    }
    if let Some(most) = limits.max_latency_ms {
        let values = samples(|sample| sample.latency_ms);
        judged.push(highest("append, ms", most, &values));
    }
    if let Some(most) = limits.max_open_ms {
        let values = curve
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Opened { at, open_ms, .. } => Some((at.second, *open_ms)),
                _ => None,
            })
            .collect::<Vec<_>>();
        judged.push(highest("open, ms", most, &values));
    }
    if let Some(most) = limits.max_whole_file_read_bytes_per_second {
        judged.push(whole_file_reads(curve, most));
    }
    for table in &limits.tables_checked {
        judged.push(table_checked(curve, table));
    }
    judged.extend(brakes_pulled(curve));
    let text = page(curve, &judged);
    Summary { judged, text }
}

/// What every run is judged by: that it wrote for all its seconds and ended, at every kill point it
/// was to reach.
fn run_is_whole(curve: &Curve) -> Vec<Judged> {
    let progress = curve.progress();
    let (seconds, points) = curve
        .load()
        .map_or((0, 0), |load| (load.seconds, load.kill_at.len()));
    let whole = |limit: &str, allowed: String, measured: String, kept: bool| Judged {
        limit: limit.to_owned(),
        allowed,
        measured,
        verdict: if kept {
            Verdict::Within
        } else {
            Verdict::NotMeasured
        },
        crossed_at: None,
        crossed_times: 0,
    };
    let done = curve.load().is_some_and(|load| progress.is_done(load));
    let mut judged = vec![whole(
        "the run wrote for its seconds and ended",
        seconds.to_string(),
        format!(
            "{}{}",
            progress.written_ms / 1_000,
            if progress.ended {
                ""
            } else {
                ", and did not end"
            }
        ),
        done,
    )];
    if points > 0 {
        judged.push(whole(
            "kill points reached",
            points.to_string(),
            progress.kills.to_string(),
            progress.kills >= points,
        ));
    }
    judged
}

fn highest(limit: &str, most: u64, values: &[(u64, u64)]) -> Judged {
    let worst = values.iter().map(|(_, value)| *value).max();
    by_value(limit, format!("at most {most}"), worst, values, |value| {
        value > most
    })
}

fn lowest(limit: &str, least: u64, values: &[(u64, u64)]) -> Judged {
    let worst = values.iter().map(|(_, value)| *value).min();
    by_value(limit, format!("at least {least}"), worst, values, |value| {
        value < least
    })
}

/// A limit judged value by value, each with its second.
fn by_value(
    limit: &str,
    allowed: String,
    worst: Option<u64>,
    values: &[(u64, u64)],
    crosses: impl Fn(u64) -> bool,
) -> Judged {
    let crossed = values
        .iter()
        .filter(|(_, value)| crosses(*value))
        .map(|(second, _)| *second)
        .collect::<Vec<_>>();
    Judged {
        limit: limit.to_owned(),
        allowed,
        measured: worst.map_or_else(|| "nothing".to_owned(), |worst| worst.to_string()),
        verdict: match (worst, crossed.is_empty()) {
            (None, _) => Verdict::NotMeasured,
            (Some(_), true) => Verdict::Within,
            (Some(_), false) => Verdict::Crossed,
        },
        crossed_at: crossed.first().copied(),
        crossed_times: crossed.len() as u64,
    }
}

/// The mean over every second in which the check had a table under way, the waits between two
/// included.
fn whole_file_reads(curve: &Curve, most: u64) -> Judged {
    let mut reads = Totals::default();
    for sample in curve.samples().filter(|sample| sample.table.is_some()) {
        reads.add(sample);
    }
    let mean = (reads.elapsed_ms > 0).then(|| (0, reads.mean(reads.read_bytes)));
    Judged {
        crossed_at: None,
        ..highest(
            "read while the check reads tables, bytes a second in the mean",
            most,
            mean.as_slice(),
        )
    }
}

fn table_checked(curve: &Curve, table: &str) -> Judged {
    let found = curve.lines.iter().find_map(|line| match line {
        Line::Report {
            at,
            checked: Some(checked),
            ..
        } if checked.table == table => Some((at.second, checked.elapsed_ms)),
        _ => None,
    });
    Judged {
        limit: format!("the check read {table} to its end"),
        allowed: "once".to_owned(),
        measured: found.map_or_else(
            || "never".to_owned(),
            |(second, elapsed_ms)| format!("at second {second}, in {elapsed_ms} ms"),
        ),
        verdict: if found.is_some() {
            Verdict::Within
        } else {
            Verdict::NotMeasured
        },
        crossed_at: None,
        crossed_times: 0,
    }
}

/// The brakes that stopped a process of the run, each as it was the first time; none when none did.
fn brakes_pulled(curve: &Curve) -> Vec<Judged> {
    let mut judged = BTreeMap::<Brake, Judged>::new();
    for line in &curve.lines {
        if let Line::Stopped {
            at,
            brake,
            least,
            measured,
        } = line
        {
            judged
                .entry(*brake)
                .or_insert_with(|| Judged {
                    limit: format!("brake: {}, bytes", brake.text()),
                    allowed: format!("at least {least}"),
                    measured: measured.to_string(),
                    verdict: Verdict::Crossed,
                    crossed_at: Some(at.second),
                    crossed_times: 0,
                })
                .crossed_times += 1;
        }
    }
    judged.into_values().collect()
}

/// Lines added up.
#[derive(Default)]
struct Totals {
    lines: u64,
    elapsed_ms: u64,
    read_bytes: u64,
    write_bytes: u64,
    most_read: u64,
    least_available: Option<u64>,
    least_free_disk: Option<u64>,
    most_working_set: u64,
    most_private: u64,
    most_wal: u64,
    slowest_ms: u64,
}

impl Totals {
    fn add(&mut self, sample: &Sample) {
        self.lines += 1;
        self.elapsed_ms += sample.elapsed_ms;
        self.read_bytes += sample.read_bytes;
        self.write_bytes += sample.write_bytes;
        self.most_read = self
            .most_read
            .max(a_second(sample.read_bytes, sample.elapsed_ms));
        self.least_available = Some(
            self.least_available
                .unwrap_or(u64::MAX)
                .min(sample.available_memory_bytes),
        );
        self.least_free_disk = Some(
            self.least_free_disk
                .unwrap_or(u64::MAX)
                .min(sample.free_disk_bytes),
        );
        self.most_working_set = self.most_working_set.max(sample.working_set_bytes);
        self.most_private = self.most_private.max(sample.private_bytes);
        self.most_wal = self.most_wal.max(sample.wal_bytes);
        self.slowest_ms = self.slowest_ms.max(sample.latency_ms);
    }

    fn mean(&self, bytes: u64) -> u64 {
        a_second(bytes, self.elapsed_ms)
    }
}

fn a_second(amount: u64, elapsed_ms: u64) -> u64 {
    amount.saturating_mul(1_000) / elapsed_ms.max(1)
}

fn mib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

/// `text` inside a cell of a table.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn row(page: &mut String, cells: &[String]) {
    page.push_str("| ");
    page.push_str(&cells.join(" | "));
    page.push_str(" |\n");
}

fn table(page: &mut String, title: &str, heads: &[&str]) {
    page.push_str(&format!("\n## {title}\n\n"));
    row(
        page,
        &heads
            .iter()
            .map(|head| (*head).to_owned())
            .collect::<Vec<_>>(),
    );
    row(page, &vec!["---".to_owned(); heads.len()]);
}

fn page(curve: &Curve, judged: &[Judged]) -> String {
    let mut page = "# Ledger stress run\n\n".to_owned();
    say_the_load(&mut page, curve);
    table(
        &mut page,
        "Limits",
        &["limit", "allowed", "measured", "verdict", "crossed at"],
    );
    for judged in judged {
        row(
            &mut page,
            &[
                cell(&judged.limit),
                judged.allowed.clone(),
                judged.measured.clone(),
                judged.verdict.to_string(),
                match (judged.crossed_at, judged.crossed_times) {
                    (Some(second), times) => format!("second {second}, {times} in all"),
                    (None, _) => String::new(),
                },
            ],
        );
    }
    let mut steps = BTreeMap::<Step, Totals>::new();
    for sample in curve.samples() {
        steps.entry(sample.step).or_default().add(sample);
    }
    table(
        &mut page,
        "Step by step (MiB, and MiB a second)",
        &[
            "step",
            "seconds",
            "available memory, least",
            "free disk, least",
            "working set, most",
            "private memory, most",
            "read, mean",
            "read, most",
            "written, mean",
            "log, most",
            "append, slowest, ms",
        ],
    );
    for (step, totals) in &steps {
        row(
            &mut page,
            &[
                step.text().to_owned(),
                totals.lines.to_string(),
                mib(totals.least_available.unwrap_or(0)),
                mib(totals.least_free_disk.unwrap_or(0)),
                mib(totals.most_working_set),
                mib(totals.most_private),
                mib(totals.mean(totals.read_bytes)),
                mib(totals.most_read),
                mib(totals.mean(totals.write_bytes)),
                mib(totals.most_wal),
                totals.slowest_ms.to_string(),
            ],
        );
    }
    say_the_processes(&mut page, curve);
    say_the_tables(&mut page, curve);
    say_the_reports(&mut page, curve);
    page
}

fn say_the_load(page: &mut String, curve: &Curve) {
    let Some(load) = curve.load() else {
        return;
    };
    let progress = curve.progress();
    // What each process counted last, added up.
    let (mut last, mut sent, mut bytes, mut committed) = (None::<&Sample>, 0, 0, 0);
    let mut missed = 0;
    for sample in curve.samples() {
        match last {
            Some(before) if before.at.process == sample.at.process => {
                missed += sample.at.second - before.at.second - 1;
                sent += sample.sent - before.sent;
                bytes += sample.sent_bytes - before.sent_bytes;
                committed += sample.committed - before.committed;
            }
            _ => {
                sent += sample.sent;
                bytes += sample.sent_bytes;
                committed += sample.committed;
            }
        }
        last = Some(sample);
    }
    let settings = load
        .settings
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
    page.push_str(&format!(
        "- The copy: {}\n- Asked for: {} records a second of {} bytes in the mean, for {} s; a fact \
         store of {} bytes every {} s\n- Settings: {}\n- Written: {sent} records, {} bytes each in \
         the mean, {} a second; {committed} seen committed\n- The curve: {} lines; {missed} seconds \
         without one, {} lines cut off\n",
        load.state_root,
        load.records_per_1000_s as f64 / 1_000.0,
        load.record_bytes,
        load.seconds,
        load.snapshot_bytes,
        load.snapshot_every_seconds,
        if settings.is_empty() {
            "the shipped ones"
        } else {
            settings.as_str()
        },
        bytes / sent.max(1),
        a_second(sent, progress.written_ms),
        curve.samples().count(),
        curve.torn,
    ));
}

fn say_the_processes(page: &mut String, curve: &Curve) {
    table(
        page,
        "Processes",
        &["process", "at second", "what", "open, ms", "newest record"],
    );
    for line in &curve.lines {
        let (at, what, open, head) = match line {
            Line::Opened { at, open_ms, head } => (
                at,
                "opened".to_owned(),
                open_ms.to_string(),
                head.to_string(),
            ),
            Line::Kill { at, point } => (
                at,
                format!("ended by the tool at {point:?}"),
                String::new(),
                String::new(),
            ),
            Line::Stopped { at, brake, .. } => (
                at,
                format!("stopped by its brake: {}", brake.text()),
                String::new(),
                String::new(),
            ),
            Line::End { at, .. } => (at, "ended".to_owned(), String::new(), String::new()),
            Line::Start { .. } | Line::Sample(_) | Line::Report { .. } => continue,
        };
        row(
            page,
            &[
                at.process.to_string(),
                at.second.to_string(),
                what,
                open,
                head,
            ],
        );
    }
}

fn say_the_tables(page: &mut String, curve: &Curve) {
    table(
        page,
        "Tables the check read to their end",
        &["table", "at second", "ms"],
    );
    for line in &curve.lines {
        if let Line::Report {
            at,
            checked: Some(checked),
            ..
        } = line
        {
            row(
                page,
                &[
                    cell(&checked.table),
                    at.second.to_string(),
                    checked.elapsed_ms.to_string(),
                ],
            );
        }
    }
}

fn say_the_reports(page: &mut String, curve: &Curve) {
    let mut kinds = BTreeMap::<String, (u64, u64, &str)>::new();
    for line in &curve.lines {
        if let Line::Report {
            at,
            outcome,
            text,
            checked: None,
        } = line
        {
            let kind = outcome.as_ref().map_or_else(
                || "a line".to_owned(),
                |outcome| outcome.code().as_str().to_owned(),
            );
            let (times, _, _) = kinds.entry(kind).or_insert((0, at.second, text.as_str()));
            *times += 1;
        }
    }
    table(
        page,
        "What else the ledger said",
        &["what", "times", "first at second", "the first"],
    );
    for (kind, (times, second, text)) in &kinds {
        row(
            page,
            &[
                cell(kind),
                times.to_string(),
                second.to_string(),
                cell(text),
            ],
        );
    }
}
