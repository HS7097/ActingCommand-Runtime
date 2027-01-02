// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R9a (`contracts/ledger-observer.md` §11.12): what the ledger says of the reclaiming of a
// run's records, read by the run (`GlobalLedger::reclaimed_runs`, and the same of the state root without
// its writer, `GlobalLedger::reclaimed_runs_offline`) and beside the rows of a `QueryRuns` page that asks
// for it.
// - (a) a run is answered with each class the ledger has a row of, `steps` first, in the three states,
//   with its time and the count of what is gone of it: 0 of a class that was only marked, and what the
//   earlier rounds took of one that is marked again; a run without a row is answered as nothing
//   reclaimed, in the same page; a page that does not ask has the same rows without the member;
// - (b) a row no build writes (a word, a count below 0) is the code `ledger_reclaimed_run_unreadable` of
//   its run alone, beside the class that reads; a table that cannot be read at all is its failure's code
//   in every run asked about; the page is answered with all its rows every time;
// - (c) a ledger of format 2, which has no such table, is not read for it: the reads say nothing, and a
//   page that asks is the page that does not; nor is a folder without a database;
// - (d) the one statement seeks the table's key.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep. Reclaimed records are made with R2's
// helper, the rows of the runs by hand: no production code writes one yet.

use super::gate_468_s1::{connection, doctor, formal_root};
use super::gate_468_s4a::{MAIN, Records, SINCE, request, whole_page};
use super::reclaimed_runs::OF_RUN;
use super::*;
use crate::global::{GlobalLedger, ReclaimForTest, reclaim_for_test};
use ReclaimState::{Done, Marked, Partial};
use ReclaimedClass::{Observations, Steps};
use actingcommand_contract::{
    IdentifierIssuer, QueryRunsPage, QueryRunsRequest, ReclaimState, ReclaimedClass,
    ReclaimedRecords, ReclaimedRun, RunReclaimed, TaskOutcome,
};
use tempfile::TempDir;

/// When the rows were written: the first row's time, each later one a millisecond after it.
const AT: u64 = SINCE + 50_000;

/// A formal root with `RUNS` whole runs in the window, its writer open.
struct Root {
    database: Arc<RuntimeDatabase>,
    ledger: GlobalLedger,
    /// The runs, the oldest first, each with the sequence of its start, the record a test takes out.
    runs: Vec<(RunId, u64)>,
    directory: TempDir,
}

const RUNS: usize = 5;

impl Root {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("state root");
        let (database, ledger) = formal_root(directory.path());
        let runs = {
            let records = Records::new(&ledger, SINCE);
            let instance = records.instance();
            (0..RUNS)
                .map(|_| {
                    let run = records.run(instance);
                    records.by_hand(records.tick(), &run);
                    records.admitted(records.tick(), &run, MAIN);
                    let started = records.started(records.tick(), &run);
                    records.ended(records.tick(), &run, TaskOutcome::Success);
                    (run.identity.run_id, started.sequence())
                })
                .collect()
        };
        Self {
            database,
            ledger,
            runs,
            directory,
        }
    }

    /// One of format 3, in which the starts of the runs at `gone` were reclaimed.
    fn with_reclaimed(gone: &[usize]) -> Self {
        let root = Self::new();
        let sequences = gone
            .iter()
            .map(|place| root.runs[*place].1)
            .collect::<Vec<_>>();
        reclaim_for_test(&root.database, &sequences, ReclaimForTest::Reclaimed)
            .expect("reclaim the starts");
        root
    }

    /// Writes a row of the run at `place`, as `words` and `records` say, at `at`.
    fn row(&self, place: usize, words: (&str, &str), records: i64, at: u64) {
        doctor(
            &self.database,
            &format!(
                "PRAGMA ignore_check_constraints=ON;
                 INSERT INTO ledger_reclaimed_runs (run_id,class,state,records,at_unix_ms) VALUES ('{}','{}','{}',{records},{});
                 PRAGMA ignore_check_constraints=OFF;",
                self.runs[place].0.text(),
                words.0,
                words.1,
                encode(at)
            ),
        );
    }

    /// What `read` says of each run, in the order of [`Self::runs`], read by the run.
    fn by_run(
        &self,
        read: impl FnOnce(&[RunId]) -> GlobalLedgerResult<Vec<ReclaimedRun>>,
    ) -> Vec<Option<RunReclaimed>> {
        let ids = self.runs.iter().map(|(run, _)| *run).collect::<Vec<_>>();
        let mut said = read(&ids)
            .expect("what was reclaimed of them")
            .into_iter()
            .peekable();
        let found = ids
            .iter()
            .map(|run| {
                said.next_if(|of: &ReclaimedRun| of.run_id == *run)
                    .map(|of| of.reclaimed)
            })
            .collect();
        assert!(
            said.next().is_none(),
            "only the runs asked about, in their order"
        );
        found
    }

    /// One page of every run, which asks for what was reclaimed or does not.
    fn page(&self, with_reclaimed: bool) -> QueryRunsPage {
        let head = self.ledger.latest_sequence().expect("head");
        let asked = QueryRunsRequest {
            with_reclaimed,
            ..request(100)
        };
        whole_page(&self.database, head, &asked)
    }

    /// What is said of each run, in the order of [`Self::runs`], beside its row of a page that asks;
    /// the page has every run, and is otherwise the page that does not ask.
    fn by_row(&self) -> Vec<Option<RunReclaimed>> {
        let mut page = self.page(true);
        let found = self
            .runs
            .iter()
            .map(|(run, _)| {
                page.rows
                    .iter()
                    .find(|row| row.status.run_id == Some(*run))
                    .expect("the run's row")
                    .reclaimed
                    .clone()
            })
            .collect();
        for row in &mut page.rows {
            row.reclaimed = None;
        }
        let without = self.page(false);
        assert_eq!(page, without, "the page that does not ask");
        let written = serde_json::to_string(&without).expect("its JSON");
        assert!(!written.contains("\"reclaimed\""), "{written}");
        found
    }

    /// Every read says `expected`, a run each.
    fn says(&self, expected: &[Option<RunReclaimed>], case: &str) {
        let online = self.by_run(|runs| self.ledger.reclaimed_runs(runs));
        assert_eq!(online, expected, "{case}, by the run");
        let root = self.directory.path();
        let offline = self.by_run(|runs| GlobalLedger::reclaimed_runs_offline(root, runs));
        assert_eq!(offline, expected, "{case}, by the run, without the writer");
        assert_eq!(self.by_row(), expected, "{case}, beside the rows");
    }

    fn close(self) {
        self.ledger.close().expect("close the writer");
    }
}

fn said(class: ReclaimedClass, state: ReclaimState, records: u64, at: u64) -> ReclaimedRecords {
    ReclaimedRecords {
        class,
        state,
        records,
        at_unix_ms: at,
    }
}

/// What reads as `classes`, whole.
fn whole(classes: Vec<ReclaimedRecords>) -> Option<RunReclaimed> {
    Some(RunReclaimed {
        classes,
        unread_code: None,
    })
}

/// What reads as `classes`, beside a row or a table that does not, because of `code`.
fn unread(classes: Vec<ReclaimedRecords>, code: LedgerCode) -> Option<RunReclaimed> {
    Some(RunReclaimed {
        classes,
        unread_code: Some(code.code().into()),
    })
}

#[test]
fn r9a_a_a_run_is_answered_with_what_was_reclaimed_of_it_and_the_others_without() {
    let root = Root::with_reclaimed(&[1, 2, 3]);
    root.says(&[None, None, None, None, None], "no run has a row");

    // Marked for the first time, none of it gone yet; and again, after a round that took 400.
    root.row(0, ("steps", "marked"), 0, AT);
    root.row(0, ("observations", "marked"), 400, AT + 5);
    root.row(1, ("steps", "done"), 1, AT + 1);
    root.row(2, ("observations", "partial"), 3, AT + 2);
    root.row(3, ("observations", "done"), 40, AT + 3);
    root.row(3, ("steps", "done"), 1, AT + 4);
    root.says(
        &[
            whole(vec![
                said(Steps, Marked, 0, AT),
                said(Observations, Marked, 400, AT + 5),
            ]),
            whole(vec![said(Steps, Done, 1, AT + 1)]),
            whole(vec![said(Observations, Partial, 3, AT + 2)]),
            whole(vec![
                said(Steps, Done, 1, AT + 4),
                said(Observations, Done, 40, AT + 3),
            ]),
            None,
        ],
        "the three states",
    );

    // A run the ledger has no record of.
    let unknown = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_run_id()
        .expect("run")
        .transport();
    assert_eq!(
        root.ledger
            .reclaimed_runs(&[unknown, root.runs[1].0])
            .expect("what was reclaimed of them")
            .iter()
            .map(|of| of.run_id)
            .collect::<Vec<_>>(),
        [root.runs[1].0]
    );
    root.close();
}

#[test]
fn r9a_b_a_row_that_does_not_read_is_said_of_its_run_and_fails_no_read() {
    let root = Root::with_reclaimed(&[]);
    root.row(0, ("steps", "done"), -1, AT);
    root.row(1, ("steps", "lost"), 5, AT);
    root.row(2, ("steps", "done"), 5, AT);
    root.row(2, ("observations", "done"), -5, AT);
    root.row(3, ("observations", "done"), 9, AT);
    let unreadable = LedgerCode::LedgerReclaimedRunUnreadable;
    root.says(
        &[
            unread(Vec::new(), unreadable),
            unread(Vec::new(), unreadable),
            unread(vec![said(Steps, Done, 5, AT)], unreadable),
            whole(vec![said(Observations, Done, 9, AT)]),
            None,
        ],
        "rows no build writes",
    );

    doctor(&root.database, "DROP TABLE ledger_reclaimed_runs");
    let failed = || unread(Vec::new(), LedgerCode::LedgerSqliteFailed);
    root.says(
        &[failed(), failed(), failed(), failed(), failed()],
        "no table to read",
    );
    root.close();
}

#[test]
fn r9a_c_a_ledger_of_format_2_is_not_read_for_what_it_does_not_have() {
    // Its table would be missing: a read of it is `ledger_sqlite_failed` in every run, as (b) shows.
    let root = Root::new();
    assert_eq!(
        format_version(&connection(&root.database)).expect("the format"),
        FORMAL_FORMAT_VERSION
    );
    root.says(&[None, None, None, None, None], "format 2");
    assert_eq!(
        serde_json::to_string(&root.page(true)).expect("the page that asks"),
        serde_json::to_string(&root.page(false)).expect("the page that does not"),
        "byte for byte"
    );
    let bare = tempfile::tempdir().expect("a folder without a database");
    assert!(
        GlobalLedger::reclaimed_runs_offline(bare.path(), &[root.runs[0].0])
            .expect("a folder without a database")
            .is_empty()
    );
    root.close();
}

#[test]
fn r9a_d_the_statement_seeks_the_tables_key() {
    let root = Root::with_reclaimed(&[]);
    let plan = {
        let connection = connection(&root.database);
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {OF_RUN}"))
            .expect("the statement's plan");
        statement
            .query_map(["run"], |step| step.get::<_, String>(3))
            .expect("the plan's steps")
            .collect::<Result<Vec<_>, _>>()
            .expect("read the plan")
    };
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert!(
        plan[0].starts_with("SEARCH ledger_reclaimed_runs") && plan[0].contains("(run_id=?)"),
        "{plan:?}"
    );
    root.close();
}
