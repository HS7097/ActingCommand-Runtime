// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522: the anchors' cross-check of an installed game root. Use the CFL-2 source packs
// with both texts declaring the shared read's chain. The recognition targets of the slots are
// named only by their layout. No device, model or game asset is used.
use crate::gate_428_cfl2::{self as fixture, GAME, SERVER};
use crate::{StandardPackCheckRequest, StandardPackCheckResponse, check_standard_pack_root};
use actingcommand_contract::outcome::Category;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

const A: &str = "neutral.test.a";
const B: &str = "neutral.test.b";
const C: &str = "neutral.test.c";
const FEATURES: &str = "neutral.test.features";
const DIVERGENT: &str = "package_bundle_anchor_divergent";

fn check(ids: &[&str], configure: impl Fn(&str, &mut Value)) -> StandardPackCheckResponse {
    let temp = TempDir::new().expect("temporary directory");
    let root = temp.path().join("packages").join(GAME);
    let mut packs = Vec::new();
    for &id in ids {
        let directory = root.join(id);
        fixture::write_pack(&directory, id);
        let path = directory.join("resources/operations/task/task.json");
        let mut task: Value =
            serde_json::from_slice(&fs::read(&path).expect("read task")).expect("task JSON");
        if id != FEATURES {
            task["ocr_targets"][1]["preprocess"] = task["ocr_targets"][0]["preprocess"].clone();
        }
        configure(id, &mut task);
        let template = task.get("verify_templates").is_some();
        if template {
            let assets = directory.join("resources/operations/task/assets");
            fs::create_dir_all(&assets).expect("assets directory");
            fs::write(assets.join("mark.png"), crate::gate_522_c2a::mark_png()).expect("mark");
        }
        fs::write(path, serde_json::to_vec(&task).expect("task JSON")).expect("write task");
        packs.push(json!({
            "package_id": id, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{id}"), "file_count": if template { 4 } else { 3 }, "byte_count": 64
        }));
    }
    let index = json!({"schema_version": "actingcommand.bundle.v4", "game": GAME, "packs": packs});
    fs::write(root.join("bundle.json"), index.to_string()).expect("bundle index");
    if ids.contains(&FEATURES) {
        let pages = json!({
            "schema_version": "actingcommand.pages.v1", "game": GAME, "features": [FEATURES],
            "pages": [{"id": "home", "kind": "page"}, {"id": "page_b", "kind": "page"}]
        });
        fs::write(root.join("pages.json"), pages.to_string()).expect("page list");
    }
    let result = check_standard_pack_root(StandardPackCheckRequest { root })
        .unwrap_or_else(|error| panic!("standard-pack check: {}: {}", error.code, error.message));
    assert_eq!(result.status, "checked");
    for warning in &result.warnings {
        assert_eq!(warning.code().as_str(), DIVERGENT, "{warning:?}");
        assert_eq!(warning.category(), Category::Warning);
    }
    result
}

#[test]
fn anchors_each_later_pack_compares_with_the_first_once_across_pages() {
    // The registry orders the ids even when the index lists the packs in another order.
    for (second, expected) in [("right", &[B, C][..]), ("left", &[C][..])] {
        let checked = check(&[C, A, B], |id, task| {
            let word = match id {
                A => "left",
                B => second,
                _ => "bottom",
            };
            task["color_probes"][0]["display_anchor"] = json!(word);
            task["page_rules"]["page_b"]["optional"] = json!(["home_colour"]);
        });
        assert_eq!(checked.warnings.len(), expected.len());
        for (warning, &id) in checked.warnings.iter().zip(expected) {
            assert_eq!(
                Value::Object(warning.values().clone()),
                json!({
                    "package_id": id, "baseline_package_id": A,
                    "page_id": "home", "target_id": "home_colour", "member": "display_anchor",
                    "display_anchor": if id == B { second } else { "bottom" },
                    "baseline_display_anchor": "left"
                })
            );
        }
    }
}

#[test]
fn anchors_only_the_declared_side_names_a_word_and_equal_words_are_quiet() {
    // The feature pack is admitted first for pages.json, but A is first in the registry.
    for present in [A, FEATURES] {
        let checked = check(&[FEATURES, A], |id, task| {
            if id == present {
                task["color_probes"][0]["display_anchor"] = json!("center");
            }
        });
        assert_eq!(checked.warnings.len(), 1);
        let mut values = json!({
            "package_id": FEATURES, "baseline_package_id": A,
            "page_id": "home", "target_id": "home_colour", "member": "display_anchor"
        });
        let name = if present == A {
            "baseline_display_anchor"
        } else {
            "display_anchor"
        };
        values[name] = json!("center");
        assert_eq!(Value::Object(checked.warnings[0].values().clone()), values);
    }
    let same = check(&[A, B], |_, task| {
        task["color_probes"][0]["display_anchor"] = json!("left");
    });
    assert!(same.warnings.is_empty());

    // The pack accepts ids longer than an outcome can carry. Compare the full id and
    // return the position in the recognition pack rather than a truncated identifier.
    let long = "x".repeat(actingcommand_contract::outcome::NAME_MAX_BYTES + 1);
    let checked = check(&[A, B], |id, task| {
        task["color_probes"][0]["id"] = json!(long);
        task["page_rules"]["home"]["required"] = json!([long]);
        if id == B {
            task["color_probes"][0]["display_anchor"] = json!("left");
        }
    });
    assert_eq!(checked.warnings.len(), 1);
    assert_eq!(
        Value::Object(checked.warnings[0].values().clone()),
        json!({
            "package_id": B, "baseline_package_id": A, "page_id": "home",
            "json_pointer": "/targets/0", "member": "display_anchor", "display_anchor": "left"
        })
    );
}

#[test]
fn anchors_the_first_comparable_click_colour_check_and_layout_each_have_their_own_baseline() {
    let checked = check(&[A, B, C], |id, task| {
        // A has no click. B's click inherits right, C names right: the effective placement is
        // the same, but the declarations differ and the baseline of that member is B.
        let text = &mut task["ocr_targets"][0];
        text["display_anchor"] = json!("right");
        if id != A {
            text["click"] = json!({"x": 34, "y": 2, "width": 12, "height": 8});
        }
        task["verify_templates"] = json!([{
            "id": "mark", "template": "assets/mark.png",
            "region": {"mode":"rect", "rect":{"x":0, "y":0, "width":32, "height":20}},
            "color_check": {"region":{"mode":"rect","rect":{"x":2,"y":4,"width":2,"height":2}},
                            "expected": [1,2,3], "display_anchor": "top"}
        }]);
        task["page_rules"]["home"]["optional"] = json!(["mark"]);
        if id == C {
            task["ocr_targets"][0]["click_display_anchor"] = json!("right");
            task["verify_templates"][0]["color_check"]["display_anchor"] = json!("bottom");
            task["candidate_layouts"][0]["display_anchor"] = json!("center");
        }
    });
    let values = checked
        .warnings
        .iter()
        .map(|w| Value::Object(w.values().clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            json!({"package_id": C, "baseline_package_id": A, "page_id": "home", "target_id": "mark",
               "member": "color_check/display_anchor", "display_anchor": "bottom", "baseline_display_anchor": "top"}),
            json!({"package_id": C, "baseline_package_id": B, "page_id": "home", "target_id": "slot/a",
               "member": "click_display_anchor", "display_anchor": "right"}),
            json!({"package_id": C, "baseline_package_id": A, "page_id": "home", "layout_id": "layout/cells",
               "member": "display_anchor", "display_anchor": "center"}),
        ]
    );
}

#[test]
fn anchors_distinguish_pages_and_kinds_and_ignore_operations_own_clicks() {
    let checked = check(&[A, B, C], |id, task| {
        let mut other = task["color_probes"][0].clone();
        other["id"] = json!("other");
        other["display_anchor"] = json!(if id == A { "left" } else { "right" });
        task["color_probes"]
            .as_array_mut()
            .expect("colour probes")
            .push(other);
        // Required, so that no page is left with the text alone: that is another hint's.
        let page = if id == A { "page_b" } else { "home" };
        task["page_rules"][page]["required"]
            .as_array_mut()
            .expect("the page's targets")
            .push(json!("other"));
        if id == A {
            task["color_probes"][0]["display_anchor"] = json!("top");
            task["operations"][0]["click"]["display_anchor"] = json!("top_right");
        } else {
            let mut text = task["ocr_targets"][0].clone();
            text["id"] = json!("home_colour");
            text["display_anchor"] = json!(if id == B { "left" } else { "right" });
            task["ocr_targets"]
                .as_array_mut()
                .expect("OCR targets")
                .push(text);
            task["color_probes"]
                .as_array_mut()
                .expect("colour probes")
                .remove(0);
        }
    });
    assert_eq!(checked.warnings.len(), 1);
    assert_eq!(
        Value::Object(checked.warnings[0].values().clone()),
        json!({
            "package_id": C, "baseline_package_id": B, "page_id": "home",
            "target_id": "home_colour", "member": "display_anchor",
            "display_anchor": "right", "baseline_display_anchor": "left"
        })
    );
}

#[test]
fn anchors_a_root_without_words_keeps_the_whole_answer() {
    let checked = check(&[A, B], |_, _| {});
    let root = serde_json::to_string(&checked.root).expect("root");
    let models = serde_json::to_string(&checked.models).expect("models");
    let catalog = serde_json::to_string(&checked.catalog).expect("catalog");
    assert_eq!(
        serde_json::to_string(&checked).expect("answer"),
        format!(
            r#"{{"status":"checked","root":{root},"game":"{GAME}","root_files":["bundle.json"],"pack_count":2,"warnings":[],"models":{models},"catalog":{catalog}}}"#
        )
    );
}
