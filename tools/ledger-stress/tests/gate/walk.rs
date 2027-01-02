// SPDX-License-Identifier: AGPL-3.0-only

//! One process of a run on a clock of the test's own, which goes on only once the ledger has
//! answered: the writer, the background check and the synthetic records on a copy of 4,000. The
//! records come at the rate asked for, every second has its line, the check is walked into its
//! whole-file part and held there while the writes go on, and the page is made from it all.

use crate::{GATE_WAIT, command_line, mark, state_root};
use actingcommand_contract::IdentifierIssuer;
use actingcommand_ledger::{
    LedgerScrubClock, SteppingScrubClock, SyntheticInstance, SyntheticLedgerSpec,
    write_synthetic_ledger,
};
use actingcommand_ledger_stress::copy_guard::MarkedCopy;
use actingcommand_ledger_stress::curve::{CURVE_FILE, Curve, Line, Step};
use actingcommand_ledger_stress::error::StressError;
use actingcommand_ledger_stress::options::{self, Command, KillPoint};
use actingcommand_ledger_stress::segment;
use actingcommand_ledger_stress::summary::{self, Limits, SUMMARY_FILE};
use actingcommand_ledger_stress::surroundings::{Meter, Pace, Reading, Surroundings};
use actingcommand_runtime_database::RuntimeDatabase;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

const AT_MS: u64 = 1_752_147_200_000;
const HISTORY_RECORDS: u64 = 4_000;
/// The check goes into the whole file here, is held in the first table that takes more than a look,
/// and is let go here.
const HELD_FROM_MS: u64 = 2_000;
const HELD_UNTIL_MS: u64 = 4_000;
/// The check's clock may go as far as its second pass, whose end is when the whole file is due, and
/// not to its third.
const CHECK_UNTIL_MS: u64 = 4_000_000;
const RECORDS_A_SECOND: u64 = 200;
const SECONDS: u64 = 6;
/// A fact store of a little less than a MiB, sealed in three parts at the seconds 2 and 4.
const SEALED_PARTS: u64 = 3;
const READ_A_LINE: u64 = 1_000;

/// The time of the process, which moves when it sleeps, and with it the check.
struct Scripted {
    now_ms: AtomicU64,
    check: Arc<SteppingScrubClock>,
}

impl Pace for Scripted {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }

    fn unix_ms(&self) -> u64 {
        AT_MS + self.now_ms()
    }

    fn sleep_until(&self, at_ms: u64) {
        let before = self.now_ms.fetch_max(at_ms, Ordering::SeqCst);
        if before < HELD_FROM_MS && at_ms >= HELD_FROM_MS {
            self.check.hold_whole_file_check(true);
            self.check.run_until(CHECK_UNTIL_MS);
            assert!(
                self.check.wait_whole_file_check_held(GATE_WAIT),
                "the check reads a table"
            );
        } else if !(HELD_FROM_MS..HELD_UNTIL_MS).contains(&at_ms) {
            self.check.hold_whole_file_check(false);
            assert!(self.check.wait_idle(GATE_WAIT), "the check waits");
        }
    }

    fn patience_until(&self, _at_ms: u64) -> Duration {
        GATE_WAIT
    }
}

/// Counters that grow by the same at each look.
struct Steady {
    looks: u64,
}

impl Meter for Steady {
    fn read(&mut self) -> Result<Reading, StressError> {
        self.looks += 1;
        Ok(Reading {
            available_memory_bytes: 8 << 30,
            free_disk_bytes: 8 << 30,
            working_set_bytes: 64 << 20,
            private_bytes: 32 << 20,
            read_bytes: self.looks * READ_A_LINE,
            write_bytes: self.looks,
        })
    }
}

/// What the copy holds before the run.
fn write_history(root: &Path) {
    let instance = IdentifierIssuer::new()
        .and_then(|issuer| issuer.mint_instance_id())
        .expect("an instance");
    let database = RuntimeDatabase::open_existing(root, false).expect("the database");
    let spec = SyntheticLedgerSpec::new(
        HISTORY_RECORDS,
        vec![SyntheticInstance {
            alias: "history".to_owned(),
            instance_id: *instance.transport(),
        }],
    );
    write_synthetic_ledger(&database, &spec).expect("the history");
}

#[test]
fn a_process_writes_at_its_rate_beside_the_check_with_a_line_a_second() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    write_history(&root);
    mark(&root);
    let out = home.path().join("out");
    let line = command_line(
        "run",
        &root,
        &out,
        &[
            "--records-per-second",
            "200",
            "--record-bytes",
            "2000",
            "--seconds",
            "6",
            "--snapshot-bytes",
            "1000000",
            "--snapshot-every-seconds",
            "2",
            "--kill-at",
            "whole-file",
            "--set",
            "ledger_observer.scrub_rows_per_second=100000",
            "--set",
            "ledger_observer.scrub_pass_interval_ms=3600000",
            "--set",
            "ledger_observer.scrub_whole_file_check_interval_ms=3600000",
        ],
    );
    let Ok(Command::Run(options)) = options::parse(&line) else {
        panic!("{line:?} is a run");
    };
    let copy = MarkedCopy::check(&root).expect("a marked copy");
    let load = options.load(&copy);

    let check = SteppingScrubClock::starting_at(AT_MS);
    let asked = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&asked);
    let around = Surroundings {
        pace: Arc::new(Scripted {
            now_ms: AtomicU64::new(0),
            check: Arc::clone(&check),
        }),
        meter: Box::new(Steady { looks: 0 }),
        scrub_clock: Arc::clone(&check) as Arc<dyn LedgerScrubClock>,
        // Never let go: nothing copies the log back, and a small one needs no copy.
        log_clock: Some(SteppingScrubClock::new() as Arc<dyn LedgerScrubClock>),
        // Nobody ends this process, so it goes on, as one does until it is ended.
        ask_to_be_ended: Box::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        parent_gone: Arc::new(AtomicBool::new(false)),
    };
    segment::run(&copy, &out, &load, options.brakes, around)
        .expect("the process writes for its seconds");

    let curve = Curve::read(&out.join(CURVE_FILE)).expect("the curve");
    assert_eq!(curve.torn, 0);
    assert_eq!(curve.load(), Some(&load));
    let samples = curve.samples().collect::<Vec<_>>();
    let seconds = samples
        .iter()
        .map(|sample| sample.at.second)
        .collect::<Vec<_>>();
    assert_eq!(seconds, (1..=SECONDS).collect::<Vec<_>>());
    for sample in &samples {
        let second = sample.at.second;
        // A line is taken before what is due in the same millisecond is sent.
        let sealed = match second {
            0..=2 => 0,
            3..=4 => SEALED_PARTS,
            _ => 2 * SEALED_PARTS,
        };
        assert_eq!(sample.sent, second * RECORDS_A_SECOND + sealed);
        assert_eq!(sample.committed, sample.sent);
        assert!(sample.head >= HISTORY_RECORDS + sample.committed);
        assert_eq!(sample.writing_ms, second * 1_000);
        assert_eq!(sample.elapsed_ms, 1_000);
        assert_eq!(sample.read_bytes, READ_A_LINE);
        assert!(sample.wal_bytes > 0);
        let held = (HELD_FROM_MS..HELD_UNTIL_MS).contains(&(second * 1_000));
        assert_eq!(sample.step == Step::WholeFile, held, "{sample:?}");
        assert_eq!(sample.table.is_some(), held, "{sample:?}");
        // The check came to the tables only past every record of the history.
        assert!(!held || sample.check_rows >= HISTORY_RECORDS, "{sample:?}");
    }
    // A frame's records are of the size asked for; those of its steps and runs are smaller. What a
    // sealed fact store adds is far more than its few records.
    let mean = samples[0].sent_bytes / samples[0].sent;
    assert!((1_200..2_500).contains(&mean), "{mean}");
    let sealed = samples[2].sent_bytes - samples[1].sent_bytes;
    assert!(sealed > 1_000_000 + RECORDS_A_SECOND * mean / 2, "{sealed}");

    // The point was reached in second 2, and asked for once.
    let kills = curve
        .lines
        .iter()
        .filter_map(|line| match line {
            Line::Kill { at, point } => Some((at.second, point.clone())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(kills, [(2, KillPoint::WholeFile)]);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert!(curve.progress().is_done(&load));

    let limits = Limits {
        max_whole_file_read_bytes_per_second: Some(READ_A_LINE),
        tables_checked: vec!["ledger_events".to_owned()],
        ..Limits::default()
    };
    let summary = summary::write(&out, &limits).expect("the page");
    assert!(summary.is_within(), "{}", summary.text);
    let page = std::fs::read_to_string(out.join(SUMMARY_FILE)).expect("the page");
    assert_eq!(page, summary.text);
}
