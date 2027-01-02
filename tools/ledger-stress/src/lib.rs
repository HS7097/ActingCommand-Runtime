// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285: whether a ledger of more than a hundred GiB bears its own background check and the
//! Runtime's writes at the same time. On an isolated copy of a state root this tool opens the
//! ledger's writer as the Runtime does, writes synthetic records at a fixed rate while the check goes
//! its way, and keeps a line a second of memory, reads and writes, the write-ahead log and the
//! appends' latency. It can end its own process at chosen points and start it cold, and closes with
//! one page saying which limits were crossed.
//!
//! **It writes synthetic records into the ledger it is given**, so it runs on nothing but a copy that
//! a person marked by hand ([`copy_guard`]), and a copy it ran on is of no use for anything else. It
//! is a development tool: in no release, no installation, and no part of the Runtime.

pub mod copy_guard;
pub mod curve;
pub mod error;
pub mod mix;
pub mod options;
pub mod segment;
pub mod summary;
pub mod supervise;
pub mod surroundings;
pub mod writer;

use crate::copy_guard::{MARKER_FILE, MARKER_SENTENCE, MarkedCopy, check_output_place};
use crate::error::StressError;
use crate::options::{Command, USAGE};
use crate::surroundings::Surroundings;

/// Runs the command that `arguments` name, without the program's own name. Whether every limit it
/// was given was kept.
pub fn run(arguments: &[String]) -> Result<bool, StressError> {
    match options::parse(arguments)? {
        Command::Help => {
            println!(
                "{USAGE}\nmarker: {MARKER_FILE} in the state root, written by hand, UTF-8 text of \
                 two lines:\n{MARKER_SENTENCE}\n<the full path of the state root itself>"
            );
            Ok(true)
        }
        Command::Run(options) => {
            let summary = supervise::run(&options, arguments.get(1..).unwrap_or_default())?;
            print!("{}", summary.text);
            Ok(summary.is_within())
        }
        Command::Segment(options) => {
            let copy = MarkedCopy::check(&options.state_root)?;
            let load = options.load(&copy);
            let around =
                Surroundings::of_child_process(copy.root()).map_err(StressError::Thread)?;
            segment::run(&copy, &options.out, &load, options.brakes, around)?;
            Ok(true)
        }
        Command::Summary { out, limits } => {
            check_output_place(&out)?;
            let summary = summary::write(&out, &limits)?;
            print!("{}", summary.text);
            Ok(summary.is_within())
        }
    }
}
