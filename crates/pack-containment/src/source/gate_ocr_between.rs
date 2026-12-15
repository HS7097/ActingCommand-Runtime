// SPDX-License-Identifier: AGPL-3.0-only

// An OCR target's region between two templates in a source pack (`contracts/ocr-fields.md`, "A
// region between two templates"; `contracts/resource-declarations.md`). The declaration gate takes
// it on an `ocr_targets[]` entry only, each member at its own pointer, within the task's 64 x 24
// coordinate space; the pack takes it as declared; a task read on its own takes both of its
// anchors from the tasks that declare them; a field's region is held to the coordinate space.

use super::*;

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn between() -> Value {
    json!({"mode": "between_templates",
           "left": {"anchor_target_id": "page/left", "inset": 2},
           "right": {"anchor_target_id": "icon/right", "inset": 3},
           "top": {"from": "right", "offset": -1}, "height": 14, "min_width": 10})
}

fn ocr(region: Value) -> Value {
    json!({"id": "text/between", "region": region, "languages": ["en"], "timeout_ms": 1000,
           "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
           "minimum_confidence": 0.9, "model_ref": "neutral-ocr-model",
           "model_sha256": MODEL_SHA256})
}

/// A 64 x 24 task of schema 0.9 that declares `member`.
fn bundle(member: &str, value: Value) -> Bundle {
    let mut data = json!({
        "schema_version": "0.9", "task_id": "task", "game": "neutral",
        "server_scope": ["test"], "coordinate_space": {"width": 64, "height": 24},
        "operations": []
    });
    data[member] = value;
    Bundle {
        task_id: "task".to_owned(),
        dir: PathBuf::from("resources/operations/task"),
        data,
    }
}

/// The source gate on a task that declares `member`.
fn gate(member: &str, value: Value) -> CliOutcome<()> {
    declaration_file_requests(&[bundle(member, value)]).map(|_| ())
}

/// The pointer and the reason of the gate's refusal.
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

/// A change to the region, the pointer below the region it is refused at, and the reason.
type Case<'a> = (&'a dyn Fn(&mut Value), &'a str, &'a str);

#[test]
fn between_the_source_gate_refuses_each_member_at_its_pointer() {
    gate("ocr_targets", json!([ocr(between())]))
        .unwrap_or_else(|error| panic!("the region is taken: {}", error.message));

    let region = "/ocr_targets/0/region";
    let cases: [Case<'_>; 19] = [
        (
            &|region: &mut Value| region["left"]["edge"] = json!("right"),
            "/left/edge",
            "unknown_field",
        ),
        (
            &|region: &mut Value| region["max_width"] = json!(40),
            "/max_width",
            "unknown_field",
        ),
        (
            &|region: &mut Value| {
                region.as_object_mut().expect("region").remove("min_width");
            },
            "/min_width",
            "missing_field",
        ),
        (
            &|region: &mut Value| {
                region.as_object_mut().expect("region").remove("right");
            },
            "/right",
            "missing_field",
        ),
        (
            &|region: &mut Value| region["left"] = json!("page/left"),
            "/left",
            "invalid_type",
        ),
        (
            &|region: &mut Value| region["left"]["anchor_target_id"] = json!(7),
            "/left/anchor_target_id",
            "invalid_type",
        ),
        (
            &|region: &mut Value| region["left"]["inset"] = json!("2"),
            "/left/inset",
            "invalid_type",
        ),
        (
            &|region: &mut Value| region["left"]["inset"] = json!(65),
            "/left/inset",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["right"]["anchor_target_id"] = json!("page/left"),
            "/right/anchor_target_id",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["top"]["from"] = json!("middle"),
            "/top/from",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["top"]["from"] = json!(1),
            "/top/from",
            "invalid_type",
        ),
        (
            &|region: &mut Value| region["top"]["offset"] = json!("up"),
            "/top/offset",
            "invalid_type",
        ),
        (
            &|region: &mut Value| region["top"]["offset"] = json!(2_147_483_648_i64),
            "/top/offset",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["top"]["offset"] = json!(25),
            "/top/offset",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["top"]["offset"] = json!(-25),
            "/top/offset",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["height"] = json!(0),
            "/height",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["height"] = json!(25),
            "/height",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["min_width"] = json!(65),
            "/min_width",
            "invalid_value",
        ),
        (
            &|region: &mut Value| region["min_width"] = json!(-1),
            "/min_width",
            "invalid_type",
        ),
    ];
    for (change, pointer, reason) in cases {
        let mut changed = between();
        change(&mut changed);
        assert_eq!(
            refused(gate("ocr_targets", json!([ocr(changed.clone())]))),
            at(&format!("{region}{pointer}"), reason),
            "{changed}"
        );
    }

    // Anywhere but an OCR target's region the mode is refused: a template's search region, a
    // colour probe's, a template's color check.
    let template = |extra: Value| {
        let mut template = json!({"id": "icon/right", "template": "assets/right.png",
                                  "region": {"mode": "full_frame"}});
        for (key, value) in extra.as_object().expect("members") {
            template[key] = value.clone();
        }
        template
    };
    for (member, value, pointer) in [
        (
            "verify_templates",
            json!([template(json!({"region": between()}))]),
            "/verify_templates/0/region/mode",
        ),
        (
            "color_probes",
            json!([{"id": "mark/colour", "region": between(), "expected": [1, 2, 3]}]),
            "/color_probes/0/region/mode",
        ),
        (
            "verify_templates",
            json!([template(
                json!({"color_check": {"region": between(), "expected": [1, 2, 3]}})
            )]),
            "/verify_templates/0/color_check/region/mode",
        ),
    ] {
        assert_eq!(
            refused(gate(member, value)),
            at(pointer, "invalid_value"),
            "{pointer}"
        );
    }
}

// The pack takes the region as declared, member for member; a member more is refused.
#[test]
fn between_the_region_passes_to_the_pack_as_declared() {
    assert_eq!(
        ocr_region_to_pack(&between()).expect("the pack's region"),
        between()
    );
    let target = ocr_target_to_pack(&ocr(between())).expect("the pack's target");
    assert_eq!(target["region"], between());
    let mut more = between();
    more["top"]["edge"] = json!("top");
    assert!(ocr_region_to_pack(&more).is_err());
}

// A task read on its own takes both anchors of its region from the tasks that declare them: the
// page anchor `left` (`page/left`) and the verify template `icon/right`, and nothing else of
// theirs.
#[test]
fn between_both_anchors_come_with_a_task_read_on_its_own() {
    let reader = bundle("ocr_targets", json!([ocr(between())]));
    let mut donor = bundle(
        "anchors",
        json!([{"id": "left", "template": "assets/left.png", "region": {"mode": "full_frame"}},
               {"id": "other", "template": "assets/other.png", "region": {"mode": "full_frame"}}]),
    );
    donor.task_id = "donor".to_owned();
    donor.data["task_id"] = json!("donor");
    donor.data["verify_templates"] = json!([
        {"id": "icon/right", "template": "assets/right.png", "region": {"mode": "full_frame"}},
        {"id": "icon/other", "template": "assets/other.png", "region": {"mode": "full_frame"}}
    ]);
    let parser = OperationParser {
        root: PathBuf::from("resources"),
        game: "neutral".to_owned(),
        server: "test".to_owned(),
        locale: "en".to_owned(),
        coordinate_space: json!({"width": 64, "height": 24}),
        defaults: json!({}),
        resource_ids: HashSet::new(),
        bundles: vec![reader.clone(), donor],
        existing_navigation: None,
        maa_task_overlays: HashMap::new(),
    };
    let dependencies = parser
        .relative_ocr_dependencies(&[reader])
        .expect("the donors");
    assert_eq!(dependencies.len(), 1);
    let ids = |list: &str| {
        array_field(&dependencies[0].data, list)
            .iter()
            .map(|row| row["id"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids("anchors"), [json!("left")]);
    assert_eq!(ids("verify_templates"), [json!("icon/right")]);
}

// A field's region between two templates is held to the coordinate space: its height and its
// least width.
#[test]
fn between_a_fields_region_keeps_within_the_coordinate_space() {
    let task = bundle("ocr_targets", json!([]));
    validate_post_admission_ocr_target_region(&task, "text/between", &ocr(between()))
        .expect("within the coordinate space");
    for (member, value) in [("height", 25), ("min_width", 65), ("height", 0)] {
        let mut region = between();
        region[member] = json!(value);
        assert!(
            validate_post_admission_ocr_target_region(&task, "text/between", &ocr(region)).is_err(),
            "{member} {value}"
        );
    }
}
