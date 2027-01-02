// SPDX-License-Identifier: AGPL-3.0-only

//! The page says of each limit that it was kept, crossed and where, or never measured, and only a
//! curve that kept them all is within. Judged on curves written here line by line.

use actingcommand_ledger_stress::curve::{
    At, CURVE_FILE, CheckedTable, Curve, CurveWriter, Line, Sample, Step,
};
use actingcommand_ledger_stress::error::StressError;
use actingcommand_ledger_stress::options::{KillPoint, Load};
use actingcommand_ledger_stress::summary::{Judged, Limits, Verdict, judge};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;

fn at(process: u64, second: u64) -> At {
    At {
        process,
        second,
        unix_ms: 1_752_147_200_000 + second * 1_000,
    }
}

fn load(kill_at: Vec<KillPoint>) -> Load {
    Load {
        state_root: "a copy".to_owned(),
        records_per_1000_s: 10_000,
        record_bytes: 2_000,
        seconds: 3,
        snapshot_bytes: 0,
        snapshot_every_seconds: 60,
        kill_at,
        settings: BTreeMap::new(),
    }
}

fn start(process: u64, second: u64, load: &Load) -> Line {
    Line::Start {
        at: at(process, second),
        pid: 1,
        load: Box::new(load.clone()),
        database_bytes: 1,
        wal_bytes: 0,
    }
}

fn sample(second: u64, table: Option<&str>) -> Sample {
    Sample {
        at: at(1, second),
        step: if table.is_some() {
            Step::WholeFile
        } else {
            Step::Rows
        },
        table: table.map(str::to_owned),
        check_rows: 1,
        check_rows_total: 2,
        available_memory_bytes: 1_000,
        free_disk_bytes: 1_000,
        working_set_bytes: 1,
        private_bytes: 1,
        elapsed_ms: 1_000,
        read_bytes: 100,
        write_bytes: 1,
        wal_bytes: 50,
        head: second,
        writing_ms: second * 1_000,
        sent: second * 10,
        sent_bytes: second * 20_000,
        committed: second * 10,
        latency_ms: 5,
    }
}

fn line(sample: Sample) -> Line {
    Line::Sample(Box::new(sample))
}

/// A whole run of one process: three seconds, the last two with the check in a table it finds sound.
fn curve(second: impl Fn(&mut Sample)) -> Curve {
    let mut lines = vec![
        start(1, 0, &load(Vec::new())),
        Line::Opened {
            at: at(1, 0),
            open_ms: 700,
            head: 1,
        },
    ];
    for (number, table) in [(1, None), (2, Some("ledger_events")), (3, Some("other"))] {
        let mut sample = sample(number, table);
        second(&mut sample);
        lines.push(line(sample));
    }
    lines.push(Line::Report {
        at: at(1, 3),
        outcome: None,
        text: "at=table table=ledger_events elapsed_ms=900".to_owned(),
        checked: Some(CheckedTable {
            table: "ledger_events".to_owned(),
            elapsed_ms: 900,
        }),
    });
    lines.push(Line::End {
        at: at(1, 3),
        writing_ms: 3_000,
        sent: 30,
    });
    Curve { lines, torn: 0 }
}

fn limits() -> Limits {
    Limits {
        min_available_memory_bytes: Some(1_000),
        max_wal_bytes: Some(50),
        max_latency_ms: Some(5),
        max_open_ms: Some(700),
        max_whole_file_read_bytes_per_second: Some(100),
        tables_checked: vec!["ledger_events".to_owned()],
    }
}

fn verdicts(judged: &[Judged]) -> Vec<Verdict> {
    judged.iter().map(|judged| judged.verdict).collect()
}

#[test]
fn a_curve_at_every_limit_is_within() {
    let summary = judge(&curve(|_| {}), &limits());
    assert_eq!(verdicts(&summary.judged), [Verdict::Within; 7]);
    assert!(summary.is_within());
}

/// What is changed in every line, the place of the limit it crosses, and the first second it does.
type Crossing = (fn(&mut Sample), usize, u64);

#[test]
fn each_limit_is_crossed_by_its_own_quantity_alone_and_says_where() {
    let cases: [Crossing; 3] = [
        (
            |sample| sample.available_memory_bytes -= sample.at.second / 2,
            1,
            2,
        ),
        (|sample| sample.wal_bytes += sample.at.second / 3, 2, 3),
        (|sample| sample.latency_ms += sample.at.second / 3, 3, 3),
    ];
    for (change, crossed, second) in cases {
        let summary = judge(&curve(change), &limits());
        let mut expected = [Verdict::Within; 7];
        expected[crossed] = Verdict::Crossed;
        assert_eq!(verdicts(&summary.judged), expected, "{:?}", summary.judged);
        assert_eq!(summary.judged[crossed].crossed_at, Some(second));
        assert!(!summary.is_within());
        assert!(
            summary
                .text
                .contains(&format!("CROSSED | second {second},")),
            "{}",
            summary.text
        );
    }

    // What is read is judged in the mean, and only while a table is read: a busy second before it
    // crosses nothing.
    let busy_before = curve(|sample| {
        if sample.table.is_none() {
            sample.read_bytes = 1_000_000;
        }
    });
    assert!(judge(&busy_before, &limits()).is_within());
    let busy_table = curve(|sample| sample.read_bytes += sample.at.second / 3 * 2);
    assert_eq!(
        verdicts(&judge(&busy_table, &limits()).judged)[5],
        Verdict::Crossed
    );

    let faster = Limits {
        max_open_ms: Some(699),
        ..limits()
    };
    assert_eq!(
        verdicts(&judge(&curve(|_| {}), &faster).judged)[4],
        Verdict::Crossed
    );
}

#[test]
fn a_limit_nothing_was_measured_for_is_not_kept() {
    // The check never came to a table.
    let mut early = curve(|sample| {
        sample.step = Step::Rows;
        sample.table = None;
    });
    early
        .lines
        .retain(|line| !matches!(line, Line::Report { .. }));
    let summary = judge(&early, &limits());
    assert_eq!(
        verdicts(&summary.judged)[5..],
        [Verdict::NotMeasured, Verdict::NotMeasured]
    );
    assert!(!summary.is_within());

    // A table another was read for.
    let other = Limits {
        tables_checked: vec!["other".to_owned()],
        ..Limits::default()
    };
    assert!(!judge(&curve(|_| {}), &other).is_within());

    // A run that stopped half way, and one whose kill point was never reached.
    let mut cut = curve(|_| {});
    cut.lines.truncate(4);
    assert!(!judge(&cut, &Limits::default()).is_within());
    let mut missed = curve(|_| {});
    missed.lines[0] = start(1, 0, &load(vec![KillPoint::WholeFile]));
    assert!(!judge(&missed, &Limits::default()).is_within());
}

#[test]
fn a_line_its_process_did_not_end_is_counted_and_any_other_is_refused() {
    let home = tempfile::tempdir().expect("a home");
    let path = home.path().join(CURVE_FILE);
    let torn = |text: &str| {
        OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .expect("the cut line");
    };
    let load = load(Vec::new());
    let write = |lines: &[Line]| {
        let mut writer = CurveWriter::open(&path).expect("the curve");
        for line in lines {
            writer.write(line).expect("a line");
        }
    };

    write(&[start(1, 0, &load), line(sample(1, None))]);
    torn("{\"line\":\"sam");
    write(&[start(2, 1, &load), line(sample(2, None))]);
    torn("{\"line\":\"sam");
    let curve = Curve::read(&path).expect("the curve");
    assert_eq!((curve.torn, curve.lines.len()), (2, 4));
    assert_eq!(curve.progress().processes, 2);

    // One in the middle of a process's lines is no cut: something else wrote there.
    write(&[line(sample(3, None))]);
    assert!(matches!(
        Curve::read(&path),
        Err(StressError::Curve { line: 6, .. })
    ));
}
