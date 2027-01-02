// SPDX-License-Identifier: AGPL-3.0-only

// The suppression of a layout's instance rectangles (since 0.12.206; contracts/component-interfaces.md,
// the `package` row 60; contracts/resource-verify.md, "The `package` revision"): every Runtime before
// it refuses a candidate layout's `instance_suppress_iou_milli` at its declaration gate
// (`UnknownField` at `/candidate_layouts/<i>/instance_suppress_iou_milli`), so a pack whose task file
// writes it takes the `package` revision 60, which `standard-pack build`'s revision table counts for
// the member of a candidate layout, whatever it holds, in a pack of either mode; a layout without it,
// and the same name anywhere else, keep their revision. The packs are the made-up ones of
// `gate_522_s4e`.

use super::*;

const MEMBER: &str = "instance_suppress_iou_milli";

/// This build's range, [3, 60], holds 60, and one that ends at 59, every earlier build's, does not.
#[test]
fn instance_suppress_the_member_needs_revision_60_and_a_pack_without_it_keeps_its_revision() {
    for mode in ["linear_steps", "navigable_route"] {
        let revision_with = |layout: Value| {
            revision_of(&[control(mode), task(json!({"candidate_layouts": [layout]}))])
        };
        for held in [json!(500), json!(0), Value::Null] {
            let mut suppressing = rows(None);
            suppressing[MEMBER] = held.clone();
            assert_eq!(revision_with(suppressing), 60, "{mode}: {held}");
        }
        let without = revision_with(rows(None));
        assert!(without < 60, "{mode}: {without}");

        let mut elsewhere = rows(None);
        elsewhere["instance_rect"][MEMBER] = json!(500);
        assert_eq!(
            revision_with(elsewhere),
            without,
            "{mode}: the name in another member of the layout"
        );
    }

    let own = own_package_range();
    assert_eq!(own, [3, 60]);
    assert!(package_edge_holds(own, [60, 60]));
    assert!(!package_edge_holds([3, 59], [60, 60]));
}
