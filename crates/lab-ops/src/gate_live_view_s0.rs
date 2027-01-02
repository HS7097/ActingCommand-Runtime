// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S0 (since 0.12.181; `runtime-client` 34; the coordinator's rulings
// of 12-20; contracts/live-view.md): the operation table's rows of the four requests of a view.
// Each of `OpenLiveView`, `RenewLiveView`, `CloseLiveView` and `LiveViewStatus` is a read on the
// table's `ui_kinds`, which the console does not send yet, under no rule and taken off by no
// slice, and the contract crate's `ui_allows` holds it. Since the Lab's probe (0.12.183; the
// coordinator's rulings of 12-20 on the probe, items 10 and 11, which replace the 1.0.0 ruling that
// no Lab row sends them) the debugging row `live-view probe` sends it, no other row does, and
// `not_exposed` lists it no more. Since 0.12.205 the probe of a window's control, `live-view control`,
// sends all but the status too, and it alone the instruction `LiveViewControl`. No Runtime, no clock.

use crate::live_view_probe::{ROW, control};
use crate::table::{OperationTable, RequestClass, operation_table, request_kind_name};
use actingcommand_contract::{RuntimeOperationKind as Kind, ui_allows};

/// The four requests of a view.
const LIVE_VIEW_KINDS: [Kind; 4] = [
    Kind::OpenLiveView,
    Kind::RenewLiveView,
    Kind::CloseLiveView,
    Kind::LiveViewStatus,
];

#[test]
fn live_view_s0_l1_the_four_requests_are_on_the_ui_list_and_only_the_probe_sends_them() {
    let table =
        operation_table().unwrap_or_else(|outcome| panic!("the operation table reads: {outcome}"));
    for kind in LIVE_VIEW_KINDS {
        let name = request_kind_name(kind);
        assert!(ui_allows(kind), "{name}");
        let rows = table
            .ui_kinds
            .iter()
            .filter(|row| row.kind == kind)
            .collect::<Vec<_>>();
        let [row] = rows.as_slice() else {
            panic!("ui_kinds lists {name} once: {rows:?}");
        };
        assert_eq!(row.class, RequestClass::Read, "{name}");
        assert!(!row.console_today, "{name}");
        assert!(row.rule.is_none() && row.until.is_none(), "{name}");

        let probes: &[&str] = if kind == Kind::LiveViewStatus {
            &[ROW]
        } else {
            &[ROW, control::ROW]
        };
        assert_eq!(senders(&table, kind), probes, "only the probes send {name}");
        assert!(
            table.not_exposed.iter().all(|row| row.kind != kind),
            "not_exposed lists {name} no more"
        );
    }
    // The probe of a view remains read-only. Control has its own UI instruction and its own row, which
    // writes.
    let instruction = Kind::LiveViewControl;
    assert!(ui_allows(instruction));
    assert!(
        table
            .ui_kinds
            .iter()
            .any(|row| row.kind == instruction && row.class == RequestClass::Write)
    );
    assert!(table.not_exposed.iter().all(|row| row.kind != instruction));
    assert_eq!(senders(&table, instruction), [control::ROW]);
    let writes = |name| table.operation(name).map(|row| row.writes);
    assert_eq!(
        (writes(ROW), writes(control::ROW)),
        (Some(false), Some(true))
    );
}

/// The rows that send `kind`, in the table's order.
fn senders(table: &OperationTable, kind: Kind) -> Vec<&str> {
    table
        .operations
        .iter()
        .filter(|operation| operation.requests.contains(&kind))
        .map(|operation| operation.name.as_str())
        .collect()
}
