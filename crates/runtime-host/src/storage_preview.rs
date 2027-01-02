// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, the metering step (since 0.12.205), pure: what a retention profile would mean for
//! what is stored now: how far back each class could be looked at, and how much would have to go. It
//! only computes; nothing is removed, no file, ledger or clock is read, and no profile is in effect.
//!
//! What the profile may not decide about comes off its target first. What is left goes to the
//! summaries, the steps, the observations and the ordinary frames, in this order, the reverse of the
//! one in which a tight target gives them up. Each takes what its window needs at what it writes a
//! day, as far as there is room; where the room ends, the look-back ends.
//!
//! The record classes are the contract's (`actingcommand_contract::retention_class`), ordinary frames
//! are files only, and key evidence is the records at Warning or higher with the kept files. Bytes of
//! records are given with the share of the indexes they take ([`index_bytes_per_record`]). What an
//! event type cannot tell (which press was a purchase, which step belongs to a failed run) is the
//! caller's to say beside the answer: what would have to go is "at most" for that reason.

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;
const GIB: u64 = 1 << 30;

/// Growth seen for less than this is no day's growth, and the answer is that it is still being
/// measured.
pub(crate) const MIN_GROWTH_MS: u64 = 6 * HOUR_MS;

/// The profiles a person chooses between, by the names a request file gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RetentionProfile {
    Light,
    Standard,
    Detailed,
    Developer,
}

/// How far back each class may be looked at while there is room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RetentionWindows {
    pub(crate) summary_ms: u64,
    pub(crate) steps_ms: u64,
    pub(crate) observations_ms: u64,
    pub(crate) frames_ms: u64,
    pub(crate) evidence_ms: u64,
}

/// A profile's numbers, as preset or as a person changed them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProfileSettings {
    pub(crate) profile: RetentionProfile,
    /// Absent until the person who chooses the profile names one.
    pub(crate) target_bytes: Option<u64>,
    pub(crate) windows: RetentionWindows,
}

/// The presets of the approved design: data until they are in the default configuration, which then
/// replaces this table. No function here reads it.
pub(crate) const PRESET_PROFILES: [ProfileSettings; 4] = [
    ProfileSettings {
        profile: RetentionProfile::Light,
        target_bytes: Some(GIB),
        windows: RetentionWindows {
            summary_ms: 7 * DAY_MS,
            steps_ms: 6 * HOUR_MS,
            observations_ms: HOUR_MS,
            frames_ms: HOUR_MS,
            evidence_ms: 15 * DAY_MS,
        },
    },
    ProfileSettings {
        profile: RetentionProfile::Standard,
        target_bytes: Some(5 * GIB),
        windows: RetentionWindows {
            summary_ms: 30 * DAY_MS,
            steps_ms: 3 * DAY_MS,
            observations_ms: 12 * HOUR_MS,
            frames_ms: DAY_MS,
            evidence_ms: 15 * DAY_MS,
        },
    },
    ProfileSettings {
        profile: RetentionProfile::Detailed,
        target_bytes: Some(20 * GIB),
        windows: RetentionWindows {
            summary_ms: 90 * DAY_MS,
            steps_ms: 14 * DAY_MS,
            observations_ms: 3 * DAY_MS,
            frames_ms: 3 * DAY_MS,
            evidence_ms: 30 * DAY_MS,
        },
    },
    ProfileSettings {
        profile: RetentionProfile::Developer,
        target_bytes: None,
        windows: RetentionWindows {
            summary_ms: 180 * DAY_MS,
            steps_ms: 30 * DAY_MS,
            observations_ms: 7 * DAY_MS,
            frames_ms: 7 * DAY_MS,
            evidence_ms: 90 * DAY_MS,
        },
    },
];

/// Bytes stored between two times, taken as spread evenly over them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AgedBytes {
    pub(crate) oldest_unix_ms: u64,
    pub(crate) newest_unix_ms: u64,
    pub(crate) bytes: u64,
}

/// What is stored of a class, in the database and in files of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) in_database: Vec<AgedBytes>,
    pub(crate) on_disk: Vec<AgedBytes>,
}

/// What a class wrote lately: all of it, also what was removed again meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) bytes: u64,
    pub(crate) over_ms: u64,
    /// What the busiest of the last days wrote; absent until one is known.
    pub(crate) busiest_day_bytes: Option<u64>,
}

/// What was measured of a class a profile decides about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClassUse {
    pub(crate) stored: Stored,
    pub(crate) written: Written,
}

/// What was measured; an absent part was not, and is never taken for nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Measured {
    pub(crate) now_unix_ms: u64,
    pub(crate) state_bytes: Option<u64>,
    /// The records of `RetentionClass::NotByTier`.
    pub(crate) not_by_tier_bytes: Option<u64>,
    /// Files kept because a person asked for them.
    pub(crate) preserved_bytes: Option<u64>,
    pub(crate) diagnostics_bytes: Option<u64>,
    pub(crate) evidence: Option<Stored>,
    pub(crate) summary: Option<ClassUse>,
    pub(crate) steps: Option<ClassUse>,
    pub(crate) observations: Option<ClassUse>,
    pub(crate) frames: Option<ClassUse>,
}

/// A class as a preview answers for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewClass {
    Summary,
    Steps,
    Observations,
    Frames,
    KeyEvidence,
}

/// Why a class has no numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unknown {
    NotMeasured,
    /// Its growth has been seen for too short a time; `more_ms` are still wanted.
    StillMeasuring {
        more_ms: u64,
    },
}

/// What ends the look-back there is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReachLimit {
    Window,
    Space,
    /// Nothing older is stored; a longer window brings nothing back.
    History,
}

/// What the profile would mean for one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClassReach {
    /// How far back the class could be looked at once the profile has been in effect that long.
    pub(crate) reachable_ms: u64,
    /// The same if every day were as the busiest one; absent while a busiest day is not known.
    pub(crate) reachable_busy_ms: Option<u64>,
    /// How far back of that there is anything now.
    pub(crate) available_now_ms: u64,
    pub(crate) limited_by: ReachLimit,
    /// What would go from the database: pages to write again, the file does not get smaller.
    pub(crate) frees_in_database_bytes: u64,
    /// What would go in files: given back to the disk.
    pub(crate) frees_on_disk_bytes: u64,
    /// Something that takes its room before this class is unknown: the look-back is at most this, and
    /// more than this may have to go.
    pub(crate) reach_at_most: bool,
}

/// A class's numbers, or why it has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassAnswer {
    Unknown(Unknown),
    Known(ClassReach),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClassPreview {
    pub(crate) class: PreviewClass,
    pub(crate) window_ms: u64,
    pub(crate) answer: ClassAnswer,
}

/// What a profile would mean for what is stored now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoragePreview {
    pub(crate) target_bytes: u64,
    /// What the profile does not decide about, with the key evidence inside its window.
    pub(crate) fixed_bytes: u64,
    /// A part of it was not measured: it is at least `fixed_bytes`, and so is what it is over by.
    pub(crate) fixed_at_least: bool,
    /// By how much that alone is over the target: then no removal meets it.
    pub(crate) over_by_bytes: u64,
    pub(crate) classes: Vec<ClassPreview>,
}

/// What a record takes in the database beside its own bytes, from what a recent stretch added to the
/// database and to the records in it. `None` when the stretch does not say: no record was written, or
/// the database grew by less than its records, which went into pages it had free.
pub(crate) fn index_bytes_per_record(
    database_growth_bytes: u64,
    record_growth_bytes: u64,
    records: u64,
) -> Option<u64> {
    database_growth_bytes
        .checked_sub(record_growth_bytes)?
        .checked_div(records)
}

/// What `settings` would mean for what was `measured`; `None` for settings without a target.
pub(crate) fn preview(settings: &ProfileSettings, measured: &Measured) -> Option<StoragePreview> {
    let target_bytes = settings.target_bytes?;
    let windows = &settings.windows;
    let now = measured.now_unix_ms;
    let evidence = measured
        .evidence
        .as_ref()
        .map(|stored| (stored, stored.split(now, windows.evidence_ms)));
    let fixed = [
        measured.state_bytes,
        measured.not_by_tier_bytes,
        measured.preserved_bytes,
        measured.diagnostics_bytes,
        evidence.map(|(_, split)| split.inside_bytes),
    ];
    let fixed_bytes = fixed
        .iter()
        .flatten()
        .fold(0_u64, |sum, bytes| sum.saturating_add(*bytes));
    let fixed_at_least = fixed.iter().any(Option::is_none);

    let room = target_bytes.saturating_sub(fixed_bytes);
    let mut ordinary = Room(room);
    let mut busy = Some(Room(room));
    let mut reach_at_most = fixed_at_least;
    let mut classes = Vec::with_capacity(5);
    for (class, window_ms, used) in [
        (PreviewClass::Summary, windows.summary_ms, &measured.summary),
        (PreviewClass::Steps, windows.steps_ms, &measured.steps),
        (
            PreviewClass::Observations,
            windows.observations_ms,
            &measured.observations,
        ),
        (PreviewClass::Frames, windows.frames_ms, &measured.frames),
    ] {
        let answer = match known_day(used.as_ref()) {
            Err(unknown) => {
                reach_at_most = true;
                ClassAnswer::Unknown(unknown)
            }
            Ok((used, daily_bytes)) => {
                let empty = used.stored.is_empty();
                let (reachable_ms, limit) = ordinary.take(window_ms, daily_bytes, empty);
                let reachable_busy_ms = busy
                    .as_mut()
                    .zip(used.written.busiest_day_bytes)
                    .map(|(busy, busiest)| busy.take(window_ms, busiest.max(daily_bytes), empty).0);
                if reachable_busy_ms.is_none() {
                    busy = None;
                }
                let split = used.stored.split(now, reachable_ms);
                ClassAnswer::Known(ClassReach {
                    reachable_busy_ms,
                    reach_at_most,
                    ..used.stored.reach(now, reachable_ms, limit, split)
                })
            }
        };
        classes.push(ClassPreview {
            class,
            window_ms,
            answer,
        });
    }
    // Key evidence is off the target before the classes: its window is what it has.
    classes.push(ClassPreview {
        class: PreviewClass::KeyEvidence,
        window_ms: windows.evidence_ms,
        answer: evidence.map_or(
            ClassAnswer::Unknown(Unknown::NotMeasured),
            |(stored, split)| {
                ClassAnswer::Known(stored.reach(
                    now,
                    windows.evidence_ms,
                    ReachLimit::Window,
                    split,
                ))
            },
        ),
    });
    Some(StoragePreview {
        target_bytes,
        fixed_bytes,
        fixed_at_least,
        over_by_bytes: fixed_bytes.saturating_sub(target_bytes),
        classes,
    })
}

/// A class with what it writes a day, or why that is not known.
fn known_day(used: Option<&ClassUse>) -> Result<(&ClassUse, u64), Unknown> {
    let used = used.ok_or(Unknown::NotMeasured)?;
    let over_ms = used.written.over_ms;
    if over_ms < MIN_GROWTH_MS {
        return Err(Unknown::StillMeasuring {
            more_ms: MIN_GROWTH_MS - over_ms,
        });
    }
    Ok((used, scaled(used.written.bytes, DAY_MS, over_ms)))
}

/// The bytes of a target that no class has taken yet.
struct Room(u64);

impl Room {
    /// Takes what `window_ms` of a class that writes `daily_bytes` a day needs, as far as there is
    /// room, and answers how far back that reaches and what ends it. A class that writes nothing has
    /// its window, except where there is no room at all for what it holds.
    fn take(&mut self, window_ms: u64, daily_bytes: u64, empty: bool) -> (u64, ReachLimit) {
        let wanted = scaled(daily_bytes, window_ms, DAY_MS);
        if wanted <= self.0 && (self.0 > 0 || empty) {
            self.0 -= wanted;
            return (window_ms, ReachLimit::Window);
        }
        let given = std::mem::take(&mut self.0);
        (
            scaled(given, DAY_MS, daily_bytes.max(1)).min(window_ms),
            ReachLimit::Space,
        )
    }
}

/// What is stored inside and outside a look-back.
#[derive(Debug, Clone, Copy)]
struct Split {
    inside_bytes: u64,
    outside_in_database_bytes: u64,
    outside_on_disk_bytes: u64,
}

impl Stored {
    fn is_empty(&self) -> bool {
        self.in_database
            .iter()
            .chain(&self.on_disk)
            .all(|held| held.bytes == 0)
    }

    fn split(&self, now_unix_ms: u64, reach_ms: u64) -> Split {
        let cutoff = now_unix_ms.saturating_sub(reach_ms);
        let (database_inside, outside_in_database_bytes) = split_at(&self.in_database, cutoff);
        let (disk_inside, outside_on_disk_bytes) = split_at(&self.on_disk, cutoff);
        Split {
            inside_bytes: database_inside.saturating_add(disk_inside),
            outside_in_database_bytes,
            outside_on_disk_bytes,
        }
    }

    /// The numbers of a look-back of `reachable_ms` that `limit` ends; its busy one is the same.
    fn reach(
        &self,
        now_unix_ms: u64,
        reachable_ms: u64,
        limit: ReachLimit,
        split: Split,
    ) -> ClassReach {
        let oldest_age_ms = self
            .in_database
            .iter()
            .chain(&self.on_disk)
            .filter(|held| held.bytes > 0)
            .map(|held| now_unix_ms.saturating_sub(held.oldest_unix_ms))
            .max()
            .unwrap_or(0);
        let available_now_ms = reachable_ms.min(oldest_age_ms);
        ClassReach {
            reachable_ms,
            reachable_busy_ms: Some(reachable_ms),
            available_now_ms,
            limited_by: if available_now_ms < reachable_ms {
                ReachLimit::History
            } else {
                limit
            },
            frees_in_database_bytes: split.outside_in_database_bytes,
            frees_on_disk_bytes: split.outside_on_disk_bytes,
            reach_at_most: false,
        }
    }
}

/// The bytes from `cutoff_unix_ms` on, and the bytes before it; a stretch the cutoff is inside of is
/// cut by time.
fn split_at(held: &[AgedBytes], cutoff_unix_ms: u64) -> (u64, u64) {
    held.iter().fold((0_u64, 0_u64), |(inside, outside), held| {
        let older = if held.oldest_unix_ms >= cutoff_unix_ms {
            0
        } else if held.newest_unix_ms <= cutoff_unix_ms {
            held.bytes
        } else {
            scaled(
                held.bytes,
                cutoff_unix_ms - held.oldest_unix_ms,
                held.newest_unix_ms - held.oldest_unix_ms,
            )
        };
        (
            inside.saturating_add(held.bytes - older),
            outside.saturating_add(older),
        )
    })
}

/// `amount * numerator / denominator`, rounded down; an answer over `u64` is its largest value.
fn scaled(amount: u64, numerator: u64, denominator: u64) -> u64 {
    u64::try_from(u128::from(amount) * u128::from(numerator) / u128::from(denominator))
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "storage_preview/gate_285_preview.rs"]
mod gate_285_preview;
