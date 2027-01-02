// SPDX-License-Identifier: AGPL-3.0-only

// ROUT-L RL-1c follow-up (#411 6444982862 L1; 0.12 wave 1 slice W1-9, fix round 1, review
// rd-1028/review-w1-9.md L1): the read of one run a report shows, under a deadline, stops wherever
// the deadline passes, in the middle of its pages included, and nothing of that run is kept: a run
// is read whole or not at all. Since 0.12.205 that read is `LedgerReportReader::linked_records`, by
// the run's link index (until then a range read of every row between the run's dispatch and its
// settlement, `GlobalLedger::open_range_within`): it reads no record of another run.
//
// The deadline is the fake read clock's (`LedgerReadClock`): it passes after a number of looks.
// The test tries every number below the looks of the whole read, so it does not depend on how
// many looks a row takes; the read counter (`LedgerReadCounter`) tells which event rows each
// stopped read had read, and so where its deadline passed. No sleep, no wall clock.

use super::missing_material::formal_root;
use super::*;
use crate::global::{DEFAULT_REPORT_CHECK_VM_STEPS, LedgerReportLink, LedgerReportReader};
use crate::{LedgerReadClock, LedgerReadCounter};
use std::collections::BTreeSet;

/// The records of each of the two runs, which the ledger holds in turn: several of the tests'
/// pages of a run's read.
const RUN_RECORDS: usize = 10;

#[test]
fn rl1c_follow_l1_a_runs_read_its_deadline_stops_anywhere_keeps_none_of_the_run() {
    let root = tempfile::tempdir().expect("root");
    let (database, ledger) = formal_root(root.path());
    let (shown, other) = (run_id(), run_id());
    let mut of_shown = BTreeSet::new();
    for index in 0..RUN_RECORDS {
        for run in [shown, other] {
            let record = ledger
                .append(event_with_links(
                    &format!("run-record-{index}"),
                    EventLinksDraft::default().with_run_id(run),
                    AuditInput::new(),
                ))
                .expect("history");
            if run == shown {
                of_shown.insert(record.sequence());
            }
        }
    }
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    let clock = LedgerReadClock::arm(u64::MAX);
    let reader = LedgerReportReader::open(
        database,
        &[],
        clock.deadline(),
        DEFAULT_REPORT_CHECK_VM_STEPS,
    )
    .expect("the opening")
    .expect("a deadline that never passes");
    drop(clock);
    let shown = LedgerReportLink::Run(*shown.transport());
    // The run's records under a deadline that passes after `ahead` looks, the looks taken, and the
    // event rows read.
    let attempt = |ahead: u64| {
        let clock = LedgerReadClock::arm(ahead);
        let counter = LedgerReadCounter::start();
        let records = reader
            .linked_records(shown, &[EventType::CommandReceived], (0, head))
            .expect("a read its deadline stops is no error");
        let read = counter.sequences_read().events;
        let looks = clock.looks();
        drop(counter);
        drop(clock);
        (records, looks, read)
    };

    let (whole, looks, read) = attempt(u64::MAX);
    assert_eq!(
        whole
            .expect("the whole read")
            .iter()
            .map(PersistedEvent::sequence)
            .collect::<BTreeSet<_>>(),
        of_shown
    );
    assert_eq!(read, of_shown, "no record of the other run is read");

    let mut inside = 0_u64;
    for ahead in 0..looks {
        let (records, _, read) = attempt(ahead);
        assert!(
            records.is_none(),
            "a deadline at {ahead} of {looks} looks: {records:?}"
        );
        if !read.is_empty() && read.len() < of_shown.len() {
            inside += 1;
        }
    }
    assert!(
        inside > 0,
        "no deadline passed between the run's first record and its last ({looks} looks)"
    );
}
