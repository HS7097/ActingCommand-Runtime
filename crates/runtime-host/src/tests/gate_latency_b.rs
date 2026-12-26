// SPDX-License-Identifier: AGPL-3.0-only

// LATENCY-B: two answers a policy cycle, a read and an admission computed again each time although
// they cannot change are kept in memory. Given evaluation times, no clock read, no sleep.
// - k1: the outcome keys a catalog names of its tasks are read out of it once; under another
//   catalog, a rollback to the first included, they are that catalog's own.
// - s1: a clock-slot record the last cycle found or wrote is not asked about; one not found is asked
//   about at every cycle; after a restart both are asked about once more.
// - s2: a record written between two cycles is seen by the next one, although the last one asked
//   about it and was told there is none.
// The clock-slot scenarios run on the fixture instance of `gate_372k2` (activity window 06:00-23:30
// UTC, UTC clocks, a manual Runtime clock).

use super::gate_372k2::{SLOT_TASK, SlotRow, SlotTask, Slots, at, slot_sources, slot_task};
use super::*;
use crate::PolicyCycle;
use crate::policy_host::clock_slot::{SlotRecord, SlotValues, clock_slot_signal};

const PRODUCER: &str = "fixture.observe";
const RENAMED_PRODUCER: &str = "fixture.renamed";
const HEAD: &str = "fixture.head";
const FOLLOWER: &str = "fixture.follower";

/// Version `version` of the mapped catalog, whose follow-up reads the outcome key `outcome_key` of
/// the producer, which has the id `producer` here.
fn catalog_reading(version: u64, producer: &str, outcome_key: &str) -> CatalogSources {
    let mut sources = mapped_policy_sources_with_keys(version, &[outcome_key]);
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
    ] {
        source.bytes = String::from_utf8(source.bytes.clone())
            .expect("fixture UTF-8")
            .replace(&format!("\"{PRODUCER}\""), &format!("\"{producer}\""))
            .into_bytes();
    }
    sources
}

/// The one (task, outcome key) a catalog of [`catalog_reading`] names.
fn named(producer: &str, outcome_key: &str) -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::from([(
        producer.to_owned(),
        BTreeSet::from([outcome_key.to_owned()]),
    )])
}

#[test]
fn latency_b_k1_a_catalogs_outcome_keys_are_read_out_once_and_another_catalogs_are_its_own() {
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    let read = |case: &str| {
        host.policy_outcome_key_snapshot_for_test()
            .unwrap_or_else(|error| panic!("{case}: {error}"))
    };
    let walks = || {
        host.policy_outcome_key_walks_for_test()
            .expect("the walks so far")
    };

    // One catalog: the second answer is the first, and only one of them walked the catalog.
    let first = host
        .activate_policy_catalog(&catalog_reading(1, PRODUCER, "key-a"))
        .expect("activate the first catalog");
    let once = read("the first read");
    assert_eq!(once.generation.as_ref(), Some(&first));
    assert_eq!(*once.keys, named(PRODUCER, "key-a"));
    assert_eq!(walks(), 1);
    assert_eq!(read("the second read"), once);
    assert_eq!(walks(), 1, "the second read walks no catalog");

    // Another catalog: the new task's key is there and the task that went is gone.
    let second = host
        .activate_policy_catalog(&catalog_reading(2, RENAMED_PRODUCER, "key-b"))
        .expect("activate the second catalog");
    for case in ["the first read of it", "the second read of it"] {
        let other = read(case);
        assert_eq!(other.generation.as_ref(), Some(&second), "{case}");
        assert_eq!(*other.keys, named(RENAMED_PRODUCER, "key-b"), "{case}");
        assert_eq!(walks(), 2, "{case}");
    }

    // Back to the first: its own keys again.
    host.rollback_policy_catalog(first.catalog_hash())
        .expect("roll back to the first catalog");
    assert_eq!(read("after the rollback"), once);
    assert_eq!(walks(), 3);
    host.close().expect("close the runtime");
}

/// The cycle's reads of the planning-signal store by the clock slots' preview.
fn store_reads(cycle: &PolicyCycle) -> u64 {
    cycle
        .measurement
        .expect("an evaluated cycle carries its measurement")
        .clock_slots
        .store_reads
}

/// The (kind, task, occurrence) of each record.
fn records(rows: &[SlotRow]) -> Vec<(&str, &str, Option<u64>)> {
    rows.iter()
        .map(|row| {
            (
                row.kind.as_str(),
                row.task_id.as_str(),
                row.time("occurrence_unix_ms"),
            )
        })
        .collect()
}

#[test]
fn latency_b_s1_only_the_records_not_found_are_asked_about_again_until_a_restart() {
    // `daily [06:00, 19:00]` with one run a day: the 06:05 run spends the budget, so 19:00 is
    // refused, and the next morning's 06:00 absorbs it.
    let mut slots = Slots::start_without_no_progress_guard(
        &slot_sources(1, &[slot_task(&[360, 1140], 1)], None),
        at(0, 6, 0),
    );
    slots.dispatch(at(0, 6, 5), SLOT_TASK);
    slots.new_rows();

    // 19:00: no refused record of it is found, so one is written; the next cycle does not ask.
    let cycle = slots.evaluate(at(0, 19, 0));
    assert_eq!(store_reads(&cycle), 1, "the refused record's id");
    assert_eq!(
        records(&slots.new_rows()),
        [("refused", SLOT_TASK, Some(at(0, 19, 0)))]
    );
    let cycle = slots.evaluate(at(0, 19, 1));
    assert_eq!(store_reads(&cycle), 0, "the record the last cycle wrote");

    // The next morning 19:00 is superseded: that it has no superseded record is asked at every
    // cycle; that it has the refused one, which is why none is written, at none.
    for unix_ms in [at(1, 6, 1), at(1, 6, 2)] {
        let cycle = slots.evaluate(unix_ms);
        assert_eq!(
            store_reads(&cycle),
            1,
            "only the superseded record's id at {unix_ms}"
        );
    }

    // A restart knows neither: both are asked about, then the one not found alone.
    let mut slots = slots.restart(at(1, 6, 3));
    let cycle = slots.evaluate(at(1, 6, 3));
    assert_eq!(store_reads(&cycle), 2, "both ids after a restart");
    let cycle = slots.evaluate(at(1, 6, 4));
    assert_eq!(store_reads(&cycle), 1, "the superseded record's id again");
    assert!(
        slots.new_rows().is_empty(),
        "the refused occurrence has its trace: nothing more is written"
    );
    slots.close();
}

#[test]
fn latency_b_s2_a_record_written_between_two_cycles_is_seen_by_the_next() {
    for written_between in [true, false] {
        let case = format!("written_between={written_between}");
        // A follower of a daily head, with a reset of every `task.` fact at 06:29.
        let head = SlotTask {
            id: HEAD,
            priority: 200,
            ..slot_task(&[390], 1)
        };
        let follower = SlotTask {
            id: FOLLOWER,
            trigger: serde_json::json!({
                "kind": "all",
                "predicates": [
                    slot_task(&[390, 480], 1).trigger,
                    {"kind": "dependency_completed", "task_id": HEAD, "terminal_states": ["succeeded"]}
                ]
            }),
            ..slot_task(&[390, 480], 1)
        };
        let mut slots = Slots::start_without_no_progress_guard(
            &slot_sources(1, &[head, follower], Some(389)),
            at(0, 6, 0),
        );
        slots.dispatch(at(0, 6, 31), HEAD);
        slots.dispatch(at(0, 8, 1), FOLLOWER);
        slots.new_rows();

        // Day 1, the head not run yet: the follower's 06:30 is superseded by its 08:00, but the
        // follower is not live, so nothing is written and every cycle asks for the four records
        // that would be its trace.
        for unix_ms in [at(1, 8, 1), at(1, 8, 2)] {
            let cycle = slots.evaluate(unix_ms);
            assert_eq!(store_reads(&cycle), 4, "{case}: asked at {unix_ms}");
        }
        assert!(slots.new_rows().is_empty(), "{case}: not live, not written");

        if written_between {
            let lost = SlotValues {
                occurrence_unix_ms: at(1, 6, 30),
                next_occurrence_unix_ms: Some(at(1, 8, 0)),
                ..SlotValues::default()
            };
            slots
                .host
                .record_policy_planning_signal(clock_slot_signal(
                    SlotRecord::Superseded,
                    FOLLOWER,
                    POLICY_INSTANCE_ALIAS,
                    &lost,
                    at(1, 8, 2),
                ))
                .expect("write the superseded record between two cycles");
            assert_eq!(slots.new_rows().len(), 1, "{case}");
        }

        // The head runs, so the follower is live from the next cycle on: its lost occurrence is
        // written then, unless it was written between.
        slots.dispatch(at(1, 8, 3), HEAD);
        let cycle = slots.evaluate(at(1, 8, 4));
        let rows = slots.new_rows();
        if written_between {
            assert!(
                rows.is_empty(),
                "{case}: seen, not written again: {rows:#?}"
            );
            assert_eq!(store_reads(&cycle), 0, "{case}");
        } else {
            assert_eq!(
                records(&rows),
                [("superseded", FOLLOWER, Some(at(1, 6, 30)))],
                "{case}"
            );
            assert_eq!(store_reads(&cycle), 4, "{case}");
        }
        let cycle = slots.evaluate(at(1, 8, 5));
        assert_eq!(store_reads(&cycle), 0, "{case}: written, not asked about");
        assert!(slots.new_rows().is_empty(), "{case}: written once");
        slots.close();
    }
}
