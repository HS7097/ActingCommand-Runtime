// SPDX-License-Identifier: AGPL-3.0-only

// The share of an area's pixels near a few colors (`package` 58; `contracts/resource-declarations.md`,
// "a share of an area's pixels") in a source pack.
// - The declaration gate takes `share` on a `color_probes[]` entry of task schema 0.9 and refuses
//   each row of the contract's table at its pointer with its reason; a loading copy's probe takes
//   none.
// - A color probe's region past the coordinate space, of every task schema, is refused as a
//   digest's is.
// - The derived pack carries the share as a `color_share` target, at schema 0.7, after every older
//   kind; a task without one derives the literal it derived before.
// - A check's member, a guard's color probe, a slot's target and a field list's `start` and `end`
//   take the kind; a feature read at an offset does not.

use super::*;

fn rect(x: i64, y: i64, width: i64, height: i64) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}})
}

fn probe() -> Value {
    json!({"id": "tab/on", "region": rect(8, 4, 40, 16),
           "share": {"colors": [[250, 210, 60], [200, 160, 40]], "tolerance": 16,
                     "min_milli": 700}})
}

fn mean() -> Value {
    json!({"id": "tab/mean", "region": rect(8, 4, 40, 16), "expected": [250, 210, 60]})
}

/// The probe with `value` at `pointer`, a member's own pointer.
fn with(pointer: &str, value: Value) -> Value {
    let mut probe = probe();
    let (holder, member) = pointer.rsplit_once('/').expect("a member's pointer");
    probe
        .pointer_mut(holder)
        .unwrap_or_else(|| panic!("{holder} of the probe"))[member] = value;
    probe
}

/// The probe without the member at `pointer`.
fn without(pointer: &str) -> Value {
    let mut probe = probe();
    let (holder, member) = pointer.rsplit_once('/').expect("a member's pointer");
    probe
        .pointer_mut(holder)
        .and_then(Value::as_object_mut)
        .unwrap_or_else(|| panic!("{holder} of the probe"))
        .remove(member)
        .unwrap_or_else(|| panic!("{pointer} of the probe"));
    probe
}

/// A 64 x 24 task of `schema` whose members are `members`.
fn bundle(schema: &str, members: Value) -> Bundle {
    let mut data = json!({
        "schema_version": schema, "task_id": "task", "game": "neutral",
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

fn gate(schema: &str, probe: Value) -> CliOutcome<()> {
    declaration_file_requests(&[bundle(schema, json!({"color_probes": [probe]}))]).map(|_| ())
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
    (
        Value::from(format!("/color_probes/0{pointer}")),
        Value::from(reason),
    )
}

/// The recognition pack the parser derives from one task whose members are `members`.
fn derived_pack(schema: &str, members: Value) -> CliOutcome<Value> {
    let parser = OperationParser {
        root: PathBuf::from("resources"),
        game: "neutral".to_owned(),
        server: "test".to_owned(),
        locale: "en".to_owned(),
        coordinate_space: json!({"width": 64, "height": 24}),
        defaults: json!({}),
        resource_ids: HashSet::new(),
        bundles: vec![bundle(schema, members)],
        existing_navigation: None,
        maa_task_overlays: HashMap::new(),
    };
    parser.build_pack(&ParseFiles {
        files: Arc::new(BTreeMap::new()),
        projection_bytes: Ok(None),
        projection_exists: Ok(false),
    })
}

#[test]
fn color_share_d1_the_gate_refuses_each_row_of_the_table_at_its_pointer() {
    gate("0.9", probe()).unwrap_or_else(|error| panic!("the share is taken: {}", error.message));
    for (case, schema, probe, pointer, reason) in [
        (
            "an older task schema",
            "0.6",
            probe(),
            "/share",
            "unconsumed_field",
        ),
        (
            "beside expected",
            "0.9",
            with("/expected", json!([250, 210, 60])),
            "/share",
            "invalid_value",
        ),
        (
            "beside a digest",
            "0.9",
            with("/digest", json!({"algorithm": "color_digest.v1"})),
            "/share",
            "invalid_value",
        ),
        (
            "a max_distance",
            "0.9",
            with("/max_distance", json!(30)),
            "/max_distance",
            "unconsumed_field",
        ),
        (
            "alternatives",
            "0.9",
            with("/alternatives", json!([[1, 2, 3]])),
            "/alternatives",
            "unconsumed_field",
        ),
        (
            "the whole frame",
            "0.9",
            with("/region", json!({"mode": "full_frame"})),
            "/region/mode",
            "invalid_value",
        ),
        (
            "past the coordinate space",
            "0.9",
            with("/region", rect(30, 4, 40, 16)),
            "/region/rect",
            "invalid_value",
        ),
        (
            "a negative origin",
            "0.9",
            with("/region/rect/x", json!(-1)),
            "/region/rect/x",
            "invalid_value",
        ),
        (
            "no height",
            "0.9",
            with("/region/rect/height", json!(0)),
            "/region/rect/height",
            "invalid_value",
        ),
        (
            "colors that are no array",
            "0.9",
            with("/share/colors", json!("yellow")),
            "/share/colors",
            "invalid_type",
        ),
        (
            "no color",
            "0.9",
            with("/share/colors", json!([])),
            "/share/colors",
            "invalid_value",
        ),
        (
            "nine colors",
            "0.9",
            with(
                "/share/colors",
                (0..9).map(|level| json!([level, level, level])).collect(),
            ),
            "/share/colors",
            "invalid_value",
        ),
        (
            "a color twice",
            "0.9",
            with("/share/colors", json!([[1, 2, 3], [1, 2, 3]])),
            "/share/colors",
            "invalid_value",
        ),
        (
            "a color of two channels",
            "0.9",
            with("/share/colors", json!([[1, 2, 3], [1, 2]])),
            "/share/colors/1",
            "invalid_value",
        ),
        (
            "a channel above 255",
            "0.9",
            with("/share/colors", json!([[1, 2, 256]])),
            "/share/colors/0/2",
            "invalid_value",
        ),
        (
            "a tolerance that is no integer",
            "0.9",
            with("/share/tolerance", json!(16.5)),
            "/share/tolerance",
            "invalid_type",
        ),
        (
            "a tolerance above 32",
            "0.9",
            with("/share/tolerance", json!(33)),
            "/share/tolerance",
            "invalid_value",
        ),
        (
            "a tolerance above 255",
            "0.9",
            with("/share/tolerance", json!(300)),
            "/share/tolerance",
            "invalid_value",
        ),
        (
            "a share that is no integer",
            "0.9",
            with("/share/min_milli", json!("700")),
            "/share/min_milli",
            "invalid_type",
        ),
        (
            "a share of 0",
            "0.9",
            with("/share/min_milli", json!(0)),
            "/share/min_milli",
            "invalid_value",
        ),
        (
            "a share of 1000",
            "0.9",
            with("/share/min_milli", json!(1000)),
            "/share/min_milli",
            "invalid_value",
        ),
        // 40 x 16 holds 914 thousandths a pixel off, 3 x 12 holds 611.
        (
            "a share one pixel loses",
            "0.9",
            with("/share/min_milli", json!(915)),
            "/share/min_milli",
            "invalid_value",
        ),
        (
            "an area too thin for its share",
            "0.9",
            with("/region", rect(8, 4, 3, 12)),
            "/share/min_milli",
            "invalid_value",
        ),
        (
            "no colors member",
            "0.9",
            without("/share/colors"),
            "/share/colors",
            "missing_field",
        ),
        (
            "no tolerance",
            "0.9",
            without("/share/tolerance"),
            "/share/tolerance",
            "missing_field",
        ),
        (
            "no least share",
            "0.9",
            without("/share/min_milli"),
            "/share/min_milli",
            "missing_field",
        ),
        (
            "another member",
            "0.9",
            with("/share/max_milli", json!(900)),
            "/share/max_milli",
            "unknown_field",
        ),
    ] {
        assert_eq!(refused(gate(schema, probe)), at(pointer, reason), "{case}");
    }
    gate("0.9", with("/share/min_milli", json!(914)))
        .unwrap_or_else(|error| panic!("the most a pixel off leaves: {}", error.message));
}

#[test]
fn color_share_d2_a_loading_page_takes_none() {
    let copy = |mut probe: Value| {
        // A copy's target ids are `loading/<name>`.
        probe["id"] = json!("loading/on");
        let copy = json!({
            "schema_version": "actingcommand.pack-loading.v1",
            "coordinate_space": {"width": 64, "height": 24},
            "max_ms": 30000,
            "anchors": [{"id": "loading/spinner", "template": "loading/spinner.png",
                         "region": rect(0, 8, 8, 8), "threshold": 0.8}],
            "color_probes": [probe],
            "pages": [{"id": "transition", "required": ["loading/spinner", "loading/on"]}]
        });
        let bytes = serde_json::to_vec(&copy).expect("the copy's JSON");
        let copy = actingcommand_contract::parse_pack_loading(&bytes).expect("a loading copy");
        declarations::validate_pack_loading_declarations(&copy, [64, 24], None)
    };
    copy(mean()).unwrap_or_else(|error| panic!("a mean color is taken: {}", error.message));
    assert_eq!(refused(copy(probe())), at("/share", "unconsumed_field"));
}

#[test]
fn color_share_d3_a_colors_region_past_the_coordinate_space_is_refused_in_every_schema() {
    for schema in ["0.3", "0.6", "0.9"] {
        for (region, pointer) in [
            (rect(60, 4, 5, 4), "/region/rect"),
            (rect(4, 20, 4, 5), "/region/rect"),
            (rect(-1, 4, 4, 4), "/region/rect/x"),
            (rect(4, 4, 0, 4), "/region/rect/width"),
        ] {
            let mut probe = mean();
            probe["region"] = region.clone();
            assert_eq!(
                refused(gate(schema, probe)),
                at(pointer, "invalid_value"),
                "{schema}: {region}"
            );
        }
        let mut probe = mean();
        probe["region"] = rect(60, 20, 4, 4);
        gate(schema, probe).unwrap_or_else(|error| {
            panic!(
                "{schema}: a region that ends where the space does: {}",
                error.message
            )
        });
    }
}

#[test]
fn color_share_d4_the_pack_carries_the_share_at_schema_0_7_and_a_task_without_one_as_before() {
    let mut anchored = probe();
    anchored["display_anchor"] = json!("top");
    anchored["id"] = json!("tab/anchored");
    let pack = derived_pack(
        "0.9",
        json!({"color_probes": [probe(), mean(), anchored],
               "checks": [{"id": "check/on", "all_of": ["tab/on", "tab/mean"]}]}),
    )
    .unwrap_or_else(|error| panic!("the derived pack: {}", error.message));
    assert_eq!(pack["schema_version"], "0.7");
    let region = json!({"x": 8, "y": 4, "width": 40, "height": 16});
    assert_eq!(
        pack["targets"].to_string(),
        json!([
            {"type": "color", "id": "tab/mean", "region": region, "expected": [250, 210, 60]},
            {"type": "color_share", "id": "tab/on", "region": region,
             "colors": [[250, 210, 60], [200, 160, 40]], "tolerance": 16, "min_milli": 700},
            {"type": "color_share", "id": "tab/anchored", "region": region,
             "colors": [[250, 210, 60], [200, 160, 40]], "tolerance": 16, "min_milli": 700,
             "display_anchor": "top"},
            {"type": "composite", "id": "check/on", "mode": "all_of",
             "members": ["tab/on", "tab/mean"]}
        ])
        .to_string()
    );
    actingcommand_recognition_pack::load_pack_from_json_str(&pack.to_string())
        .expect("the derived pack is read");

    // Byte for byte what the parser derived before it knew a share.
    let before = derived_pack("0.9", json!({"color_probes": [mean()]}))
        .unwrap_or_else(|error| panic!("the derived pack: {}", error.message));
    assert_eq!(before["schema_version"], "0.6");
    assert_eq!(
        before["targets"].to_string(),
        r#"[{"type":"color","id":"tab/mean","region":{"x":8,"y":4,"width":40,"height":16},"expected":[250,210,60]}]"#
    );
}

#[test]
fn color_share_d5_a_guard_and_a_slot_take_the_kind_and_an_offset_does_not() {
    let guarded = |kind: &str| {
        validate_parsed_guard_references(
            &json!({"game": "neutral", "targets": [{"type": kind, "id": "tab/on"}]}),
            &json!({"pages": [{"id": "neutral/home"}]}),
            &json!({"primitives": [{
                "id": "open", "from": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "guard": {"page_id": "neutral/home", "target_id": "tab/on",
                          "expected_rect": {"x": 8, "y": 4, "width": 40, "height": 16},
                          "color_probe": "tab/on"}
            }]}),
        )
    };
    guarded("color_share").unwrap_or_else(|error| panic!("a guard: {}", error.message));
    guarded("ocr").expect_err("a guard's color probe is a color");

    let targets = HashMap::from([(
        "tab/on".to_owned(),
        json!({"type": "color_share", "id": "tab/on"}),
    )]);
    let layout = |feature: Value, slot_targets: Value| {
        bundle(
            "0.9",
            json!({
                "entry_page": "home",
                "candidate_layouts": [{
                    "id": "choices", "page_id": "home", "kind": "fixed_slots",
                    "features": [feature],
                    "slots": [{"rect": {"x": 8, "y": 4, "width": 40, "height": 16},
                               "click": {"x": 8, "y": 4, "width": 40, "height": 16},
                               "targets": slot_targets}]
                }]
            }),
        )
    };
    let derived = derive_candidate_layouts(
        &targets,
        &[layout(
            json!({"name": "lit", "value": "measure_milli"}),
            json!({"lit": "tab/on"}),
        )],
        "neutral",
    )
    .unwrap_or_else(|error| panic!("a slot's target: {}", error.message));
    assert_eq!(derived[0]["slots"][0]["targets"], json!({"lit": "tab/on"}));
    let error = derive_candidate_layouts(
        &targets,
        &[layout(
            json!({"name": "lit", "value": "passed", "target": "tab/on",
                   "offset": {"x": 0, "y": 0}}),
            json!({}),
        )],
        "neutral",
    )
    .expect_err("a feature read at an offset");
    let issue = error.details.expect("declaration issue");
    assert_eq!(
        (&issue["field_path"], &issue["reason"]),
        (
            &json!("/candidate_layouts/0/features/0/target"),
            &json!("invalid_value")
        )
    );
}

#[test]
fn color_share_d6_a_field_lists_start_and_end_take_the_kind() {
    let pack = json!({"targets": [
        {"id": "tab/on", "type": "color_share"},
        {"id": "tab/digest", "type": "color_digest"}
    ]});
    let lists = |target: &str| {
        [bundle(
            "0.9",
            json!({"field_lists": [{"id": "list_a", "start": {"required": [target]},
                                    "end": {"page_ids": ["last"], "forbidden": [target]}}]}),
        )]
    };
    validate_field_list_targets(&pack, &lists("tab/on"))
        .unwrap_or_else(|error| panic!("a share as a condition: {}", error.message));
    let error = validate_field_list_targets(&pack, &lists("tab/digest"))
        .expect_err("a digest is no condition");
    for pointer in [
        "/field_lists/0/start/required/0",
        "/field_lists/0/end/forbidden/0",
    ] {
        assert!(error.message.contains(pointer), "{}", error.message);
    }
}
