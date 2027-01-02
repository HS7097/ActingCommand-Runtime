// SPDX-License-Identifier: AGPL-3.0-only

//! Whether the write-ahead log holds out for the check of one table, estimated before it begins
//! (since 0.12.205, `contracts/ledger-observer.md` §15). The check's read snapshot holds the log, so a
//! table whose check outlasts the log's limit is read for nothing: the log ends it, and the next
//! attempt begins it anew.
//!
//! - **How long the check reads**: about the bytes it reads of the table
//!   (`RuntimeDatabase::table_check_bytes`, a few pages of each tree), at
//!   `ledger_observer.scrub_table_check_bytes_per_second`, or as slowly as the latest check of that
//!   table in this open read, when that was slower and the table was read to its end or the log ended
//!   it: one that low memory ended after a moment says nothing of the pace.
//! - **What the log becomes meanwhile**: its length now and what commits add in that time at the rate
//!   of `ledger_observer.scrub_table_check_estimate_window_ms` (`WalShared::growth`).
//!
//! It says nothing about the file. Where a part of it is not known the table is read, as without an
//! estimate. Without a window, the default, nothing is estimated and nothing read for it.

use super::ScrubShared;
use crate::codes::LedgerLocation;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_database::{RuntimeDatabase, RuntimeDatabaseResult};
use rusqlite::Connection;
use std::collections::BTreeMap;

/// What the check of a table is expected to need, and the log at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Forecast {
    read_bytes: u64,
    read_ms: u64,
    /// The log's length now.
    log_bytes: u64,
    log_bytes_per_second: u64,
    expected_bytes: u64,
    limit_bytes: u64,
}

impl Forecast {
    pub(super) const fn holds_out(&self) -> bool {
        self.expected_bytes <= self.limit_bytes
    }

    pub(super) fn stamp(&self, outcome: Outcome) -> Outcome {
        outcome
            .check_read_bytes(self.read_bytes)
            .check_read_ms(self.read_ms)
            .actual_bytes(self.log_bytes)
            .wal_bytes_per_second(self.log_bytes_per_second)
            .expected_bytes(self.expected_bytes)
            .limit_bytes(self.limit_bytes)
    }

    /// The developer text of a line about it.
    pub(super) fn text(&self) -> String {
        format!(
            "read_bytes={} read_ms={} wal_bytes={} wal_bytes_per_second={} expected_wal_bytes={} limit_bytes={}",
            self.read_bytes,
            self.read_ms,
            self.log_bytes,
            self.log_bytes_per_second,
            self.expected_bytes,
            self.limit_bytes
        )
    }
}

pub(super) enum Judged {
    /// No window is set.
    Off,
    /// A part of the estimate is not known: which, for the daemon's log.
    Unknown {
        developer: String,
    },
    Known(Forecast),
}

fn unknown(developer: impl Into<String>) -> Judged {
    Judged::Unknown {
        developer: developer.into(),
    }
}

/// How the latest check of a table in this open read, to its end or until the log ended it.
#[derive(Debug, Clone, Copy)]
struct Pace {
    bytes: u128,
    elapsed_ms: u64,
}

#[derive(Default)]
pub(super) struct Forecasts {
    /// About what the check of each table reads; `None` until the check after a pass first asks.
    read_bytes: Option<BTreeMap<String, u64>>,
    paces: BTreeMap<String, Pace>,
}

impl Forecasts {
    /// The check after a pass begins: the tables are sized anew.
    pub(super) fn begin(&mut self) {
        self.read_bytes = None;
    }

    /// A check of `table` read `bytes` in `elapsed_ms`, to its end or until the log ended it.
    pub(super) fn table_read(&mut self, table: &str, bytes: u128, elapsed_ms: u64) {
        if bytes > 0 {
            self.paces
                .insert(table.to_owned(), Pace { bytes, elapsed_ms });
        }
    }

    pub(super) fn of(
        &mut self,
        shared: &ScrubShared,
        connection: &Connection,
        table: &str,
    ) -> RuntimeDatabaseResult<Judged> {
        let Some(wal) = shared.wal.as_ref().filter(|wal| wal.measures_growth()) else {
            return Ok(Judged::Off);
        };
        let growth = match wal.growth() {
            Ok(growth) => growth,
            Err(why) => return Ok(unknown(format!("wal_growth={why}"))),
        };
        let Some(log_bytes) = wal.length() else {
            return Ok(unknown("wal_bytes=unknown"));
        };
        let sizes = match self.read_bytes.take() {
            Some(sizes) => sizes,
            None => RuntimeDatabase::table_check_bytes(
                connection,
                LedgerLocation::LedgerScrub.location(),
            )?,
        };
        let read_bytes = sizes.get(table).copied();
        self.read_bytes = Some(sizes);
        let Some(read_bytes) = read_bytes else {
            return Ok(unknown("read_bytes=unknown"));
        };

        let bytes = u128::from(read_bytes);
        let rate = u128::from(shared.table_check.bytes_per_second.max(1));
        let mut read_ms = (bytes * 1_000).div_ceil(rate);
        if let Some(pace) = self.paces.get(table) {
            // One the log ended had read less than all of it, and took at least that long.
            let all = bytes.max(pace.bytes);
            read_ms = read_ms.max((all * u128::from(pace.elapsed_ms)).div_ceil(pace.bytes));
        }
        let read_ms = value(read_ms);
        let (grown, over_ms) = (u128::from(growth.bytes), u128::from(growth.over_ms));
        let added = (grown * u128::from(read_ms)).div_ceil(over_ms);
        Ok(Judged::Known(Forecast {
            read_bytes: value(bytes),
            read_ms,
            log_bytes: value(u128::from(log_bytes)),
            log_bytes_per_second: value(grown * 1_000 / over_ms),
            expected_bytes: value(u128::from(log_bytes) + added),
            limit_bytes: value(u128::from(wal.check_limit_bytes())),
        }))
    }
}

/// `number` as far as an outcome's value goes.
fn value(number: u128) -> u64 {
    const MOST: u64 = i64::MAX as u64;
    u64::try_from(number).map_or(MOST, |number| number.min(MOST))
}
