// SPDX-License-Identifier: AGPL-3.0-only

//! #285 S12, the host's half (since 0.12.205; `contracts/capacity-admission.md`, "How much is stored
//! and how long the disk lasts"; `contracts/runtime-fact-store.md`, `host.storage`).
//!
//! - h1: the reading is the volume's free space and the real database's own numbers; the free line is
//!   one warning as it is crossed, one more a day later and not one sooner over a restart, and one info
//!   when three readings in a row were clear of it, each a record that is no `runtime.failed` and a line
//!   of the daemon's log.
//! - h2: the days line by a database that grows, with the numbers it was judged by; a database that
//!   cannot be read is one warning however often it fails, leaves its numbers out and ends nothing.
//! - h3: the materials are the sum of the frame cleaner's own walk, with the time of that walk: a
//!   reading walks nothing and needs nothing the cleaner holds. On the performance loop the two take
//!   turns on one thread, so a long walk makes the next reading late; that is not shown here.
//! - h4: a warning makes the wake of a rule that names `storage_low`, whatever instances it covers.
//! - h5: the hours between two starts are in no growth, and the first reading after them ends no warning.
//!
//! Each host's Runtime clock is manual, the test says how much space is free and takes each look of the
//! performance loop itself. Nothing sleeps.

use super::gate_513_hot2::{MIB, Volumes, pair};
use super::gate_agt_2::{ALIAS, Bed, CHANNEL, delivering, rows, section, step};
use super::instance_workers::all_events;
use super::*;
use crate::codes::HostCode;
use crate::failure_identity::identifier_text;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AgentDeliveryState, ConfigParameter, ConfigParameterSource, FactScalar, RuntimeConfigManifest,
    RuntimePayload, STORAGE_FACT_KEY,
};
use actingcommand_runtime_config::storage::{DAYS_LEFT_WARN, FREE_WARN_BYTES};
use actingcommand_runtime_database::{DatabaseFileUsage, RuntimeDatabase, RuntimeDatabaseError};
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::Mutex;

const GIB: u64 = 1024 * MIB;
const HOUR_MS: u64 = 60 * 60 * 1_000;
/// The Unix time of the first look.
const T0: u64 = 1_793_000_000_000;
/// The first look comes a minute after a start, and each next one the default interval later.
const FIRST_LOOK_MS: u64 = 60_000;
const LOOK_INTERVAL_MS: u64 = 1_800_000;

/// The daemon's log, as actingd's reporter writes it.
#[derive(Default)]
struct DaemonLog(Mutex<Vec<Outcome>>);

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.0.lock().expect("daemon log").push(outcome.clone());
    }
}

fn says_of_storage(outcome: &Outcome) -> bool {
    [
        HostCode::CapacityFreeLow,
        HostCode::CapacityFreeRecovered,
        HostCode::CapacityDaysLow,
        HostCode::CapacityDaysRecovered,
        HostCode::CapacityUsageUnreadable,
    ]
    .into_iter()
    .any(|code| outcome.is(code))
}

/// One state root with the lines its configuration sets.
struct Disk {
    root: TempDir,
    registered: InstanceId,
    clock: Arc<ManualRuntimeClock>,
    free: Arc<AtomicU64>,
    log: Arc<DaemonLog>,
    lines: [(&'static str, u64); 2],
}

/// A started host and how many looks it took.
struct Started {
    host: RuntimeHost,
    looks: Cell<u64>,
}

impl Disk {
    fn new(free_warn_bytes: u64, days_left_warn: u64) -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            registered: instance_id(),
            clock: Arc::new(ManualRuntimeClock::new(T0, 0)),
            free: Arc::new(AtomicU64::new(0)),
            log: Arc::new(DaemonLog::default()),
            lines: [
                (FREE_WARN_BYTES, free_warn_bytes),
                (DAYS_LEFT_WARN, days_left_warn),
            ],
        }
    }

    fn start(&self, free: u64) -> Started {
        let mut parameters = self
            .lines
            .iter()
            .map(|(key, line)| ConfigParameter {
                key: (*key).to_owned(),
                value: FactScalar::Integer(i64::try_from(*line).expect("a line")),
                source: ConfigParameterSource::Explicit,
                settable: false,
            })
            .collect::<Vec<_>>();
        actingcommand_runtime_config::annotate_settable(&mut parameters)
            .expect("every key is in the key table");
        let clock: Arc<dyn RuntimeClock> = self.clock.clone();
        let host = RuntimeHost::start(
            config(&self.root)
                .with_runtime_clock(clock)
                .with_capacity_thresholds(pair(1, 2))
                .with_performance_ticks_held_for_test()
                .with_daemon_reporter(self.log.clone())
                .with_config_manifest(RuntimeConfigManifest {
                    subsystems: Vec::new(),
                    parameters,
                }),
            Arc::new(FakeProvider::one(
                "node.a",
                self.registered,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("runtime host");
        self.free.store(free, Ordering::Release);
        host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&self.free))))
            .expect("the volumes' free space");
        Started {
            host,
            looks: Cell::new(0),
        }
    }

    /// The performance loop's tick and its look at what is stored, `after_ms` after [`T0`], with `free`
    /// bytes on every volume; the fact's first row after it.
    fn look(&self, started: &Started, after_ms: u64, free: u64) -> BTreeMap<String, FactScalar> {
        self.free.store(free, Ordering::Release);
        advance_manual_clock_to(&self.clock, T0 + after_ms);
        started
            .host
            .sample_performance_for_test(T0 + after_ms)
            .expect("the performance tick");
        let look = started.looks.replace(started.looks.get() + 1);
        started
            .host
            .watch_storage_for_test(FIRST_LOOK_MS + look * LOOK_INTERVAL_MS)
            .expect("the look at what is stored");
        reading(&started.host)
    }

    /// What the daemon's log was handed of the storage so far.
    fn logged(&self) -> Vec<Outcome> {
        self.log
            .0
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| says_of_storage(outcome))
            .cloned()
            .collect()
    }
}

/// The first row of the fact `host.storage`, as a client reads it.
fn reading(host: &RuntimeHost) -> BTreeMap<String, FactScalar> {
    let snapshot = host.runtime_fact_snapshot().expect("the Runtime's facts");
    let record = snapshot
        .records
        .iter()
        .find(|record| record.key == STORAGE_FACT_KEY)
        .expect("a reading");
    let ContractFactValue::RecordList(rows) = &record.value else {
        panic!("a record list: {record:?}");
    };
    rows.first().cloned().expect("the reading's row")
}

fn number(row: &BTreeMap<String, FactScalar>, member: &str) -> Option<u64> {
    match row.get(member)? {
        FactScalar::Integer(number) => u64::try_from(*number).ok(),
        FactScalar::TimestampMs(at) => Some(*at),
        other => panic!("{member}: {other:?}"),
    }
}

/// The records of the storage watch in ledger order, with their severity; none of them is a
/// `runtime.failed` or names an instance.
fn recorded(host: &RuntimeHost) -> Vec<(EventSeverity, Outcome)> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => value
                .outcome()
                .filter(|outcome| says_of_storage(outcome))
                .map(|outcome| {
                    assert!(event.links().instance_id().is_none(), "{outcome:?}");
                    (event.severity(), outcome.clone())
                }),
            EventPayload::Runtime(RuntimePayload::Failed(value)) => {
                assert!(!says_of_storage(value.outcome()), "{:?}", value.outcome());
                None
            }
            _ => None,
        })
        .collect()
}

fn value(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(Value::as_u64)
}

fn file_length(root: &TempDir, file: &str) -> u64 {
    fs::metadata(root.path().join(file))
        .expect("the file's length")
        .len()
}

#[test]
fn s12_h1_the_free_line_is_said_once_a_day_over_a_restart_and_once_when_it_is_over() {
    let disk = Disk::new(8 * MIB, 0);
    let first = disk.start(16 * MIB);
    // Both files only grow while the Runtime runs, so each number lies between the lengths around it.
    let log_file = format!("{RUNTIME_STATE_DATABASE_FILE}-wal");
    let before = [
        file_length(&disk.root, RUNTIME_STATE_DATABASE_FILE),
        file_length(&disk.root, &log_file),
    ];
    let row = disk.look(&first, 0, 16 * MIB);
    let after = [
        file_length(&disk.root, RUNTIME_STATE_DATABASE_FILE),
        file_length(&disk.root, &log_file),
    ];
    assert_eq!(number(&row, "free_bytes"), Some(16 * MIB));
    assert_eq!(number(&row, "free_warn_bytes"), Some(8 * MIB));
    for (index, member) in ["database_bytes", "log_bytes"].into_iter().enumerate() {
        let measured = number(&row, member).expect("the database was read");
        assert!(
            (before[index]..=after[index]).contains(&measured),
            "{member}: {measured}"
        );
    }
    assert!(number(&row, "database_free_bytes").is_some());
    assert_eq!(number(&row, "days_left"), None, "one reading has no growth");
    assert!(recorded(&first.host).is_empty(), "sixteen of eight");

    // Crossed: said once, and not at the next look.
    let row = disk.look(&first, HOUR_MS / 2, 4 * MIB);
    assert_eq!(
        number(&row, "free_low_since_unix_ms"),
        Some(T0 + HOUR_MS / 2)
    );
    disk.look(&first, HOUR_MS, 4 * MIB);
    let said = recorded(&first.host);
    let [(severity, low)] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert!(low.is(HostCode::CapacityFreeLow), "{low:?}");
    assert_eq!(value(low, "free_bytes"), Some(4 * MIB));
    assert_eq!(value(low, "limit_bytes"), Some(8 * MIB));
    assert_eq!(value(low, "elapsed_ms"), Some(0));

    // A restart goes on from the record: silent until a day after the warning was said, then again.
    first.host.close().expect("close the first host");
    let second = disk.start(4 * MIB);
    disk.look(&second, 2 * HOUR_MS, 4 * MIB);
    assert_eq!(recorded(&second.host).len(), 1, "no sooner for the restart");
    disk.look(&second, HOUR_MS / 2 + 24 * HOUR_MS, 4 * MIB);
    // Over: with the third reading in a row that is clear of the line, once.
    for (hour, free) in [(25, 8 * MIB), (26, 16 * MIB), (27, 16 * MIB)] {
        let row = disk.look(&second, hour * HOUR_MS, free);
        assert_eq!(
            number(&row, "free_low_since_unix_ms"),
            Some(T0 + HOUR_MS / 2),
            "hour {hour}"
        );
    }
    assert_eq!(
        recorded(&second.host).len(),
        2,
        "at the line, and clear of it twice, it still holds"
    );
    let row = disk.look(&second, 28 * HOUR_MS, 16 * MIB);
    assert_eq!(number(&row, "free_low_since_unix_ms"), None);
    disk.look(&second, 29 * HOUR_MS, 16 * MIB);
    let said = recorded(&second.host);
    assert_eq!(
        said.iter()
            .map(|(severity, outcome)| (
                *severity,
                outcome.code().as_str(),
                value(outcome, "elapsed_ms")
            ))
            .collect::<Vec<_>>(),
        [
            (
                EventSeverity::Warning,
                HostCode::CapacityFreeLow.as_str(),
                Some(0)
            ),
            (
                EventSeverity::Warning,
                HostCode::CapacityFreeLow.as_str(),
                Some(24 * HOUR_MS)
            ),
            (
                EventSeverity::Info,
                HostCode::CapacityFreeRecovered.as_str(),
                Some(27 * HOUR_MS + HOUR_MS / 2)
            ),
        ]
    );
    assert_eq!(
        disk.logged()
            .iter()
            .map(|outcome| outcome.code().as_str().to_owned())
            .collect::<Vec<_>>(),
        [
            HostCode::CapacityFreeLow.as_str(),
            HostCode::CapacityFreeLow.as_str(),
            HostCode::CapacityFreeRecovered.as_str(),
        ],
        "each is a line of the daemon's log too"
    );
}

/// A database of `bytes`, as it answers.
fn usage(bytes: u64) -> Result<DatabaseFileUsage, RuntimeDatabaseError> {
    Ok(DatabaseFileUsage {
        main_file_bytes: bytes,
        wal_file_bytes: MIB,
        page_size_bytes: 4_096,
        page_count: bytes / 4_096,
        free_page_count: 3,
    })
}

#[test]
fn s12_h2_the_days_line_is_judged_by_the_growth_and_an_unreadable_database_ends_nothing() {
    let disk = Disk::new(0, 30);
    let started = disk.start(96 * GIB);
    let look = |hour: u64, answer: Result<DatabaseFileUsage, RuntimeDatabaseError>| {
        started
            .host
            .answer_database_usage_for_test(answer)
            .expect("the database's answer");
        disk.look(&started, hour * HOUR_MS, 96 * GIB)
    };
    // Half a GiB an hour: twelve a day, known once the readings span six hours.
    for hour in 0..6 {
        let row = look(hour, usage(10 * GIB + hour * GIB / 2));
        assert_eq!(number(&row, "growth_bytes_per_day"), None, "hour {hour}");
    }
    assert!(recorded(&started.host).is_empty());
    let row = look(6, usage(13 * GIB));
    assert_eq!(number(&row, "database_bytes"), Some(13 * GIB));
    assert_eq!(number(&row, "database_free_bytes"), Some(3 * 4_096));
    assert_eq!(number(&row, "growth_bytes_per_day"), Some(12 * GIB));
    assert_eq!(number(&row, "growth_since_unix_ms"), Some(T0));
    assert_eq!(number(&row, "days_left"), Some(8));
    let said = recorded(&started.host);
    let [(severity, low)] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert!(low.is(HostCode::CapacityDaysLow), "{low:?}");
    for (key, expected) in [
        ("days_left", 8),
        ("days_left_limit", 30),
        ("free_bytes", 96 * GIB),
        ("growth_bytes_per_day", 12 * GIB),
        ("elapsed_ms", 0),
    ] {
        assert_eq!(value(low, key), Some(expected), "{key}: {low:?}");
    }

    // Not read twice: one warning with the database's failure, its numbers gone, the other kept.
    let refusal = RuntimeDatabase::open_existing(&disk.root.path().join("no-such-root"), true)
        .err()
        .expect("nothing to open there");
    for hour in [7, 8] {
        let row = look(hour, Err(refusal.clone()));
        assert_eq!(number(&row, "database_bytes"), None, "hour {hour}");
        assert_eq!(number(&row, "days_left"), None, "hour {hour}");
        assert_eq!(number(&row, "free_bytes"), Some(96 * GIB), "hour {hour}");
        assert_eq!(
            number(&row, "days_low_since_unix_ms"),
            Some(T0 + 6 * HOUR_MS),
            "hour {hour}"
        );
    }
    let said = recorded(&started.host);
    let [_, (severity, unreadable)] = said.as_slice() else {
        panic!("one warning more: {said:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert!(
        unreadable.is(HostCode::CapacityUsageUnreadable),
        "{unreadable:?}"
    );
    assert_eq!(disk.logged().len(), 2);

    // Read again, with nothing more in it than then. What the last day stored falls from three GiB at
    // hour 24 to one at hour 28: 33 days at hour 25 are not clear of the line, 48, 50 and 96 are.
    for hour in 9..28 {
        look(hour, usage(13 * GIB));
    }
    assert_eq!(recorded(&started.host).len(), 2, "clear of the line twice");
    look(28, usage(13 * GIB));
    let said = recorded(&started.host);
    let [_, _, (severity, over)] = said.as_slice() else {
        panic!("one info more: {said:?}");
    };
    assert_eq!(*severity, EventSeverity::Info);
    assert!(over.is(HostCode::CapacityDaysRecovered), "{over:?}");
    assert_eq!(value(over, "days_left"), Some(96));
    assert_eq!(value(over, "elapsed_ms"), Some(22 * HOUR_MS));
}

#[test]
fn s12_h5_a_stop_of_hours_is_no_growth_and_the_first_reading_after_it_ends_no_warning() {
    let disk = Disk::new(0, 30);
    // Half a GiB for each hour the Runtime worked: twelve a day, and 240 free are twenty days.
    let look = |started: &Started, hour: u64, worked: u64| {
        started
            .host
            .answer_database_usage_for_test(usage(10 * GIB + worked * GIB / 2))
            .expect("the database's answer");
        disk.look(started, hour * HOUR_MS, 240 * GIB)
    };
    let first = disk.start(240 * GIB);
    for hour in 0..=6 {
        look(&first, hour, hour);
    }
    let said = recorded(&first.host);
    let [(_, low)] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert!(low.is(HostCode::CapacityDaysLow), "{low:?}");
    assert_eq!(value(low, "days_left"), Some(20));
    first.host.close().expect("close the first host");

    // Eighteen hours on, with nothing stored meanwhile. Taken into the last day they would make eighty
    // days of the twenty; they are in none, so the growth is not known and the warning holds.
    let second = disk.start(240 * GIB);
    let row = look(&second, 24, 6);
    assert_eq!(number(&row, "database_bytes"), Some(13 * GIB));
    for unknown in [
        "growth_bytes_per_day",
        "days_left",
        "days_low_clear_readings",
    ] {
        assert_eq!(number(&row, unknown), None, "{unknown}");
    }
    assert_eq!(
        number(&row, "days_low_since_unix_ms"),
        Some(T0 + 6 * HOUR_MS)
    );
    assert_eq!(recorded(&second.host).len(), 1);

    // Six hours of readings later it is known again: the same warning, a day after it was said.
    for hour in 25..=30 {
        look(&second, hour, hour - 18);
    }
    let said = recorded(&second.host);
    let [_, (_, again)] = said.as_slice() else {
        panic!("said again and never over: {said:?}");
    };
    assert!(again.is(HostCode::CapacityDaysLow), "{again:?}");
    assert_eq!(value(again, "days_left"), Some(20));
    assert_eq!(value(again, "elapsed_ms"), Some(24 * HOUR_MS));
}

#[test]
fn s12_h3_the_materials_are_the_cleaners_own_sum_and_a_reading_walks_nothing() {
    let disk = Disk::new(8 * MIB, 0);
    let started = disk.start(16 * MIB);
    let shard = disk.root.path().join("artifacts").join("aa");
    fs::create_dir_all(&shard).expect("a shard folder");
    fs::write(shard.join("first.bin"), [0; 700]).expect("a stored file");
    fs::write(shard.join("second.bin"), [0; 300]).expect("a stored file");

    let row = disk.look(&started, 0, 16 * MIB);
    assert_eq!(
        number(&row, "materials_bytes"),
        None,
        "nothing was counted yet, and a reading counts nothing itself"
    );
    advance_manual_clock_to(&disk.clock, T0 + HOUR_MS / 4);
    assert!(started.host.clean_frames_for_test().expect("a round"));
    let row = disk.look(&started, HOUR_MS / 2, 16 * MIB);
    let counted = [
        ("materials_files", Some(2)),
        ("materials_bytes", Some(1_000)),
        ("materials_counted_at_unix_ms", Some(T0 + HOUR_MS / 4)),
    ];
    for (member, expected) in counted {
        assert_eq!(number(&row, member), expected, "{member}");
    }

    // More is stored and nobody walked since, and what the cleaner holds is held: the reading needs
    // nothing of it, and tells the last sum with its own time.
    fs::write(shard.join("third.bin"), [0; 5_000]).expect("a stored file");
    let walking = started
        .host
        .hold_frame_cleaner_for_test()
        .expect("the cleaner at work");
    let row = disk.look(&started, HOUR_MS, 16 * MIB);
    for (member, expected) in counted {
        assert_eq!(number(&row, member), expected, "{member}");
    }
    drop(walking);
}

#[test]
fn s12_h4_a_warning_wakes_the_rule_that_names_it_whatever_instances_it_covers() {
    let bed = Bed::new();
    let forward = delivering(1);
    let rules = json!([{
        "id": "disk", "on": {"kinds": ["storage_low"]}, "instances": [ALIAS], "to": CHANNEL,
        "cooldown_ms": 0, "daily_cap": 8,
    }]);
    // The defaults' lines: ten GiB are fewer than thirty-two.
    let host = bed.start(section(rules), forward.clone(), 0);
    host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::new(AtomicU64::new(10 * GIB)))))
        .expect("the volumes' free space");
    host.watch_storage_for_test(FIRST_LOOK_MS)
        .expect("the look at what is stored");
    let warned = all_events(&host)
        .iter()
        .filter(|event| event.payload().outcome().is_some_and(says_of_storage))
        .map(|event| identifier_text(event.event_id()))
        .collect::<Vec<_>>();
    assert_eq!(warned.len(), 1);

    step(&host);
    let kept = rows(&host);
    let [row] = kept.as_slice() else {
        panic!("one wake: {kept:?}");
    };
    assert_eq!(row.kind, "storage_low");
    assert_eq!(row.rule.as_deref(), Some("disk"));
    assert_eq!(row.instance_alias, None);
    assert_eq!(row.trigger_event_id.as_ref(), warned.first());
    assert_eq!(row.state, AgentDeliveryState::Delivered);
    let sends = forward.sends();
    assert_eq!(sends.len(), 1);
    let start = format!("ActingCommand to {CHANNEL}\n空间不足 正文 ");
    assert!(
        sends[0].message.text.starts_with(&start),
        "{}",
        sends[0].message.text
    );
    let body = bed.body(row);
    assert_eq!(
        body["trigger"]["code"],
        json!(HostCode::CapacityFreeLow.as_str())
    );
    assert_eq!(
        body["next_reads"][0],
        json!({"tool": "ac_status", "args": {"sections": ["storage"]}})
    );
    assert_eq!(body["next_reads"][1]["tool"], json!("ac_events"));
}
