// SPDX-License-Identifier: AGPL-3.0-only

//! About how much [`RuntimeDatabase::quick_check_table`] reads of each table, known without reading
//! the tables (`contracts/runtime-database.md`, "One table at a time").
//!
//! SQLite keeps no size of a table. Its `dbstat` table gives the pages of one tree in the tree's
//! order, a page at a time as the rows are fetched, the way down to the first leaf first. Only that
//! way is read, a handful of pages for each tree however long it is: the children of the pages on it,
//! multiplied, are about the tree's leaves, and the overflow pages of its first leaf about those of
//! each. What the trees come to so is then scaled to the pages the file has in use, which its header
//! says exactly, so the sum is right whatever one way down was like.
//!
//! No row of `dbstat` may be asked for in an order of the query's own: SQLite would read the whole
//! tree to sort it.

use super::*;
use rusqlite::Statement;
use std::collections::BTreeMap;

/// The rows of `dbstat` read for one tree at most: its way down (SQLite allows 20 pages of depth)
/// and the overflow pages of its first leaf, which SQLite has read with that leaf.
const TREE_ROWS: usize = 4_096;

/// The pages of a tree, about: those of the tree itself and the overflow pages of its entries.
#[derive(Debug, Clone, Copy)]
struct TreePages {
    own: u64,
    overflow: u64,
}

impl RuntimeDatabase {
    /// Since 0.12.205: about how many bytes [`Self::quick_check_table`] reads of each table of the
    /// file, by its name: every page of the table and of its indexes once, and the table's own again
    /// for its rows, without their overflow pages. A table whose trees do not say (a damaged page on
    /// the way down) is left out. Reads some pages of each tree, never a whole one. Every failure is
    /// `database_maintenance_sql_failed` of `operation`.
    pub fn table_check_bytes(
        connection: &Connection,
        operation: Location,
    ) -> RuntimeDatabaseResult<BTreeMap<String, u64>> {
        Self::read_table_check_bytes(connection)
            .map_err(|error| RuntimeDatabaseError::sql(operation, &error))
    }

    fn read_table_check_bytes(connection: &Connection) -> rusqlite::Result<BTreeMap<String, u64>> {
        let header = |name: &str| -> rusqlite::Result<u32> {
            connection.pragma_query_value(None, name, |row| row.get(0))
        };
        let page_bytes = header("page_size")?;
        let pages = header("page_count")?;
        let free = header("freelist_count")?;
        let mut trees = vec![(SCHEMA_TABLE.to_owned(), SCHEMA_TABLE.to_owned())];
        let mut schema = connection.prepare(
            "SELECT tbl_name, name FROM sqlite_schema WHERE type IN ('table', 'index') AND rootpage > 0",
        )?;
        let mut rows = schema.query([])?;
        while let Some(row) = rows.next()? {
            trees.push((row.get(0)?, row.get(1)?));
        }

        let mut dbstat =
            connection.prepare("SELECT pagetype, ncell FROM dbstat WHERE name = ?1")?;
        let mut all = 0_u128;
        let mut read = BTreeMap::<String, Option<u128>>::new();
        for (table, tree) in trees {
            let found = tree_pages(&mut dbstat, &tree)?;
            let of_tree = found.map(|found| {
                let once = u128::from(found.own) + u128::from(found.overflow);
                all += once;
                // The rows of the table are gone through once more.
                if tree == table {
                    once + u128::from(found.own)
                } else {
                    once
                }
            });
            let of_table = read.entry(table).or_insert(Some(0));
            *of_table = of_table.zip(of_tree).map(|(table, tree)| table + tree);
        }
        let in_use = u128::from(pages.saturating_sub(free)) * u128::from(page_bytes);
        Ok(read
            .into_iter()
            .filter_map(|(table, pages)| {
                let bytes = (pages? * in_use).checked_div(all)?;
                Some((table, u64::try_from(bytes).unwrap_or(u64::MAX)))
            })
            .collect())
    }
}

/// The pages of `tree`, about, by its way down to its first leaf; `None` when it has none or one of
/// them is damaged.
fn tree_pages(dbstat: &mut Statement<'_>, tree: &str) -> rusqlite::Result<Option<TreePages>> {
    let mut rows = dbstat.query([tree])?;
    // The pages above the level the way has come to, and about how many that level has.
    let (mut above, mut level) = (0_u64, 1_u64);
    let mut leaf: Option<u64> = None;
    for _ in 0..TREE_ROWS {
        let Some(page) = rows.next()? else { break };
        let kind: String = page.get(0)?;
        match (kind.as_str(), leaf) {
            ("overflow", Some(of_leaf)) => leaf = Some(of_leaf + 1),
            // An entry of a page above the leaves can have some too.
            ("overflow", None) => {}
            (_, Some(_)) => break,
            ("internal", None) => {
                let cells: u32 = page.get(1)?;
                above = above.saturating_add(level);
                level = level.saturating_mul(u64::from(cells) + 1);
            }
            ("leaf", None) => leaf = Some(0),
            _ => return Ok(None),
        }
    }
    Ok(leaf.map(|of_leaf| TreePages {
        own: above.saturating_add(level),
        overflow: level.saturating_mul(of_leaf),
    }))
}
