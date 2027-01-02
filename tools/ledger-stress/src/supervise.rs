// SPDX-License-Identifier: AGPL-3.0-only

//! A run from outside: it starts one process after the other, ends each where that one asks for it,
//! and starts the next cold, until the run's seconds are written or a brake stopped one. It ends the
//! process it started itself, through that process's own handle, and no other.

use crate::copy_guard::MarkedCopy;
use crate::curve::{CURVE_FILE, Curve};
use crate::error::StressError;
use crate::mix::Mix;
use crate::options::{Load, RunOptions};
use crate::summary::{self, Summary};
use crate::surroundings::END_REQUEST;
use crate::writer;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Runs `options`, whose command line after `run` was `arguments`, and judges the curve. Given the
/// output directory of a run that did not finish, one a brake stopped included, it goes on with that
/// run.
pub fn run(options: &RunOptions, arguments: &[String]) -> Result<Summary, StressError> {
    let copy = MarkedCopy::check(&options.state_root)?;
    copy.check_output(&options.out)?;
    let load = options.load(&copy);
    // What a process would refuse is refused here, before the output directory is made.
    writer::section(&load.settings)?;
    Mix::sized(load.record_bytes)?;
    let program = std::env::current_exe().map_err(|error| StressError::File {
        path: PathBuf::from("the path of this program"),
        error,
    })?;
    match run_processes(&program, options, &load, arguments) {
        Ok(()) => summary::write(&options.out, &options.limits),
        Err(error) => {
            // A run that failed on its way has a curve to read too; another run's is left alone.
            if !error.is_refusal()
                && let Err(unjudged) = summary::write(&options.out, &options.limits)
            {
                eprintln!("ERROR ledger-stress: no summary: {unjudged}");
            }
            Err(error)
        }
    }
}

fn run_processes(
    program: &Path,
    options: &RunOptions,
    load: &Load,
    arguments: &[String],
) -> Result<(), StressError> {
    let curve = options.out.join(CURVE_FILE);
    let failed = |error| StressError::File {
        path: program.to_path_buf(),
        error,
    };
    loop {
        let before = Curve::read(&curve)?;
        if before.load().is_some_and(|earlier| earlier != load) {
            return Err(StressError::OtherRun { path: curve });
        }
        let before = before.progress();
        if before.is_done(load) {
            return Ok(());
        }
        let mut process = Command::new(program)
            .arg("segment")
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        // Held while the process works: its end tells the process that it is alone.
        let input = process.stdin.take();
        // The request to be ended, or what kept it from being read; nothing once the process ends.
        let asked = process.stdout.take().and_then(|output| {
            BufReader::new(output)
                .lines()
                .find(|line| !matches!(line, Ok(line) if line != END_REQUEST))
        });
        let taken = match asked {
            Some(Ok(_)) => process.kill(),
            Some(Err(error)) => Err(error),
            None => Ok(()),
        };
        drop(input);
        let status = process.wait().map_err(failed)?;
        taken.map_err(failed)?;
        let after = Curve::read(&curve)?.progress();
        let began = after.processes > before.processes;
        if began && after.stopped && after.ended {
            // The brake is the result, which the summary says; the next process is not started.
            return Ok(());
        }
        let ended_as_asked = after.kills > before.kills || after.is_done(load);
        if !began || !ended_as_asked {
            return Err(StressError::Segment(status));
        }
    }
}
