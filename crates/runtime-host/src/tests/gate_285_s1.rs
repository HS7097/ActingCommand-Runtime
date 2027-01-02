// SPDX-License-Identifier: AGPL-3.0-only

//! #285, slice 1 (since 0.12.205; `contracts/runtime-fact-store.md`, "Periodic snapshot" and "Startup
//! replay"), the host's half: the store of the Runtime's own facts is written whole into the ledger
//! at most once per `ledger_observer.fact_snapshot_interval_ms`, ten minutes unless set, the first
//! time a minute after the start, and a start between two such seals rebuilds the store as it was.
//!
//! - h1: a file that does not name the key. The store the start changed is sealed at the tick that
//!   ends the first minute and at none before it; a change after it at the tick that ends ten more
//!   and at none before it; while nothing changes nothing is sealed, however many intervals pass;
//!   the next change is sealed at the next tick an interval ends at.
//! - h2: a file that names two minutes is sealed by them. A shorter and a longer interval set while
//!   the Runtime runs, and the file's own once the setting is cleared, are in force from the next
//!   tick on, each measured from the last time an interval ended.
//! - h3: one tick before the second seal, with a change at every tick since the first (records
//!   replaced, dropped and recorded again, more of them than one page of the recovery's read), what
//!   a start would rebuild from the ledger as it is committed is, record for record, what the
//!   Runtime holds; so it is before the first seal and right after it. The next start reads from
//!   the last set on, holds every one of those records as they were, and neither the close nor the
//!   start sealed anything.
//! - h4: three runs of two minutes each, a fifth of the interval, with a change at every tick: the
//!   start after the third replays no more changes than the start after the first.
//! - h5: a seal whose read of the ledger's position the writer does not answer in time is skipped and
//!   stops nothing; the store is sealed at the tick that ends the minute after it and at none before
//!   it, and from then on by the interval again.
//!
//! Each host's performance loop is held; the test takes the loop's seal tick by tick, each with the
//! sleep a tick has. Nothing sleeps; h5's one real wait is the reply limit of the read that is not
//! answered.

use super::*;
use crate::host::RuntimeFactSealPace;
use actingcommand_contract::{
    RuntimeConfigManifest, RuntimeFactInvalidationReason, RuntimeFactRecord, RuntimeFactScope,
    RuntimePayload,
};
use actingcommand_ledger::WriterReadHoldGate;
use actingcommand_runtime_config::ledger_observer::FACT_SNAPSHOT_INTERVAL_MS;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

/// The sleep of each tick.
const TICK_MS: u64 = 2_000;
/// Also how long after the start the first seal is due, and after a skipped one the next try.
const MINUTE_MS: u64 = 60_000;
/// `ledger_observer.fact_snapshot_interval_ms` of the defaults file.
const DEFAULT_MS: u64 = 10 * MINUTE_MS;
/// h5: how long a caller waits for one reply of the ledger's writer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// The keys of the test's own facts begin so: the Runtime's and the instance's.
const RUNTIME_PREFIX: &str = "host.fact_seal_";
const INSTANCE_PREFIX: &str = "task.fact_seal_";

/// The configuration actingd reports for a file whose `ledger_observer` section is `section`.
fn manifest(section: Value) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "ledger_observer": section }),
        &|_| None,
    )
    .expect("the section resolves");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

fn start(
    root: &TempDir,
    instance: InstanceId,
    clock: &Arc<ManualRuntimeClock>,
    section: Value,
) -> RuntimeHost {
    start_with(root, instance, clock, section, std::convert::identity)
}

/// [`start`] with its configuration as `configure` changes it.
fn start_with(
    root: &TempDir,
    instance: InstanceId,
    clock: &Arc<ManualRuntimeClock>,
    section: Value,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    RuntimeHost::start(
        configure(
            config(root)
                .with_runtime_clock(clock.clone())
                .with_performance_ticks_held_for_test()
                .with_config_manifest(manifest(section)),
        ),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// The monitor's loop as far as the seal goes: it begins as the loop of a start does, and each tick
/// hands on what the one before it counted.
struct Ticks<'a> {
    host: &'a RuntimeHost,
    pace: RuntimeFactSealPace,
}

impl<'a> Ticks<'a> {
    fn of(host: &'a RuntimeHost) -> Self {
        Self {
            host,
            pace: RuntimeFactSealPace::at_start(),
        }
    }

    /// The ticks of the next `ms` milliseconds.
    fn pass(&mut self, ms: u64) {
        for _ in 0..ms / TICK_MS {
            self.pace = self
                .host
                .seal_runtime_facts_on_tick_for_test(self.pace, Duration::from_millis(TICK_MS))
                .expect("the loop's tick");
        }
    }
}

/// One sealed set of the ledger: its identity, its last part's sequence and how many changes were
/// recorded between the set before it and its first part.
#[derive(Debug, PartialEq, Eq)]
struct Sealed {
    set: u64,
    last_part: u64,
    changes: usize,
}

/// The sets the ledger holds, oldest first, and how many changes were recorded after the last.
fn sealed(host: &RuntimeHost) -> (Vec<Sealed>, usize) {
    let events = host
        .query_persisted_events_for_test(EventQuery {
            origin_module: Some(OriginModule::RuntimeFacts),
            ..EventQuery::default()
        })
        .expect("the runtime-fact events");
    let mut sets: Vec<Sealed> = Vec::new();
    let mut changes = 0;
    for event in &events {
        let EventPayload::Runtime(RuntimePayload::FactSnapshot(part)) = event.payload() else {
            changes += 1;
            continue;
        };
        let set = part.snapshot().snapshot_id;
        match sets.last_mut() {
            Some(last) if last.set == set => last.last_part = event.sequence(),
            _ => sets.push(Sealed {
                set,
                last_part: event.sequence(),
                changes: std::mem::take(&mut changes),
            }),
        }
    }
    (sets, changes)
}

fn sets_sealed(host: &RuntimeHost) -> usize {
    sealed(host).0.len()
}

/// Where the test's fact `index` is: the first two are the Runtime's, the others the instance's.
fn place(instance: InstanceId, index: u64) -> (RuntimeFactScope, String) {
    if index < 2 {
        (
            RuntimeFactScope::Runtime,
            format!("{RUNTIME_PREFIX}{index:02}"),
        )
    } else {
        (
            RuntimeFactScope::Instance {
                instance_id: instance,
            },
            format!("{INSTANCE_PREFIX}{index:02}"),
        )
    }
}

/// The test's fact `index` recorded with the value `round`, observed `round` milliseconds after the
/// fixture's time.
fn record(host: &RuntimeHost, instance: InstanceId, index: u64, round: u64) {
    let (scope, key) = place(instance, index);
    host.record_runtime_fact_for_test(RuntimeFactRecord {
        scope,
        key,
        value: ContractFactValue::Integer(i64::try_from(round).expect("a round")),
        observed_at_unix_ms: POLICY_NOW_UNIX_MS + round,
        source: OriginModule::Policy,
        ttl_ms: None,
    })
    .expect("the test's fact");
}

/// The test's own facts among `records`.
fn own(records: &[RuntimeFactRecord]) -> Vec<RuntimeFactRecord> {
    records
        .iter()
        .filter(|record| {
            record.key.starts_with(RUNTIME_PREFIX) || record.key.starts_with(INSTANCE_PREFIX)
        })
        .cloned()
        .collect()
}

/// The records a start would rebuild now, which are, record for record, those the host holds.
#[track_caller]
fn rebuilt_as_held(host: &RuntimeHost, when: &str) -> Vec<RuntimeFactRecord> {
    let (rebuilt, held) = host
        .runtime_facts_rebuilt_and_held_for_test()
        .expect("the recovery beside the running host");
    assert_eq!(rebuilt, held, "{when}");
    rebuilt
}

#[test]
fn fact_snapshot_h1_a_changed_store_is_sealed_after_ten_minutes_and_an_unchanged_one_is_not() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    // The section of a file written before the key.
    let host = start(&root, instance, &clock, json!({}));
    let mut ticks = Ticks::of(&host);

    // The first seal of the start, after a minute.
    ticks.pass(MINUTE_MS - TICK_MS);
    let (sets, changes) = sealed(&host);
    assert!(sets.is_empty(), "sealed before a minute: {sets:?}");
    assert!(changes > 0, "the start recorded no fact");
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 1);

    // From then on by the interval.
    record(&host, instance, 0, 1);
    ticks.pass(DEFAULT_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 1, "sealed again before ten minutes");
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 2);

    // Three more intervals, in which the test changes nothing. A fact the host records of its own
    // meanwhile may be sealed; a set no change comes before may not be.
    ticks.pass(3 * DEFAULT_MS);
    let (sets, _) = sealed(&host);
    assert!(
        sets.iter().all(|set| set.changes > 0),
        "a set with no change before it: {sets:?}"
    );

    let before = sets.len();
    record(&host, instance, 0, 2);
    ticks.pass(DEFAULT_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), before);
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), before + 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn fact_snapshot_h2_the_files_interval_and_one_set_while_running_are_in_force() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(
        &root,
        instance,
        &clock,
        json!({ "fact_snapshot_interval_ms": 2 * MINUTE_MS }),
    );
    let configure = |value: Option<Value>| {
        let mut client = TestClient::connect(&host);
        super::gate_513_hot2::set(&mut client, &[(FACT_SNAPSHOT_INTERVAL_MS, value)]);
    };
    let mut ticks = Ticks::of(&host);

    // The first seal of the start, which no interval holds back.
    ticks.pass(MINUTE_MS);
    assert_eq!(sets_sealed(&host), 1);

    // The file's two minutes.
    record(&host, instance, 0, 1);
    ticks.pass(2 * MINUTE_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 1);
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 2);

    // One minute, set.
    configure(Some(json!(MINUTE_MS)));
    record(&host, instance, 0, 2);
    ticks.pass(MINUTE_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 2);
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 3);

    // An hour, set: nothing is sealed while twice the file's interval passes.
    configure(Some(json!(60 * MINUTE_MS)));
    record(&host, instance, 0, 3);
    ticks.pass(4 * MINUTE_MS);
    assert_eq!(sets_sealed(&host), 3);

    // Cleared: the file's two minutes again, which are past since the last seal.
    configure(None);
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 4);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn fact_snapshot_h3_a_start_between_two_seals_rebuilds_the_store_as_it_was() {
    /// The test's facts, each changed in its turn.
    const FACTS: u64 = 16;
    /// A page of the recovery's read (`ledger_observer.history_page_rows` of the defaults file).
    const PAGE: usize = 256;
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance, &clock, json!({}));
    let mut ticks = Ticks::of(&host);
    for index in 0..FACTS {
        record(&host, instance, index, 0);
    }
    rebuilt_as_held(&host, "before the first seal");
    ticks.pass(MINUTE_MS);
    assert_eq!(sets_sealed(&host), 1);
    rebuilt_as_held(&host, "right after the first seal");

    // One change at each tick but the one that ends the interval. Every seventh drops its fact,
    // which its next turn records again; the last two dropped have no further turn.
    for round in 1..DEFAULT_MS / TICK_MS {
        ticks.pass(TICK_MS);
        let index = round % FACTS;
        if round.is_multiple_of(7) {
            let (scope, key) = place(instance, index);
            host.invalidate_runtime_fact_for_test(
                &scope,
                &key,
                RuntimeFactInvalidationReason::Expired,
            )
            .expect("the test's fact dropped");
        } else {
            record(&host, instance, index, round);
        }
    }
    let (sets, changes) = sealed(&host);
    let [only] = sets.as_slice() else {
        panic!("sealed again before the interval: {sets:?}");
    };
    assert!(changes > PAGE, "{changes} changes fit one page of the read");

    // The process gone now: what its ledger holds gives back what it held.
    let _ = RuntimeHost::take_last_runtime_fact_replay_for_test();
    let held = rebuilt_as_held(&host, "one tick before the second seal");
    let (from, read) = RuntimeHost::take_last_runtime_fact_replay_for_test()
        .expect("the recovery read the changes");
    assert_eq!(from, only.last_part + 1, "read from the last set on");
    assert!(read >= changes, "{read} of {changes} changes read");
    let kept = own(&held);
    assert_eq!(kept.len() as u64, FACTS - 2, "{kept:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    // The next start: the same records, and no seal since.
    clock.advance(MINUTE_MS);
    let restarted = start(&root, instance, &clock, json!({}));
    let (from, read) =
        RuntimeHost::take_last_runtime_fact_replay_for_test().expect("the start read the changes");
    assert_eq!(from, only.last_part + 1, "read from the last set on");
    assert!(read >= changes, "{read} of {changes} changes read");
    assert_eq!(
        sealed(&restarted).0,
        sets,
        "neither the close nor the start seals"
    );
    let after = rebuilt_as_held(&restarted, "after the restart");
    assert_eq!(own(&after), kept);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
}

#[test]
fn fact_snapshot_h4_starts_after_runs_shorter_than_an_interval_replay_no_more_each_time() {
    const RUNS: usize = 3;
    const RUN_MS: u64 = 2 * MINUTE_MS;
    /// The test's facts, each changed in its turn.
    const FACTS: u64 = 4;
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let mut host = start(&root, instance, &clock, json!({}));
    let mut round = 0;
    // What the start after each run read after the last set.
    let mut replayed = Vec::new();
    for run in 1..=RUNS {
        let mut ticks = Ticks::of(&host);
        for _ in 0..RUN_MS / TICK_MS {
            ticks.pass(TICK_MS);
            round += 1;
            record(&host, instance, round % FACTS, round);
        }
        assert_eq!(sets_sealed(&host), run, "one set a run");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
        clock.advance(RUN_MS);
        host = start(&root, instance, &clock, json!({}));
        let (_, read) = RuntimeHost::take_last_runtime_fact_replay_for_test()
            .expect("the start read the changes");
        replayed.push(read);
    }
    assert!(replayed[0] > 0, "the first run left nothing to replay");
    assert!(
        replayed[RUNS - 1] <= replayed[0],
        "each run adds to what the next start replays: {replayed:?}"
    );
    host.close().expect("close the last host");
}

#[test]
fn fact_snapshot_h5_a_seal_the_writer_does_not_answer_is_tried_again_a_minute_later() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start_with(&root, instance, &clock, json!({}), |config| {
        config
            .with_frame_cleaner_held_for_test()
            .with_ledger_reply_timeout(REPLY_TIMEOUT)
    });
    let mut ticks = Ticks::of(&host);
    ticks.pass(MINUTE_MS);
    assert_eq!(sets_sealed(&host), 1);
    record(&host, instance, 0, 1);
    ticks.pass(DEFAULT_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 1);

    // The tick that ends the interval, with the ledger's writer held in a read past the limit.
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    ticks.pass(TICK_MS);
    assert!(
        hold.wait_held(Duration::ZERO),
        "the writer was held in a read"
    );
    hold.release();
    assert_eq!(sets_sealed(&host), 1, "sealed by a read not answered");
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert!(
        !host.is_shutdown_requested().expect("shutdown flag"),
        "no stop requested"
    );

    // A minute later, not an interval.
    ticks.pass(MINUTE_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 1, "tried again before a minute");
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 2);

    // From then on by the interval again.
    record(&host, instance, 0, 2);
    ticks.pass(DEFAULT_MS - TICK_MS);
    assert_eq!(sets_sealed(&host), 2, "sealed again before ten minutes");
    ticks.pass(TICK_MS);
    assert_eq!(sets_sealed(&host), 3);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
