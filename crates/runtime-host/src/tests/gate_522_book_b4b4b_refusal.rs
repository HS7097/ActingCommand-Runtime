// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-4b (`contracts/instance-fact-store.md`, "Projection into the evaluation", *Marked
// rows*), on the two-instance bench of `gate_522_book_b4a3`: that a row stands for the runs before it is
// part of what its instance's intents were judged by.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one.

use super::*;
use crate::resource_booking::{BookedRun, Compared, ComparedRow, RunProof};
use actingcommand_runtime_config::scheduling::RESOURCE_BOOK_SPENDING;

// Notes beside the books of `alias` that a reading of a run was compared with the row of `run-1`.
fn compared(bench: &Bench, alias: &str, found: Compared) {
    let row = ComparedRow {
        first_run: Some("run-1".to_owned()),
        found,
    };
    let proof = RunProof {
        compared: vec![(KEY_A.to_owned(), row)],
        ..RunProof::default()
    };
    bench
        .host
        .note_book_proof_for_test(alias, "reader", &proof)
        .expect("the proofs");
}

// Notes beside the books of `alias` that `run-1` opened the key's row and booked 30 on it, by the catalog in
// force, and that a reading matched it.
fn proved(bench: &Bench, alias: &str) {
    let catalog = bench
        .host
        .active_policy_catalog()
        .expect("the catalog in force")
        .map(|generation| generation.catalog_hash().to_owned());
    let booked = BookedRun {
        first_run: Some("run-1".to_owned()),
        run: "run-1".to_owned(),
        opened: true,
        after_head: false,
        read_back: false,
        least: Some(30),
        max_runs: Some(8),
    };
    let proof = RunProof {
        booked: vec![(KEY_A.to_owned(), booked)],
        catalog_hash: catalog,
        ..RunProof::default()
    };
    bench
        .host
        .note_book_proof_for_test(alias, "package", &proof)
        .expect("the proofs");
    compared(
        bench,
        alias,
        Compared::Matched {
            width: 0,
            own: None,
        },
    );
}

// The run the key's row of `alias` is marked by now, if it is.
fn marked(bench: &Bench, alias: &str) -> Option<String> {
    bench
        .host
        .given_book_for_test(alias)
        .expect("what is given of the book")
        .rows
        .get(KEY_A)
        .and_then(|(_, covering)| covering.clone())
}

// Both instances' intents are judged in one evaluation, each by a row that is marked. Then a drift takes
// back what was proved of A's: the stored row and the key's record are as they were, only the mark is gone.
// A's intent is refused `policy_facts_stale`; B's is admitted. Evaluated again, A's is admitted.
#[test]
fn book_b4b4b_e6_trust_taken_back_before_the_admission_refuses_that_instance_alone() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A, B]);
    let at = bench.advance(1_000);
    for alias in [A, B] {
        let event = bench.read(alias, KEY_A, 100);
        let row = in_force(&event, 100, at, 0, 30, 1, ("run-1", "run-1"), at);
        bench.book(alias, KEY_A, &row);
        proved(&bench, alias);
        assert_eq!(marked(&bench, alias), None, "{alias}: the switch off");
    }
    let changes = bench.ids.map(|id| ConfigSettingChange {
        key: actingcommand_runtime_config::instance_key(
            &crate::failure_identity::identifier_text(&id),
            RESOURCE_BOOK_SPENDING,
        ),
        value: Some(json!(true)),
    });
    bench.send(RuntimeOperation::ConfigureSettings {
        expected_version: None,
        changes: changes.to_vec(),
    });
    for alias in [A, B] {
        let by = marked(&bench, alias);
        assert_eq!(by.as_deref(), Some("run-1"), "{alias}");
    }

    let evaluation = bench.evaluate();
    let [of_a, of_b] = [TASK_A, TASK_B].map(|task_id| intent_of(&evaluation, task_id));
    let before = (bench.row(A, KEY_A), bench.record(KEY_A));
    compared(&bench, A, Compared::Drifted);
    assert_eq!((bench.row(A, KEY_A), bench.record(KEY_A)), before);
    assert_eq!(marked(&bench, A), None);
    assert_eq!(marked(&bench, B).as_deref(), Some("run-1"));
    assert_eq!(
        bench
            .admit(&of_a)
            .expect_err("A's row stands for nothing since the evaluation")
            .code(),
        "policy_facts_stale"
    );
    assert!(matches!(
        bench.admit(&of_b).expect("B's admission"),
        PolicyDispatchAdmission::Granted { .. }
    ));
    let again = intent_of(&bench.evaluate(), TASK_A);
    assert!(matches!(
        bench.admit(&again).expect("A's admission"),
        PolicyDispatchAdmission::Granted { .. }
    ));
    bench.close();
}
