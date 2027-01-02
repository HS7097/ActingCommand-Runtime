// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R9a (`contracts/ledger-observer.md` §11.12; `runtime-client` 58), the wire:
// - c1: what is said of a run keeps its members and its words, in the three states and both classes,
//   with and without the code of a row that did not read; one that says nothing, or a class twice, is
//   refused, and so are an unknown member and an unknown word;
// - c2: `ReclaimedRuns` and its answer go there and back, the request takes 1 to 100 runs, each once,
//   and an answer about another run, or a run twice, is none;
// - c3: a `QueryRuns` request without `with_reclaimed` is the one of before, and one with it names it.

use super::*;
use crate::{
    IdentifierIssuer, QueryRunsRequest, RuntimeOperation, RuntimeOperationKind, RuntimeResult,
    ui_allows,
};
use serde_json::{Value, json};

fn runs(count: usize) -> Vec<RunId> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    (0..count)
        .map(|_| *ids.mint_run_id().expect("run").transport())
        .collect()
}

fn said(class: ReclaimedClass, state: ReclaimState) -> ReclaimedRecords {
    ReclaimedRecords {
        class,
        state,
        records: 12,
        at_unix_ms: 1_700_000_000_000,
    }
}

fn code(spelling: &str) -> CodeStr {
    serde_json::from_value(json!(spelling)).expect("a code's text")
}

#[test]
fn r9a_c1_what_is_said_of_a_run_keeps_its_members_and_its_words() {
    // `records` counts what is gone, so a class that was only chosen has 0 and is said all the same.
    for (state, word, records) in [
        (ReclaimState::Marked, "marked", 0),
        (ReclaimState::Done, "done", 12),
        (ReclaimState::Partial, "partial", 5),
    ] {
        let reclaimed = RunReclaimed {
            classes: vec![
                ReclaimedRecords {
                    records,
                    ..said(ReclaimedClass::Steps, state)
                },
                said(ReclaimedClass::Observations, ReclaimState::Done),
            ],
            unread_code: None,
        };
        assert!(reclaimed.is_well_formed());
        let written = serde_json::to_value(&reclaimed).expect("its JSON");
        assert_eq!(
            written,
            json!({"classes": [
                {"class": "steps", "state": word, "records": records, "at_unix_ms": 1_700_000_000_000_u64},
                {"class": "observations", "state": "done", "records": 12, "at_unix_ms": 1_700_000_000_000_u64},
            ]})
        );
        assert_eq!(
            serde_json::from_value::<RunReclaimed>(written).expect("it reads back"),
            reclaimed
        );
    }

    // A row that did not read: its code, alone or beside the class that did.
    let unread = RunReclaimed::unread(code("ledger_reclaimed_run_unreadable"));
    assert!(unread.is_well_formed());
    assert_eq!(
        serde_json::to_value(&unread).expect("its JSON"),
        json!({"classes": [], "unread_code": "ledger_reclaimed_run_unreadable"})
    );
    let beside = RunReclaimed {
        classes: vec![said(ReclaimedClass::Observations, ReclaimState::Done)],
        ..unread
    };
    assert!(beside.is_well_formed());

    let twice = said(ReclaimedClass::Steps, ReclaimState::Done);
    for classes in [Vec::new(), vec![twice, twice]] {
        let refused = RunReclaimed {
            classes,
            unread_code: None,
        };
        assert!(!refused.is_well_formed(), "{refused:?}");
    }
    let known = serde_json::to_value(&beside).expect("its JSON");
    for (path, value) in [
        ("/more", json!(1)),
        ("/classes/0/more", json!(1)),
        ("/classes/0/class", json!("summary")),
        ("/classes/0/state", json!("lost")),
    ] {
        let mut changed = known.clone();
        let (at, member) = path.rsplit_once('/').expect("a path");
        changed
            .pointer_mut(at)
            .and_then(Value::as_object_mut)
            .expect("an object")
            .insert(member.to_owned(), value);
        assert!(
            serde_json::from_value::<RunReclaimed>(changed).is_err(),
            "{path}"
        );
    }
}

#[test]
fn r9a_c2_the_request_and_its_answer_go_there_and_back() {
    let asked = runs(2);
    let request = RuntimeOperation::ReclaimedRuns {
        runs: asked.clone(),
    };
    assert!(request.validate().is_ok());
    let written = serde_json::to_value(&request).expect("the request's JSON");
    assert_eq!(
        written,
        json!({"operation": "reclaimed_runs", "runs": [asked[0], asked[1]]})
    );
    assert_eq!(
        serde_json::from_value::<RuntimeOperation>(written).expect("the request reads"),
        request
    );
    assert_eq!(request.kind(), RuntimeOperationKind::ReclaimedRuns);
    assert!(ui_allows(RuntimeOperationKind::ReclaimedRuns));
    assert_eq!(
        RuntimeOperationKind::ReclaimedRuns
            .success_code()
            .map(|code| code.as_str()),
        Some("request_reclaimed_runs_completed")
    );

    assert!(
        RuntimeOperation::ReclaimedRuns {
            runs: runs(MAX_RECLAIMED_RUNS)
        }
        .validate()
        .is_ok()
    );
    for (what, runs) in [
        ("none", Vec::new()),
        ("one too many", runs(MAX_RECLAIMED_RUNS + 1)),
        ("one twice", vec![asked[0], asked[1], asked[0]]),
    ] {
        let refused = RuntimeOperation::ReclaimedRuns { runs }
            .validate()
            .expect_err(what);
        assert_eq!(refused.code().as_str(), "invalid_arguments", "{what}");
    }

    let of = |run_id: RunId| ReclaimedRun {
        run_id,
        reclaimed: RunReclaimed {
            classes: vec![said(ReclaimedClass::Steps, ReclaimState::Done)],
            unread_code: None,
        },
    };
    let view = ReclaimedRunsView {
        runs: vec![of(asked[1])],
    };
    let answer = RuntimeResult::ReclaimedRunsRead { view: view.clone() };
    let written = serde_json::to_value(&answer).expect("the answer's JSON");
    assert_eq!(written["view"]["runs"][0]["run_id"], json!(asked[1]));
    assert_eq!(
        written["view"]["runs"][0]["reclaimed"]["classes"][0]["class"],
        json!("steps")
    );
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(written).expect("the answer reads"),
        answer
    );
    assert!(view.answers(&asked), "of a run asked about");
    assert!(ReclaimedRunsView::default().answers(&asked), "of none");
    assert!(!view.answers(&asked[..1]), "of a run not asked about");
    let twice = ReclaimedRunsView {
        runs: vec![of(asked[0]), of(asked[0])],
    };
    assert!(!twice.answers(&asked), "of a run twice");
}

#[test]
fn r9a_c3_a_question_that_does_not_ask_has_no_member_more() {
    let least = json!({"since_unix_ms": 1, "limit": 1});
    let mut request: QueryRunsRequest =
        serde_json::from_value(least.clone()).expect("the request of before");
    assert!(!request.with_reclaimed);
    assert_eq!(
        serde_json::to_value(&request).expect("its JSON"),
        least,
        "the request of before, byte for byte"
    );
    request.with_reclaimed = true;
    assert_eq!(
        serde_json::to_value(&request).expect("its JSON"),
        json!({"since_unix_ms": 1, "limit": 1, "with_reclaimed": true})
    );
}
