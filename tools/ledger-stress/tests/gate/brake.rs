// SPDX-License-Identifier: AGPL-3.0-only

//! Below a brake the tool sends nothing more, closes its writer and ends, and the page says so; below
//! one from the start it opens no ledger at all. The clock and the counters are the test's own, but
//! for the program itself, whose brake lies above what any machine has.

use crate::refusals::contents;
use crate::{GATE_WAIT, command_line, mark, state_root};
use actingcommand_ledger::{LedgerScrubClock, SteppingScrubClock};
use actingcommand_ledger_stress::copy_guard::MarkedCopy;
use actingcommand_ledger_stress::curve::{CURVE_FILE, Curve, Line};
use actingcommand_ledger_stress::error::StressError;
use actingcommand_ledger_stress::options::{self, Brake, Command as Parsed, Load, RunOptions};
use actingcommand_ledger_stress::segment;
use actingcommand_ledger_stress::summary::{self, Limits, Verdict};
use actingcommand_ledger_stress::surroundings::{Meter, Pace, Reading, Surroundings};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

const AT_MS: u64 = 1_752_147_200_000;
const LEAST_MEMORY: u64 = 4 << 30;
const LEAST_DISK: u64 = 6 << 30;
const PLENTY: u64 = 64 << 30;

/// The time of the process, which moves when it sleeps.
struct Scripted {
    now_ms: AtomicU64,
}

impl Pace for Scripted {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }

    fn unix_ms(&self) -> u64 {
        AT_MS + self.now_ms()
    }

    fn sleep_until(&self, at_ms: u64) {
        self.now_ms.fetch_max(at_ms, Ordering::SeqCst);
    }

    fn patience_until(&self, _at_ms: u64) -> Duration {
        GATE_WAIT
    }
}

/// The memory and the disk the machine has left, at each look what `left` answers; the first look,
/// 0, is the one before the open, and look n the one for second n.
struct Left {
    looks: u64,
    left: fn(u64) -> (u64, u64),
}

impl Meter for Left {
    fn read(&mut self) -> Result<Reading, StressError> {
        let (available_memory_bytes, free_disk_bytes) = (self.left)(self.looks);
        self.looks += 1;
        Ok(Reading {
            available_memory_bytes,
            free_disk_bytes,
            working_set_bytes: 1,
            private_bytes: 1,
            read_bytes: self.looks,
            write_bytes: self.looks,
        })
    }
}

/// One process of the run `options`, on a machine that has `left` left.
fn process(copy: &MarkedCopy, options: &RunOptions, load: &Load, left: fn(u64) -> (u64, u64)) {
    // Neither clock is let go: the check and the log's copy wait for it until the writer closes.
    let around = Surroundings {
        pace: Arc::new(Scripted {
            now_ms: AtomicU64::new(0),
        }),
        meter: Box::new(Left { looks: 0, left }),
        scrub_clock: SteppingScrubClock::starting_at(AT_MS) as Arc<dyn LedgerScrubClock>,
        log_clock: Some(SteppingScrubClock::new() as Arc<dyn LedgerScrubClock>),
        ask_to_be_ended: Box::new(|| Ok(())),
        parent_gone: Arc::new(AtomicBool::new(false)),
    };
    segment::run(copy, &options.out, load, options.brakes, around).expect("the process ends well");
}

/// What the lines of process `number` say of its writer, its brake and its end.
fn told(out: &Path, number: u64) -> Vec<String> {
    let curve = Curve::read(&out.join(CURVE_FILE)).expect("the curve");
    curve
        .lines
        .iter()
        .filter_map(|line| match line {
            Line::Opened { at, .. } if at.process == number => Some("opened".to_owned()),
            Line::Sample(sample) if sample.at.process == number => {
                assert_eq!(sample.committed, sample.sent);
                Some(format!("sent {}", sample.sent))
            }
            Line::Stopped {
                at,
                brake,
                least,
                measured,
            } if at.process == number => Some(format!(
                "second {}: {} {measured} below {least}",
                at.second,
                brake.text()
            )),
            Line::End {
                at,
                writing_ms,
                sent,
            } if at.process == number => Some(format!("ended, wrote {writing_ms} ms, sent {sent}")),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_below_a_brake_stops_writing_ends_and_says_so() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    mark(&root);
    let out = home.path().join("out");
    let line = command_line(
        "run",
        &root,
        &out,
        &[
            "--records-per-second",
            "10",
            "--record-bytes",
            "2000",
            "--seconds",
            "4",
            "--stop-below-available-memory-bytes",
            &LEAST_MEMORY.to_string(),
            "--stop-below-free-disk-bytes",
            &LEAST_DISK.to_string(),
        ],
    );
    let Ok(Parsed::Run(options)) = options::parse(&line) else {
        panic!("{line:?} is a run");
    };
    let copy = MarkedCopy::check(&root).expect("a marked copy");
    let load = options.load(&copy);

    // At the line it goes on; one byte below, at second 2, it stops with what it had sent.
    process(&copy, &options, &load, |look| match look {
        0 | 1 => (LEAST_MEMORY, LEAST_DISK),
        _ => (LEAST_MEMORY - 1, LEAST_DISK),
    });
    assert_eq!(
        told(&out, 1),
        [
            "opened".to_owned(),
            "sent 10".to_owned(),
            "sent 20".to_owned(),
            format!(
                "second 2: available memory {} below {LEAST_MEMORY}",
                LEAST_MEMORY - 1
            ),
            // The record due at the second of the brake was not sent any more.
            "ended, wrote 2000 ms, sent 20".to_owned(),
        ]
    );
    let progress = Curve::read(&out.join(CURVE_FILE))
        .expect("the curve")
        .progress();
    assert!(progress.stopped && progress.ended, "{progress:?}");
    assert!(!progress.is_done(&load), "{progress:?}");

    // Below the other one from the start: no ledger is opened, and the copy is as it was.
    let before = contents(&root);
    process(&copy, &options, &load, |_| (PLENTY, LEAST_DISK - 1));
    assert_eq!(
        told(&out, 2),
        [
            format!("second 2: free disk {} below {LEAST_DISK}", LEAST_DISK - 1),
            "ended, wrote 0 ms, sent 0".to_owned(),
        ]
    );
    assert!(contents(&root) == before, "the copy was written to");

    // With enough left again the run goes on and becomes whole; that it was stopped stays said.
    process(&copy, &options, &load, |_| (PLENTY, PLENTY));
    let progress = Curve::read(&out.join(CURVE_FILE))
        .expect("the curve")
        .progress();
    assert!(progress.is_done(&load) && !progress.stopped, "{progress:?}");
    assert_eq!(progress.written_ms, 4_000);
    let summary = summary::write(&out, &Limits::default()).expect("the page");
    let judged = summary
        .judged
        .iter()
        .map(|judged| (judged.limit.as_str(), judged.verdict, judged.crossed_at))
        .collect::<Vec<_>>();
    let brake = |brake: Brake| format!("brake: {}, bytes", brake.text());
    assert_eq!(
        judged,
        [
            (
                "the run wrote for its seconds and ended",
                Verdict::Within,
                None
            ),
            (
                brake(Brake::AvailableMemory).as_str(),
                Verdict::Crossed,
                Some(2)
            ),
            (brake(Brake::FreeDisk).as_str(), Verdict::Crossed, Some(2)),
        ]
    );
    assert!(!summary.is_within());
}

#[test]
fn the_program_below_a_brake_opens_no_ledger_and_ends_with_the_exit_code_of_a_crossed_limit() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    mark(&root);
    let before = contents(&root);
    let more_than_any = u64::MAX.to_string();
    let line = command_line(
        "run",
        &root,
        &home.path().join("out"),
        &[
            "--records-per-second",
            "10",
            "--record-bytes",
            "2000",
            "--seconds",
            "1",
            "--stop-below-free-disk-bytes",
            &more_than_any,
        ],
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ledger-stress"))
        .args(&line)
        .output()
        .expect("the program runs");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let page = String::from_utf8_lossy(&output.stdout);
    assert!(page.contains("stopped by its brake: free disk"), "{page}");
    assert!(contents(&root) == before, "the copy was written to");

    // A run that leaves a brake out is no run.
    let line = line
        .into_iter()
        .filter(|argument| *argument != more_than_any && !argument.contains("free-disk"))
        .collect::<Vec<_>>();
    assert!(matches!(options::parse(&line), Err(StressError::Usage(_))));
}
