// SPDX-License-Identifier: AGPL-3.0-only

//! The structure check of the whole database file for `ledger-maintenance verify --structure`
//! (`contracts/ledger-maintenance.md`, "The structure of the whole file"): one `PRAGMA quick_check`
//! without a time limit, which says how far it is while it runs, can be stopped, and lists what it
//! found with the table or index it is in.

use super::*;
use rusqlite::ErrorCode;
use std::collections::BTreeMap;
use std::ffi::c_int;
use std::sync::Arc;

/// The findings after which SQLite ends the check, its own default.
const MAX_FINDINGS: usize = 100;
/// The check is looked at every this many steps.
const STEPS_PER_LOOK: u16 = 1_000;
/// How SQLite begins a finding in the tree of a table or an index, before its root page's number.
const TREE: &str = "Tree ";

/// How far a running structure check is. SQLite first walks the pages of every table and index, one
/// step for each page (none for an overflow page or a free one), then reads every row, several steps
/// for each: once `steps` is past `file_pages` the check of a sound file reads rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructureProgress {
    pub steps: u64,
    /// The pages of the file, the ones in its write-ahead log included.
    pub file_pages: u64,
}

/// What a structure check found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureDamage {
    /// SQLite's own texts, never empty: they name tables, indexes, columns and page numbers and hold
    /// no stored value. Where SQLite names a tree by its root page alone, the table or index follows
    /// the number in parentheses.
    pub findings: Vec<String>,
    /// The check ran to its end, so there is nothing else. `false`: it was stopped, an error ended
    /// it, or it ended at its hundredth finding.
    pub complete: bool,
}

/// What a structure check answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureCheck {
    /// The check ran to its end and found nothing.
    Sound,
    Damaged(StructureDamage),
    /// The check was stopped before its end and had handed nothing out: it says nothing about the
    /// file, for what it had found in the pages' walk is lost with it.
    Stopped,
}

impl RuntimeDatabase {
    /// Checks the structure of the whole file on the shared connection, which it holds to its end,
    /// with no time limit. `look` is called once before the check begins, with no steps, and then
    /// every thousand steps; the first `true` it returns stops the check. An error that is no damage
    /// of the file is returned (`database_maintenance_sql_failed`), unless something was found
    /// before it.
    pub fn check_structure(
        &self,
        mut look: impl FnMut(StructureProgress) -> bool + Send + 'static,
    ) -> RuntimeDatabaseResult<StructureCheck> {
        const OPERATION: Location = DatabaseLocation::VerifyExistingDatabase.location();
        let connection = self.connection(OPERATION)?;
        // The connection's first read: a file SQLite cannot open as a database ends here.
        let file_pages =
            match connection.pragma_query_value(None, "page_count", |row| row.get::<_, i64>(0)) {
                Ok(pages) => u64::try_from(pages).unwrap_or_default(),
                Err(error) if is_damage(&error) => {
                    return Ok(StructureCheck::Damaged(StructureDamage {
                        findings: vec![error.to_string()],
                        complete: false,
                    }));
                }
                Err(error) => return Err(RuntimeDatabaseError::sql(OPERATION, &error)),
            };
        if look(StructureProgress {
            steps: 0,
            file_pages,
        }) {
            return Ok(StructureCheck::Stopped);
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let watch = {
            let stopped = Arc::clone(&stopped);
            let mut steps = 0_u64;
            move || {
                steps = steps.saturating_add(u64::from(STEPS_PER_LOOK));
                // What stopped the check stays: SQLite may ask again on its way out.
                if !stopped.load(Ordering::SeqCst) && look(StructureProgress { steps, file_pages })
                {
                    stopped.store(true, Ordering::SeqCst);
                }
                stopped.load(Ordering::SeqCst)
            }
        };
        connection
            .progress_handler(c_int::from(STEPS_PER_LOOK), Some(watch))
            .map_err(|error| RuntimeDatabaseError::sql(OPERATION, &error))?;
        #[cfg(any(test, feature = "test-hooks"))]
        open_count::whole_file_check();
        let mut lines = Vec::new();
        let read = read_check(&connection, &mut lines);
        connection
            .progress_handler(0, None::<fn() -> bool>)
            .map_err(|error| RuntimeDatabaseError::sql(OPERATION, &error))?;
        let stopped = stopped.load(Ordering::SeqCst);

        let sound = lines == ["ok"];
        let mut findings = lines
            .into_iter()
            .filter(|line| line != "ok" && !line.starts_with("*** in database "))
            .collect::<Vec<_>>();
        let complete = read.is_ok() && findings.len() < MAX_FINDINGS;
        match read {
            Ok(()) if sound => return Ok(StructureCheck::Sound),
            // SQLite answers one row at least.
            Ok(()) if findings.is_empty() => {
                return Err(failure(
                    DatabaseCode::StateIntegrityCheckFailed.code(),
                    OPERATION,
                ));
            }
            Ok(()) => {}
            Err(error) if is_damage(&error) => findings.push(error.to_string()),
            Err(_) if stopped && findings.is_empty() => return Ok(StructureCheck::Stopped),
            Err(_) if stopped => {}
            Err(error) if findings.is_empty() => {
                return Err(RuntimeDatabaseError::sql(OPERATION, &error));
            }
            Err(error) => findings.push(format!("the check ended here: {error}")),
        }
        name_trees(&connection, &mut findings);
        Ok(StructureCheck::Damaged(StructureDamage {
            findings,
            complete,
        }))
    }
}

/// Runs the check; `lines` keeps what it had answered, also when an error ends it.
fn read_check(connection: &Connection, lines: &mut Vec<String>) -> rusqlite::Result<()> {
    let mut statement = connection.prepare(&format!("PRAGMA quick_check({MAX_FINDINGS})"))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        // The findings of the pages' walk come as one row of many lines.
        let text: String = row.get(0)?;
        lines.extend(text.lines().map(str::to_owned));
    }
    Ok(())
}

/// Whether SQLite says with `error` that the file is damaged or is no database.
fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

/// Puts the table's or index's name behind the root page's number of each finding in a tree.
fn name_trees(connection: &Connection, findings: &mut Vec<String>) {
    if !findings.iter().any(|finding| finding.starts_with(TREE)) {
        return;
    }
    let names = match tree_names(connection) {
        Ok(names) => names,
        Err(error) => {
            findings.push(format!("the names of the trees cannot be read: {error}"));
            return;
        }
    };
    for finding in findings {
        let named = finding
            .strip_prefix(TREE)
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(tree, rest)| {
                let name = names.get(&tree.parse::<i64>().ok()?)?;
                Some(format!("{TREE}{tree} ({name}) {rest}"))
            });
        if let Some(named) = named {
            *finding = named;
        }
    }
}

/// Every table and index of the file by its root page.
fn tree_names(connection: &Connection) -> rusqlite::Result<BTreeMap<i64, String>> {
    let mut names = BTreeMap::from([(1, "sqlite_schema".to_owned())]);
    let mut statement =
        connection.prepare("SELECT rootpage, name FROM sqlite_schema WHERE rootpage > 0")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        names.insert(row.get(0)?, row.get(1)?);
    }
    Ok(names)
}
