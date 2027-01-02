// SPDX-License-Identifier: AGPL-3.0-only

//! #285 S12 (since 0.12.205; `contracts/capacity-admission.md`, "How much is stored and how long the
//! disk lasts"): how large the ledger's database and the materials are, how fast they grow, how long
//! the free space of the state root's volume lasts, and two lines under which the Runtime warns.
//!
//! - **It only tells.** Nothing is deleted, cleared, stopped or refused here; what refuses new work is
//!   the disk capacity gate ([`super::performance`]).
//! - **No number costs more with a longer history.** The free space is the last capacity sample's. The
//!   database's numbers are its files' lengths and two fields of its first page
//!   ([`GlobalLedger::database_usage`]). The materials are summed by the walk the frame cleaner makes
//!   at each of its pass starts anyway ([`super::frame_retention`]): this watch walks no folder, so it
//!   has the last walk's sum with the time of it, and none before the first.
//! - **Where it is kept.** One reading is one record of the runtime fact [`STORAGE_FACT_KEY`]: its first
//!   row is the reading with what the two warnings have said, the rows behind it are the earlier
//!   readings the growth is measured from. It is the only memory: the next reading goes on from the
//!   record, before a restart and after one, so a restart neither forgets the growth nor repeats a
//!   warning. The Lab's `status` shows the first row (`storage`) and waits for nothing.
//! - **When.** On the performance loop, [`FIRST_READING_MS`] after the start and then every
//!   `storage.sample_interval_ms`.

use super::frame_retention::MaterialsCount;
use super::*;
use crate::codes::ConfigHostLocation;
use crate::performance::StateVolume;
use actingcommand_artifact_store::MaterialSize;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::{FactScalar, FactValue, STORAGE_FACT_KEY};
use actingcommand_runtime_config::StorageConfig;
use actingcommand_runtime_database::DatabaseFileUsage;
#[cfg(test)]
use actingcommand_runtime_database::RuntimeDatabaseResult;
use std::sync::PoisonError;

/// How long after the start the first reading is: the start's own work is over, and the frame
/// cleaner's first walk has been made.
const FIRST_READING_MS: u64 = 60_000;
/// How far apart two tries are while the section that says it does not read.
const UNREAD_INTERVAL_MS: u64 = 30 * 60 * 1_000;
const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
/// The growth is measured over the last day, and while there is no reading that old, over no less
/// than this: a start's work or one busy hour is no day's growth.
const LEAST_GROWTH_SPAN_MS: u64 = 6 * 60 * 60 * 1_000;
/// A reading older than this says nothing of the last day: the database was not read since.
const OLDEST_POINT_MS: u64 = 2 * DAY_MS;
/// How far apart the readings are that are kept to measure from: at most thirteen of a day.
const POINT_SPACING_MS: u64 = 2 * 60 * 60 * 1_000;
/// How much later than it was due a reading may come. Before one that comes later still the Runtime
/// stood still and stored nothing: that time is in no growth, and the readings before it are in no row
/// with the ones behind it. At the default interval a stop that passes is a quarter of the shortest
/// growth span at most, which lifts no number of days from under its line to clear of it.
const LATE_MS: u64 = 60 * 60 * 1_000;
/// How many readings in a row have to be clear of a line before its warning is over.
const CLEAR_READINGS: u64 = 3;
/// How far over its line a number is clear of it, as the part of the line that is: a tenth for the
/// free space, and half for the days, because one day's growth is easily half or twice the next one's.
const FREE_CLEAR_PART: u64 = 10;
const DAYS_CLEAR_PART: u64 = 2;

/// One row of the fact.
type Row = BTreeMap<String, FactScalar>;

const AT: &str = "at_unix_ms";
const DATABASE_BYTES: &str = "database_bytes";
const MATERIALS_BYTES: &str = "materials_bytes";
const MATERIALS_FILES: &str = "materials_files";
/// The files whose size the walk could not read; absent when there are none.
const MATERIALS_UNREAD_FILES: &str = "materials_unread_files";
const MATERIALS_COUNTED_AT: &str = "materials_counted_at_unix_ms";
/// The members of the two warnings: since when each holds, when it was last said, and how many readings
/// in a row, up to the last one, were clear of its line; the third is absent when that one was not.
const FREE_LOW: [&str; 3] = [
    "free_low_since_unix_ms",
    "free_low_said_at_unix_ms",
    "free_low_clear_readings",
];
const DAYS_LOW: [&str; 3] = [
    "days_low_since_unix_ms",
    "days_low_said_at_unix_ms",
    "days_low_clear_readings",
];

/// What the watch holds in memory, none of it a state a restart would miss: when it read last, the
/// frame cleaner's last sum, and whether the database's failure was said.
pub(super) struct StorageWatch {
    origin: Instant,
    last_reading_ms: Mutex<Option<u64>>,
    materials: Mutex<Option<MaterialsCount>>,
    unreadable_said: AtomicBool,
    /// Test only: what the database answers in place of its own numbers.
    #[cfg(test)]
    database_for_test: Mutex<Option<RuntimeDatabaseResult<DatabaseFileUsage>>>,
}

impl Default for StorageWatch {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            last_reading_ms: Mutex::new(None),
            materials: Mutex::new(None),
            unreadable_said: AtomicBool::new(false),
            #[cfg(test)]
            database_for_test: Mutex::new(None),
        }
    }
}

impl StorageWatch {
    /// What the frame cleaner's last pass start counted; nothing before its first.
    pub(super) fn note_materials(&self, count: Option<MaterialsCount>) {
        if count.is_some() {
            *self
                .materials
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = count;
        }
    }

    fn materials(&self) -> Option<MaterialsCount> {
        *self
            .materials
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a reading is due at `monotonic_ms` of this process, and takes it as made.
    fn take_due(&self, monotonic_ms: u64, interval_ms: u64) -> bool {
        let mut last = self
            .last_reading_ms
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let due = match *last {
            None => monotonic_ms >= FIRST_READING_MS,
            Some(last) => monotonic_ms.saturating_sub(last) >= interval_ms,
        };
        if due {
            *last = Some(monotonic_ms);
        }
        due
    }
}

/// What one reading found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reading {
    at_unix_ms: u64,
    volume: Option<StateVolume>,
    database: Option<DatabaseFileUsage>,
    materials: Option<MaterialsCount>,
}

/// An earlier reading the growth is measured from: what then lay on the state root's volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Point {
    at_unix_ms: u64,
    database_bytes: u64,
    /// `None` when they were not counted yet, or lie on another volume.
    materials_bytes: Option<u64>,
}

/// How much was stored more in a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Growth {
    since_unix_ms: u64,
    /// Negative when less is stored than at `since_unix_ms`.
    bytes_per_day: i64,
}

/// How long the free space lasts at the growth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lasts {
    Unknown,
    /// Nothing grows.
    Endless,
    Days(u64),
}

/// A warning that holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    since_unix_ms: u64,
    said_at_unix_ms: u64,
    /// How many readings in a row, up to the last one, were clear of the line.
    clear_readings: u64,
}

/// Where a number stands against its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Against {
    /// The line is 0.
    Off,
    Unknown,
    Low,
    /// At or above the line and not clear of it: a warning that holds goes on holding.
    Near,
    Clear,
}

/// What a warning has to say now, with how long it has held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Say {
    Low(u64),
    Over(u64),
}

/// A number is clear of its line when it is over it by the line's `clear_part`th part.
fn against(number: Option<u64>, line: u64, clear_part: u64) -> Against {
    match number {
        _ if line == 0 => Against::Off,
        None => Against::Unknown,
        Some(number) if number < line => Against::Low,
        Some(number) if number < line.saturating_add(line.div_ceil(clear_part)) => Against::Near,
        Some(_) => Against::Clear,
    }
}

/// Whether the warning `held` is said now: as it begins, each `repeat_ms` while it lasts, and once
/// when it is over. It is over when [`CLEAR_READINGS`] in a row were clear of the line, so that a
/// number that goes up and down at its line does not say one thing and the other by turns, and at once
/// when the line is off.
fn judge(held: &mut Option<Stretch>, stands: Against, now: u64, repeat_ms: u64) -> Option<Say> {
    let Some(low) = *held else {
        if stands != Against::Low {
            return None;
        }
        *held = Some(Stretch {
            since_unix_ms: now,
            said_at_unix_ms: now,
            clear_readings: 0,
        });
        return Some(Say::Low(0));
    };
    let lasted_ms = now.saturating_sub(low.since_unix_ms);
    let clear_readings = match stands {
        Against::Clear => low.clear_readings.saturating_add(1),
        _ => 0,
    };
    if stands == Against::Off || clear_readings >= CLEAR_READINGS {
        *held = None;
        return Some(Say::Over(lasted_ms));
    }
    let again = stands == Against::Low && now.saturating_sub(low.said_at_unix_ms) >= repeat_ms;
    *held = Some(Stretch {
        since_unix_ms: low.since_unix_ms,
        said_at_unix_ms: if again { now } else { low.said_at_unix_ms },
        clear_readings,
    });
    again.then_some(Say::Low(lasted_ms))
}

/// How fast what lies on the volume grew from the newest of `points` that is a day old, or from the
/// oldest there is, to `now`. The materials count where both readings know them.
fn growth(points: &[Point], now: Point) -> Option<Growth> {
    let base = points
        .iter()
        .rfind(|point| now.at_unix_ms.saturating_sub(point.at_unix_ms) >= DAY_MS)
        .or_else(|| points.first())?;
    let span = now.at_unix_ms.saturating_sub(base.at_unix_ms);
    if span < LEAST_GROWTH_SPAN_MS {
        return None;
    }
    let more = |after: u64, before: u64| i128::from(after) - i128::from(before);
    let materials = match (now.materials_bytes, base.materials_bytes) {
        (Some(after), Some(before)) => more(after, before),
        _ => 0,
    };
    let per_day = (more(now.database_bytes, base.database_bytes) + materials) * i128::from(DAY_MS)
        / i128::from(span);
    Some(Growth {
        since_unix_ms: base.at_unix_ms,
        bytes_per_day: i64::try_from(per_day).unwrap_or(if per_day < 0 {
            i64::MIN
        } else {
            i64::MAX
        }),
    })
}

fn lasts(free_bytes: Option<u64>, growth: Option<Growth>) -> Lasts {
    let (Some(free), Some(growth)) = (free_bytes, growth) else {
        return Lasts::Unknown;
    };
    match u64::try_from(growth.bytes_per_day) {
        Ok(per_day) if per_day > 0 => Lasts::Days(free / per_day),
        _ => Lasts::Endless,
    }
}

/// What the fact keeps from one reading to the next.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Kept {
    /// When the reading it keeps from was made; `None` before the first.
    read_at_unix_ms: Option<u64>,
    /// Oldest first.
    points: Vec<Point>,
    free_low: Option<Stretch>,
    days_low: Option<Stretch>,
    /// The last sum of the materials: a start has none of its own before its first walk.
    materials: Option<MaterialsCount>,
}

/// One reading, taken: the fact's rows, and what is to be said of the two lines.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Taken {
    rows: Vec<Row>,
    say: Vec<Outcome>,
}

fn integer(number: u64) -> FactScalar {
    FactScalar::Integer(i64::try_from(number).unwrap_or(i64::MAX))
}

/// A member's number, whether it was written as a count or as a time.
fn number(row: &Row, member: &str) -> Option<u64> {
    match row.get(member)? {
        FactScalar::Integer(number) => u64::try_from(*number).ok(),
        FactScalar::TimestampMs(at) => Some(*at),
        _ => None,
    }
}

impl Kept {
    /// What the rows of an earlier reading keep, which was made at `read_at_unix_ms`. A member this
    /// build does not know is passed over, and what is missing is not known.
    fn of_rows(rows: &[Row], read_at_unix_ms: u64) -> Self {
        let Some((first, points)) = rows.split_first() else {
            return Self::default();
        };
        let stretch = |[since, said, clear]: [&str; 3]| {
            Some(Stretch {
                since_unix_ms: number(first, since)?,
                said_at_unix_ms: number(first, said)?,
                clear_readings: number(first, clear).unwrap_or(0),
            })
        };
        let materials = || {
            Some(MaterialsCount {
                size: MaterialSize {
                    files: number(first, MATERIALS_FILES)?,
                    bytes: number(first, MATERIALS_BYTES)?,
                    unread_files: number(first, MATERIALS_UNREAD_FILES).unwrap_or(0),
                },
                counted_at_unix_ms: number(first, MATERIALS_COUNTED_AT)?,
            })
        };
        let point = |row: &Row| {
            Some(Point {
                at_unix_ms: number(row, AT)?,
                database_bytes: number(row, DATABASE_BYTES)?,
                materials_bytes: number(row, MATERIALS_BYTES),
            })
        };
        Self {
            read_at_unix_ms: Some(read_at_unix_ms),
            points: points.iter().filter_map(point).collect(),
            free_low: stretch(FREE_LOW),
            days_low: stretch(DAYS_LOW),
            materials: materials(),
        }
    }

    /// Takes `reading` by `lines`: the next fact's rows, and what is said now.
    fn take(mut self, reading: Reading, lines: &StorageConfig) -> Taken {
        let now = reading.at_unix_ms;
        // A clock that was set back leaves nothing that lies ahead of it.
        for held in [&mut self.free_low, &mut self.days_low]
            .into_iter()
            .flatten()
        {
            held.since_unix_ms = held.since_unix_ms.min(now);
            held.said_at_unix_ms = held.said_at_unix_ms.min(now);
        }
        self.points.retain(|point| {
            now.checked_sub(point.at_unix_ms)
                .is_some_and(|age| age <= OLDEST_POINT_MS)
        });
        // What was before a stop of the Runtime says nothing of how fast it stores, and a number that
        // was clear of its line before one is not known to have stayed so.
        let latest = lines.sample_interval_ms.saturating_add(LATE_MS);
        if self
            .read_at_unix_ms
            .is_some_and(|before| now.saturating_sub(before) > latest)
        {
            self.points.clear();
            for held in [&mut self.free_low, &mut self.days_low]
                .into_iter()
                .flatten()
            {
                held.clear_readings = 0;
            }
        }
        let materials = reading.materials.or(self.materials);
        let point = reading.database.map(|database| Point {
            at_unix_ms: now,
            database_bytes: database.main_file_bytes,
            materials_bytes: materials
                .filter(|_| reading.volume.is_some_and(|volume| volume.holds_artifacts))
                .map(|materials| materials.size.bytes),
        });
        let growth = point.and_then(|point| growth(&self.points, point));
        let free_bytes = reading.volume.and_then(|volume| volume.free_bytes);
        let lasts = lasts(free_bytes, growth);
        let mut say = Vec::new();
        if let Some(free) = judge(
            &mut self.free_low,
            against(free_bytes, lines.free_warn_bytes, FREE_CLEAR_PART),
            now,
            lines.warn_repeat_ms,
        ) {
            say.push(free_outcome(free, free_bytes, lines.free_warn_bytes));
        }
        let days = match lasts {
            Lasts::Unknown => None,
            Lasts::Endless => Some(u64::MAX),
            Lasts::Days(days) => Some(days),
        };
        if let Some(said) = judge(
            &mut self.days_low,
            against(days, lines.days_left_warn, DAYS_CLEAR_PART),
            now,
            lines.warn_repeat_ms,
        ) {
            say.push(days_outcome(
                said,
                lasts,
                lines.days_left_warn,
                free_bytes,
                growth,
            ));
        }

        let mut row = Row::new();
        let mut put = |member: &str, number: Option<u64>| {
            if let Some(number) = number {
                row.insert(member.to_owned(), integer(number));
            }
        };
        put("free_bytes", free_bytes);
        put("free_warn_bytes", Some(lines.free_warn_bytes));
        put("days_left_warn", Some(lines.days_left_warn));
        if let Some(database) = reading.database {
            put(DATABASE_BYTES, Some(database.main_file_bytes));
            put("database_free_bytes", Some(database.free_page_bytes()));
            put("log_bytes", Some(database.wal_file_bytes));
        }
        put(MATERIALS_BYTES, materials.map(|count| count.size.bytes));
        put(MATERIALS_FILES, materials.map(|count| count.size.files));
        put(
            MATERIALS_UNREAD_FILES,
            materials
                .map(|count| count.size.unread_files)
                .filter(|files| *files > 0),
        );
        if let Lasts::Days(days) = lasts {
            put("days_left", Some(days));
        }
        for (members, held) in [(FREE_LOW, self.free_low), (DAYS_LOW, self.days_low)] {
            put(
                members[2],
                held.map(|low| low.clear_readings)
                    .filter(|readings| *readings > 0),
            );
        }
        if let Some(growth) = growth {
            row.insert(
                "growth_bytes_per_day".to_owned(),
                FactScalar::Integer(growth.bytes_per_day),
            );
        }
        let times = [
            (
                MATERIALS_COUNTED_AT,
                materials.map(|count| count.counted_at_unix_ms),
            ),
            (
                "growth_since_unix_ms",
                growth.map(|growth| growth.since_unix_ms),
            ),
            (FREE_LOW[0], self.free_low.map(|low| low.since_unix_ms)),
            (FREE_LOW[1], self.free_low.map(|low| low.said_at_unix_ms)),
            (DAYS_LOW[0], self.days_low.map(|low| low.since_unix_ms)),
            (DAYS_LOW[1], self.days_low.map(|low| low.said_at_unix_ms)),
        ];
        for (member, at) in times {
            if let Some(at) = at {
                row.insert(member.to_owned(), FactScalar::TimestampMs(at));
            }
        }

        if let Some(point) = point
            && self
                .points
                .last()
                .is_none_or(|last| now.saturating_sub(last.at_unix_ms) >= POINT_SPACING_MS)
        {
            self.points.push(point);
        }
        // Only the newest of those a day old is measured from again.
        if let Some(base) = self
            .points
            .iter()
            .rposition(|point| now.saturating_sub(point.at_unix_ms) >= DAY_MS)
        {
            self.points.drain(..base);
        }
        let mut rows = vec![row];
        rows.extend(self.points.iter().map(|point| {
            let mut row = Row::from([
                (AT.to_owned(), FactScalar::TimestampMs(point.at_unix_ms)),
                (DATABASE_BYTES.to_owned(), integer(point.database_bytes)),
            ]);
            if let Some(bytes) = point.materials_bytes {
                row.insert(MATERIALS_BYTES.to_owned(), integer(bytes));
            }
            row
        }));
        Taken { rows, say }
    }
}

fn operation() -> Location {
    ContractLocation::SampleCapacity.location()
}

fn free_outcome(say: Say, free_bytes: Option<u64>, line: u64) -> Outcome {
    let (code, elapsed_ms) = match say {
        Say::Low(elapsed_ms) => (HostCode::CapacityFreeLow, elapsed_ms),
        Say::Over(elapsed_ms) => (HostCode::CapacityFreeRecovered, elapsed_ms),
    };
    let outcome = Outcome::new(code)
        .operation(operation())
        .limit_bytes(line)
        .elapsed_ms(elapsed_ms);
    match free_bytes {
        Some(free) => outcome.free_bytes(free),
        None => outcome,
    }
}

fn days_outcome(
    say: Say,
    lasts: Lasts,
    line: u64,
    free_bytes: Option<u64>,
    growth: Option<Growth>,
) -> Outcome {
    let (code, elapsed_ms) = match say {
        Say::Low(elapsed_ms) => (HostCode::CapacityDaysLow, elapsed_ms),
        Say::Over(elapsed_ms) => (HostCode::CapacityDaysRecovered, elapsed_ms),
    };
    let mut outcome = Outcome::new(code)
        .operation(operation())
        .days_left_limit(line)
        .elapsed_ms(elapsed_ms);
    if let Lasts::Days(days) = lasts {
        outcome = outcome.days_left(days);
    }
    if let (Say::Low(_), Some(free), Some(growth)) = (say, free_bytes, growth) {
        outcome = outcome
            .free_bytes(free)
            .growth_bytes_per_day(growth.bytes_per_day);
    }
    outcome
}

impl HostShared {
    /// The performance loop's look: a reading when one is due. A failure the Runtime survives is a
    /// line of the daemon's log and the next reading tries again; only the ledger's own failure comes
    /// back.
    pub(super) fn watch_storage(&self) -> RuntimeHostResult<()> {
        let elapsed = self.storage_watch.origin.elapsed().as_millis();
        self.watch_storage_at(u64::try_from(elapsed).unwrap_or(u64::MAX))
    }

    fn watch_storage_at(&self, monotonic_ms: u64) -> RuntimeHostResult<()> {
        let lines = self.storage_settings();
        let interval_ms = lines
            .as_ref()
            .map_or(UNREAD_INTERVAL_MS, |lines| lines.sample_interval_ms);
        if !self.storage_watch.take_due(monotonic_ms, interval_ms) {
            return Ok(());
        }
        match lines.and_then(|lines| self.read_storage(&lines)) {
            Err(error) if !error.is_fatal() => {
                self.fatal.report_warning(&error.outcome());
                Ok(())
            }
            read => read,
        }
    }

    /// The `storage` section in effect. One that does not read passed no check, which cannot be; it
    /// costs the readings and never the Runtime.
    fn storage_settings(&self) -> RuntimeHostResult<StorageConfig> {
        lock(&self.runtime_config, ConfigHostLocation::ReadRuntimeConfig)?
            .storage()
            .map_err(|failure| {
                RuntimeHostError::request(
                    failure.failure_code(),
                    ConfigHostLocation::ReadRuntimeConfig,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// One reading: what is to be said is said first, then the reading is recorded, so that a stop
    /// between the two says something twice rather than never.
    fn read_storage(&self, lines: &StorageConfig) -> RuntimeHostResult<()> {
        let volume = lock(&self.performance, operation())?.state_volume()?;
        let database = self.database_usage()?;
        let stored = lock(&self.runtime_facts, operation())?
            .get(&RuntimeFactScope::Runtime, STORAGE_FACT_KEY)
            .cloned();
        let before = stored
            .as_ref()
            .map(|record| (&record.value, record.observed_at_unix_ms));
        let kept = match before {
            None => Kept::default(),
            Some((FactValue::RecordList(rows), read_at)) => Kept::of_rows(rows, read_at),
            // Written by no build there is: said once, and the record below takes its place.
            Some(_) => {
                self.fatal.report_warning(
                    &Outcome::new(SanitizationCode::InvalidRuntimeStateFact).operation(operation()),
                );
                Kept::default()
            }
        };
        let now = self.clock.sample()?.unix_ms;
        let taken = kept.take(
            Reading {
                at_unix_ms: now,
                volume,
                database,
                materials: self.storage_watch.materials(),
            },
            lines,
        );
        for outcome in taken.say {
            self.say_of_storage(outcome)?;
        }
        self.record_runtime_fact(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: STORAGE_FACT_KEY.to_owned(),
            value: FactValue::RecordList(taken.rows),
            observed_at_unix_ms: stored.map_or(now, |before| {
                now.max(before.observed_at_unix_ms.saturating_add(1))
            }),
            source: OriginModule::Runtime,
            ttl_ms: None,
        })?;
        Ok(())
    }

    /// The database's numbers; a failure to read them is one warning until they are read again, and the
    /// other numbers go on.
    fn database_usage(&self) -> RuntimeHostResult<Option<DatabaseFileUsage>> {
        let answer = self.ledger.database_usage(operation());
        #[cfg(test)]
        let answer = self
            .storage_watch
            .database_for_test
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .or(answer);
        match answer {
            None => Ok(None),
            Some(Ok(usage)) => {
                self.storage_watch
                    .unreadable_said
                    .store(false, Ordering::Release);
                Ok(Some(usage))
            }
            Some(Err(error)) => {
                if !self
                    .storage_watch
                    .unreadable_said
                    .swap(true, Ordering::AcqRel)
                {
                    self.say_of_storage(
                        Outcome::new(HostCode::CapacityUsageUnreadable)
                            .operation(operation())
                            .caused_by(Outcome::new(error.code()).operation(error.operation())),
                    )?;
                }
                Ok(None)
            }
        }
    }

    /// One `runtime.lifecycle_observed` record of `outcome` in the phase `device_state_observed`, which
    /// takes any outcome, with system links, and its line of the daemon's log. As the adb gate's
    /// records it is no `runtime.failed`, one of which without an instance ends every fact that lists
    /// that type in its `invalidate_on`: a disk that fills up changes nothing a fact says of a game, and
    /// neither does a ledger hold that does not read (`ledger_holds`).
    pub(super) fn say_of_storage(&self, outcome: Outcome) -> RuntimeHostResult<()> {
        self.fatal.report_warning(&outcome);
        self.append_event_raw(
            // The envelope derives the record's severity from the outcome's category.
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::DeviceStateObserved { outcome },
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// The performance loop's look `monotonic_ms` after the start ([`HostShared::watch_storage`]).
    pub(crate) fn watch_storage_for_test(&self, monotonic_ms: u64) -> RuntimeHostResult<()> {
        self.shared_ref(operation())?.watch_storage_at(monotonic_ms)
    }

    /// What the ledger's database answers from now on in place of its own numbers.
    pub(crate) fn answer_database_usage_for_test(
        &self,
        answer: RuntimeDatabaseResult<DatabaseFileUsage>,
    ) -> RuntimeHostResult<()> {
        *self
            .shared_ref(operation())?
            .storage_watch
            .database_for_test
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(answer);
        Ok(())
    }

    /// One round of the frame cleaner, whose first walks the store.
    pub(crate) fn clean_frames_for_test(&self) -> RuntimeHostResult<bool> {
        self.shared_ref(operation())?.maintain_frame_retention()
    }

    /// The frame cleaner, held as a round that walks a large store holds it, until the guard drops.
    pub(crate) fn hold_frame_cleaner_for_test(&self) -> RuntimeHostResult<impl Sized + '_> {
        lock(&self.shared_ref(operation())?.frame_retention, operation())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const HOUR_MS: u64 = 60 * 60 * 1_000;
    const T0: u64 = 1_700_000_000_000;
    const LINES: StorageConfig = StorageConfig {
        sample_interval_ms: 1_800_000,
        free_warn_bytes: 30 * GIB,
        days_left_warn: 30,
        warn_repeat_ms: DAY_MS,
    };

    fn reading(at_unix_ms: u64, free: u64, database: u64, materials: u64) -> Reading {
        Reading {
            at_unix_ms,
            volume: Some(StateVolume {
                free_bytes: Some(free),
                holds_artifacts: true,
            }),
            database: Some(DatabaseFileUsage {
                main_file_bytes: database,
                wal_file_bytes: GIB,
                page_size_bytes: 4_096,
                page_count: database / 4_096,
                free_page_count: 2,
            }),
            materials: Some(MaterialsCount {
                size: MaterialSize {
                    files: 7,
                    bytes: materials,
                    unread_files: 1,
                },
                counted_at_unix_ms: at_unix_ms - 1_000,
            }),
        }
    }

    /// The fact, as the Runtime records it from one reading to the next.
    #[derive(Clone, Default)]
    struct Fact {
        rows: Vec<Row>,
        observed_at_unix_ms: u64,
    }

    impl Fact {
        /// The next reading, over the record of the one before; what it says.
        fn read(&mut self, reading: Reading) -> Vec<Outcome> {
            self.read_by(reading, &LINES)
        }

        fn read_by(&mut self, reading: Reading, lines: &StorageConfig) -> Vec<Outcome> {
            let taken = Kept::of_rows(&self.rows, self.observed_at_unix_ms).take(reading, lines);
            self.rows = taken.rows;
            self.observed_at_unix_ms = reading.at_unix_ms.max(self.observed_at_unix_ms + 1);
            taken.say
        }

        /// A member of the reading's row.
        fn number(&self, member: &str) -> Option<u64> {
            number(&self.rows[0], member)
        }

        fn growth(&self) -> Option<i64> {
            match self.rows[0].get("growth_bytes_per_day")? {
                FactScalar::Integer(number) => Some(*number),
                other => panic!("the growth: {other:?}"),
            }
        }
    }

    /// What was said: at which step of a test, which code, and its `elapsed_ms`.
    type Told = Vec<(u64, String, Option<u64>)>;

    fn tell(told: &mut Told, step: u64, say: &[Outcome]) {
        for outcome in say {
            told.push((
                step,
                outcome.code().as_str().to_owned(),
                outcome.value("elapsed_ms").and_then(|ms| ms.as_u64()),
            ));
        }
    }

    fn said(step: u64, code: HostCode, elapsed_ms: u64) -> (u64, String, Option<u64>) {
        (step, code.as_str().to_owned(), Some(elapsed_ms))
    }

    // The growth: none before the readings span six hours, then over what there is, then over the last
    // day alone, from readings at least two hours apart that are never more than a day's; with the
    // materials where they lie on the same volume, and of the database alone where they do not; and from
    // no reading before a stop of the Runtime.
    #[test]
    fn the_growth_is_the_last_days_and_waits_for_six_hours_of_readings() {
        let mut fact = Fact::default();
        // The database grows by 3 GiB a day and the materials by 1, each hour a part of it.
        let at = |hour: u64| {
            reading(
                T0 + hour * HOUR_MS,
                400 * GIB,
                100 * GIB + hour * (3 * GIB / 24),
                10 * GIB + hour * (GIB / 24),
            )
        };
        for hour in 0..=60 {
            let say = fact.read(at(hour));
            assert!(say.is_empty(), "hour {hour}: {say:?}");
            if hour < 6 {
                assert_eq!(fact.growth(), None, "hour {hour}");
                assert_eq!(fact.number("days_left"), None, "hour {hour}");
            } else {
                let day = i64::try_from(4 * GIB).expect("a day's growth");
                let growth = fact.growth().expect("a growth");
                assert!((day - growth).abs() < 4_096, "hour {hour}: {growth}");
                assert!(
                    (99..=100).contains(&fact.number("days_left").expect("days")),
                    "hour {hour}"
                );
                let since = fact.number("growth_since_unix_ms").expect("since when");
                let span = T0 + hour * HOUR_MS - since;
                assert!(span <= 26 * HOUR_MS, "hour {hour}: {span}");
            }
            let rows = fact.rows.len();
            assert!(rows <= 15, "hour {hour}: {rows} rows");
        }

        // A reading an hour later than it was due still counts from the ones before it. One that comes
        // later still counts from itself alone: the Runtime stood still, and nobody knows for how much
        // of that time.
        let late = |ms: u64| {
            let mut reading = at(60);
            reading.at_unix_ms += LINES.sample_interval_ms + ms;
            reading
        };
        let mut in_time = fact.clone();
        assert!(in_time.read(late(HOUR_MS)).is_empty());
        assert!(in_time.growth().is_some());
        assert!(fact.read(late(HOUR_MS + 1)).is_empty());
        assert_eq!(fact.growth(), None);
        assert_eq!(fact.number("days_left"), None);
        assert_eq!(
            fact.rows.len(),
            2,
            "the reading and the one it is counted from next"
        );

        // On another volume the materials take nothing of this one's room.
        let apart = |hour: u64| {
            let mut reading = at(hour);
            reading.volume = Some(StateVolume {
                free_bytes: Some(400 * GIB),
                holds_artifacts: false,
            });
            reading
        };
        let mut fact = Fact::default();
        for hour in 0..=24 {
            assert!(fact.read(apart(hour)).is_empty(), "hour {hour}");
        }
        assert_eq!(fact.growth(), i64::try_from(3 * GIB).ok());
        assert!(fact.number(MATERIALS_BYTES).is_some(), "told all the same");
    }

    // Each line by itself: said as it is crossed, silent for a day, said again with how long it has
    // held, silent again at the line, over with the third reading in a row that is clear of it, and
    // nothing more.
    #[test]
    fn a_line_is_said_once_a_day_while_it_holds_and_once_when_it_is_over() {
        // Free space alone: nothing grows. 33 GiB are a tenth over the line.
        let mut fact = Fact::default();
        let mut told = Told::new();
        for (hour, gib) in [
            (0, 31),
            (1, 29),
            (2, 28),
            (24, 27),
            (25, 27),
            (26, 32),
            (50, 26),
            (51, 33),
            (52, 34),
            (53, 33),
            (54, 31),
        ] {
            let say = fact.read(reading(T0 + hour * HOUR_MS, gib * GIB, 100 * GIB, 0));
            tell(&mut told, hour, &say);
            assert_eq!(
                fact.number(FREE_LOW[0]),
                (1..53).contains(&hour).then_some(T0 + HOUR_MS),
                "hour {hour}"
            );
            let clear = match hour {
                51 => Some(1),
                52 => Some(2),
                _ => None,
            };
            assert_eq!(fact.number(FREE_LOW[2]), clear, "hour {hour}");
        }
        assert_eq!(
            told,
            [
                said(1, HostCode::CapacityFreeLow, 0),
                said(25, HostCode::CapacityFreeLow, 24 * HOUR_MS),
                said(50, HostCode::CapacityFreeLow, 49 * HOUR_MS),
                said(53, HostCode::CapacityFreeRecovered, 52 * HOUR_MS),
            ]
        );

        // The days alone: 300 GiB free, and 10 GiB a day is thirty days, 11 is fewer. On the third day
        // nothing more is stored: that is over, and no number of days is made up.
        let mut fact = Fact::default();
        let mut told = Told::new();
        for hour in 0..=74 {
            let database = match hour {
                0..=23 => 100,
                24..=47 => 110,
                _ => 121,
            };
            let say = fact.read(reading(T0 + hour * HOUR_MS, 300 * GIB, database * GIB, 0));
            tell(&mut told, hour, &say);
            if hour == 24 {
                assert_eq!(fact.number("days_left"), Some(30));
            }
            if hour == 48 {
                let outcome = say.first().expect("the warning");
                for (key, value) in [
                    ("days_left", 27),
                    ("days_left_limit", 30),
                    ("free_bytes", 300 * GIB),
                    ("growth_bytes_per_day", 11 * GIB),
                ] {
                    assert_eq!(
                        outcome.value(key).and_then(|number| number.as_u64()),
                        Some(value),
                        "{key}: {outcome:?}"
                    );
                }
            }
            if hour == 74 {
                let outcome = say.first().expect("the end of it");
                assert_eq!(outcome.value("days_left"), None);
            }
        }
        assert_eq!(
            told,
            [
                said(48, HostCode::CapacityDaysLow, 0),
                said(74, HostCode::CapacityDaysRecovered, 26 * HOUR_MS),
            ]
        );
        assert_eq!(fact.number("days_left"), None);
        assert_eq!(fact.number(DAYS_LOW[0]), None);
    }

    // A number that goes up and down at its line is one warning, said again a day later: readings clear
    // of the line end it only three in a row, and one under the line or near it starts the row anew.
    #[test]
    fn a_number_that_comes_and_goes_at_its_line_is_one_warning_a_day() {
        // The free GiB of six readings half an hour apart, two days round and round: under the line,
        // twice clear of it, near it, twice clear of it. The free space by itself; then the days, which
        // are known after six hours, at 10 GiB a day: 28, 46, 50, 40, 46 and 50 of them.
        for (round, a_day, first, low, over) in [
            (
                [29, 34, 40, 32, 33, 36],
                0,
                0,
                HostCode::CapacityFreeLow,
                HostCode::CapacityFreeRecovered,
            ),
            (
                [285, 465, 500, 405, 465, 500],
                10,
                12,
                HostCode::CapacityDaysLow,
                HostCode::CapacityDaysRecovered,
            ),
        ] {
            let mut fact = Fact::default();
            let mut told = Told::new();
            // At last the free space stays.
            let free = round.into_iter().cycle().take(96).chain([round[5]; 2]);
            for (step, gib) in (0_u64..).zip(free) {
                let say = fact.read(reading(
                    T0 + step * HOUR_MS / 2,
                    gib * GIB,
                    100 * GIB + step * a_day * GIB / 48,
                    0,
                ));
                tell(&mut told, step, &say);
            }
            assert_eq!(
                told,
                [
                    said(first, low, 0),
                    said(first + 48, low, 24 * HOUR_MS),
                    said(96, over, (96 - first) * HOUR_MS / 2),
                ]
            );
        }
    }

    // A stop of some hours is in no growth, which the first reading after it does not know and so ends
    // no warning by; and readings clear of a line before the stop are in no row with those after it.
    #[test]
    fn a_stop_of_hours_is_in_no_growth_and_ends_no_warning() {
        // 300 GiB free and 11 GiB a day are twenty-seven days. From hour 29 to hour 41 nothing is stored,
        // which taken into the last day would make fifty of them.
        let mut fact = Fact::default();
        let mut told = Told::new();
        for hour in (0..=29).chain(41..=47) {
            let worked = if hour < 41 { hour } else { hour - 12 };
            let say = fact.read(reading(
                T0 + hour * HOUR_MS,
                300 * GIB,
                100 * GIB + worked * 11 * GIB / 24,
                0,
            ));
            tell(&mut told, hour, &say);
            if (41..47).contains(&hour) {
                assert_eq!(fact.growth(), None, "hour {hour}");
                assert_eq!(fact.number("days_left"), None, "hour {hour}");
                let since = fact.number(DAYS_LOW[0]);
                assert_eq!(since, Some(T0 + 6 * HOUR_MS), "hour {hour}");
            }
        }
        assert_eq!(fact.number("days_left"), Some(27));
        assert_eq!(
            told,
            [
                said(6, HostCode::CapacityDaysLow, 0),
                said(47, HostCode::CapacityDaysLow, 41 * HOUR_MS),
            ]
        );

        let mut fact = Fact::default();
        let mut told = Told::new();
        for (hour, gib) in [(0, 29), (1, 40), (2, 40), (8, 40), (9, 40), (10, 40)] {
            let say = fact.read(reading(T0 + hour * HOUR_MS, gib * GIB, 100 * GIB, 0));
            tell(&mut told, hour, &say);
        }
        assert_eq!(
            told,
            [
                said(0, HostCode::CapacityFreeLow, 0),
                said(10, HostCode::CapacityFreeRecovered, 10 * HOUR_MS),
            ]
        );
    }

    // A clock that is set back ends no warning and says none sooner: what lies ahead of it is as old as
    // the reading that finds it, and the growth is known again after six hours.
    #[test]
    fn a_clock_that_is_set_back_ends_no_warning_and_repeats_none_sooner() {
        let mut fact = Fact::default();
        let mut told = Told::new();
        // At hour 12 it is set back to hour 3, and 11 GiB a day are stored all along.
        for (worked, hour) in (0_u64..).zip((5..=12).chain(3..=27)) {
            let say = fact.read(reading(
                T0 + hour * HOUR_MS,
                300 * GIB,
                100 * GIB + worked * 11 * GIB / 24,
                0,
            ));
            tell(&mut told, hour, &say);
            if worked == 8 {
                assert_eq!(fact.growth(), None);
                assert_eq!(fact.number(DAYS_LOW[0]), Some(T0 + 3 * HOUR_MS));
            }
        }
        assert_eq!(
            told,
            [
                said(11, HostCode::CapacityDaysLow, 0),
                said(27, HostCode::CapacityDaysLow, 24 * HOUR_MS),
            ]
        );
    }

    // What is not known starts no warning, ends none and is in no row of readings clear of the line; a
    // line of 0 is off and ends its own at once.
    #[test]
    fn an_unknown_number_keeps_a_warning_as_it_is_and_a_line_of_zero_ends_it() {
        let mut fact = Fact::default();
        let mut told = Told::new();
        tell(&mut told, 0, &fact.read(reading(T0, GIB, 100 * GIB, 0)));
        let at =
            |hour: u64, free: u64| reading(T0 + 3 * DAY_MS + hour * HOUR_MS, free, 100 * GIB, 0);
        let unread = |hour: u64| Reading {
            volume: None,
            database: None,
            materials: None,
            ..at(hour, GIB)
        };
        tell(&mut told, 1, &fact.read(unread(0)));
        assert_eq!(fact.number(FREE_LOW[0]), Some(T0));
        assert_eq!(fact.number("free_bytes"), None);
        assert_eq!(fact.number(DATABASE_BYTES), None);
        assert_eq!(
            fact.number(MATERIALS_BYTES),
            Some(0),
            "the last sum there was"
        );
        assert_eq!(fact.number(MATERIALS_UNREAD_FILES), Some(1));
        for reading in [at(1, 40 * GIB), at(2, 40 * GIB), unread(3), at(4, 40 * GIB)] {
            tell(&mut told, 2, &fact.read(reading));
        }
        assert_eq!(fact.number(FREE_LOW[2]), Some(1));

        let off = StorageConfig {
            free_warn_bytes: 0,
            days_left_warn: 0,
            ..LINES
        };
        tell(&mut told, 3, &fact.read_by(at(5, GIB), &off));
        assert_eq!(
            told,
            [
                said(0, HostCode::CapacityFreeLow, 0),
                said(3, HostCode::CapacityFreeRecovered, 3 * DAY_MS + 5 * HOUR_MS),
            ]
        );
        assert_eq!(fact.number(FREE_LOW[0]), None);
    }

    // The first reading comes a minute after the start and the next ones an interval apart, whatever
    // the loop's own pace.
    #[test]
    fn a_reading_is_due_a_minute_after_the_start_and_then_an_interval_apart() {
        let watch = StorageWatch::default();
        let interval = LINES.sample_interval_ms;
        let due = [
            0,
            59_999,
            60_000,
            62_000,
            60_000 + interval - 1,
            60_000 + interval,
        ]
        .map(|at| watch.take_due(at, interval));
        assert_eq!(due, [false, false, true, false, false, true]);
    }
}
