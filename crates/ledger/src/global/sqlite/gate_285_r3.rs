// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R3 (`contracts/ledger-observer.md` §11.12): what a ledger that may be without some of
// its records tells a reader of the facts at an earlier position. Through the running writer's own
// calls, beside it:
// - (a) from which position on its facts can be told: nothing to say of a ledger of format 2; of one of
//   format 3 the position its state names, 0 while it names none; a state without its row is a failed
//   read, not fatal;
// - (b) on which side of a position a record lies: a stored one by its own sequence, in both formats; a
//   reclaimed one where only one side has reclaimed records, across segments too; where both have some
//   and where a row that cannot be trusted stands for one of them, as little as is known is said; where
//   neither has any the record was lost, a failed read, not fatal, with the code of that damage;
// - (c) the statement by which a start finds the publication that stands before the latest record of a
//   fact (§11.5 step 2) goes by the type index between its two bounds, without a sort.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep. In tests a segment is 64 records.

use super::gate_285_m1::append;
use super::gate_468_s1::{doctor, formal_root};
use super::plan_check::check_plan;
use super::tagged::LAST_BETWEEN;
use super::usage_tally::SEGMENT_RECORDS;
use super::*;
use crate::global::{
    GlobalLedger, LedgerRecordSide, ReclaimForTest, reclaim_facts_through_for_test,
    reclaim_for_test,
};
use LedgerRecordSide::{After, Through, Unknown};
use actingcommand_contract::IdentifierIssuer;

// The sequences below are chosen by hand from it.
const _: () = assert!(SEGMENT_RECORDS == 64);

/// The records of the fixture of (b): three whole segments and a part of the fourth.
const RECORDS: u64 = 200;

#[test]
fn r3_a_a_ledger_says_from_which_position_on_its_facts_can_be_told() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    append(&ledger, 4);
    let kept_from = || ledger.facts_kept_from().expect("the ledger's state");
    assert_eq!(kept_from(), None, "a ledger of format 2 has every record");

    reclaim_for_test(&database, &[2], ReclaimForTest::Reclaimed).expect("reclaim a record");
    assert_eq!(kept_from(), Some(0), "no fact was reclaimed");
    reclaim_facts_through_for_test(&database, 3).expect("name the position");
    assert_eq!(kept_from(), Some(3));

    doctor(&database, "DELETE FROM ledger_reclaim_state");
    let error = ledger
        .facts_kept_from()
        .expect_err("a state without its row tells nothing");
    assert_eq!(
        (error.code(), error.operation(), error.is_fatal()),
        ("invalid_sqlite_value", "ledger_point_read", false)
    );
    ledger.close().expect("close the writer");
}

#[test]
fn r3_b_a_record_lies_on_the_side_its_sequence_or_the_reclaimed_ones_tell() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    append(&ledger, RECORDS);
    let ids = ledger
        .query(EventQuery::default())
        .expect("every record")
        .iter()
        .map(|event| *event.event_id())
        .collect::<Vec<_>>();
    assert_eq!(ids.len() as u64, RECORDS);
    let side = |ledger: &GlobalLedger, sequence: u64, between: (u64, u64), position: u64| {
        ledger
            .record_side(&ids[sequence as usize - 1], between, position)
            .expect("the record's side")
    };

    for reclaimed in [&[][..], &[10, 150][..]] {
        if !reclaimed.is_empty() {
            reclaim_for_test(&database, reclaimed, ReclaimForTest::Reclaimed)
                .expect("reclaim two records");
        }
        for (position, lies) in [(19, After), (20, Through), (21, Through)] {
            assert_eq!(side(&ledger, 20, (5, 160), position), lies, "at {position}");
        }
    }

    for (sequence, between, position, lies) in [
        // Right before it, at it and after it.
        (10, (5, 15), 9, After),
        (10, (5, 15), 10, Through),
        (10, (5, 15), 14, Through),
        // Across segments, one without a reclaimed record among them.
        (150, (100, 160), 101, After),
        (150, (100, 160), 155, Through),
        // Reclaimed records on both sides.
        (10, (5, 160), 100, Unknown),
    ] {
        assert_eq!(
            side(&ledger, sequence, between, position),
            lies,
            "{sequence} between {between:?}, at {position}"
        );
    }

    // A record the ledger never had, where it says nothing was reclaimed.
    let made_up = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_event_id()
        .expect("event id")
        .transport();
    let lost = ledger
        .record_side(&made_up, (20, 30), 25)
        .expect_err("the record is neither there nor reclaimed");
    assert_eq!(
        (lost.code(), lost.operation(), lost.is_fatal()),
        ("sequence_discontinuity", "ledger_point_read", false)
    );

    // Nothing is known of the third segment: a record may be gone wherever it reaches.
    doctor(
        &database,
        "UPDATE ledger_reclaimed SET records=records+1 WHERE segment=2",
    );
    assert_eq!(side(&ledger, 150, (100, 160), 120), After);
    assert_eq!(side(&ledger, 150, (100, 160), 155), Unknown);
    ledger.close().expect("close the writer");
}

#[test]
fn r3_c_the_last_record_of_a_type_between_two_is_found_by_the_type_index() {
    let check = check_plan(LAST_BETWEEN);
    assert!(check.violations.is_empty(), "{check:?}");
    assert!(
        check.plan.iter().all(|step| step.starts_with("SEARCH ")),
        "{check:?}"
    );
}
