// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, ledger holds (`contracts/ledger-store.md`, "Ledger holds"): where a time stands among
// the records and where a run's records lie.
// - (a) the halving alone: over times in order it ends at the last record no later than the time, in at
//   most one read for each halving of the ledger; over times that step back, neighbours' and a clock set
//   back, the span between two times, some records wider at both ends, holds every record of that time;
// - (b) the same on a formal root, whose answer is the halving's over the records' own times, by as few
//   reads, before the first record and after the last one too;
// - (c) a run's first and last record and its application, by the writer and by the frame cleaner's
//   query; a run the ledger has no record of has none;
// - (d) every statement of these reads passes the plan rule (`plan_check`) and finds its row by a key;
//   none of them walks the records or an index by time.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep.

use super::gate_468_s1::{AT_MS, PACKAGE, Records, formal_root};
use super::plan_check::check_plan;
use super::point_read::{LedgerRunSpan, STATEMENTS, halve_for_test};
use super::*;
use crate::global::Sha256SecretFingerprinter;
use actingcommand_contract::{
    AuditInput, CommandPayloadDraft, EventAction, EventActor, EventDraft, EventLinksDraft,
    EventOrigin, EventSeverity, EventSource, IdentifierIssuer, OriginModule,
};

/// The records of the fixture whose times step back.
const RECORDS: u64 = 240;
/// The record from which the fixture's clock is set back by twenty seconds.
const SET_BACK_AT: u64 = 100;
/// How many records more a span takes at each end here: more than the farthest two records of the
/// fixture lie out of order (the 97th is later than the 120th).
const MARGIN: u64 = 32;

/// The time of the record after `before` others: one a second, every fifth three and a half seconds
/// early, and all of them twenty seconds early from `SET_BACK_AT` on.
fn time_after(before: u64) -> u64 {
    let set_back = if before >= SET_BACK_AT { 20_000 } else { 0 };
    let early = if before % 5 == 4 { 3_500 } else { 0 };
    AT_MS + before * 1_000 - set_back - early
}

fn times() -> Vec<u64> {
    (0..RECORDS).map(time_after).collect()
}

/// Every record of `times` from `from` to `to` lies in the span `at` finds for them, `MARGIN` records
/// wider at both ends; the span's two ends.
fn assert_span_holds(times: &[u64], from: u64, to: u64, at: impl Fn(u64) -> u64) -> (u64, u64) {
    let first = (at(from - 1) + 1).saturating_sub(MARGIN).max(1);
    let last = at(to) + MARGIN;
    for (sequence, time) in (1_u64..).zip(times) {
        if (from..=to).contains(time) {
            assert!(
                (first..=last).contains(&sequence),
                "record {sequence} at {time} is of {from}..={to}, outside {first}..={last}"
            );
        }
    }
    (first, last)
}

/// [`assert_span_holds`] for spans of three lengths from every seventh record's time.
fn assert_spans_hold(times: &[u64], at: impl Fn(u64) -> u64) {
    for from in times.iter().step_by(7) {
        for length in [0_u64, 5_000, 40_000] {
            assert_span_holds(times, *from, from + length, &at);
        }
    }
}

#[test]
fn r6_a_the_halving_reads_few_records_and_its_span_holds_times_that_step_back() {
    // In order, two records a time: the last no later than it, at most seventeen reads among a hundred
    // thousand.
    let ordered = (0..100_000_u64)
        .map(|before| AT_MS + before / 2 * 1_000)
        .collect::<Vec<_>>();
    for before in [0_u64, 1, 2, 77, 49_999, 65_536, 99_998, 99_999] {
        let time = AT_MS + before / 2 * 1_000;
        let (sequence, read) = halve_for_test(&ordered, time);
        assert_eq!(sequence, before / 2 * 2 + 2, "at {time}");
        assert!(read <= 17, "{read} reads at {time}");
        // Between two times: still the last one before.
        assert_eq!(halve_for_test(&ordered, time + 999).0, sequence);
    }
    assert_eq!(halve_for_test(&ordered, AT_MS - 1).0, 0, "before them all");
    assert_eq!(halve_for_test(&ordered, u64::MAX).0, 100_000);
    assert_eq!(halve_for_test(&[], AT_MS), (0, 0), "an empty ledger");

    // Out of order: a place where the time is crossed, and the span holds them all without being the
    // whole ledger.
    let times = times();
    let at = |time| halve_for_test(&times, time).0;
    assert_spans_hold(&times, at);
    let (first, last) = assert_span_holds(&times, time_after(50), time_after(60), at);
    assert!(
        first > 1 && last < 120,
        "a span of eleven records is not the ledger: {first}..={last}"
    );
}

#[test]
fn r6_b_a_time_on_a_formal_root_is_found_by_as_few_reads_and_its_span_holds() {
    let dir = tempfile::tempdir().expect("state root");
    let (_database, ledger) = formal_root(dir.path());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let fingerprinter =
        Sha256SecretFingerprinter::new(b"gate-285-r6-fixture").expect("fingerprinter");
    for before in 0..RECORDS {
        let draft = EventDraft::new(
            ids.mint_event_id().expect("event"),
            time_after(before),
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new()).into(),
        )
        .sanitize(&fingerprinter)
        .expect("a sanitized record");
        let event = ledger.append(draft).expect("the record is committed");
        assert_eq!(event.sequence(), before + 1);
    }

    let times = times();
    let at = |time| {
        let found = ledger.sequence_at(time).expect("the time's place");
        assert_eq!(found.head_sequence, RECORDS);
        assert!(found.records_read <= 8, "{found:?}");
        assert_eq!(
            (found.sequence, found.records_read),
            halve_for_test(&times, time),
            "the halving over the records' own times, at {time}"
        );
        found.sequence
    };
    assert_spans_hold(&times, at);
    assert_eq!(at(AT_MS - 1), 0, "before the first record");
    assert_eq!(at(u64::MAX), RECORDS, "after the last record");
    ledger.close().expect("close the writer");
}

#[test]
fn r6_c_a_runs_first_and_last_record_and_its_application_are_found_by_its_run() {
    let dir = tempfile::tempdir().expect("state root");
    let (_database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instances = [records.instance(), records.instance()];
    let mut query = ledger
        .frame_query(Arc::new(|| false))
        .expect("the frame cleaner's query");
    for instance in instances {
        let run = records.whole_run(instance, PACKAGE);
        let (first, last) = (
            run.first().expect("a record"),
            run.last().expect("a record"),
        );
        let run_id = *first.links().run_id().expect("the run's id");
        let expected = Some(LedgerRunSpan {
            first_sequence: first.sequence(),
            last_sequence: last.sequence(),
            instance_id: Some(*instance.transport()),
        });
        assert!(first.sequence() < last.sequence());
        assert_eq!(ledger.run_span(run_id).expect("the run's span"), expected);
        assert_eq!(query.run_span(run_id).expect("the run's span"), expected);
    }
    let unknown = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_run_id()
        .expect("run")
        .transport();
    assert_eq!(ledger.run_span(unknown).expect("no span"), None);
    assert_eq!(query.run_span(unknown).expect("no span"), None);
    drop(query);
    ledger.close().expect("close the writer");
}

#[test]
fn r6_d_every_statement_of_the_point_reads_passes_the_plan_rule() {
    for sql in STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            check.plan.iter().all(|step| step.starts_with("SEARCH ")),
            "{sql}: {check:?}"
        );
        assert!(
            check.plan.iter().all(|step| !step.contains("_time")),
            "{sql}: {check:?}"
        );
    }
}
