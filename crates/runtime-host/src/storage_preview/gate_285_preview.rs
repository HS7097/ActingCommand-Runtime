// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, the metering step (since 0.12.205): what a retention profile would mean for what is
// stored. The approved design's own example answers two days; a fixed part over the target is said as
// that, with no look-back pretended; what was not measured, or not for long enough, has a cause and no
// number, and what comes after it in the target says that it is at most; each profile's preset numbers
// answer for one and the same use, the developer's only once a target is named.

use super::*;

const MIB: u64 = 1 << 20;
/// Any time later than every age below.
const NOW: u64 = 1_000 * DAY_MS;

/// `bytes` written evenly over the last `days` days.
fn over_days(days: u64, bytes: u64) -> Vec<AgedBytes> {
    vec![AgedBytes {
        oldest_unix_ms: NOW - days * DAY_MS,
        newest_unix_ms: NOW,
        bytes,
    }]
}

fn records(days: u64, daily_bytes: u64) -> ClassUse {
    ClassUse {
        stored: Stored {
            in_database: over_days(days, days * daily_bytes),
            on_disk: Vec::new(),
        },
        written: day(daily_bytes),
    }
}

fn files(days: u64, daily_bytes: u64) -> ClassUse {
    ClassUse {
        stored: Stored {
            in_database: Vec::new(),
            on_disk: over_days(days, days * daily_bytes),
        },
        written: day(daily_bytes),
    }
}

/// A day's writing, the busiest day twice as much.
fn day(bytes: u64) -> Written {
    Written {
        bytes,
        over_ms: DAY_MS,
        busiest_day_bytes: Some(2 * bytes),
    }
}

/// A fixed part of `fixed_bytes` and nothing in any class.
fn only_fixed(fixed_bytes: u64) -> Measured {
    Measured {
        now_unix_ms: NOW,
        state_bytes: Some(fixed_bytes),
        not_by_tier_bytes: Some(0),
        preserved_bytes: Some(0),
        diagnostics_bytes: Some(0),
        evidence: Some(Stored::default()),
        summary: Some(records(0, 0)),
        steps: Some(records(0, 0)),
        observations: Some(records(0, 0)),
        frames: Some(files(0, 0)),
    }
}

/// One use for the four profiles: 512 MiB fixed, 32 MiB of key evidence a day for 20 days (a quarter
/// of it records), 20 days of records and one day of frames.
fn in_use() -> Measured {
    Measured {
        now_unix_ms: NOW,
        state_bytes: Some(256 * MIB),
        not_by_tier_bytes: Some(128 * MIB),
        preserved_bytes: Some(64 * MIB),
        diagnostics_bytes: Some(64 * MIB),
        evidence: Some(Stored {
            in_database: over_days(20, 20 * 8 * MIB),
            on_disk: over_days(20, 20 * 24 * MIB),
        }),
        summary: Some(records(20, 4 * MIB)),
        steps: Some(records(20, 128 * MIB)),
        observations: Some(records(20, 1024 * MIB)),
        frames: Some(files(1, 256 * MIB)),
    }
}

fn preset(profile: RetentionProfile) -> ProfileSettings {
    *PRESET_PROFILES
        .iter()
        .find(|settings| settings.profile == profile)
        .expect("a preset of every profile")
}

fn answer(preview: &StoragePreview, class: PreviewClass) -> ClassAnswer {
    preview
        .classes
        .iter()
        .find(|preview| preview.class == class)
        .expect("an answer for every class")
        .answer
}

fn known(preview: &StoragePreview, class: PreviewClass) -> ClassReach {
    match answer(preview, class) {
        ClassAnswer::Known(reach) => reach,
        ClassAnswer::Unknown(cause) => panic!("{class:?} is unknown: {cause:?}"),
    }
}

/// The look-back, what there is of it now, and what would go from the database and from the disk.
fn numbers(preview: &StoragePreview, class: PreviewClass) -> [u64; 4] {
    let reach = known(preview, class);
    [
        reach.reachable_ms,
        reach.available_now_ms,
        reach.frees_in_database_bytes,
        reach.frees_on_disk_bytes,
    ]
}

fn limits(preview: &StoragePreview) -> Vec<ReachLimit> {
    preview
        .classes
        .iter()
        .map(|class| known(preview, class.class).limited_by)
        .collect()
}

#[test]
fn m285_the_designs_example_answers_two_days() {
    // 5 GiB wanted, 3.5 GiB fixed, 0.75 GiB of steps a day, 7.5 GiB of them over ten days.
    let mut measured = only_fixed(3 * GIB + GIB / 2);
    measured.steps = Some(records(10, GIB / 4 * 3));
    let preview = preview(&preset(RetentionProfile::Standard), &measured).expect("a target");
    assert_eq!(preview.target_bytes, 5 * GIB);
    assert_eq!(preview.fixed_bytes, 3 * GIB + GIB / 2);
    assert!(!preview.fixed_at_least);
    assert_eq!(preview.over_by_bytes, 0);
    let steps = known(&preview, PreviewClass::Steps);
    assert_eq!(
        steps,
        ClassReach {
            reachable_ms: 2 * DAY_MS,
            // Every day as the busiest one: twice as much a day, half as far.
            reachable_busy_ms: Some(DAY_MS),
            available_now_ms: 2 * DAY_MS,
            limited_by: ReachLimit::Space,
            frees_in_database_bytes: 6 * GIB,
            // The file of the database does not get smaller.
            frees_on_disk_bytes: 0,
            reach_at_most: false,
        }
    );
}

#[test]
fn m285_a_fixed_part_over_the_target_is_said_and_nothing_is_pretended() {
    let mut measured = in_use();
    measured.state_bytes = Some(6 * GIB);
    // A class that wrote nothing lately has no look-back either, while it holds anything.
    measured.summary = Some(ClassUse {
        written: day(0),
        ..records(20, 4 * MIB)
    });
    let preview = preview(&preset(RetentionProfile::Standard), &measured).expect("a target");
    // 6144 MiB, 256 MiB of the other fixed parts and 15 days of evidence, with 5120 MiB wanted.
    assert_eq!(preview.fixed_bytes, (6144 + 256 + 480) * MIB);
    assert_eq!(preview.over_by_bytes, (6144 + 256 + 480 - 5120) * MIB);
    for (class, in_database, on_disk) in [
        (PreviewClass::Summary, 80 * MIB, 0),
        (PreviewClass::Steps, 2560 * MIB, 0),
        (PreviewClass::Observations, 20_480 * MIB, 0),
        (PreviewClass::Frames, 0, 256 * MIB),
    ] {
        assert_eq!(numbers(&preview, class), [0, 0, in_database, on_disk]);
        assert_eq!(known(&preview, class).limited_by, ReachLimit::Space);
        assert_eq!(known(&preview, class).reachable_busy_ms, Some(0));
    }
}

#[test]
fn m285_what_is_not_known_has_a_cause_and_no_number() {
    let standard = preset(RetentionProfile::Standard);
    // A class that was not measured, and one whose growth was seen for two hours.
    let mut measured = in_use();
    measured.steps = None;
    let mut started = records(20, 1024 * MIB);
    started.written.over_ms = 2 * HOUR_MS;
    measured.observations = Some(started);
    let without = preview(&standard, &measured).expect("a target");
    assert_eq!(
        answer(&without, PreviewClass::Steps),
        ClassAnswer::Unknown(Unknown::NotMeasured)
    );
    assert_eq!(
        answer(&without, PreviewClass::Observations),
        ClassAnswer::Unknown(Unknown::StillMeasuring {
            more_ms: 4 * HOUR_MS
        })
    );
    // The others answer; what takes its room after an unknown class says that it is at most.
    assert!(!known(&without, PreviewClass::Summary).reach_at_most);
    assert!(known(&without, PreviewClass::Frames).reach_at_most);
    assert!(!without.fixed_at_least);

    // Six hours are enough, and are taken up to a day.
    let mut enough = in_use();
    enough.steps = Some(ClassUse {
        written: Written {
            bytes: 32 * MIB,
            over_ms: MIN_GROWTH_MS,
            busiest_day_bytes: None,
        },
        ..records(20, 128 * MIB)
    });
    let enough = preview(&standard, &enough).expect("a target");
    let whole = preview(&standard, &in_use()).expect("a target");
    assert_eq!(
        known(&enough, PreviewClass::Steps),
        ClassReach {
            reachable_busy_ms: None,
            ..known(&whole, PreviewClass::Steps)
        }
    );
    // A busiest day that is not known is not known for what comes after it either.
    assert_eq!(known(&enough, PreviewClass::Frames).reachable_busy_ms, None);

    // A fixed part that was not measured: the sum is at least, every look-back at most.
    let mut partly = in_use();
    partly.evidence = None;
    let partly = preview(&standard, &partly).expect("a target");
    assert_eq!(partly.fixed_bytes, 512 * MIB);
    assert!(partly.fixed_at_least);
    assert!(known(&partly, PreviewClass::Summary).reach_at_most);
    assert_eq!(
        answer(&partly, PreviewClass::KeyEvidence),
        ClassAnswer::Unknown(Unknown::NotMeasured)
    );

    // What a record takes beside its bytes: not said without records, nor by a database that grew by
    // less than its records.
    assert_eq!(index_bytes_per_record(3_000, 1_000, 4), Some(500));
    assert_eq!(index_bytes_per_record(3_000, 1_000, 0), None);
    assert_eq!(index_bytes_per_record(1_000, 3_000, 4), None);
}

#[test]
fn m285_the_light_profile_over_one_use() {
    let preview = preview(&preset(RetentionProfile::Light), &in_use()).expect("a target");
    assert_eq!(preview.target_bytes, GIB);
    // 512 MiB and 15 of the 20 days of evidence: 32 MiB are left, 28 for the summaries' week.
    assert_eq!(preview.fixed_bytes, 992 * MIB);
    assert_eq!(preview.over_by_bytes, 0);
    assert_eq!(
        numbers(&preview, PreviewClass::Summary),
        [7 * DAY_MS, 7 * DAY_MS, 52 * MIB, 0]
    );
    // 4 MiB at 128 MiB a day are 45 minutes of the six hours.
    let steps = 45 * 60_000;
    assert_eq!(
        numbers(&preview, PreviewClass::Steps),
        [steps, steps, 2556 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Observations),
        [0, 0, 20_480 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Frames),
        [0, 0, 0, 256 * MIB]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::KeyEvidence),
        [15 * DAY_MS, 15 * DAY_MS, 40 * MIB, 120 * MIB]
    );
    assert_eq!(
        limits(&preview),
        [
            ReachLimit::Window,
            ReachLimit::Space,
            ReachLimit::Space,
            ReachLimit::Space,
            ReachLimit::Window,
        ]
    );
}

#[test]
fn m285_the_standard_profile_over_one_use() {
    let preview = preview(&preset(RetentionProfile::Standard), &in_use()).expect("a target");
    assert_eq!(preview.target_bytes, 5 * GIB);
    assert_eq!(preview.fixed_bytes, 992 * MIB);
    // Everything fits; of the summaries' thirty days there are twenty.
    assert_eq!(
        numbers(&preview, PreviewClass::Summary),
        [30 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Steps),
        [3 * DAY_MS, 3 * DAY_MS, 2176 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Observations),
        [12 * HOUR_MS, 12 * HOUR_MS, 19_968 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Frames),
        [DAY_MS, DAY_MS, 0, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::KeyEvidence),
        [15 * DAY_MS, 15 * DAY_MS, 40 * MIB, 120 * MIB]
    );
    assert_eq!(
        limits(&preview),
        [
            ReachLimit::History,
            ReachLimit::Window,
            ReachLimit::Window,
            ReachLimit::Window,
            ReachLimit::Window,
        ]
    );
}

#[test]
fn m285_the_detailed_profile_over_one_use() {
    let preview = preview(&preset(RetentionProfile::Detailed), &in_use()).expect("a target");
    assert_eq!(preview.target_bytes, 20 * GIB);
    // All twenty days of evidence are inside its thirty.
    assert_eq!(preview.fixed_bytes, 1152 * MIB);
    assert_eq!(
        numbers(&preview, PreviewClass::Summary),
        [90 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Steps),
        [14 * DAY_MS, 14 * DAY_MS, 768 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Observations),
        [3 * DAY_MS, 3 * DAY_MS, 17_408 * MIB, 0]
    );
    // A longer window brings no frame back: there is the one day.
    assert_eq!(
        numbers(&preview, PreviewClass::Frames),
        [3 * DAY_MS, DAY_MS, 0, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::KeyEvidence),
        [30 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    assert_eq!(
        limits(&preview),
        [
            ReachLimit::History,
            ReachLimit::Window,
            ReachLimit::Window,
            ReachLimit::History,
            ReachLimit::History,
        ]
    );
}

#[test]
fn m285_the_developer_profile_answers_once_a_target_is_named() {
    let unnamed = preset(RetentionProfile::Developer);
    assert_eq!(preview(&unnamed, &in_use()), None);

    let named = ProfileSettings {
        target_bytes: Some(10 * GIB),
        ..unnamed
    };
    let preview = preview(&named, &in_use()).expect("a target");
    assert_eq!(preview.fixed_bytes, 1152 * MIB);
    assert_eq!(
        numbers(&preview, PreviewClass::Summary),
        [180 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Steps),
        [30 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    // 10240 less 1152 fixed, 720 of summaries and 3840 of steps: 4528 MiB at 1024 MiB a day.
    let observations = 4528 * (DAY_MS / 1024);
    assert_eq!(
        numbers(&preview, PreviewClass::Observations),
        [observations, observations, 15_952 * MIB, 0]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::Frames),
        [0, 0, 0, 256 * MIB]
    );
    assert_eq!(
        numbers(&preview, PreviewClass::KeyEvidence),
        [90 * DAY_MS, 20 * DAY_MS, 0, 0]
    );
    assert_eq!(
        limits(&preview),
        [
            ReachLimit::History,
            ReachLimit::History,
            ReachLimit::Space,
            ReachLimit::Space,
            ReachLimit::History,
        ]
    );
}
