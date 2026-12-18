// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"; `package` 51):
// in a source pack the declaration gate takes `display_anchor`, one of the nine anchor words, in an
// operation's click with a box or a point of its own (a point, a box, a long press, a drag, a drag
// with a vertical brake), and `click_display_anchor` beside an OCR target's `click`; the derived
// operation's click carries the word, and so does the navigation click a page change or a page
// operation derives from it (a segmented drag's none: the Lab never presses it), and the derived
// recognition pack carries the click's anchor on its target; a task without the members derives byte
// for byte as before. The navigation gate takes the word on an edge's, a page operation's and a
// control point's click of those kinds. Each gate refuses a value that is no word and a word outside
// the nine, and the member where no record or rule takes it: on a click that follows a found box
// (`target`, `target_center`, `offset`, a click a `rect_move` turns into an offset), on a path drag,
// on a navigation segmented drag and on one end of a navigation drag, and `click_display_anchor`
// beside no `click`, each at the member, within a 64 x 24 coordinate space.

use super::*;

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn rect(x: u32, y: u32, width: u32, height: u32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

fn ocr(id: &str) -> Value {
    json!({"id": id, "region": {"mode": "rect", "rect": rect(4, 4, 24, 12)},
           "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["7"],
           "case_sensitive": false, "minimum_confidence": 0.9, "model_ref": "neutral-ocr-model",
           "model_sha256": MODEL_SHA256})
}

/// `object` with `member` holding `word`.
fn with(mut object: Value, member: &str, word: Value) -> Value {
    object[member] = word;
    object
}

/// A 64 x 24 task of schema 0.9 whose members are `members`.
fn bundle(members: Value) -> Bundle {
    let mut data = json!({
        "schema_version": "0.9", "task_id": "task", "game": "neutral",
        "server_scope": ["test"], "coordinate_space": {"width": 64, "height": 24},
        "operations": []
    });
    for (member, value) in members.as_object().expect("the task's members") {
        data[member] = value.clone();
    }
    Bundle {
        task_id: "task".to_owned(),
        dir: PathBuf::from("resources/operations/task"),
        data,
    }
}

/// The source gate on a task whose members are `members`.
fn gate(members: Value) -> CliOutcome<()> {
    declaration_file_requests(&[bundle(members)]).map(|_| ())
}

/// The pointer and the reason of a refusal.
fn refused(outcome: CliOutcome<()>) -> (Value, Value) {
    let error = outcome.expect_err("the gate refuses it");
    assert_eq!(
        error.code, "resource_declaration_invalid",
        "{}",
        error.message
    );
    let issue = error.details.expect("declaration issue");
    (issue["field_path"].clone(), issue["reason"].clone())
}

fn at(pointer: &str, reason: &str) -> (Value, Value) {
    (Value::from(pointer), Value::from(reason))
}

/// The parser of one task whose members are `members`.
fn parser(members: Value) -> OperationParser {
    OperationParser {
        root: PathBuf::from("resources"),
        game: "neutral".to_owned(),
        server: "test".to_owned(),
        locale: "en".to_owned(),
        coordinate_space: json!({"width": 64, "height": 24}),
        defaults: json!({}),
        resource_ids: HashSet::new(),
        bundles: vec![bundle(members)],
        existing_navigation: None,
        maa_task_overlays: HashMap::new(),
    }
}

/// The trusted operation `id` from `home` to `to` (`null` for a page operation) whose click is
/// `click`.
fn operation(id: &str, to: Value, click: Value) -> Value {
    json!({"id": id, "from": "home", "to": to, "click": click,
           "unguarded_trusted_coordinate": true})
}

/// The operations of one task, each click with its anchor where `anchors` says: a point under
/// `top`, a box under `right`, a long press under `left`, a drag under `bottom` and a drag with a
/// vertical brake under `center`, each to a page of its own, and a page operation's box under
/// `bottom_right`.
fn operations(anchors: bool) -> Value {
    let word = |click: Value, anchor: &str| {
        if anchors {
            with(click, "display_anchor", json!(anchor))
        } else {
            click
        }
    };
    json!({"operations": [
        operation("tap", json!("a"), word(json!({"kind": "point", "x": 1, "y": 0}), "top")),
        operation("box", json!("b"), word(
            json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}), "right")),
        operation("hold", json!("c"), word(
            json!({"kind": "long_press", "x": 8, "y": 8, "duration_ms": 600}), "left")),
        operation("swipe", json!("d"), word(
            json!({"kind": "drag", "from": rect(0, 0, 4, 4), "to": rect(40, 8, 4, 4),
                   "duration_ms": 300}), "bottom")),
        operation("brake", json!("e"), word(
            json!({"kind": "single_touch_drag_with_vertical_brake_v1", "from": rect(40, 16, 4, 4),
                   "corner": rect(4, 16, 4, 4), "horizontal_duration_ms": 200,
                   "corner_hold_ms": 150, "brake_distance_px": 100,
                   "brake_duration_ms": 200}), "center")),
        operation("stay", Value::Null, word(
            json!({"kind": "rect", "x": 8, "y": 0, "width": 4, "height": 4}), "bottom_right")),
    ]})
}

/// `value` with every member named `member` taken out, wherever it stands.
fn without(value: &Value, member: &str) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .filter(|(name, _)| name.as_str() != member)
                .map(|(name, inner)| (name.clone(), without(inner, member)))
                .collect(),
        ),
        Value::Array(elements) => Value::Array(
            elements
                .iter()
                .map(|element| without(element, member))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The element of `list` whose member `key` is `id`.
fn entry<'v>(list: &'v Value, key: &str, id: &str) -> &'v Value {
    list.as_array()
        .expect("a list")
        .iter()
        .find(|element| element[key] == id)
        .unwrap_or_else(|| panic!("no {key} {id}: {list}"))
}

#[test]
fn s4d_the_source_gate_takes_an_inputs_own_anchor_and_the_derived_clicks_carry_it() {
    gate(operations(true))
        .unwrap_or_else(|error| panic!("the anchors are taken: {}", error.message));
    for anchor in actingcommand_contract::DisplayAnchor::ALL {
        gate(json!({"operations": [operation(
            "box",
            json!("b"),
            json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4,
                   "display_anchor": anchor.word()}),
        )]}))
        .unwrap_or_else(|error| panic!("{}: {}", anchor.word(), error.message));
    }

    let primitives = parser(operations(true))
        .build_primitives()
        .unwrap_or_else(|error| panic!("the primitives: {}", error.message));
    let click = |id: &str| entry(&primitives["primitives"], "id", id)["click"].clone();
    for (id, word) in [
        ("tap", "top"),
        ("box", "right"),
        ("hold", "left"),
        ("swipe", "bottom"),
        ("brake", "center"),
        ("stay", "bottom_right"),
    ] {
        assert_eq!(click(id)["display_anchor"], word, "{id}");
    }
    assert!(
        click("swipe").get("from_rect").is_some(),
        "the canonical drag"
    );
    let plain = parser(operations(false))
        .build_primitives()
        .expect("the plain primitives");
    assert_eq!(without(&primitives, "display_anchor"), plain);
    assert!(!plain.to_string().contains("display_anchor"), "{plain}");

    let navigation = parser(operations(true))
        .build_navigation()
        .unwrap_or_else(|error| panic!("the navigation: {}", error.message));
    let edge = |id: &str| entry(&navigation["navigation"], "id", id)["click"].clone();
    for (id, word) in [
        ("tap", "top"),
        ("box", "right"),
        ("hold", "left"),
        ("swipe", "bottom"),
    ] {
        assert_eq!(edge(id)["display_anchor"], word, "{id}");
    }
    assert!(
        edge("brake").get("display_anchor").is_none(),
        "a segmented drag's navigation click: {}",
        edge("brake")
    );
    assert_eq!(
        entry(&navigation["page_operations"], "id", "stay")["click"]["display_anchor"],
        "bottom_right"
    );
    let plain = parser(operations(false))
        .build_navigation()
        .expect("the plain navigation");
    assert_eq!(without(&navigation, "display_anchor"), plain);
    validate_navigation_declarations(Path::new("navigation.json"), &navigation)
        .unwrap_or_else(|error| panic!("the derived navigation: {}", error.message));

    let clicked = with(
        with(ocr("text/count"), "click", rect(4, 4, 8, 8)),
        "click_display_anchor",
        json!("bottom"),
    );
    gate(json!({"ocr_targets": [clicked.clone()]}))
        .unwrap_or_else(|error| panic!("the click's anchor is taken: {}", error.message));
    let derived = ocr_target_to_pack(&clicked).expect("the OCR target");
    assert_eq!(derived["click_display_anchor"], "bottom");
    assert_eq!(
        without(&derived, "click_display_anchor"),
        ocr_target_to_pack(&with(ocr("text/count"), "click", rect(4, 4, 8, 8)))
            .expect("the plain OCR target")
    );
}

#[test]
fn s4d_the_source_gate_refuses_another_word_and_an_own_anchor_where_none_is_taken() {
    let boxed = |word: Value| {
        json!({"operations": [operation(
            "box",
            json!("b"),
            json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4,
                   "display_anchor": word}),
        )]})
    };
    for (word, reason) in [
        (json!("middle"), "invalid_value"),
        (json!("Top"), "invalid_value"),
        (json!(3), "invalid_type"),
        (Value::Null, "invalid_type"),
    ] {
        assert_eq!(
            refused(gate(boxed(word.clone()))),
            at("/operations/0/click/display_anchor", reason),
            "{word}"
        );
    }

    let guard = json!({"page_id": "home", "target_id": "mark",
                       "expected_rect": rect(0, 0, 64, 24), "verify_template": "mark"});
    let followed = |click: Value| {
        json!({"operations": [{"id": "open", "from": "home", "to": "a",
                               "click": with(click, "display_anchor", json!("top")),
                               "guard": guard.clone()}]})
    };
    for (case, members) in [
        (
            "a target click",
            followed(json!({"kind": "target", "target_id": "mark"})),
        ),
        (
            "a target_center click",
            followed(json!({"kind": "target_center", "target_id": "mark"})),
        ),
        (
            "an offset click",
            followed(json!({"kind": "offset", "target_id": "mark",
                            "offset": rect(0, 4, 4, 4)})),
        ),
        (
            "a path drag",
            json!({"operations": [operation("trace", json!("a"), json!({
                "kind": "single_touch_path_drag_v1", "box": rect(0, 0, 40, 20), "turns": 2,
                "min_segment_px": 5, "duration_ms": 900, "corner_hold_ms": 0,
                "display_anchor": "top"}))]}),
        ),
        (
            "a click a rect_move turns into an offset",
            json!({"operations": [{"id": "open", "from": "home", "to": "a",
                                   "verify_template": "mark.png",
                                   "rect_move": rect(0, 4, 4, 4),
                                   "click": {"kind": "rect", "x": 0, "y": 0, "width": 4,
                                             "height": 4, "display_anchor": "top"}}]}),
        ),
    ] {
        assert_eq!(
            refused(gate(members)),
            at("/operations/0/click/display_anchor", "unconsumed_field"),
            "{case}"
        );
    }

    let unclicked = with(ocr("text/count"), "click_display_anchor", json!("bottom"));
    assert_eq!(
        refused(gate(json!({"ocr_targets": [unclicked]}))),
        at("/ocr_targets/0/click_display_anchor", "unconsumed_field")
    );
    let clicked = with(ocr("text/count"), "click", rect(4, 4, 8, 8));
    assert_eq!(
        refused(gate(json!({"ocr_targets": [with(
            clicked,
            "click_display_anchor",
            json!("middle")
        )]}))),
        at("/ocr_targets/0/click_display_anchor", "invalid_value")
    );
    assert_eq!(
        refused(gate(json!({"color_probes": [{"id": "probe/right",
                                               "region": {"mode": "rect",
                                                          "rect": rect(48, 8, 8, 8)},
                                               "expected": [1, 2, 3],
                                               "click_display_anchor": "top"}]}))),
        at("/color_probes/0/click_display_anchor", "unknown_field")
    );

    let navigation = |member: &str, entry: Value| {
        let mut document = json!({});
        document[member] = json!([entry]);
        validate_navigation_declarations(Path::new("navigation.json"), &document)
    };
    let edge = |click: Value| json!({"id": "edge", "from_page": "home", "to_page": "list", "click": click});
    for (member, entry) in [
        (
            "navigation",
            edge(
                json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4,
                        "display_anchor": "top"}),
            ),
        ),
        (
            "navigation",
            edge(
                json!({"kind": "drag", "from": {"kind": "rect", "x": 0, "y": 0, "width": 4,
                                                 "height": 4},
                        "to": {"kind": "rect", "x": 40, "y": 8, "width": 4, "height": 4},
                        "duration_ms": 300, "display_anchor": "left"}),
            ),
        ),
        (
            "page_operations",
            json!({"task_id": "task", "page": "home", "id": "stay",
                   "click": {"kind": "point", "point": "1,0", "display_anchor": "right"}}),
        ),
        (
            "control_points",
            json!({"name": "back",
                   "click": {"kind": "long_press", "x": 1, "y": 0, "duration_ms": 600,
                             "display_anchor": "bottom"}}),
        ),
    ] {
        navigation(member, entry.clone())
            .unwrap_or_else(|error| panic!("{member} {entry}: {}", error.message));
    }
    for (case, entry, pointer) in [
        (
            "an edge that follows a target",
            edge(json!({"kind": "target", "target_id": "mark", "display_anchor": "top"})),
            "/navigation/0/click/display_anchor",
        ),
        (
            "one end of a drag",
            edge(json!({"kind": "drag",
                        "from": {"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4,
                                 "display_anchor": "top"},
                        "to": {"kind": "rect", "x": 40, "y": 8, "width": 4, "height": 4},
                        "duration_ms": 300})),
            "/navigation/0/click/from/display_anchor",
        ),
        (
            "a segmented drag",
            edge(json!({"kind": "single_touch_drag_with_vertical_brake_v1",
                        "from_rect": rect(40, 16, 4, 4), "corner_rect": rect(4, 16, 4, 4),
                        "horizontal_duration_ms": 200, "corner_hold_ms": 150,
                        "brake_distance_px": 100, "brake_duration_ms": 200,
                        "display_anchor": "top"})),
            "/navigation/0/click/display_anchor",
        ),
    ] {
        assert_eq!(
            refused(navigation("navigation", entry)),
            at(pointer, "unconsumed_field"),
            "{case}"
        );
    }
}
