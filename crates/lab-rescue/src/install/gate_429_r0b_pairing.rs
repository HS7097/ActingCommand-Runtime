// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #429 R-0b (register §1.238, since 0.12.36; contracts/component-interfaces.md, the
// `runtime-client` rows; contracts/runtime-interface.md, "Workbench request kinds", revision rule
// 3): this build fills `RuntimeInstanceStatus.activity`, which a revision-2 reader refuses (the
// status denies unknown members), so its declaration raises `runtime-client` `min` to 3: [3, 4].
// Read from the declaration this build carries in its manifests (`host.rs`'s `OWN_DECLARATION`,
// the same file), as R* and as every other Runtime party:
// - a console that speaks 3 or 4 pairs with it (`ui_meets_next` passes): [3, 3], [3, 4] (what the
//   UI's v0.12.0 and v0.12.1 declare) and [4, 4];
// - a console whose `max` is 2 does not: the existing refusal, the failed `ui_meets_next` row
//   naming both sides with their source and range, the only failed edge.
// Workflow #437 G1 fix round 2 (register §1.433, 0.12.67) raises `max` to 10 and keeps the floor:
// a console that speaks at most 9 ([3, 9], the revision before) still meets this build's [3, 10].
// Workflow #463 S3-8 (register §1.444, 0.12.68) raises `max` to 11 and keeps the floor: a console
// that speaks at most 10 ([3, 10], the revision before) still meets this build's [3, 11]. #480
// PG-2c (register §1.472, 0.12.73) raises `max` to 12 and keeps the floor: the console of today,
// pinned to v0.12.71 ([3, 11]), still meets this build's [3, 12]. #480 PG-2e (register §1.485,
// 0.12.75) raises the floor this file is about to 12: the Runtime answers the instance pause's
// `pause_mode` and `in_the_way`, which a reader below 12 refuses, so [12, 12]; a console that reads
// 12 pairs, one whose `max` is below 12 fails `ui_meets_next` alone (the second test, renamed; fix
// round 1 renamed the first for the range it asserts). #479 F-3b fix round 1 (register §1.487,
// 0.12.75) raises `max` to 13 and keeps the floor: [12, 13]; the first test, renamed for the range
// it asserts, and the second's refused row, whose R* is that range. Workflow #489 AVAIL-1 (register
// §1.493, 0.12.76) raises `max` to 14 and keeps the floor: [12, 14]; the first test, renamed for
// the range it asserts, and the second's refused row, whose R* is that range. Workflow #455 RR4b-1
// (register §1.557, 0.12.104) raises `max` to 15 and keeps the floor: [12, 15]; the first test,
// renamed for the range it asserts, and the second's refused row, whose R* is that range. Workflow
// #455 RR4b-2 with #503 FACT-P (register §1.562 and §1.563, 0.12.105) raises `max` to 16 and keeps the floor: [12, 16]; the
// first test, renamed for the range it asserts, and the second's refused row, whose R* is that
// range. Workflow #482 T (0.12.110) raises `max` to 17 and keeps the floor: [12, 17]; the first
// test, renamed for the range it asserts, and the second's refused row, whose R* is that range.
// Workflow #511 HOSTDESK-1 (0.12.114) raises `max` to 18 and keeps the floor: [12, 18]; the first
// test, renamed for the range it asserts, and the second's refused row, whose R* is that range.
// #479 PERSON fix round 1 (0.12.116) raises `max` to 19 and keeps the floor: [12, 19]; the first
// test, renamed for the range it asserts, and the second's refused row, whose R* is that range.
// Workflow #512 (0.12.130) raises `max` to 20 and keeps the floor: [12, 20]; the first test,
// renamed for the range it asserts, and the second's refused row, whose R* is that range.
// Workflow #513 B1-1a (0.12.131) raises `max` to 21 and keeps the floor: [12, 21]; the first
// test, renamed for the range it asserts, and the second's refused row, whose R* is that range.
// Workflow #513 A3 with Workflow #392 (0.12.137) raises `max` to 22 and keeps the floor: [12, 22];
// the first test, renamed for the range it asserts, and the second's refused row, whose R* is that
// range. POOL-VIEW raises `max` to 23 and keeps the floor: [12, 23]; the first test, renamed for
// the range it asserts, and the second's refused row, whose R* is that range. HOLD-WAIT raises
// `max` to 24 and keeps the floor: [12, 24]; the first test, renamed for the range it asserts, and
// the second's refused row, whose R* is that range. FGBG-1 raises `max` to 25 and the floor this
// file is about to 18: the Runtime answers `emulator_host` on the console's connections too, which
// a reader below 18 refuses, so [18, 25]; a console that reads 18 pairs, one whose `max` is below
// 18 fails `ui_meets_next` alone (both tests renamed). LIFECYCLE-PHASE raises `max` to 26 and
// keeps the floor: [18, 26]; the first test, renamed for the range it asserts, the second's
// consoles that pair, which take [18, 26] too, and its refused row, whose R* is that range.
// FACT-PREFIX raises `max` to 27 and keeps the floor: [18, 27]; the first test, renamed for the
// range it asserts, the second's consoles that pair, which take [18, 27] too, and its refused row,
// whose R* is that range. PAUSE-EXPIRY raises `max` to 28 and keeps the floor: [18, 28]; the first
// test, renamed for the range it asserts, the second's consoles that pair, which take [18, 28] too,
// and its refused row, whose R* is that range. Workflow #515 INSTANCE-FACTS raises `max` to 29 and
// keeps the floor: [18, 29]; the first test, renamed for the range it asserts, the second's
// consoles that pair, which take [18, 29] too, and its refused row, whose R* is that range.
// Workflow #515 ACIPB-WIRE raises `max` to 30 and keeps the floor: [18, 30]; the first test,
// renamed for the range it asserts, the second's consoles that pair, which take [18, 30] too, and
// its refused row, whose R* is that range. Workflow #515 FOCUS-READ raises `max` to 31 and keeps
// the floor: [18, 31]; the first test, renamed for the range it asserts, the second's consoles that
// pair, which take [18, 31] too, and its refused row, whose R* is that range. Workflow #468 S4b
// raises `max` to 32 and keeps the floor: [18, 32]; the first test, renamed for the range it
// asserts, the second's consoles that pair, which take [18, 32] too, and its refused row, whose R*
// is that range. Realtime S2 raises `max` to 33 and keeps the floor: [18, 33]; the first test,
// renamed for the range it asserts, the second's consoles that pair, which take [18, 33] too, and
// its refused row, whose R* is that range. The console's live view, S0, raises `max` to 34 and
// keeps the floor: [18, 34]; the first test, renamed for the range it asserts, the second's
// consoles that pair, which take [18, 34] too, and its refused row, whose R* is that range.
// Realtime S3 raises `max` to 35 and keeps the floor: [18, 35]; the first test, renamed for the
// range it asserts, the second's consoles that pair, which take [18, 35] too, and its refused row,
// whose R* is that range. A pause lifted by hand raises `max` to 36 and keeps the floor: [18, 36];
// the first test, renamed for the range it asserts, the second's consoles that pair, which take
// [18, 36] too, and its refused row, whose R* is that range. The removal of the named tap (0.12.185)
// raises `max` to 37 and keeps the floor: [18, 37]; the first test, renamed for the range it
// asserts, the second's consoles that pair, which take [18, 37] too, and its refused row, whose R*
// is that range. Workflow #501 E1 raises `max` to 38 and keeps the floor: [18, 38]; the first test,
// renamed for the range it asserts, the second's consoles that pair, which take [18, 38] too, and
// its refused row, whose R* is that range. Workflow #522 BOOK-B5-1 raises `max` to 39 and keeps the
// floor: [18, 39]; the first test, renamed for the range it asserts, the second's consoles that
// pair, which take [18, 39] too, and its refused row, whose R* is that range. External runners E4
// raises `max` to 40 and keeps the floor: [18, 40]; the first test, renamed for the range it asserts,
// the second's consoles that pair, which take [18, 40] too, and its refused row, whose R* is that
// range. Workflow #522 BOOK-B5-3 raises `max` to 41 and keeps the floor: [18, 41]; the first test,
// renamed for the range it asserts, the second's consoles that pair, which take [18, 41] too, and its
// refused row, whose R* is that range. The press in one action raises `max` to 42 and keeps the floor:
// [18, 42]; the first test, renamed for the range it asserts, the second's consoles that pair, which
// take [18, 42] too, and its refused row, whose R* is that range. The ledger's background check in the
// performance status (0.12.196) raises `max` to 43 and keeps the floor: [18, 43]; the first test,
// renamed for the range it asserts, the second's consoles that pair, which take [18, 43] too, and its
// refused row, whose R* is that range. A realtime takeover handed over raises `max` to 44 and keeps
// the floor: [18, 44]; the first test, renamed for the range it asserts, the second's consoles that
// pair, which take [18, 44] too, and its refused row, whose R* is that range. Four reads of a client
// (0.12.198) raise `max` to 45 and keep the floor: [18, 45]; the first test, renamed for the range it
// asserts, the second's consoles that pair, which take [18, 45] too, and its refused row, whose R* is
// that range. An emulator renumbered (0.12.200) raises `max` to 46 and keeps the floor: [18, 46]; the
// first test, renamed for the range it asserts, the second's consoles that pair, which take [18, 46]
// too, and its refused row, whose R* is that range.
// Read-only device windows raise `max` to 47 with the same floor. A console of [18, 46] still
// pairs, as does one of [18, 47]; the refused row now gives R* as [18, 47].
// Explicit window control raises `max` to 48, still pairing with a client of revision 47.
// The optional status read of pause deadlines raises it to 49, still pairing with revision 48.
// The optional status read of handset bindings raises it to 50, still pairing with revision 49.
// The conditional change of a handset binding raises it to 51, still pairing with revision 50.
// The conditional change of one named group raises it to 52, still pairing with revision 51.
// The optional status read of the instances' standby raises it to 53, still pairing with revision 52.
// An iPhone's window raises it to 54 (53 is another slice's), still pairing with revision 52.
// How long a start took, in the start report, raises it to 55 (53 and 54 are other slices'), still
// pairing with revision 52.
// The ledger holds raise it to 56, still pairing with revision 55.
// Control on a window's live video raises it to 57, still pairing with revisions 55 and 56.
// What was reclaimed of a run's records raises it to 58, still pairing with revision 57.

use super::manifest::{Speaks, UiDeclaration, parse_declaration};
use super::plan::{Edge, EdgeResult, ui_edges};
use serde_json::{Value, json};

/// The declaration this build copies into its Runtime and Tools manifests.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");

fn own() -> Value {
    serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON")
}

fn own_speaks() -> Speaks {
    parse_declaration(&own()).expect("the build's declaration follows the parse rules")
}

/// A console that declares what this build declares, except `runtime-client` `range`.
fn console(range: [u64; 2]) -> UiDeclaration {
    let mut declared = own();
    declared["speaks"]["runtime-client"] = json!(range);
    UiDeclaration::parse(&declared).expect("a valid UI declaration")
}

fn edges_with(console_range: [u64; 2]) -> Vec<Edge> {
    let runtime = own_speaks();
    ui_edges(&runtime, &runtime, &runtime, &console(console_range))
}

fn failed(edges: &[Edge]) -> Vec<(&'static str, &'static str)> {
    edges
        .iter()
        .filter(|edge| edge.result == EdgeResult::Fail)
        .map(|edge| (edge.interface, edge.check))
        .collect()
}

#[test]
fn r0b_the_build_declares_runtime_client_18_to_58() {
    // Workflow #432 AGT-1b (register §1.246) raises `max` to 5, #407 PERF-READ (§1.280) to 6,
    // #428 S168-LB1a (§1.311) to 7, #434 LAB-6S1a (§1.287) to 8, #463 V3 (§1.383) to 9, #437
    // G1 fix round 2 (§1.433) to 10, #463 S3-8 (§1.444) to 11, #480 PG-2c (§1.472) to 12,
    // #479 F-3b fix round 1 (§1.487) to 13, Workflow #489 AVAIL-1 (§1.493) to 14, Workflow
    // #455 RR4b-1 (§1.557) to 15, Workflow #455 RR4b-2 with #503 FACT-P (§1.562, §1.563) to 16,
    // Workflow #482 T to 17, Workflow #511 HOSTDESK-1 to 18, #479 PERSON fix round 1 to 19 and
    // Workflow #512 to 20, then Workflow #513 B1-1a to 21, Workflow #513 A3 with Workflow #392
    // to 22, POOL-VIEW to 23, HOLD-WAIT to 24, FGBG-1 to 25, LIFECYCLE-PHASE to 26, FACT-PREFIX
    // to 27, PAUSE-EXPIRY to 28, Workflow #515 INSTANCE-FACTS to 29, Workflow #515 ACIPB-WIRE to
    // 30, Workflow #515 FOCUS-READ to 31, Workflow #468 S4b to 32, Realtime S2 to 33, the
    // console's live view, S0, to 34, Realtime S3 to 35, a pause lifted by hand to 36, the
    // removal of the named tap to 37, Workflow #501 E1 to 38, Workflow #522 BOOK-B5-1 to 39,
    // External runners E4 to 40, Workflow #522 BOOK-B5-3 to 41, the press in one action to 42, the
    // ledger's background check in the performance status to 43, a realtime takeover handed over to
    // 44, four reads of a client to 45, an emulator renumbered to 46 and read-only device windows
    // to 47, explicit window control to 48, pause deadlines on request to 49 and handset bindings
    // to 50. A conditional change of one binding raises it to 51, a group to 52, the instances'
    // standby on request to 53, an iPhone's window to 54, a start's timings to 55, the ledger
    // holds to 56, control on a window's live video to 57 and what was reclaimed of a run's
    // records to 58. The floor
    // stayed at 3 until #480 PG-2e (§1.485) raised it to 12, and FGBG-1 to 18.
    assert_eq!(own_speaks().get("runtime-client"), Some(&[18, 58]));
}

#[test]
fn r0b_a_console_that_reads_18_pairs_and_one_whose_max_is_below_18_is_refused() {
    // FGBG-1: a console that reads revision 18 pairs ([12, 18], [12, 24], [18, 25], the build
    // before LIFECYCLE-PHASE, [18, 26], [18, 27], [18, 28], [18, 29], [18, 30], [18, 31], [18, 32],
    // [18, 33], [18, 34], [18, 35], [18, 36], [18, 37], [18, 38], [18, 39], [18, 40], [18, 41],
    // [18, 42], [18, 43], [18, 44], [18, 45], [18, 46], [18, 47], [18, 48], [18, 49], [18, 50],
    // [18, 51], [18, 52], [18, 53], [18, 54], [18, 55], [18, 56], [18, 57] and [18, 58]);
    // one below the floor ([12, 17], [3, 11] and [2, 2]) fails `ui_meets_next`, the only failed edge.
    for range in [
        [12, 18],
        [12, 24],
        [18, 25],
        [18, 26],
        [18, 27],
        [18, 28],
        [18, 29],
        [18, 30],
        [18, 31],
        [18, 32],
        [18, 33],
        [18, 34],
        [18, 35],
        [18, 36],
        [18, 37],
        [18, 38],
        [18, 39],
        [18, 40],
        [18, 41],
        [18, 42],
        [18, 43],
        [18, 44],
        [18, 45],
        [18, 46],
        [18, 47],
        [18, 48],
        [18, 49],
        [18, 50],
        [18, 51],
        [18, 52],
        [18, 53],
        [18, 54],
        [18, 55],
        [18, 56],
        [18, 57],
        [18, 58],
    ] {
        let edges = edges_with(range);
        assert!(
            failed(&edges).is_empty(),
            "a console at {range:?}: {edges:?}"
        );
    }
    for range in [[12, 17], [3, 11], [2, 2]] {
        let refused = edges_with(range);
        assert_eq!(
            failed(&refused),
            [("runtime-client", "ui_meets_next")],
            "a console at {range:?}: {refused:?}"
        );
    }
    let refused = edges_with([12, 17]);
    let row = refused
        .iter()
        .find(|edge| edge.interface == "runtime-client" && edge.check == "ui_meets_next")
        .expect("the runtime-client row");
    assert_eq!(
        serde_json::to_value(row).expect("a row"),
        json!({
            "interface": "runtime-client",
            "check": "ui_meets_next",
            "result": "fail",
            "parties": [
                {"party": "U*", "source": "manifest", "range": [12, 17]},
                {"party": "R*", "source": "manifest", "range": [18, 58]},
            ],
        })
    );
}
