// SPDX-License-Identifier: AGPL-3.0-only

// #480 PG-2e (0.12.75; register §1.485; contracts/component-interfaces.md, the `runtime-client`
// row of revision 12; contracts/install-cli.md, "Interface checks"): the Runtime answers an
// instance pause's `pause_mode` and `in_the_way`, which a reader below 12 refuses, so this build
// declares `runtime-client` [12, 12] in the declaration its Runtime and Tools manifests carry, and
// the interfaces document's row says so. The installer's edges an update or a rollback computes
// (`plan::interface_edges`, the rows `install update plan`, `install rollback plan`, `install undo`
// and the Lab's `deploy` and `rollback` refuse by), read on this build's own declaration as R*,
// Rp and I, beside the builds the plan meets: 0.12.73 and 0.12.74 declare `runtime-client`
// [3, 12], 0.12.72 and older [3, 11]; every one of them `ledger` [3, 9] from 0.12.71 on,
// `runtime-outcomes` [1, 1] and `install-control` [0, 0], as this build (no placed pack here, so
// no `package` edge; #503 CYC-3, 0.12.86: this build's `ledger` is [3, 10] now, and the builds
// below are given this build's own declaration, so the edges these cases compute are as before):
// - the update from 0.12.74 passes every edge without `--accept-ledger-one-way`, whether the
//   installer is the live build's (I [3, 12]) or this build's (I [12, 12]);
// - the way back to 0.12.74 and to 0.12.73, by this build's installer, passes every edge too;
// - the way back to a build whose tools end at 11 fails `runtime-client` `installer_meets_next`
//   alone, both parties named with their source and range; the ledger's edges pass.
// #479 F-3b fix round 1 (0.12.75; register §1.487; the `runtime-client` row of revision 13) raises
// `max` to 13 in the same release: this build declares [12, 13]. The first test, renamed for the
// range it asserts, reads it and the two rows that state it (revision 12 its floor, revision 13
// the range); the other two ask the same edges on [12, 13] (I [12, 13] in the refused row), and
// the update from 0.12.74 and the way back to 0.12.74 and 0.12.73 still pass without a flag.
// Workflow #489 AVAIL-1 (0.12.76; register §1.493; the `runtime-client` row of revision 14) raises
// `max` to 14 and keeps the floor: this build declares [12, 14]. The first test, renamed for the
// range it asserts, reads it and the rows that state it (revision 12 its floor, revision 14 the
// range); the other two ask the same edges on [12, 14] (I [12, 14] in the refused row).
// Workflow #455 RR4b-1 (0.12.104; register §1.557; the `runtime-client` row of revision 15) raises
// `max` to 15 and keeps the floor: this build declares [12, 15]. The first test, renamed for the
// range it asserts, reads it and the rows that state it (revision 12 its floor, revision 15 the
// range); the other two ask the same edges on [12, 15] (I [12, 15] in the refused row).
// Workflow #455 RR4b-2 with Workflow #503 FACT-P (0.12.105; register §1.562 and §1.563; the `runtime-client` row of revision 16) raises
// `max` to 16 and keeps the floor: this build declares [12, 16]. The first test, renamed for the
// range it asserts, reads it and the rows that state it (revision 12 its floor, revision 16 the
// range); the other two ask the same edges on [12, 16] (I [12, 16] in the refused row).
// Workflow #482 T (0.12.110; the `runtime-client` row of revision 17) raises `max` to 17 and keeps
// the floor: this build declares [12, 17]. The first test, renamed for the range it asserts, reads
// it and the rows that state it (revision 12 its floor, revision 17 the range); the other two ask
// the same edges on [12, 17] (I [12, 17] in the refused row).
// Workflow #511 HOSTDESK-1 (0.12.114; the `runtime-client` row of revision 18) raises `max` to 18
// and keeps the floor: this build declares [12, 18]. The first test, renamed for the range it
// asserts, reads it and the rows that state it (revision 12 its floor, revision 18 the range); the
// other two ask the same edges on [12, 18] (I [12, 18] in the refused row).
// #479 PERSON fix round 1 (0.12.116; the `runtime-client` row of revision 19) raises `max` to 19
// and keeps the floor: this build declares [12, 19]. The first test, renamed for the range it
// asserts, reads it and the rows that state it (revision 12 its floor, revision 19 the range); the
// other two ask the same edges on [12, 19] (I [12, 19] in the refused row).
// Workflow #512 (0.12.130; the `runtime-client` row of revision 20) raises `max` to 20 and keeps
// the floor: this build declares [12, 20]. The first test, renamed for the range it asserts, reads
// it and the rows that state it (revision 12 its floor, revision 20 the range); the other two ask
// the same edges on [12, 20] (I [12, 20] in the refused row).
// Workflow #513 B1-1a (0.12.131; the `runtime-client` row of revision 21) raises `max` to 21 and
// keeps the floor: this build declares [12, 21]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 12 its floor, revision 21 the range); the other
// two ask the same edges on [12, 21] (I [12, 21] in the refused row).
// Workflow #513 A3 with Workflow #392 (0.12.137; the `runtime-client` row of revision 22) raises
// `max` to 22 and keeps the floor: this build declares [12, 22]. The first test, renamed for the
// range it asserts, reads it and the rows that state it (revision 12 its floor, revision 22 the
// range); the other two ask the same edges on [12, 22] (I [12, 22] in the refused row).
// POOL-VIEW (the `runtime-client` row of revision 23) raises `max` to 23 and keeps the floor: this
// build declares [12, 23]. The first test, renamed for the range it asserts, reads it and the rows
// that state it (revision 12 its floor, revision 23 the range); the other two ask the same edges on
// [12, 23] (I [12, 23] in the refused row).
// HOLD-WAIT (the `runtime-client` row of revision 24) raises `max` to 24 and keeps the floor: this
// build declares [12, 24]. The first test, renamed for the range it asserts, reads it and the rows
// that state it (revision 12 its floor, revision 24 the range); the other two ask the same edges on
// [12, 24] (I [12, 24] in the refused row).
// FGBG-1 (the `runtime-client` row of revision 25) raises `max` to 25 and the floor to 18: the
// Runtime answers `emulator_host` on the console's connections too, which a reader below 18
// refuses, so this build declares [18, 25]. The first test, renamed for the range it asserts, reads
// it and the row that states both (revision 25: the floor and the range); the second, renamed,
// asks the update from the build before this one ([12, 24]) and the way back to it, which pass;
// the third asks the same refused edge on [18, 25] (I [18, 25] in the refused row).
// LIFECYCLE-PHASE (the `runtime-client` row of revision 26) raises `max` to 26 and keeps the
// floor: this build declares [18, 26]. The first test, renamed for the range it asserts, reads it
// and the rows that state it (revision 25 its floor, revision 26 the range); the second asks the
// update from the build before this one, now FGBG-1's [18, 25], and the way back to it; the third
// asks the same refused edge on [18, 26] (I [18, 26] in the refused row).
// FACT-PREFIX (the `runtime-client` row of revision 27) raises `max` to 27 and keeps the floor:
// this build declares [18, 27]. The first test, renamed for the range it asserts, reads it and the
// rows that state it (revision 25 its floor, revision 27 the range); the second asks the update
// from the build before this one, now LIFECYCLE-PHASE's [18, 26], and the way back to it; the third
// asks the same refused edge on [18, 27] (I [18, 27] in the refused row).
// PAUSE-EXPIRY (the `runtime-client` row of revision 28) raises `max` to 28 and keeps the floor:
// this build declares [18, 28]. The first test, renamed for the range it asserts, reads it and the
// rows that state it (revision 25 its floor, revision 28 the range); the second asks the update
// from the build before this one, now FACT-PREFIX's [18, 27], and the way back to it; the third
// asks the same refused edge on [18, 28] (I [18, 28] in the refused row).
// Workflow #515 INSTANCE-FACTS (the `runtime-client` row of revision 29) raises `max` to 29 and
// keeps the floor: this build declares [18, 29]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 25 its floor, revision 29 the range); the second
// asks the update from the build before this one, now PAUSE-EXPIRY's [18, 28], and the way back to
// it; the third asks the same refused edge on [18, 29] (I [18, 29] in the refused row).
// Workflow #515 ACIPB-WIRE (the `runtime-client` row of revision 30) raises `max` to 30 and keeps
// the floor: this build declares [18, 30]. The first test, renamed for the range it asserts, reads
// it and the rows that state it (revision 25 its floor, revision 30 the range); the second asks the
// update from the build before this one, now INSTANCE-FACTS' [18, 29], and the way back to it; the
// third asks the same refused edge on [18, 30] (I [18, 30] in the refused row).
// Workflow #515 FOCUS-READ (the `runtime-client` row of revision 31) raises `max` to 31 and keeps
// the floor: this build declares [18, 31]. The first test, renamed for the range it asserts, reads
// it and the rows that state it (revision 25 its floor, revision 31 the range); the second asks the
// update from the build before this one, now ACIPB-WIRE's [18, 30], and the way back to it; the
// third asks the same refused edge on [18, 31] (I [18, 31] in the refused row).
// Workflow #468 S4b (the `runtime-client` row of revision 32) raises `max` to 32 and keeps the
// floor: this build declares [18, 32]. The first test, renamed for the range it asserts, reads it
// and the rows that state it (revision 25 its floor, revision 32 the range); the second asks the
// update from the build before this one, now FOCUS-READ's [18, 31], and the way back to it; the
// third asks the same refused edge on [18, 32] (I [18, 32] in the refused row).
// Realtime S2 (the `runtime-client` row of revision 33) raises `max` to 33 and keeps the floor:
// this build declares [18, 33]. The first test, renamed for the range it asserts, reads it and the
// rows that state it (revision 25 its floor, revision 33 the range); the second asks the update from
// the build before this one, now Workflow #468 S4b's [18, 32], and the way back to it; the third
// asks the same refused edge on [18, 33] (I [18, 33] in the refused row).
// The console's live view, S0 (the `runtime-client` row of revision 34) raises `max` to 34 and
// keeps the floor: this build declares [18, 34]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 25 its floor, revision 34 the range); the second
// asks the update from the build before this one, now Realtime S2's [18, 33], and the way back to
// it; the third asks the same refused edge on [18, 34] (I [18, 34] in the refused row).
// Realtime S3 (the `runtime-client` row of revision 35) raises `max` to 35 and keeps the floor:
// this build declares [18, 35]. The first test, renamed for the range it asserts, reads it and the
// rows that state it (revision 25 its floor, revision 35 the range); the second asks the update from
// the build before this one, now the console's live view S0's [18, 34], and the way back to it; the
// third asks the same refused edge on [18, 35] (I [18, 35] in the refused row).
// A pause lifted by hand (the `runtime-client` row of revision 36) raises `max` to 36 and keeps the
// floor: this build declares [18, 36]. The first test, renamed for the range it asserts, reads it
// and the rows that state it (revision 25 its floor, revision 36 the range); the second asks the
// update from the build before this one, now Realtime S3's [18, 35], and the way back to it; the
// third asks the same refused edge on [18, 36] (I [18, 36] in the refused row).
// The removal of the named tap (0.12.185; the `runtime-client` row of revision 37) raises `max` to 37
// and keeps the floor: this build declares [18, 37]. The first test, renamed for the range it
// asserts, reads it and the rows that state it (revision 25 its floor, revision 37 the range); the
// second asks the update from the build before this one, now [18, 36], and the way back to it; the
// third asks the same refused edge on [18, 37] (I [18, 37] in the refused row).
// Workflow #501 E1 (the `runtime-client` row of revision 38) raises `max` to 38 and keeps the floor:
// this build declares [18, 38]. The first test, renamed for the range it asserts, reads it and the
// rows that state it (revision 25 its floor, revision 38 the range); the second asks the update from
// the build before this one, now [18, 37], and the way back to it; the third asks the same refused
// edge on [18, 38] (I [18, 38] in the refused row).
// Workflow #522 BOOK-B5-1 (0.12.192; the `runtime-client` row of revision 39) raises `max` to 39 and
// keeps the floor: this build declares [18, 39]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 25 its floor, revision 39 the range); the second asks
// the update from the build before this one, now [18, 38], and the way back to it; the third asks the
// same refused edge on [18, 39] (I [18, 39] in the refused row).
// External runners E4 (0.12.192; the `runtime-client` row of revision 40) raises `max` to 40 and keeps
// the floor: this build declares [18, 40]. The first test, renamed for the range it asserts, reads it
// and the rows that state it (revision 25 its floor, revision 40 the range); the second asks the update
// from the build before this one, now [18, 39], and the way back to it; the third asks the same
// refused edge on [18, 40] (I [18, 40] in the refused row).
// Workflow #522 BOOK-B5-3 (0.12.193; the `runtime-client` row of revision 41) raises `max` to 41 and
// keeps the floor: this build declares [18, 41]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 25 its floor, revision 41 the range); the second asks
// the update from the build before this one, now [18, 40], and the way back to it; the third asks the
// same refused edge on [18, 41] (I [18, 41] in the refused row).
// The press in one action (0.12.195; the `runtime-client` row of revision 42) raises `max` to 42 and
// keeps the floor: this build declares [18, 42]. The first test, renamed for the range it asserts,
// reads it and the rows that state it (revision 25 its floor, revision 42 the range); the second asks
// the update from the build before this one, now [18, 41], and the way back to it; the third asks the
// same refused edge on [18, 42] (I [18, 42] in the refused row).
// The ledger's background check in the performance status (0.12.196; the `runtime-client` row of
// revision 43) raises `max` to 43 and keeps the floor: this build declares [18, 43]. The first test,
// renamed for the range it asserts, reads it and the rows that state it (revision 25 its floor,
// revision 43 the range); the second asks the update from the build before this one, now [18, 42], and
// the way back to it; the third asks the same refused edge on [18, 43] (I [18, 43] in the refused row).
// A realtime takeover handed over (0.12.196; the `runtime-client` row of revision 44) raises `max` to
// 44 and keeps the floor: this build declares [18, 44]. The first test, renamed for the range it
// asserts, reads it and the rows that state it (revision 25 its floor,
// revision 44 the range); the second asks the update from the build before this one, now [18, 42], and
// the way back to it; the third asks the same refused edge on [18, 44] (I [18, 44] in the refused row).
// Four reads of a client (0.12.198; the `runtime-client` row of revision 45) raise `max` to 45 and keep
// the floor: this build declares [18, 45]. The first test, renamed for the range it asserts, reads it
// and the rows that state it (revision 25 its floor, revision 45 the range); the second asks the update
// from the build before this one, now [18, 44], and the way back to it; the third asks the same refused
// edge on [18, 45] (I [18, 45] in the refused row).
// An emulator renumbered (0.12.200; the `runtime-client` row of revision 46) raises `max` to 46 and
// keeps the floor: this build declares [18, 46]. The first test, renamed for the range it asserts, reads
// it and the rows that state it (revision 25 its floor, revision 46 the range); the second asks the
// update from the build before this one, now [18, 45], and the way back to it; the third asks the same
// refused edge on [18, 46] (I [18, 46] in the refused row).
// Read-only device windows raise `max` to 47. The floor stays 18, the previous build declares
// [18, 46] and the refused edge now gives I as [18, 47].
// Explicit window control: the same floor, updating from [18, 47] to [18, 48].
// Pause deadlines on request: the same floor, updating from [18, 48] to [18, 49].
// Handset bindings on request: the same floor, updating from [18, 49] to [18, 50].
// A conditional change of a handset binding: the same floor, from [18, 50] to [18, 51].
// An explicit change of a complete named group: the same floor, from [18, 51] to [18, 52].
// The instances' standby on request: the same floor, from [18, 52] to [18, 53].
// An iPhone's window for a console that can show one: the same floor, from [18, 52] to [18, 54].
// A start's timings in the start report: the same floor, from [18, 52] to [18, 55].
// The ledger holds: the same floor, from [18, 55] to [18, 56].
// Control on a window's live video: the same floor, from [18, 55] to [18, 57].
// What was reclaimed of a run's records: the same floor, from [18, 57] to [18, 58].
// No Runtime, no clock.

use super::manifest::{Speaks, parse_declaration};
use super::plan::{Edge, EdgeResult, interface_edges};
use crate::codes::InstallLocation;
use serde_json::{Value, json};

/// The declaration this build copies into its Runtime and Tools manifests.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");
/// The interfaces document, whose `runtime-client` rows state each revision and the range.
const INTERFACES_DOC: &str = include_str!("../../../../contracts/component-interfaces.md");
const CLIENT: &str = "runtime-client";

fn own() -> Speaks {
    let value: Value =
        serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON");
    parse_declaration(&value).expect("the build's declaration follows the parse rules")
}

/// A build that declares what this one declares, but `runtime-client` `range`.
fn with_client(range: [u64; 2]) -> Speaks {
    let mut speaks = own();
    speaks.insert(CLIENT.to_owned(), range);
    speaks
}

/// The edges of an update or a rollback (`operation`) from `live` to `target` that `installer`
/// computes, with no placed pack and no acknowledgment of a one-way ledger; nothing is warned.
fn edges_of(
    installer: &Speaks,
    live: &Speaks,
    target: &Speaks,
    operation: InstallLocation,
) -> Vec<Edge> {
    let mut warnings = Vec::new();
    let edges = interface_edges(
        installer,
        live,
        target,
        &[],
        false,
        operation,
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    edges
}

fn failed(edges: &[Edge]) -> Vec<(&'static str, &'static str)> {
    edges
        .iter()
        .filter(|edge| edge.result == EdgeResult::Fail)
        .map(|edge| (edge.interface, edge.check))
        .collect()
}

/// The `runtime-client` row of the interfaces document for `revision`.
fn client_row(revision: u64) -> &'static str {
    let head = format!("| | | | {revision} |");
    INTERFACES_DOC
        .lines()
        .skip_while(|line| !line.starts_with("| `runtime-client` |"))
        .skip(1)
        .take_while(|line| line.starts_with("| | | | "))
        .find(|line| line.starts_with(&head))
        .unwrap_or_else(|| panic!("the runtime-client row of revision {revision}"))
}

#[test]
fn pg2e_the_build_declares_runtime_client_18_to_58_and_its_rows_say_so() {
    assert_eq!(own().get(CLIENT), Some(&[18, 58]));
    assert!(
        client_row(25).contains("`min` is 18"),
        "the row of revision 25 states the floor"
    );
    assert!(
        client_row(58).contains("declares [18, 58]"),
        "the row of revision 58 states the range"
    );
}

#[test]
fn pg2e_the_update_from_the_build_before_and_the_way_back_to_it_pass() {
    // The build that says nothing of a run's reclaimed records.
    let previous = with_client([18, 57]);
    let this = own();
    for (installer, live, target, operation) in [
        (&previous, &previous, &this, InstallLocation::UpdatePlan),
        (&this, &previous, &this, InstallLocation::UpdatePlan),
        (&this, &this, &previous, InstallLocation::RollbackPlan),
    ] {
        let edges = edges_of(installer, live, target, operation);
        assert!(failed(&edges).is_empty(), "{operation:?}: {edges:?}");
        // No flag: the ledger does not move, so its one-way edge passes without one.
        assert!(
            edges.iter().any(|edge| edge.interface == "ledger"
                && edge.check == "one_way"
                && edge.result == EdgeResult::Pass),
            "{operation:?}: {edges:?}"
        );
    }
}

#[test]
fn pg2e_the_way_back_to_a_build_whose_tools_end_at_11_is_refused_installer_meets_next() {
    // 0.12.72 and older, for the interfaces these edges read.
    let older = with_client([3, 11]);
    let this = own();
    let edges = edges_of(&this, &this, &older, InstallLocation::RollbackPlan);
    assert_eq!(
        failed(&edges),
        [(CLIENT, "installer_meets_next")],
        "{edges:?}"
    );
    let row = edges
        .iter()
        .find(|edge| edge.interface == CLIENT && edge.check == "installer_meets_next")
        .expect("the runtime-client row");
    assert_eq!(
        serde_json::to_value(row).expect("a row"),
        json!({
            "interface": "runtime-client",
            "check": "installer_meets_next",
            "result": "fail",
            "parties": [
                {"party": "I", "source": "declaration", "range": [18, 58]},
                {"party": "R*", "source": "manifest", "range": [3, 11]},
            ],
        })
    );
}
