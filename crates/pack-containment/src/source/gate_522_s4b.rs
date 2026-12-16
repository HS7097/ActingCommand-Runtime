// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4b (`contracts/resource-declarations.md`, "A box's display anchor"): in a source
// pack the declaration gate takes `display_anchor`, one of the nine anchor words, on an
// `anchors[]`, `verify_templates[]`, `color_probes[]` (either kind) or `ocr_targets[]` entry whose
// region is a `rect` and on such an entry's rectangular `color_check`; the derived recognition pack
// carries each word where it was written, and a task without the member derives byte for byte as
// before. The gate refuses a value that is no word and a word outside the nine, the member beside
// a region that is no box of the entry's own and on a loading copy's target, and the name wherever
// this slice takes none (a target's `click`, an operation and its click, a check, a candidate
// layout, a navigation edge's click and a control point), each at the member, within a 64 x 24
// coordinate space.

use super::*;

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn rect(x: u32, y: u32, width: u32, height: u32) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}})
}

fn ocr(id: &str, region: Value) -> Value {
    json!({"id": id, "region": region, "languages": ["en"], "timeout_ms": 1000,
           "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
           "minimum_confidence": 0.9, "model_ref": "neutral-ocr-model",
           "model_sha256": MODEL_SHA256})
}

/// `entry` declaring the anchor `word`.
fn anchored(mut entry: Value, word: Value) -> Value {
    entry["display_anchor"] = word;
    entry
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

/// The recognition targets of a task, with the anchor of each where `anchors` says: a page
/// template under `top` whose colour check names `bottom_right`, a verify template under `left`, a
/// colour probe under `right` and a colour digest under `center`.
fn recognition_members(anchors: bool) -> Value {
    let word = |entry: Value, anchor: &str| {
        if anchors {
            anchored(entry, json!(anchor))
        } else {
            entry
        }
    };
    let mut mark = word(
        json!({"id": "mark", "template": "assets/mark.png", "region": rect(8, 4, 16, 8),
               "threshold": 0.9}),
        "top",
    );
    mark["color_check"] = json!({"region": rect(40, 4, 4, 4), "expected": [1, 2, 3]});
    if anchors {
        mark["color_check"]["display_anchor"] = json!("bottom_right");
    }
    json!({
        "anchors": [mark],
        "verify_templates": [word(
            json!({"id": "icon/left", "template": "assets/left.png", "region": rect(0, 8, 16, 8),
                   "threshold": 0.9}),
            "left",
        )],
        "color_probes": [
            word(
                json!({"id": "probe/right", "region": rect(48, 8, 8, 8), "expected": [1, 2, 3]}),
                "right",
            ),
            word(
                json!({"id": "shade/centre", "region": rect(24, 8, 16, 8),
                       "digest": {"algorithm": "color_digest.v1", "columns": 2, "rows": 2,
                                  "cells": "000000000000000000000000",
                                  "max_mean_milli": 100}}),
                "center",
            ),
        ]
    })
}

/// The recognition pack the parser derives from one task whose members are `members`.
fn derived_pack(members: Value) -> Value {
    let parser = OperationParser {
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
    };
    let files = ParseFiles {
        files: Arc::new(BTreeMap::new()),
        projection_bytes: Ok(None),
        projection_exists: Ok(false),
    };
    parser
        .build_pack(&files)
        .unwrap_or_else(|error| panic!("the derived pack: {}", error.message))
}

/// `value` with every `display_anchor` member taken out, wherever it stands.
fn without_anchors(value: &Value) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .filter(|(name, _)| name.as_str() != "display_anchor")
                .map(|(name, member)| (name.clone(), without_anchors(member)))
                .collect(),
        ),
        Value::Array(elements) => Value::Array(elements.iter().map(without_anchors).collect()),
        other => other.clone(),
    }
}

#[test]
fn s4b_the_source_gate_takes_the_word_and_the_pack_carries_it_where_it_was_written() {
    gate(recognition_members(true))
        .unwrap_or_else(|error| panic!("the anchors are taken: {}", error.message));
    let mut located = anchored(
        ocr("text/located", rect(0, 0, 64, 12)),
        json!("bottom_left"),
    );
    located["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                               "line_merge": {"gap_factor": 0}});
    gate(json!({"ocr_targets": [
        anchored(ocr("text/area", rect(4, 4, 24, 12)), json!("bottom")),
        located
    ]}))
    .unwrap_or_else(|error| panic!("the anchors of OCR targets are taken: {}", error.message));
    for anchor in actingcommand_contract::DisplayAnchor::ALL {
        gate(json!({"color_probes": [anchored(
            json!({"id": "probe/right", "region": rect(48, 8, 8, 8), "expected": [1, 2, 3]}),
            json!(anchor.word()),
        )]}))
        .unwrap_or_else(|error| panic!("{}: {}", anchor.word(), error.message));
    }

    let declared = derived_pack(recognition_members(true));
    let plain = derived_pack(recognition_members(false));
    let target = |id: &str| {
        declared["targets"]
            .as_array()
            .expect("the targets")
            .iter()
            .find(|target| target["id"] == id)
            .unwrap_or_else(|| panic!("no target {id}: {declared}"))
            .clone()
    };
    assert_eq!(target("page/mark")["display_anchor"], "top");
    assert_eq!(
        target("page/mark")["color_check"]["display_anchor"],
        "bottom_right"
    );
    assert_eq!(target("icon/left")["display_anchor"], "left");
    assert_eq!(target("probe/right")["display_anchor"], "right");
    assert_eq!(target("shade/centre")["type"], "color_digest");
    assert_eq!(target("shade/centre")["display_anchor"], "center");
    assert_eq!(without_anchors(&declared), plain);
    assert!(
        !plain.to_string().contains("display_anchor"),
        "a task without the member derives none: {plain}"
    );

    let area = anchored(ocr("text/area", rect(4, 4, 24, 12)), json!("bottom"));
    let derived = ocr_target_to_pack(&area).expect("the OCR target");
    assert_eq!(derived["display_anchor"], "bottom");
    assert_eq!(
        without_anchors(&derived),
        ocr_target_to_pack(&ocr("text/area", rect(4, 4, 24, 12))).expect("the plain OCR target")
    );
}

#[test]
fn s4b_the_source_gate_refuses_any_other_word_and_the_member_where_this_slice_takes_none() {
    let probe = |word: Value| {
        json!({"color_probes": [anchored(
            json!({"id": "probe/right", "region": rect(48, 8, 8, 8), "expected": [1, 2, 3]}),
            word,
        )]})
    };
    for (word, reason) in [
        (json!("middle"), "invalid_value"),
        (json!("CENTER"), "invalid_value"),
        (json!(3), "invalid_type"),
        (Value::Null, "invalid_type"),
    ] {
        assert_eq!(
            refused(gate(probe(word.clone()))),
            at("/color_probes/0/display_anchor", reason),
            "{word}"
        );
    }

    let relative = json!({"mode": "template_relative", "anchor_target_id": "page/mark",
                          "offset": {"x": 0, "y": 0}, "width": 8, "height": 8});
    let between = json!({"mode": "between_templates",
                         "left": {"anchor_target_id": "page/left", "inset": 2},
                         "right": {"anchor_target_id": "icon/right", "inset": 3},
                         "top": {"from": "right", "offset": -1}, "height": 14, "min_width": 10});
    let mut relative_check = json!({"id": "mark", "template": "assets/mark.png",
                                    "region": rect(8, 4, 16, 8)});
    relative_check["color_check"] = json!({"region": relative.clone(), "expected": [1, 2, 3],
                                           "display_anchor": "top"});
    let mut clicked = ocr("text/area", rect(4, 4, 24, 12));
    clicked["click"] = json!({"x": 4, "y": 4, "width": 8, "height": 8, "display_anchor": "top"});
    for (case, members, pointer, reason) in [
        (
            "a template over the whole frame",
            json!({"verify_templates": [anchored(
                json!({"id": "icon/left", "template": "assets/left.png",
                       "region": {"mode": "full_frame"}}),
                json!("left"),
            )]}),
            "/verify_templates/0/display_anchor",
            "unconsumed_field",
        ),
        (
            "a text area relative to a match",
            json!({"ocr_targets": [anchored(ocr("text/beside", relative), json!("top"))]}),
            "/ocr_targets/0/display_anchor",
            "unconsumed_field",
        ),
        (
            "a text area between two templates",
            json!({"ocr_targets": [anchored(ocr("text/between", between), json!("top"))]}),
            "/ocr_targets/0/display_anchor",
            "unconsumed_field",
        ),
        (
            "a colour check relative to its template",
            json!({"anchors": [relative_check]}),
            "/anchors/0/color_check/display_anchor",
            "unconsumed_field",
        ),
        (
            "a target's click",
            json!({"ocr_targets": [clicked]}),
            "/ocr_targets/0/click/display_anchor",
            "unknown_field",
        ),
        (
            "an operation",
            json!({"operations": [{"id": "open", "from": "home", "to": "list",
                                   "click": {"kind": "point", "x": 1, "y": 0},
                                   "display_anchor": "top"}]}),
            "/operations/0/display_anchor",
            "unknown_field",
        ),
        (
            "an operation's click",
            json!({"operations": [{"id": "open", "from": "home", "to": "list",
                                   "click": {"kind": "rect", "x": 0, "y": 0, "width": 4,
                                             "height": 4, "display_anchor": "top"}}]}),
            "/operations/0/click/display_anchor",
            "unknown_field",
        ),
        (
            "a check",
            json!({"checks": [{"id": "check/both", "all_of": ["probe/a", "probe/b"],
                               "display_anchor": "top"}]}),
            "/checks/0/display_anchor",
            "unknown_field",
        ),
        (
            "a candidate layout",
            json!({"candidate_layouts": [{"id": "list", "page_id": "home",
                                          "kind": "fixed_slots", "display_anchor": "top"}]}),
            "/candidate_layouts/0/display_anchor",
            "unknown_field",
        ),
    ] {
        assert_eq!(refused(gate(members)), at(pointer, reason), "{case}");
    }

    let navigation = |member: &str, entry: Value| {
        let mut document = json!({});
        document[member] = json!([entry]);
        validate_navigation_declarations(Path::new("navigation.json"), &document)
    };
    assert_eq!(
        refused(navigation(
            "navigation",
            json!({"id": "edge", "from_page": "home", "to_page": "list",
                   "click": {"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4,
                             "display_anchor": "top"}})
        )),
        at("/navigation/0/click/display_anchor", "unknown_field")
    );
    assert_eq!(
        refused(navigation(
            "control_points",
            json!({"name": "back", "x": 1, "y": 0, "display_anchor": "top"})
        )),
        at("/control_points/0/display_anchor", "unknown_field")
    );

    // A page's `required` names at least one template target (`parse_pack_loading` answers
    // `loading_page_invalid` otherwise), so the copy declares a spinner beside the probe.
    let copy = |probe: Value| {
        let copy = json!({
            "schema_version": "actingcommand.pack-loading.v1",
            "coordinate_space": {"width": 64, "height": 24},
            "max_ms": 30000,
            "anchors": [{"id": "loading/spinner", "template": "loading/spinner.png",
                         "region": rect(0, 8, 8, 8), "threshold": 0.8}],
            "color_probes": [probe],
            "pages": [{"id": "transition",
                       "required": ["loading/spinner", "loading/backdrop"]}]
        });
        let bytes = serde_json::to_vec(&copy).expect("the copy's JSON");
        let copy = actingcommand_contract::parse_pack_loading(&bytes).expect("a loading copy");
        declarations::validate_pack_loading_declarations(&copy, [64, 24], None)
    };
    let backdrop = json!({"id": "loading/backdrop", "region": rect(8, 8, 8, 8),
                          "expected": [8, 8, 8]});
    copy(backdrop.clone()).expect("a loading copy without the member");
    assert_eq!(
        refused(copy(anchored(backdrop, json!("top")))),
        at("/color_probes/0/display_anchor", "unconsumed_field")
    );
}

/// Fix round 1 (the independent review's item 3): a select step's scan holds exactly its members
/// (`SCAN_MEMBERS`), so the member written on a scan, beside every member a scan declares, is
/// refused as an unknown member at the member: this slice places no box of a scan by an anchor.
#[test]
fn s4b_the_source_gate_refuses_the_member_on_a_scan() {
    let step = json!({
        "id": "choose", "from": "list", "to": "detail",
        "select": {
            "layout_id": "layout/cards",
            "policy": {"path": "policies/cards.json"},
            "scan": {
                "identity_feature": "member", "axis": "vertical",
                "advance": {"kind": "drag",
                            "from": {"x": 8, "y": 16, "width": 16, "height": 4},
                            "to": {"x": 8, "y": 4, "width": 16, "height": 4},
                            "duration_ms": 1000,
                            "min_content_step_px": 8, "max_content_step_px": 12},
                "reposition": {"kind": "drag",
                               "from": {"x": 8, "y": 18, "width": 16, "height": 4},
                               "to": {"x": 8, "y": 2, "width": 16, "height": 4},
                               "duration_ms": 600, "max_content_step_px": 16},
                "settle": {"interval_ms": 200, "timeout_ms": 3000},
                "track": {"area": {"x": 0, "y": 4, "width": 64, "height": 20},
                          "edge_margin_px": 1,
                          "signature": {"rect": {"x": 0, "y": 0, "width": 8, "height": 8},
                                        "columns": 8, "rows": 8},
                          "signature_max_distance_milli": 3000,
                          "position_tolerance_px": 2, "min_overlap_instances": 3,
                          "spacing": {"max_axis_gap_px": 12, "columns": 6,
                                      "max_trailing_gap_px": 12, "max_cross_lead_px": 2,
                                      "max_cross_gap_px": 8}},
                "start": {"check": "check/list_start", "rewind": true},
                "end": {"check": "check/list_end"},
                "bounds": {"max_viewports": 80, "max_reposition_viewports": 40,
                           "max_ms": 240_000},
                "display_anchor": "top"
            }
        },
        "guard": {"page_id": "list", "target_id": "check/list_ready",
                  "expected_rect": {"x": 0, "y": 0, "width": 64, "height": 4}},
        "expect_after": {"page_id": "detail", "timeout_ms": 3000, "interval_ms": 200}
    });
    assert_eq!(
        refused(gate(json!({"operations": [step]}))),
        at("/operations/0/select/scan/display_anchor", "unknown_field")
    );
}
