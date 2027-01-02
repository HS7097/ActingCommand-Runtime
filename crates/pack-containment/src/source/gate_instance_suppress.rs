// SPDX-License-Identifier: AGPL-3.0-only

// The suppression of a layout's instance rectangles at the declaration gate and in the derived pack
// (since 0.12.206; `package` revision 60; contracts/selection-graph.md, "Source declaration"): a
// `repeated_anchor` layout's `instance_suppress_iou_milli` is taken as `suppress_iou_milli` is, an
// unsigned integer of 0 to 999: above it `InvalidValue` at the member, anything but an unsigned
// integer, `null` included, `InvalidType` there, and on a `fixed_slots` layout `UnknownField`. The
// parser writes it right after `suppress_iou_milli`, as declared; a layout without it derives byte
// for byte as before. The tasks and targets are the made-up ones of `gate_503_list_d`.

use super::*;

const MEMBER: &str = "instance_suppress_iou_milli";
const POINTER: &str = "/candidate_layouts/0/instance_suppress_iou_milli";

// The layout `layout` writing the member as `milli`.
fn suppressing(mut layout: Value, milli: Value) -> Value {
    layout[MEMBER] = milli;
    layout
}

#[test]
fn instance_suppress_the_declaration_gate_takes_0_to_999_on_a_repeated_anchor_layout_only() {
    for milli in [0, 500, 999] {
        declaration_file_requests(&[task(suppressing(anchored(None), json!(milli)))])
            .unwrap_or_else(|error| panic!("{milli}: {error:?}"));
    }
    for written in [json!(1000), json!(70_000)] {
        assert_refused(
            &written.to_string(),
            suppressing(anchored(None), written.clone()),
            POINTER,
            ResourceDeclarationReason::InvalidValue,
        );
    }
    for written in [json!("500"), json!(0.5), json!(-1), Value::Null] {
        assert_refused(
            &written.to_string(),
            suppressing(anchored(None), written.clone()),
            POINTER,
            ResourceDeclarationReason::InvalidType,
        );
    }
    assert_refused(
        "a fixed_slots layout",
        suppressing(slotted(None), json!(500)),
        POINTER,
        ResourceDeclarationReason::UnknownField,
    );
}

#[test]
fn instance_suppress_the_derived_layout_carries_the_member_and_one_without_it_is_as_before() {
    let targets = HashMap::from([
        (
            "ui/row_marker".to_owned(),
            json!({"type": "template", "id": "ui/row_marker"}),
        ),
        (
            "state/row_open".to_owned(),
            json!({"type": "color", "id": "state/row_open"}),
        ),
    ]);
    let derived = |layout: Value| {
        let layouts = derive_candidate_layouts(&targets, &[task(layout)], "fixture")
            .unwrap_or_else(|error| panic!("the layout derives: {error:?}"));
        serde_json::to_string(&layouts).expect("the derived JSON")
    };
    let head = concat!(
        r#"[{"id":"layout/rows","page_id":"fixture/list_page","kind":"repeated_anchor","#,
        r#""anchor":"ui/row_marker","max_instances":4,"order":"top_to_bottom","#,
        r#""suppress_iou_milli":0,"#
    );
    let tail = concat!(
        r#""instance_rect":{"x":-2,"y":-2,"width":40,"height":12},"#,
        r#""click":{"x":10,"y":0,"width":20,"height":6},"#,
        r#""readable_band":{"x":0,"y":0,"width":96,"height":40},"#,
        r#""features":[{"name":"open","value":"passed","target":"state/row_open","#,
        r#""offset":{"x":30,"y":1}}]}]"#
    );
    assert_eq!(derived(anchored(None)), format!("{head}{tail}"));
    assert_eq!(
        derived(suppressing(anchored(None), json!(500))),
        format!("{head}\"{MEMBER}\":500,{tail}")
    );
}
