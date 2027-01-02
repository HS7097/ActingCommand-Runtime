// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, ledger holds (`contracts/ledger-store.md`, "Ledger holds"), the contract:
// - c1: `covers` and `touches_run`, each combination a row of a table; and which lists keep all that
//   another one keeps;
// - c2: a hold and its row of the fact say each other; a row that does not read whole holds as far as
//   it reads, what is missing counting as covered, never stops the others and is counted;
// - c3: the two requests and their answers on the wire, what the requests' validation refuses, and the
//   exported file.

use super::*;
use crate::{IdentifierIssuer, RuntimeOperation, RuntimeOperationKind, ui_allows};
use serde_json::json;

/// The range of the tables: records 100 to 200, from 5 000 to 9 000.
const FROM_SEQUENCE: u64 = 100;
const TO_SEQUENCE: u64 = 200;
const FROM_MS: u64 = 5_000;
const TO_MS: u64 = 9_000;

struct Ids {
    ours: InstanceId,
    other: InstanceId,
    run: RunId,
    other_run: RunId,
}

fn ids() -> Ids {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let instance = || *ids.mint_instance_id().expect("instance").transport();
    let run = || *ids.mint_run_id().expect("run").transport();
    Ids {
        ours: instance(),
        other: instance(),
        run: run(),
        other_run: run(),
    }
}

fn range(instance_id: Option<InstanceId>) -> LedgerHeld {
    LedgerHeld::Range {
        instance_id,
        from_sequence: FROM_SEQUENCE,
        to_sequence: TO_SEQUENCE,
        from_unix_ms: FROM_MS,
        to_unix_ms: TO_MS,
    }
}

fn hold(name: &str, held: LedgerHeld) -> LedgerHold {
    LedgerHold {
        name: name.to_owned(),
        held,
        reason: LedgerHoldReason::new("the evening it stopped twice").expect("a reason"),
        marked_by: "Lab-CLI".to_owned(),
        marked_at_unix_ms: 10_000,
    }
}

/// One row: what is held, what is asked about (its sequence, its time, its application, its run), and
/// whether it is covered.
type Case<'a> = (
    &'a str,
    &'a LedgerHeld,
    (Option<u64>, Option<u64>),
    (Option<&'a InstanceId>, Option<&'a RunId>),
    bool,
);

#[test]
fn hold_c1_what_a_hold_covers_case_by_case() {
    let ids = ids();
    let run = LedgerHeld::Run { run_id: ids.run };
    let ours = range(Some(ids.ours));
    let all = range(None);
    let nowhere = (Some(1), Some(1));
    let cases: [Case<'_>; 18] = [
        // A run keeps what is of it, wherever it lies, and nothing else.
        ("its run", &run, nowhere, (None, Some(&ids.run)), true),
        (
            "another run",
            &run,
            nowhere,
            (None, Some(&ids.other_run)),
            false,
        ),
        (
            "of no run",
            &run,
            (None, None),
            (Some(&ids.ours), None),
            false,
        ),
        // A range of every application: by the sequence or by the time, one being enough.
        (
            "the sequence in it",
            &all,
            (Some(150), None),
            (None, None),
            true,
        ),
        (
            "the time in it",
            &all,
            (None, Some(7_000)),
            (None, None),
            true,
        ),
        (
            "the sequence in it, the time not",
            &all,
            (Some(150), Some(1)),
            (Some(&ids.other), Some(&ids.run)),
            true,
        ),
        (
            "the time in it, the sequence not",
            &all,
            (Some(1), Some(7_000)),
            (Some(&ids.other), None),
            true,
        ),
        ("neither in it", &all, nowhere, (None, None), false),
        (
            "both past it",
            &all,
            (Some(201), Some(9_001)),
            (None, None),
            false,
        ),
        // Both of its ends are in it.
        (
            "its first sequence",
            &all,
            (Some(100), None),
            (None, None),
            true,
        ),
        (
            "its last sequence",
            &all,
            (Some(200), None),
            (None, None),
            true,
        ),
        (
            "its first time",
            &all,
            (None, Some(5_000)),
            (None, None),
            true,
        ),
        (
            "its last time",
            &all,
            (None, Some(9_000)),
            (None, None),
            true,
        ),
        // Neither known: it may lie in it.
        ("nothing known", &all, (None, None), (None, None), true),
        // A range of one application.
        (
            "its application",
            &ours,
            (None, Some(7_000)),
            (Some(&ids.ours), None),
            true,
        ),
        (
            "another application",
            &ours,
            (Some(150), Some(7_000)),
            (Some(&ids.other), Some(&ids.run)),
            false,
        ),
        (
            "of no known application",
            &ours,
            (None, Some(7_000)),
            (None, Some(&ids.run)),
            true,
        ),
        (
            "its application, outside it",
            &ours,
            nowhere,
            (Some(&ids.ours), None),
            false,
        ),
    ];
    for (what, held, (sequence, at), (instance, run), covered) in cases {
        assert_eq!(held.covers(sequence, at, instance, run), covered, "{what}");
        let holds = LedgerHolds {
            holds: vec![hold("one", held.clone())],
            unread: Vec::new(),
        };
        assert_eq!(holds.covers(sequence, at, instance, run), covered, "{what}");
    }

    // A whole run: any part of it in the range, of the range's application or of none known.
    for (what, held, run_id, (first, last), instance, touched) in [
        ("its run", &run, ids.run, (1, 2), None, true),
        ("another run", &run, ids.other_run, (150, 160), None, false),
        (
            "it ends in the range",
            &ours,
            ids.run,
            (1, 100),
            Some(&ids.ours),
            true,
        ),
        (
            "it begins in the range",
            &ours,
            ids.run,
            (200, 900),
            None,
            true,
        ),
        (
            "it goes on around it",
            &all,
            ids.run,
            (1, 900),
            Some(&ids.other),
            true,
        ),
        ("it ends before it", &all, ids.run, (1, 99), None, false),
        ("it begins after it", &all, ids.run, (201, 900), None, false),
        (
            "another application's",
            &ours,
            ids.run,
            (150, 160),
            Some(&ids.other),
            false,
        ),
    ] {
        assert_eq!(
            held.touches_run(&run_id, first, last, instance),
            touched,
            "{what}"
        );
    }

    let none = LedgerHolds::default();
    assert!(none.is_empty() && !none.has_range() && !none.names_instance());
    assert!(
        !none.covers(None, None, None, None),
        "no hold covers nothing"
    );
    let runs = LedgerHolds {
        holds: vec![hold("one", run)],
        unread: Vec::new(),
    };
    assert!(!runs.is_empty() && !runs.has_range() && !runs.names_instance());
    let ranges = LedgerHolds {
        holds: vec![hold("one", all)],
        unread: Vec::new(),
    };
    assert!(ranges.has_range() && !ranges.names_instance());
    let named = LedgerHolds {
        holds: vec![hold("one", ours)],
        unread: Vec::new(),
    };
    assert!(named.has_range() && named.names_instance());

    // Whatever order they stand in, holds that were only added to keep what they kept; with one let go,
    // or another in its place, they may not.
    let both = LedgerHolds {
        holds: [&ranges, &runs]
            .iter()
            .flat_map(|of| of.holds.clone())
            .collect(),
        unread: Vec::new(),
    };
    assert!(runs.keep_all_of(&none) && both.keep_all_of(&runs) && both.keep_all_of(&both));
    assert!(!runs.keep_all_of(&both) && !named.keep_all_of(&ranges) && !none.keep_all_of(&runs));
}

#[test]
fn hold_c2_a_row_that_does_not_read_whole_holds_as_far_as_it_reads() {
    let ids = ids();
    let whole = [
        hold("run.one", LedgerHeld::Run { run_id: ids.run }),
        hold("range-ours", range(Some(ids.ours))),
        hold("range_all", range(None)),
    ];
    let rows = whole
        .iter()
        .map(|hold| hold.to_row().expect("a hold's row"))
        .collect::<Vec<_>>();
    assert_eq!(
        LedgerHolds::of_rows(&rows),
        LedgerHolds {
            holds: whole.to_vec(),
            unread: Vec::new(),
        }
    );
    let members = |row: &Row| row.keys().cloned().collect::<Vec<_>>();
    assert_eq!(
        members(&rows[0]),
        [
            "kind",
            "marked_at_unix_ms",
            "marked_by",
            "name",
            "reason",
            "run_id"
        ]
    );
    assert_eq!(
        members(&rows[2]),
        [
            "from_sequence",
            "from_unix_ms",
            "kind",
            "marked_at_unix_ms",
            "marked_by",
            "name",
            "reason",
            "to_sequence",
            "to_unix_ms",
        ]
    );

    let without = |index: usize, member: &str| {
        let mut row: Row = rows[index].clone();
        row.remove(member).expect("a member of the row");
        row
    };
    let with = |index: usize, member: &str, value: FactScalar| {
        let mut row: Row = rows[index].clone();
        row.insert(member.to_owned(), value);
        row
    };
    let text = |value: &str| FactScalar::String(value.to_owned());
    let by_time_alone = LedgerHeld::Range {
        instance_id: Some(ids.ours),
        from_sequence: 1,
        to_sequence: 0,
        from_unix_ms: FROM_MS,
        to_unix_ms: TO_MS,
    };
    for (what, row, held) in [
        // The run reads: it is held, whatever else is missing or new.
        (
            "no reason",
            without(0, "reason"),
            Some(LedgerHeld::Run { run_id: ids.run }),
        ),
        (
            "a member of a later build",
            with(0, "note", text("later")),
            Some(LedgerHeld::Run { run_id: ids.run }),
        ),
        // An application that does not read counts as every one.
        (
            "an application that does not read",
            with(1, "instance_id", text("nobody")),
            Some(range(None)),
        ),
        // One pair of ends is enough, and the other holds nothing.
        (
            "no last sequence",
            without(1, "to_sequence"),
            Some(by_time_alone.clone()),
        ),
        // Neither pair reads, and no run is named: nothing can be held of it.
        (
            "an end of each pair missing",
            {
                let mut row = without(1, "to_sequence");
                row.remove("from_unix_ms");
                row
            },
            None,
        ),
        (
            "a run that does not read",
            with(0, "run_id", text("nobody")),
            None,
        ),
    ] {
        let read = LedgerHolds::of_rows(&[rows[2].clone(), row, rows[0].clone()]);
        assert_eq!(read.holds, [whole[2].clone(), whole[0].clone()], "{what}");
        assert_eq!(read.unread, [held], "{what}");
    }
    assert!(!by_time_alone.covers(Some(1), Some(1), Some(&ids.ours), None));
    assert!(by_time_alone.covers(Some(1), Some(7_000), Some(&ids.ours), None));

    // What the row cannot say is refused before it is written.
    for (what, refused) in [
        ("an empty name", hold("", range(None))),
        ("a name with a capital", hold("Evening", range(None))),
        ("a name too long", hold(&"a".repeat(49), range(None))),
        (
            "its ends the wrong way round",
            hold(
                "one",
                LedgerHeld::Range {
                    instance_id: None,
                    from_sequence: 2,
                    to_sequence: 1,
                    from_unix_ms: 1,
                    to_unix_ms: 2,
                },
            ),
        ),
        (
            "a sequence past what a row carries",
            hold(
                "one",
                LedgerHeld::Range {
                    instance_id: None,
                    from_sequence: 1,
                    to_sequence: u64::MAX,
                    from_unix_ms: 1,
                    to_unix_ms: 2,
                },
            ),
        ),
        (
            "nobody made it",
            LedgerHold {
                marked_by: String::new(),
                ..hold("one", range(None))
            },
        ),
    ] {
        let error = refused.to_row().expect_err(what);
        assert_eq!(error.code().as_str(), "invalid_arguments", "{what}");
    }
}

#[test]
fn hold_c3_the_requests_their_answers_and_the_exported_file() {
    let ids = ids();
    let add = |name: &str, target: LedgerHoldTarget| RuntimeOperation::LedgerHold {
        action: LedgerHoldAction::Add {
            name: name.to_owned(),
            target,
            reason: LedgerHoldReason::new("为什么").expect("a reason"),
        },
    };
    let evening =
        |alias: Option<&str>, from_unix_ms: u64, to_unix_ms: u64| LedgerHoldTarget::Range {
            instance_alias: alias.map(str::to_owned),
            from_unix_ms,
            to_unix_ms,
        };
    let request = add("evening", evening(Some("node.a"), 1, 2));
    assert!(request.validate().is_ok());
    assert_eq!(
        serde_json::to_value(&request).expect("the request's JSON"),
        json!({
            "operation": "ledger_hold",
            "action": {
                "action": "add",
                "name": "evening",
                "target": {
                    "kind": "range",
                    "instance_alias": "node.a",
                    "from_unix_ms": 1,
                    "to_unix_ms": 2,
                },
                "reason": "为什么",
            },
        })
    );
    assert_eq!(
        serde_json::to_value(RuntimeOperation::LedgerHoldView).expect("the read's JSON"),
        json!({"operation": "ledger_hold_view"})
    );
    for (kind, completed) in [
        (
            RuntimeOperationKind::LedgerHold,
            "request_ledger_hold_completed",
        ),
        (
            RuntimeOperationKind::LedgerHoldView,
            "request_ledger_hold_view_completed",
        ),
    ] {
        assert!(ui_allows(kind));
        assert_eq!(
            kind.success_code().map(|code| code.as_str()),
            Some(completed)
        );
    }

    let import = |holds: Vec<LedgerHold>| RuntimeOperation::LedgerHold {
        action: LedgerHoldAction::Import { holds },
    };
    let release = |name: &str| RuntimeOperation::LedgerHold {
        action: LedgerHoldAction::Release {
            name: name.to_owned(),
        },
    };
    let many = |count: usize| {
        (0..count)
            .map(|index| hold(&format!("hold.{index}"), range(None)))
            .collect::<Vec<_>>()
    };
    for taken in [
        add("a_b-c.9", LedgerHoldTarget::Run { run_id: ids.run }),
        add(&"a".repeat(48), evening(None, 7, 7)),
        release("evening"),
        import(Vec::new()),
        import(many(256)),
    ] {
        assert!(taken.validate().is_ok(), "{taken:?}");
    }
    let twice = [many(2), many(1)].concat();
    for (what, refused) in [
        ("no name", add("", evening(None, 1, 2))),
        (
            "a name with a space",
            add("one evening", evening(None, 1, 2)),
        ),
        (
            "the times the wrong way round",
            add("evening", evening(None, 2, 1)),
        ),
        ("an empty alias", add("evening", evening(Some(""), 1, 2))),
        ("the release of no name", release("")),
        ("an import past the bound", import(many(257))),
        ("an import with a name twice", import(twice)),
        (
            "an import of a hold that is none",
            import(vec![hold("Evening", range(None))]),
        ),
    ] {
        assert!(refused.validate().is_err(), "{what}");
    }
    let too_many = "字".repeat(201);
    for words in ["", "   ", "a\nb", too_many.as_str()] {
        assert!(LedgerHoldReason::new(words).is_err(), "{words:?}");
        assert!(serde_json::from_value::<LedgerHoldReason>(json!(words)).is_err());
    }
    assert!(LedgerHoldReason::new("字".repeat(200)).is_ok());

    // Exported, read back and taken in as it was; another schema or an unknown member is not.
    let file = LedgerHoldsFile::new(many(3));
    assert!(file.validate().is_ok());
    let written = serde_json::to_value(&file).expect("the file's JSON");
    assert_eq!(
        written["schema_version"],
        json!("actingcommand.ledger-holds.v1")
    );
    assert_eq!(
        written["holds"][0],
        json!({
            "name": "hold.0",
            "held": {
                "kind": "range",
                "from_sequence": 100,
                "to_sequence": 200,
                "from_unix_ms": 5_000,
                "to_unix_ms": 9_000,
            },
            "reason": "the evening it stopped twice",
            "marked_by": "Lab-CLI",
            "marked_at_unix_ms": 10_000,
        })
    );
    assert_eq!(
        serde_json::from_value::<LedgerHoldsFile>(written.clone()).expect("the file reads"),
        file
    );
    let mut later = written.clone();
    later["schema_version"] = json!("actingcommand.ledger-holds.v2");
    let later = serde_json::from_value::<LedgerHoldsFile>(later).expect("its shape reads");
    assert!(later.validate().is_err());
    let mut more = written;
    more["holds"][0]["note"] = json!("more");
    assert!(serde_json::from_value::<LedgerHoldsFile>(more).is_err());

    // The answers go there and back, a member without a value left out.
    let change = LedgerHoldChange {
        holds: many(1),
        unchanged: 0,
        total: 1,
        limit: 256,
    };
    let answered = serde_json::to_value(&change).expect("the answer's JSON");
    assert_eq!(
        serde_json::from_value::<LedgerHoldChange>(answered).expect("the answer reads"),
        change
    );
    let view = LedgerHoldView {
        holds: vec![LedgerHoldRow {
            hold: hold("one", range(Some(ids.ours))),
            instance_alias: None,
        }],
        held_files: 7,
        unread_rows: 0,
        unread_names: Vec::new(),
        limit: 256,
    };
    let answered = serde_json::to_value(&view).expect("the answer's JSON");
    assert_eq!(answered["held_files"], 7);
    assert!(answered["holds"][0].get("instance_alias").is_none());
    assert!(answered.get("unread_names").is_none());
    assert_eq!(
        serde_json::from_value::<LedgerHoldView>(answered).expect("the answer reads"),
        view
    );
}
