// SPDX-License-Identifier: AGPL-3.0-only

// ROUT-L RL-1c follow-up (#411 6444982862 L1; 0.12 wave 1 slice W1-9): `actingd suspended`'s
// report. L1: a run the report shows is read once, within the deadline: a deadline that passes
// while the run's rows are read leaves the run unread (`step` null, frames `unavailable` with
// `ledger_read_budget_exceeded`) and the report answers `ledger_read_incomplete`, instead of the
// read running on until its caller ends the process.
//
// Its two tests of the walk for the latest daemon start's `config.subsystems` fact (review 2 L1)
// are retired with that walk in 0.12.205: the start is read by the derived index, with the opening
// (`gate_rl1c_fix2`), and what a deadline leaves out is `gate_diag_s2`'s.
//
// The fixture is RL-1c fix 2's closed state root (`gate_rl1c_fix2::fixture`). Deadlines are judged
// by the fake read clock (`LedgerReadClock`), which passes after a fixed number of looks; no sleep,
// and the test reads no wall clock.
//
// Fix round 1 (review rd-1028/review-w1-9.md L1): the test sets deadlines over the whole of the
// run's read, found by search, not only at one count. Where in the run's read a deadline passes is
// told apart by the rows it had read, which only the ledger's own test counter sees: that is the
// ledger gate `gate_rl1c_follow` (`crates/ledger/src/global/tests/gate_rl1c_follow.rs`).

use super::gate_rl1c_fix2::{
    PAUSED_TASK, fewest_looks, fixture, ledger_says, looks_of_whole_report, report_at, warnings,
};
use serde_json::{Value, json};

/// The most look counts [`spread`] gives: each is one whole report.
const SAMPLES: u64 = 16;

/// Up to [`SAMPLES`] look counts spread evenly over `low..=high`, both ends included; every count
/// when there are no more.
pub(super) fn spread(low: u64, high: u64) -> Vec<u64> {
    let intervals = high.saturating_sub(low).min(SAMPLES - 1);
    if intervals == 0 {
        return vec![low];
    }
    (0..=intervals)
        .map(|step| low + (high - low) * step / intervals)
        .collect()
}

/// The paused pair of a report that lists it.
fn paused_pair(report: &Value) -> &Value {
    let pair = &report["suspended"][0];
    assert_eq!(pair["task_id"], json!(PAUSED_TASK), "{report:#}");
    pair
}

/// L1 (#411 6444982862; fix round 1): `listed` is the fewest looks at which the pairs' tables are
/// read whole, `read` the fewest at which the paused pair's run is read, so every look of the run's
/// own read comes after `listed` and by `read`, however many looks it takes. Deadlines spread over
/// that window, both ends included, each leave the run unread (`step` null, frames `unavailable`
/// with `ledger_read_budget_exceeded`), warn `ledger_read_incomplete` last and answer the rest
/// (`through_sequence`, the daemon start, the pair itself). A deadline that never passes reads the
/// run.
#[test]
fn rl1c_follow_l1_a_deadline_passing_in_a_runs_read_leaves_the_run_unread() {
    let root = fixture(true);
    let (head, started, _) = ledger_says(&root);
    let looks = looks_of_whole_report(&root);
    let listed = fewest_looks(&root, looks, |report| report["suspended"].is_array());
    let read = fewest_looks(&root, looks, |report| {
        !report["suspended"][0]["step"].is_null()
    });
    assert!(
        read > listed,
        "the run's read takes looks: the pairs by {listed}, the run by {read}"
    );
    for ahead in spread(listed, read - 1) {
        let report = report_at(&root, ahead);
        assert_eq!(
            report["through_sequence"],
            json!(head),
            "{ahead} looks: {report:#}"
        );
        assert_eq!(
            report["daemon_started_at_unix_ms"],
            json!(started),
            "{ahead} looks: {report:#}"
        );
        let pair = paused_pair(&report);
        assert_eq!(pair["step"], Value::Null, "{ahead} looks: {report:#}");
        let comparison = &pair["frames"]["comparison"];
        assert_eq!(
            comparison["status"],
            json!("unavailable"),
            "{ahead} looks: {report:#}"
        );
        assert_eq!(
            comparison["outcome"]["code"],
            json!("ledger_read_budget_exceeded"),
            "{ahead} looks: {report:#}"
        );
        assert_eq!(
            warnings(&report).last().map(String::as_str),
            Some("ledger_read_incomplete"),
            "{ahead} looks: {report:#}"
        );
    }

    let whole = report_at(&root, u64::MAX);
    assert!(
        !paused_pair(&whole)["step"].is_null(),
        "the run read has a step: {whole:#}"
    );
    assert!(
        !warnings(&whole).contains(&"ledger_read_incomplete".to_owned()),
        "{whole:#}"
    );
}
