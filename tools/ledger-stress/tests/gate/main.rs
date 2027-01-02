// SPDX-License-Identifier: AGPL-3.0-only

//! The gate tests of the ledger stress tool (Workflow #285), on small ledgers of their own.

use actingcommand_ledger::LedgerMaintenance;
use actingcommand_ledger_stress::copy_guard::{MARKER_FILE, MARKER_SENTENCE, plain};
use actingcommand_runtime_database::MaintenanceLimits;
use actingcommand_runtime_state::RuntimeStateStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The bound of every wait in these gate tests.
const GATE_WAIT: Duration = Duration::from_secs(120);

mod brake;
mod not_shipped;
mod refusals;
mod restart;
mod same_plan;
mod summary;
mod walk;

/// The brakes a run has to name; what a machine has left never lies below 1 byte.
const BRAKES: [&str; 2] = [
    "--stop-below-available-memory-bytes",
    "--stop-below-free-disk-bytes",
];

/// A state root in `home` as an installation leaves one: its database, its key and a formal, empty
/// ledger, every file of it closed.
fn state_root(home: &Path) -> PathBuf {
    let root = home.join("state");
    fs::create_dir(&root).expect("the state root");
    let database =
        Arc::new(RuntimeStateStore::open_database(&root, b"ledger-stress-gate").expect("database"));
    let limits = MaintenanceLimits::default();
    let maintenance =
        LedgerMaintenance::acquire(&root, true, limits, limits.deadline().expect("deadline"))
            .expect("the ledger's lock");
    maintenance
        .initialize_empty(&database)
        .expect("a formal ledger");
    maintenance
        .open_writer(database, "ledger-stress-gate".into())
        .expect("the writer")
        .close()
        .expect("the writer closes");
    root
}

/// The marker of `directory`, as the tool tells a person to write it, in `root`.
fn mark_as(root: &Path, directory: &Path) {
    let named = plain(&directory.canonicalize().expect("the marked directory"));
    fs::write(
        root.join(MARKER_FILE),
        format!("{MARKER_SENTENCE}\r\n{named}\r\n"),
    )
    .expect("the marker");
}

fn mark(root: &Path) {
    mark_as(root, root);
}

/// The command line `command` on `root`, with `more` after the arguments every run has. A brake that
/// `more` does not set is one nothing pulls.
fn command_line(command: &str, root: &Path, out: &Path, more: &[&str]) -> Vec<String> {
    let path = |path: &Path| path.to_str().expect("a path of this test").to_owned();
    let mut line = vec![
        command.to_owned(),
        "--state-root".to_owned(),
        path(root),
        "--out".to_owned(),
        path(out),
    ];
    for brake in BRAKES.iter().filter(|brake| !more.contains(brake)) {
        line.extend([(*brake).to_owned(), "1".to_owned()]);
    }
    line.extend(more.iter().map(|argument| (*argument).to_owned()));
    line
}
