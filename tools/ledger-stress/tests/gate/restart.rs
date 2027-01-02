// SPDX-License-Identifier: AGPL-3.0-only

//! The program as it is used, on a small ledger: it ends its own process at work, starts it cold on
//! what that one left, and goes on with the same run and the same curve.

use crate::{command_line, mark, state_root};
use actingcommand_ledger_stress::curve::{CURVE_FILE, Curve, Line};
use actingcommand_ledger_stress::options::KillPoint;
use actingcommand_ledger_stress::summary::SUMMARY_FILE;
use std::fs;
use std::process::{Command, Output};

fn program(line: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ledger-stress"))
        .args(line)
        .output()
        .expect("the program runs")
}

#[test]
fn a_process_ended_at_work_is_followed_by_one_that_goes_on_where_it_was() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    mark(&root);
    let out = home.path().join("out");
    let load = |seconds| {
        command_line(
            "run",
            &root,
            &out,
            &[
                "--records-per-second",
                "50",
                "--record-bytes",
                "2000",
                "--seconds",
                seconds,
                "--kill-at",
                "1",
            ],
        )
    };

    let output = program(&load("3"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let curve = Curve::read(&out.join(CURVE_FILE)).expect("the curve");
    let progress = curve.progress();
    assert_eq!((progress.processes, progress.kills), (2, 1));
    assert!(
        progress.ended && progress.written_ms >= 3_000,
        "{progress:?}"
    );

    // The first process was ended, by its asking, and wrote no end of its own.
    let of_first = curve
        .lines
        .iter()
        .take_while(|line| !matches!(line, Line::Start { at, .. } if at.process == 2))
        .collect::<Vec<_>>();
    assert!(
        of_first.iter().any(|line| matches!(
            line,
            Line::Kill {
                point: KillPoint::Seconds(1),
                ..
            }
        )),
        "{of_first:?}"
    );
    assert!(
        !of_first.iter().any(|line| matches!(line, Line::End { .. })),
        "{of_first:?}"
    );
    // What it saw committed is there for the second, which goes on with the seconds.
    let seen = curve
        .samples()
        .filter(|sample| sample.at.process == 1)
        .map(|sample| (sample.committed, sample.head, sample.at.second))
        .last();
    let (committed, head, second) = seen.expect("the first process's lines");
    assert!(committed > 0);
    let opened = curve.lines.iter().find_map(|line| match line {
        Line::Opened { at, head, .. } if at.process == 2 => Some(*head),
        _ => None,
    });
    assert!(opened.is_some_and(|opened| opened >= head), "{opened:?}");
    let next = curve.samples().find(|sample| sample.at.process == 2);
    assert!(next.is_some_and(|next| next.at.second > second));

    // The same command again finds the run done; another load is another run's.
    let lines = curve.lines.len();
    let output = program(&load("3"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = program(&load("4"));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let curve = Curve::read(&out.join(CURVE_FILE)).expect("the curve");
    assert_eq!(curve.lines.len(), lines);

    let page = fs::read(out.join(SUMMARY_FILE)).expect("the page");
    assert!(!page.is_empty());
}
