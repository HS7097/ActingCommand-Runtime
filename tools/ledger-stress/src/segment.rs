// SPDX-License-Identifier: AGPL-3.0-only

//! One process of a run: it opens the writer on the copy, writes at the run's rate with the
//! background check beside it, and adds a line a second to the curve from its first second to its
//! last, the open and the close included.
//!
//! - **The rate holds** whatever the ledger does: each record is due at a time of its own, and one
//!   the writer is late with does not put off the next, as the Runtime's do not wait for each other.
//! - **The latency** of an append is the time from its send until its commit was seen, which is at
//!   most until the next record or second is due.
//! - **A kill point** is looked for once a second. The process asks to be ended and goes on writing
//!   until it is, so that the end finds it at work.
//! - **A brake** is looked at before the open and once a second. Below one the process sends nothing
//!   more, closes its writer and ends, and the curve says which brake it was.

use crate::copy_guard::MarkedCopy;
use crate::curve::{
    At, CURVE_FILE, CheckedTable, Curve, CurveWriter, Line, Progress, Sample, Step,
};
use crate::error::StressError;
use crate::mix::{FactImage, Mix, encoded_bytes};
use crate::options::{Brake, Brakes, KillPoint, Load};
use crate::surroundings::{Reading, Surroundings};
use crate::writer::{self, WatchedClock, WriterParts, WriterSaid};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{EventId, SanitizedEventDraft};
use actingcommand_ledger::{GlobalLedger, LedgerCode, LedgerRunFactsReport, LedgerStorageReport};
use actingcommand_runtime_config::LedgerObserverConfig;
use actingcommand_runtime_database::DATABASE_FILE;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

/// How long the last records may take to be written once all are sent.
const LAST_RECORDS_WAIT_MS: u64 = 600_000;

/// Runs one process of the run `load`, which goes on where the curve in `out` ends. One that a brake
/// stopped ended well: what stopped it is in the curve.
pub fn run(
    copy: &MarkedCopy,
    out: &Path,
    load: &Load,
    brakes: Brakes,
    mut around: Surroundings,
) -> Result<(), StressError> {
    copy.check_output(out)?;
    let section = writer::section(&load.settings)?;
    let mix = Mix::sized(load.record_bytes)?;
    let facts = FactImage::sized(load.snapshot_bytes)?;
    fs::create_dir_all(out).map_err(|error| StressError::File {
        path: out.to_path_buf(),
        error,
    })?;
    let path = out.join(CURVE_FILE);
    let before = Curve::read(&path)?;
    if before.load().is_some_and(|earlier| earlier != load) {
        return Err(StressError::OtherRun { path });
    }
    let started_ms = around.pace.now_ms();
    let reading = around.meter.read()?;
    let mut segment = Segment {
        load,
        brakes,
        database: copy.root().join(DATABASE_FILE),
        wal: copy.root().join(format!("{DATABASE_FILE}-wal")),
        parts: WriterParts {
            scrub_clock: Arc::new(WatchedClock::new(Arc::clone(&around.scrub_clock))),
            log_clock: around.log_clock.clone(),
            said: Arc::new(WriterSaid::default()),
        },
        around,
        curve: CurveWriter::open(&path)?,
        before: before.progress(),
        started_ms,
        next_second: 1,
        last: (started_ms, reading),
        opened_ms: started_ms,
        head: 0,
        kill_asked: false,
        frame_index_said: false,
        sent: Sent::default(),
    };
    segment.begin()?;
    if segment.brake()? {
        return segment.end();
    }
    let ledger = segment.open(copy, &section)?;
    let written = segment.write(&ledger, mix, facts);
    let closed = segment.close(ledger);
    match (written, closed) {
        (Ok(()), closed) => closed?,
        (Err(error), Ok(())) => return Err(error),
        (Err(error), Err(closing)) => {
            eprintln!("ERROR ledger-stress: the close failed too: {closing}");
            return Err(error);
        }
    }
    segment.end()
}

/// What this process has sent, and what of it is not answered yet.
#[derive(Default)]
struct Sent {
    writing_ms: u64,
    records: u64,
    bytes: u64,
    committed: u64,
    /// When each record without an answer was sent.
    waiting: BTreeMap<EventId, u64>,
    /// The slowest append answered since the last line.
    slowest_ms: u64,
}

struct Segment<'a> {
    load: &'a Load,
    brakes: Brakes,
    database: PathBuf,
    wal: PathBuf,
    parts: WriterParts,
    around: Surroundings,
    curve: CurveWriter,
    /// Where the processes before this one left the run.
    before: Progress,
    started_ms: u64,
    /// The second of this process that the next line is for.
    next_second: u64,
    last: (u64, Reading),
    opened_ms: u64,
    head: u64,
    kill_asked: bool,
    frame_index_said: bool,
    sent: Sent,
}

impl Segment<'_> {
    fn now(&self) -> u64 {
        self.around.pace.now_ms()
    }

    fn at(&self) -> At {
        At {
            process: self.before.processes + 1,
            second: self.before.second + (self.now() - self.started_ms) / 1_000,
            unix_ms: self.around.pace.unix_ms(),
        }
    }

    fn next_line_ms(&self) -> u64 {
        self.started_ms + self.next_second * 1_000
    }

    fn begin(&mut self) -> Result<(), StressError> {
        let line = Line::Start {
            at: self.at(),
            pid: std::process::id(),
            load: Box::new(self.load.clone()),
            database_bytes: file_bytes(&self.database)?,
            wal_bytes: file_bytes(&self.wal)?,
        };
        self.curve.write(&line)
    }

    fn end(&mut self) -> Result<(), StressError> {
        let line = Line::End {
            at: self.at(),
            writing_ms: self.sent.writing_ms,
            sent: self.sent.records,
        };
        self.curve.write(&line)
    }

    /// Whether the newest reading lies below a brake, which the curve then says.
    fn brake(&mut self) -> Result<bool, StressError> {
        let reading = self.last.1;
        let pulled = [
            (
                Brake::AvailableMemory,
                self.brakes.available_memory_bytes,
                reading.available_memory_bytes,
            ),
            (
                Brake::FreeDisk,
                self.brakes.free_disk_bytes,
                reading.free_disk_bytes,
            ),
        ]
        .into_iter()
        .find(|(_, least, measured)| measured < least);
        let Some((brake, least, measured)) = pulled else {
            return Ok(false);
        };
        eprintln!(
            "ERROR ledger-stress: stopped, {} is {measured} bytes and is to be at least {least}{}",
            brake.text(),
            brake.advice()
        );
        let line = Line::Stopped {
            at: self.at(),
            brake,
            least,
            measured,
        };
        self.curve.write(&line)?;
        Ok(true)
    }

    /// The writer, opened on a thread of its own so that the curve goes on meanwhile.
    fn open(
        &mut self,
        copy: &MarkedCopy,
        section: &LedgerObserverConfig,
    ) -> Result<GlobalLedger, StressError> {
        let from = self.now();
        let (copy, section, parts) = (copy.clone(), section.clone(), self.parts.clone());
        let unix_ms = self.around.pace.unix_ms();
        let opening = on_a_thread("ledger-stress-open", move || {
            writer::open(&copy, &section, &parts, unix_ms)
        })?;
        let ledger = self.answer(&opening, Step::Opening)??;
        self.opened_ms = self.now();
        self.head = ledger.published_head()?;
        if self.head < self.before.head {
            let missing = StressError::RecordsMissing {
                seen: self.before.head,
                head: self.head,
            };
            self.close(ledger)?;
            return Err(missing);
        }
        let line = Line::Opened {
            at: self.at(),
            open_ms: self.opened_ms - from,
            head: self.head,
        };
        self.curve.write(&line)?;
        if let Some(finding) = ledger.reader_pool_finding() {
            self.say(None, StressError::Ledger(finding.clone()).to_string())?;
        }
        Ok(ledger)
    }

    /// Writes for what is left of the run's seconds, or until a brake is pulled, then waits until
    /// every record sent is committed.
    fn write(
        &mut self,
        ledger: &GlobalLedger,
        mut mix: Mix,
        facts: Option<FactImage>,
    ) -> Result<(), StressError> {
        let opened = self.opened_ms;
        let wanted = self
            .load
            .seconds
            .saturating_mul(1_000)
            .saturating_sub(self.before.written_ms);
        let end = opened.saturating_add(wanted);
        let per_1000_s = self.load.records_per_1000_s;
        let due = |record: u64| opened + record.saturating_mul(1_000_000) / per_1000_s;
        let mut records = 0;
        let mut facts = facts.map(|image| {
            let every = self.load.snapshot_every_seconds.saturating_mul(1_000);
            let next = opened + every - self.before.written_ms % every;
            (image, every, next)
        });
        let stopped = loop {
            if self.around.parent_gone.load(Ordering::Relaxed) {
                return Err(StressError::ParentGone);
            }
            let now = self.now();
            self.sent.writing_ms = now.min(end) - opened;
            let sample = self.line_when_due(Some(ledger), Step::Starting)?;
            if self.brake()? {
                break true;
            }
            if let Some(sample) = sample {
                self.ask_for_the_end_when_due(&sample)?;
            }
            while due(records) < end
                && due(records) <= self.now()
                && self.now() < self.next_line_ms()
            {
                let draft = mix.record(self.around.pace.unix_ms())?;
                self.send(ledger, draft)?;
                records += 1;
            }
            if let Some((image, every, next)) = &mut facts
                && *next <= now
                && *next < end
            {
                for part in image.seal(ledger.published_head()?, self.around.pace.unix_ms())? {
                    self.send(ledger, part)?;
                }
                while *next <= now {
                    *next += *every;
                }
            }
            if now >= end && due(records) >= end {
                break false;
            }
            let next = facts
                .as_ref()
                .map_or(end, |(_, _, next)| end.min(*next))
                .min(self.next_line_ms())
                .min(due(records));
            self.confirm(ledger, self.around.pace.patience_until(next))?;
            if self.sent.waiting.is_empty() {
                self.around.pace.sleep_until(next);
            }
        };
        if !stopped {
            self.sent.writing_ms = wanted;
        }
        let from = self.now();
        loop {
            self.line_when_due(Some(ledger), Step::Starting)?;
            self.confirm(ledger, self.around.pace.patience_until(self.next_line_ms()))?;
            if self.sent.waiting.is_empty() {
                return Ok(());
            }
            let waited_ms = self.now() - from;
            if waited_ms >= LAST_RECORDS_WAIT_MS {
                return Err(StressError::Unconfirmed {
                    records: self.sent.waiting.len(),
                    waited_ms,
                });
            }
        }
    }

    fn send(
        &mut self,
        ledger: &GlobalLedger,
        draft: SanitizedEventDraft,
    ) -> Result<(), StressError> {
        let bytes = encoded_bytes(&draft)?;
        let now = self.now();
        let accepted = ledger.append_deferred(draft)?;
        self.sent.waiting.insert(*accepted.event_id(), now);
        self.sent.records += 1;
        self.sent.bytes += bytes;
        Ok(())
    }

    /// Takes the answers that came, and waits at most `patience` for the rest. A record the ledger
    /// refuses ends the run.
    fn confirm(&mut self, ledger: &GlobalLedger, patience: Duration) -> Result<(), StressError> {
        let answers = ledger.confirm_deferred(patience)?;
        if let Some(refused) = answers.failed.into_iter().next() {
            return Err(refused.into());
        }
        let now = self.now();
        for committed in &answers.committed {
            if let Some(sent_ms) = self.sent.waiting.remove(committed.event_id()) {
                self.sent.slowest_ms = self.sent.slowest_ms.max(now - sent_ms);
            }
            self.sent.committed += 1;
        }
        Ok(())
    }

    fn close(&mut self, ledger: GlobalLedger) -> Result<(), StressError> {
        let told = self.say_what_the_ledger_said(&ledger);
        let closing = on_a_thread("ledger-stress-close", move || ledger.close_reporting())?;
        let (closed, reports) = self.answer(&closing, Step::Closing)?;
        for report in reports {
            self.say_report(report)?;
        }
        self.say_what_the_writer_said()?;
        closed?;
        told
    }

    /// Waits for a thread's answer while the curve goes on.
    fn answer<T>(&mut self, answer: &Receiver<T>, step: Step) -> Result<T, StressError> {
        loop {
            self.line_when_due(None, step)?;
            let patience = self.around.pace.patience_until(self.next_line_ms());
            match answer.recv_timeout(patience) {
                Ok(answer) => return Ok(answer),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(StressError::ThreadEnded),
            }
        }
    }

    /// The line of the second that just ended, if its time has come. Seconds the process missed
    /// altogether have none. `otherwise` is the step while there is no `ledger` to ask.
    fn line_when_due(
        &mut self,
        ledger: Option<&GlobalLedger>,
        otherwise: Step,
    ) -> Result<Option<Sample>, StressError> {
        let now = self.now();
        if now < self.next_line_ms() {
            return Ok(None);
        }
        self.next_second = (now - self.started_ms) / 1_000 + 1;
        let reading = self.around.meter.read()?;
        let check = ledger.and_then(GlobalLedger::check_status);
        let step = check.map_or(otherwise, |check| Step::from(check.phase));
        if let Some(ledger) = ledger {
            self.head = ledger.published_head()?;
        }
        let (last_ms, last) = std::mem::replace(&mut self.last, (now, reading));
        let oldest = self.sent.waiting.values().min().copied();
        let sample = Sample {
            at: self.at(),
            step,
            table: (step == Step::WholeFile)
                .then(|| self.parts.scrub_clock.table())
                .flatten(),
            check_rows: check.map_or(0, |check| check.rows_checked),
            check_rows_total: check.map_or(0, |check| check.rows_total),
            available_memory_bytes: reading.available_memory_bytes,
            free_disk_bytes: reading.free_disk_bytes,
            working_set_bytes: reading.working_set_bytes,
            private_bytes: reading.private_bytes,
            elapsed_ms: now - last_ms,
            read_bytes: reading.read_bytes.saturating_sub(last.read_bytes),
            write_bytes: reading.write_bytes.saturating_sub(last.write_bytes),
            wal_bytes: file_bytes(&self.wal)?,
            head: self.head,
            writing_ms: self.sent.writing_ms,
            sent: self.sent.records,
            sent_bytes: self.sent.bytes,
            committed: self.sent.committed,
            latency_ms: std::mem::take(&mut self.sent.slowest_ms)
                .max(oldest.map_or(0, |sent_ms| now - sent_ms)),
        };
        self.curve.write(&Line::Sample(Box::new(sample.clone())))?;
        self.say_what_the_writer_said()?;
        if let Some(ledger) = ledger {
            self.say_what_the_ledger_said(ledger)?;
        }
        Ok(Some(sample))
    }

    fn ask_for_the_end_when_due(&mut self, sample: &Sample) -> Result<(), StressError> {
        let Some(point) = self.load.kill_at.get(self.before.kills) else {
            return Ok(());
        };
        let reached = match point {
            KillPoint::Seconds(seconds) => sample.writing_ms >= seconds.saturating_mul(1_000),
            KillPoint::Rows => sample.step == Step::Rows,
            KillPoint::WholeFile => sample.table.is_some(),
            KillPoint::WalBytes(bytes) => sample.wal_bytes >= *bytes,
        };
        if !reached || self.kill_asked {
            return Ok(());
        }
        self.kill_asked = true;
        let line = Line::Kill {
            at: self.at(),
            point: point.clone(),
        };
        self.curve.write(&line)?;
        (self.around.ask_to_be_ended)().map_err(StressError::Output)
    }

    /// What the ledger's threads found since the last time. Damage ends the run, as it stops a
    /// Runtime.
    fn say_what_the_ledger_said(&mut self, ledger: &GlobalLedger) -> Result<(), StressError> {
        for report in ledger.take_storage_reports() {
            self.say_report(report)?;
        }
        for report in ledger.take_run_facts_reports() {
            let text = match report {
                LedgerRunFactsReport::Line(line) => line.line(),
                LedgerRunFactsReport::Finding(finding) => StressError::Ledger(finding).to_string(),
            };
            self.say(None, text)?;
        }
        for finding in ledger.take_reader_pool_findings() {
            self.say(None, StressError::Ledger(finding).to_string())?;
        }
        if !self.frame_index_said
            && let Some(finding) = ledger.scrub_frame_refs_finding()
        {
            self.frame_index_said = true;
            self.say(None, StressError::Ledger(finding).to_string())?;
        }
        match ledger.scrub_finding() {
            Some(damage) => Err(damage.into()),
            None => Ok(()),
        }
    }

    fn say_what_the_writer_said(&mut self) -> Result<(), StressError> {
        for (outcome, text) in self.parts.said.take() {
            self.say(outcome, text)?;
        }
        Ok(())
    }

    fn say_report(&mut self, report: LedgerStorageReport) -> Result<(), StressError> {
        self.say(Some(report.outcome), report.developer)
    }

    fn say(&mut self, outcome: Option<Outcome>, text: String) -> Result<(), StressError> {
        let checked = outcome
            .as_ref()
            .filter(|outcome| outcome.is(LedgerCode::LedgerCheckProgress))
            .and_then(|_| checked_table(&text));
        let line = Line::Report {
            at: self.at(),
            outcome,
            text,
            checked,
        };
        self.curve.write(&line)
    }
}

/// The table a line of the check says it found sound, as the ledger's own log line names it
/// (`at=table table=<name> elapsed_ms=<n>`, `contracts/ledger-observer.md` section 15).
fn checked_table(text: &str) -> Option<CheckedTable> {
    let mut parts = text.strip_prefix("at=table ")?.split(' ');
    let table = parts.next()?.strip_prefix("table=")?.to_owned();
    let elapsed_ms = parts.next()?.strip_prefix("elapsed_ms=")?.parse().ok()?;
    Some(CheckedTable { table, elapsed_ms })
}

/// The length of the file at `path`, 0 when there is none.
fn file_bytes(path: &Path) -> Result<u64, StressError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(StressError::File {
            path: path.to_path_buf(),
            error,
        }),
    }
}

/// Runs `work` on a thread named `name`, whose answer comes through the channel returned.
fn on_a_thread<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Receiver<T>, StressError> {
    let (answer, answers): (SyncSender<T>, _) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            // Nobody takes the answer once the run has failed for another cause.
            let _unwanted = answer.send(work());
        })
        .map_err(StressError::Thread)?;
    Ok(answers)
}
