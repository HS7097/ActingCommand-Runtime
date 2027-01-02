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
/// A reading older than this says nothing of the last day: the Runtime stood still since.
const OLDEST_POINT_MS: u64 = 2 * DAY_MS;
/// How far apart the readings are that are kept to measure from: at most thirteen of a day.
const POINT_SPACING_MS: u64 = 2 * 60 * 60 * 1_000;

/// One row of the fact.
type Row = BTreeMap<String, FactScalar>;

const AT: &str = "at_unix_ms";
const DATABASE_BYTES: &str = "database_bytes";
const MATERIALS_BYTES: &str = "materials_bytes";
const MATERIALS_FILES: &str = "materials_files";
/// The files whose size the walk could not read; absent when there are none.
const MATERIALS_UNREAD_FILES: &str = "materials_unread_files";
const MATERIALS_COUNTED_AT: &str = "materials_counted_at_unix_ms";
/// The members of the two warnings: since when each holds, and when it was last said.
const FREE_LOW: [&str; 2] = ["free_low_since_unix_ms", "free_low_said_at_unix_ms"];
const DAYS_LOW: [&str; 2] = ["days_low_since_unix_ms", "days_low_said_at_unix_ms"];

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
}

/// Where a number stands against its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Against {
    Unknown,
    Low,
    /// At or above the line and less than a tenth over it: a warning that holds goes on holding, so
    /// that a number at the line does not say one thing and the other by turns.
    Near,
    Clear,
}

/// What a warning has to say now, with how long it has held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Say {
    Low(u64),
    Over(u64),
}

/// A line of 0 is off, which ends its warning.
fn against(number: Option<u64>, line: u64) -> Against {
    match number {
        _ if line == 0 => Against::Clear,
        None => Against::Unknown,
        Some(number) if number < line => Against::Low,
        Some(number) if number < line.saturating_add(line.div_ceil(10)) => Against::Near,
        Some(_) => Against::Clear,
    }
}

/// Whether the warning `held` is said now: as it begins, each `repeat_ms` while it lasts, and once
/// when it is over.
fn judge(held: &mut Option<Stretch>, stands: Against, now: u64, repeat_ms: u64) -> Option<Say> {
    let before = *held;
    match (stands, before) {
        (Against::Low, None) => {
            *held = Some(Stretch {
                since_unix_ms: now,
                said_at_unix_ms: now,
            });
            Some(Say::Low(0))
        }
        (Against::Low, Some(low)) if now.saturating_sub(low.said_at_unix_ms) >= repeat_ms => {
            *held = Some(Stretch {
                said_at_unix_ms: now,
                ..low
            });
            Some(Say::Low(now.saturating_sub(low.since_unix_ms)))
        }
        (Against::Clear, Some(low)) => {
            *held = None;
            Some(Say::Over(now.saturating_sub(low.since_unix_ms)))
        }
        _ => None,
    }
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
    /// What the rows of an earlier reading keep. A member this build does not know is passed over, and
    /// what is missing is not known.
    fn of_rows(rows: &[Row]) -> Self {
        let Some((first, points)) = rows.split_first() else {
            return Self::default();
        };
        let stretch = |[since, said]: [&str; 2]| {
            Some(Stretch {
                since_unix_ms: number(first, since)?,
                said_at_unix_ms: number(first, said)?,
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
            against(free_bytes, lines.free_warn_bytes),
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
            against(days, lines.days_left_warn),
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
        let kept = match stored.as_ref().map(|record| &record.value) {
            None => Kept::default(),
            Some(FactValue::RecordList(rows)) => Kept::of_rows(rows),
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
    /// that type in its `invalidate_on`: a disk that fills up changes nothing a fact says of a game.
    fn say_of_storage(&self, outcome: Outcome) -> RuntimeHostResult<()> {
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

    /// The next reading over the rows of the one before, as the Runtime takes it.
    fn next(rows: &[Row], reading: Reading) -> Taken {
        Kept::of_rows(rows).take(reading, &LINES)
    }

    fn says(taken: &Taken) -> Vec<&str> {
        taken
            .say
            .iter()
            .map(|outcome| outcome.code().as_str())
            .collect()
    }

    fn signed(rows: &[Row], member: &str) -> Option<i64> {
        match rows[0].get(member)? {
            FactScalar::Integer(number) => Some(*number),
            other => panic!("{member}: {other:?}"),
        }
    }

    // The growth: none before the readings span six hours, then over what there is, then over the last
    // day alone, from readings at least two hours apart that are never more than a day's; with the
    // materials where they lie on the same volume, and of the database alone where they do not.
    #[test]
    fn the_growth_is_the_last_days_and_waits_for_six_hours_of_readings() {
        let mut rows = Vec::<Row>::new();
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
            let taken = next(&rows, at(hour));
            rows = taken.rows;
            assert!(taken.say.is_empty(), "hour {hour}: {:?}", taken.say);
            let growth = signed(&rows, "growth_bytes_per_day");
            if hour < 6 {
                assert_eq!(growth, None, "hour {hour}");
                assert_eq!(number(&rows[0], "days_left"), None, "hour {hour}");
            } else {
                let day = i64::try_from(4 * GIB).expect("a day's growth");
                let growth = growth.expect("a growth");
                assert!((day - growth).abs() < 4_096, "hour {hour}: {growth}");
                assert!(
                    (99..=100).contains(&number(&rows[0], "days_left").expect("days")),
                    "hour {hour}"
                );
                let since = number(&rows[0], "growth_since_unix_ms").expect("since when");
                let span = T0 + hour * HOUR_MS - since;
                assert!(span <= 26 * HOUR_MS, "hour {hour}: {span}");
            }
            assert!(rows.len() <= 15, "hour {hour}: {} rows", rows.len());
        }

        // On another volume the materials take nothing of this one's room.
        let apart = |hour: u64| {
            let mut reading = at(hour);
            reading.volume = Some(StateVolume {
                free_bytes: Some(400 * GIB),
                holds_artifacts: false,
            });
            reading
        };
        let first = next(&[], apart(0));
        let later = next(&first.rows, apart(24));
        assert_eq!(
            signed(&later.rows, "growth_bytes_per_day"),
            i64::try_from(3 * GIB).ok()
        );
        assert!(
            number(&later.rows[0], MATERIALS_BYTES).is_some(),
            "told all the same"
        );

        // After two days in which the Runtime stood still, nothing is known of the last one.
        let after = next(&rows, at(60 + 49));
        assert_eq!(signed(&after.rows, "growth_bytes_per_day"), None);
        assert_eq!(
            after.rows.len(),
            2,
            "the reading and the one it counts from"
        );
    }

    // Each line by itself: said as it is crossed, silent for a day, said again with how long it has
    // held, silent again at the line, over a tenth past it, and nothing more.
    #[test]
    fn a_line_is_said_once_a_day_while_it_holds_and_once_when_it_is_over() {
        // Free space alone: nothing grows.
        let free = |hour: u64, free: u64| reading(T0 + hour * HOUR_MS, free, 100 * GIB, 0);
        let mut rows = Vec::<Row>::new();
        let mut told = Vec::new();
        for (hour, gib) in [
            (0, 31),
            (1, 29),
            (2, 28),
            (24, 27),
            (25, 27),
            (26, 32),
            (50, 26),
            (51, 33),
            (52, 31),
        ] {
            let taken = next(&rows, free(hour, gib * GIB));
            for outcome in &taken.say {
                told.push((
                    hour,
                    outcome.code().as_str().to_owned(),
                    outcome.value("elapsed_ms").and_then(|ms| ms.as_u64()),
                ));
            }
            assert_eq!(
                number(&taken.rows[0], FREE_LOW[0]),
                (1..51).contains(&hour).then_some(T0 + HOUR_MS),
                "hour {hour}"
            );
            rows = taken.rows;
        }
        let low = HostCode::CapacityFreeLow.as_str().to_owned();
        let over = HostCode::CapacityFreeRecovered.as_str().to_owned();
        assert_eq!(
            told,
            [
                (1, low.clone(), Some(0)),
                (25, low.clone(), Some(24 * HOUR_MS)),
                (50, low, Some(49 * HOUR_MS)),
                (51, over, Some(50 * HOUR_MS)),
            ]
        );

        // The days alone: 300 GiB free, and 10 GiB a day is thirty days, 11 is fewer.
        let grown = |hour: u64, database: u64| reading(T0 + hour * HOUR_MS, 300 * GIB, database, 0);
        let first = next(&[], grown(0, 100 * GIB));
        let thirty = next(&first.rows, grown(24, 110 * GIB));
        assert!(thirty.say.is_empty(), "{:?}", thirty.say);
        assert_eq!(number(&thirty.rows[0], "days_left"), Some(30));
        let fewer = next(&thirty.rows, grown(48, 121 * GIB));
        assert_eq!(says(&fewer), [HostCode::CapacityDaysLow.as_str()]);
        let outcome = &fewer.say[0];
        for (key, value) in [
            ("days_left", 27),
            ("days_left_limit", 30),
            ("free_bytes", 300 * GIB),
            ("growth_bytes_per_day", 11 * GIB),
            ("elapsed_ms", 0),
        ] {
            assert_eq!(
                outcome.value(key).and_then(|number| number.as_u64()),
                Some(value),
                "{key}: {outcome:?}"
            );
        }
        // Nothing more is stored on the next day: that is over, and no number of days is made up.
        let still = next(&fewer.rows, grown(72, 121 * GIB));
        assert_eq!(says(&still), [HostCode::CapacityDaysRecovered.as_str()]);
        assert_eq!(still.say[0].value("days_left"), None);
        assert_eq!(number(&still.rows[0], "days_left"), None);
        assert_eq!(number(&still.rows[0], DAYS_LOW[0]), None);
    }

    // What is not known starts no warning and ends none; a line of 0 is off and ends its own.
    #[test]
    fn an_unknown_number_keeps_a_warning_as_it_is_and_a_line_of_zero_ends_it() {
        let low = next(&[], reading(T0, GIB, 100 * GIB, 0));
        assert_eq!(says(&low), [HostCode::CapacityFreeLow.as_str()]);
        let mut unread = reading(T0 + 3 * DAY_MS, GIB, 100 * GIB, 0);
        unread.volume = None;
        unread.database = None;
        unread.materials = None;
        let unknown = next(&low.rows, unread);
        assert!(unknown.say.is_empty(), "{:?}", unknown.say);
        assert_eq!(number(&unknown.rows[0], FREE_LOW[0]), Some(T0));
        assert_eq!(number(&unknown.rows[0], "free_bytes"), None);
        assert_eq!(number(&unknown.rows[0], DATABASE_BYTES), None);
        assert_eq!(
            number(&unknown.rows[0], MATERIALS_BYTES),
            Some(0),
            "the last sum there was"
        );
        assert_eq!(number(&unknown.rows[0], MATERIALS_UNREAD_FILES), Some(1));

        let off = Kept::of_rows(&unknown.rows).take(
            reading(T0 + 3 * DAY_MS + HOUR_MS, GIB, 100 * GIB, 0),
            &StorageConfig {
                free_warn_bytes: 0,
                days_left_warn: 0,
                ..LINES
            },
        );
        assert_eq!(says(&off), [HostCode::CapacityFreeRecovered.as_str()]);
        assert_eq!(number(&off.rows[0], FREE_LOW[0]), None);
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
