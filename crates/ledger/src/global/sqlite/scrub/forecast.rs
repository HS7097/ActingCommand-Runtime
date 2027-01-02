// SPDX-License-Identifier: AGPL-3.0-only

//! Whether the write-ahead log holds out for the check of one table, estimated before it begins
//! (since 0.12.205, `contracts/ledger-observer.md` §15). The check's read snapshot holds the log, so a
//! table whose check outlasts the log's limit is read for nothing: the log ends it, and the next
//! attempt begins it anew.
//!
//! - **How long the check reads** ([`read_ms`]): about the bytes it reads of the table
//!   (`RuntimeDatabase::table_check_bytes`, a few pages of each tree), at
//!   `ledger_observer.scrub_table_check_bytes_per_second`. The latest check of that table in this open
//!   says better: what it took to its end, or, when the log ended it, how slowly it read. One that low
//!   memory ended after a moment says nothing of the pace.
//! - **What the log becomes meanwhile** ([`Forecast::new`]): its length now and what commits add in
//!   that time at the rate of `ledger_observer.scrub_table_check_estimate_window_ms`
//!   (`WalShared::growth`).
//!
//! It says nothing about the file. Where a part of it is not known, or a statement of it fails, the
//! table is read, as without an estimate. One that is too large stays so until a check of the table
//! says better, so the scrub does not go by it for ever (`whole_file_check`). Without a window, the
//! default, nothing is estimated and nothing read for it.

use super::ScrubShared;
use crate::codes::LedgerLocation;
use crate::global::sqlite::wal_checkpoint::LogGrowth;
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
    fn new(
        read_bytes: u64,
        read_ms: u64,
        log_bytes: u64,
        growth: LogGrowth,
        limit_bytes: u64,
    ) -> Self {
        let (grown, over_ms) = (u128::from(growth.bytes), u128::from(growth.over_ms.max(1)));
        let added = (grown * u128::from(read_ms)).div_ceil(over_ms);
        Self {
            read_bytes: value(read_bytes.into()),
            read_ms: value(read_ms.into()),
            log_bytes: value(log_bytes.into()),
            log_bytes_per_second: value(grown * 1_000 / over_ms),
            expected_bytes: value(u128::from(log_bytes) + added),
            limit_bytes: value(limit_bytes.into()),
        }
    }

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

/// The latest check of a table in this open: what it read, in how long, and whether that was all.
#[derive(Debug, Clone, Copy)]
struct Attempt {
    bytes: u128,
    elapsed_ms: u64,
    to_its_end: bool,
}

/// How long the check of a table of about `bytes` reads, after the `latest` one of it.
fn read_ms(bytes: u64, bytes_per_second: u64, latest: Option<Attempt>) -> u64 {
    let bytes = u128::from(bytes);
    let at_target = (bytes * 1_000).div_ceil(u128::from(bytes_per_second.max(1)));
    value(match latest {
        None => at_target,
        Some(latest) if latest.to_its_end => u128::from(latest.elapsed_ms),
        // The log ended it before it had read everything, whatever was estimated: a quarter more than
        // it had read is the least that is taken, at the pace it read. So a table that was estimated
        // too small is not begun for the same time again.
        Some(latest) => {
            let all = bytes.max(latest.bytes + latest.bytes / 4);
            let at_its_pace = (all * u128::from(latest.elapsed_ms)).div_ceil(latest.bytes.max(1));
            at_its_pace.max(at_target)
        }
    })
}

#[derive(Default)]
pub(super) struct Forecasts {
    /// About what the check of each table reads; `None` until the check after a pass first asks.
    read_bytes: Option<BTreeMap<String, u64>>,
    latest: BTreeMap<String, Attempt>,
}

impl Forecasts {
    /// The check after a pass begins: the tables are sized anew.
    pub(super) fn begin(&mut self) {
        self.read_bytes = None;
    }

    /// A check of `table` read `bytes` in `elapsed_ms`, to its end or until the log ended it.
    pub(super) fn table_read(
        &mut self,
        table: &str,
        bytes: u128,
        elapsed_ms: u64,
        to_its_end: bool,
    ) {
        if bytes > 0 {
            let attempt = Attempt {
                bytes,
                elapsed_ms,
                to_its_end,
            };
            self.latest.insert(table.to_owned(), attempt);
        }
    }

    /// What is estimated of `table`. After a statement that failed the next table asks anew.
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
        let read_ms = read_ms(
            read_bytes,
            shared.table_check.bytes_per_second,
            self.latest.get(table).copied(),
        );
        Ok(Judged::Known(Forecast::new(
            read_bytes,
            read_ms,
            log_bytes,
            growth,
            wal.check_limit_bytes(),
        )))
    }
}

/// `number` as far as an outcome's value goes.
fn value(number: u128) -> u64 {
    const MOST: u64 = i64::MAX as u64;
    u64::try_from(number).map_or(MOST, |number| number.min(MOST))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1_048_576;
    const MINUTE_MS: u64 = 60_000;

    fn attempt(mib: u64, elapsed_ms: u64, to_its_end: bool) -> Option<Attempt> {
        Some(Attempt {
            bytes: u128::from(mib * MIB),
            elapsed_ms,
            to_its_end,
        })
    }

    #[test]
    fn scrub_f1_a_table_takes_its_bytes_at_the_target_or_what_its_latest_check_says() {
        // 1920 MiB at 32 MiB/s is a minute.
        let of = |latest| read_ms(1_920 * MIB, 32 * MIB, latest);
        assert_eq!(of(None), MINUTE_MS);
        // Read to its end, it takes what it took, whatever was estimated.
        assert_eq!(of(attempt(960, MINUTE_MS / 2, true)), MINUTE_MS / 2);
        assert_eq!(of(attempt(960, 3 * MINUTE_MS, true)), 3 * MINUTE_MS);
        // Ended by the log halfway after three minutes, the rest takes as long again; ended after a
        // moment, it did not read faster than the target.
        assert_eq!(of(attempt(960, 3 * MINUTE_MS, false)), 6 * MINUTE_MS);
        assert_eq!(of(attempt(960, 1_000, false)), MINUTE_MS);
        // Ended after more than it was estimated to have: a quarter more at least.
        assert_eq!(of(attempt(3_840, 4 * MINUTE_MS, false)), 5 * MINUTE_MS);
    }

    #[test]
    fn scrub_f2_the_log_holds_out_while_its_length_and_its_growth_stay_within_the_limit() {
        // A MiB a second for two minutes beside the 8 MiB it holds.
        let growth = LogGrowth {
            bytes: 30 * MIB,
            over_ms: 30_000,
        };
        let within =
            |limit_mib: u64| Forecast::new(MIB, 2 * MINUTE_MS, 8 * MIB, growth, limit_mib * MIB);
        assert_eq!(within(128).log_bytes_per_second, MIB);
        assert_eq!(within(128).expected_bytes, 128 * MIB);
        assert!(within(128).holds_out());
        assert!(!within(127).holds_out());
        // No number is too large for a value of an outcome.
        let most = Forecast::new(u64::MAX, u64::MAX, u64::MAX, growth, u64::MAX);
        assert_eq!(most.expected_bytes, i64::MAX as u64);
    }
}
