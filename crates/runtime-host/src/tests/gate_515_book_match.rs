// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515, since 0.12.205 (`contracts/resource-readings.md`, "Reconciliation", *A match*): a real
// reading that is what the instance's resource book expected is told too, one Info record
// `resource_book_matched` under its run, so that a match can be told from a reading compared with
// nothing. On the bench of `gate_522_book_b3`, direct runs of a package that reads `resource.neutral_a`
// and gains 5 of it a run, the key's pool not regenerating:
//
// - each match is one record, with the instance's switch `scheduling.resource_book.enabled` off (the
//   default) as on, and the record holds the instance, the key, that the reading was the one value that
//   could match (`match_exact`), the run that first booked on the row and the operation: no number of any
//   kind;
// - a drift is told as before and is no match, and a reading compared with nothing is neither.
//
// A reading that lies within the range of a key that regenerates is such a record too, `match_exact`
// false: `book_b3_e2` of that gate.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one.

use super::gate_522_book_b2::{
    KEY_A, event_text, policy_reading, succeeded, warnings_of, write_rows,
};
use super::gate_522_book_b3::{ReadBench, booked_forty, key_a_catalog_with};
use super::gate_522_book_b4b2::read_by_an_evaluation;
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{ResourceBookState, RuntimeLifecyclePhase, RuntimePayload};
use serde_json::{Value, json};

const MATCHED: &str = "resource_book_matched";

// A bench whose instance's switch is `on` or left as it is by default, off, with a reading of 100 of
// `resource.neutral_a` and a row in force on it on which two runs, `run-0` first, spent 30 each: 40
// booked.
fn bench(on: bool) -> ReadBench {
    let catalog = key_a_catalog_with(json!({"kind": "none"}));
    let bench = if on {
        ReadBench::configured(&catalog, true, read_by_an_evaluation)
    } else {
        ReadBench::new(&catalog)
    };
    let event = bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, booked_forty(&event_text(&event), POLICY_NOW_UNIX_MS))],
    );
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    bench
}

// The matches the ledger tells, those under the run of `correlation_id` when one is named: each an Info
// record under a run, and none of them a failure.
#[track_caller]
pub(super) fn matches(
    bench: &ReadBench,
    correlation_id: Option<actingcommand_contract::CorrelationId>,
) -> Vec<Outcome> {
    assert!(
        warnings_of(&bench.host, MATCHED).is_empty(),
        "a match is no failure"
    );
    bench
        .host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::RuntimeLifecycleObserved),
            correlation_id,
            ..EventQuery::default()
        })
        .expect("what the runtime observed")
        .iter()
        .filter_map(|event| {
            let EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) = event.payload()
            else {
                return None;
            };
            let RuntimeLifecyclePhase::DeviceStateObserved { outcome } = payload.phase() else {
                return None;
            };
            if outcome.code().as_str() != MATCHED {
                return None;
            }
            assert_eq!(event.severity(), EventSeverity::Info);
            assert!(event.links().run_id().is_some(), "under the run's links");
            Some(outcome)
        })
        .collect()
}

// Reading 40 where 40 is booked, and then 45 where the run's own gain made it 45: one record under each
// of the two runs, with the switch off and with it on. All a record holds is four words and that the match
// was exact, compared whole: neither reading, nor what was booked, nor how many runs or when, is in it
// under any name.
#[test]
fn book_match_e1_each_match_is_one_record_switched_off_or_on_and_holds_no_number() {
    for on in [false, true] {
        let bench = bench(on);
        let both = bench.package("both", true, true);
        let mut first_run = "run-0".to_owned();
        for (told, shows) in [(1, 40), (2, 45)] {
            let (receipt, correlation_id) = bench.run(&both, shows);
            assert!(succeeded(&receipt), "on {on}, {shows}: {receipt:?}");
            let matched = matches(&bench, Some(correlation_id));
            let [record] = matched.as_slice() else {
                panic!("on {on}, {shows}: one match under the run: {matched:?}");
            };
            assert_eq!(
                Value::Object(record.values().clone()),
                json!({
                    "alias": POLICY_INSTANCE_ALIAS,
                    "fact_key": KEY_A,
                    "first_run_id": first_run,
                    "match_exact": true,
                    "operation": "write_run_resource_book",
                }),
                "on {on}, {shows}"
            );
            assert!(record.causes().is_empty(), "on {on}, {shows}: {record:?}");
            assert_eq!(matches(&bench, None).len(), told, "on {on}, {shows}");
            // The run opened a row on its reading, which the next one is compared with.
            let row = bench.row();
            assert_eq!(row.state, ResourceBookState::InForce, "on {on}, {shows}");
            first_run = row.first_run.expect("the run that opened the row");
        }
        assert!(bench.drifts(None).is_empty(), "on {on}");
        assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
        assert!(bench.host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// Reading 52 where 40 is booked drifts as before, 12 above, and is no match. The row ended on that
// reading, so the next, 30, is compared with nothing and told neither way; it opens a row of 35 with the
// run's gain, and 35 read after it is the one match.
#[test]
fn book_match_e2_a_drift_is_told_as_before_and_what_is_not_compared_is_no_match() {
    let bench = bench(false);
    let both = bench.package("both", true, true);
    for (shows, drifted_by, matched) in [(52, Some(12), 0), (30, None, 0), (35, None, 1)] {
        let (receipt, correlation_id) = bench.run(&both, shows);
        assert!(succeeded(&receipt), "{shows}: {receipt:?}");
        assert_eq!(
            bench
                .drifts(Some(correlation_id))
                .iter()
                .map(|drift| drift.value("drift_by").and_then(Value::as_i64))
                .collect::<Vec<_>>(),
            drifted_by.map(Some).into_iter().collect::<Vec<_>>(),
            "{shows}"
        );
        assert_eq!(
            matches(&bench, Some(correlation_id)).len(),
            matched,
            "{shows}"
        );
    }
    assert_eq!(bench.drifts(None).len(), 1);
    assert_eq!(matches(&bench, None).len(), 1);
    assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
