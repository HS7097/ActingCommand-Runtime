// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (contracts/package-reference.md, "Standard-pack root files"): `standard-pack check`
// and `package bundle` with a root file give one `package_bundle_page_brightness_unchecked` hint per
// page whose required targets a popup that darkens the screen does not fail, and refuse nothing.
//
// The feature package of the CFL-2 fixture, 64x24, its pages `home` and `page_b` each told by a
// color probe. Every target below is declared in every case, and the page rules (with an anchor of
// `home` in one gate) choose which of them a page requires. No clock is read and nothing sleeps.

use crate::gate_428_cfl2::{self as fixture, GAME, MODEL_REF, MODEL_SHA256, SERVER};
use crate::{
    PackageBundleRequest, StandardPackCheckRequest, StandardPackRootFiles,
    check_standard_pack_root, package_bundle,
};
use actingcommand_contract::outcome::{Category, Outcome};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const PACK: &str = "neutral.test.features";
const UNCHECKED: &str = "package_bundle_page_brightness_unchecked";

fn rect(x: u32, y: u32, width: u32, height: u32) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}})
}

// A template target `id` with the further `members`.
fn mark(id: &str, members: Value) -> Value {
    let mut target = json!({
        "id": id, "template": "assets/mark.png", "region": rect(0, 0, 32, 20)
    });
    for (member, value) in members.as_object().expect("the target's members") {
        target[member] = value.clone();
    }
    target
}

fn color_check() -> Value {
    json!({"color_check": {"region": rect(2, 4, 2, 2), "expected": [1, 2, 3]}})
}

// Writes the package with `rules` in place of the fixture's page rules of the same pages, and with
// `anchors`.
fn write_pack(directory: &Path, rules: &Value, anchors: &Value) {
    fixture::write_pack(directory, PACK);
    let task_directory = directory.join("resources/operations/task");
    let path = task_directory.join("task.json");
    let mut task: Value =
        serde_json::from_slice(&fs::read(&path).expect("read task")).expect("task JSON");
    let probes = task["color_probes"]
        .as_array_mut()
        .expect("the fixture's color probes");
    probes.push(json!({
        "id": "digest", "region": rect(8, 4, 40, 16),
        "digest": {"algorithm": "color_digest.v1", "columns": 2, "rows": 2,
                   "cells": "000000000000000000000000", "max_mean_milli": 100}
    }));
    probes.push(json!({
        "id": "share", "region": rect(8, 4, 40, 16),
        "share": {"colors": [[250, 210, 60], [200, 160, 40]], "tolerance": 16, "min_milli": 700}
    }));
    task["verify_templates"] = json!([
        mark("mark", json!({})),
        mark("mark/color", color_check()),
        mark(
            "mark/mean",
            json!({"luma_floor": {"mean_ratio_milli": 800}})
        ),
        mark(
            "mark/contrast",
            json!({"luma_floor": {"contrast_ratio_milli": 600}})
        ),
        mark("mark/no_floor", json!({"luma_floor": {}}))
    ]);
    task["ocr_targets"] = json!([{
        "id": "title", "region": rect(34, 2, 12, 8), "languages": ["en"], "timeout_ms": 1000,
        "match_mode": "exact", "expected": ["Title"], "case_sensitive": false,
        "minimum_confidence": 0.9, "model_ref": MODEL_REF, "model_sha256": MODEL_SHA256
    }]);
    task["checks"] = json!([
        {"id": "check/all_one", "all_of": ["mark", "home_colour"]},
        {"id": "check/all_none", "all_of": ["mark", "title"]},
        {"id": "check/any_one", "any_of": ["mark", "home_colour"]},
        {"id": "check/any_every", "any_of": ["mark/color", "home_colour"]}
    ]);
    task["anchors"] = anchors.clone();
    for (page, rule) in rules.as_object().expect("the pages' rules") {
        task["page_rules"][page] = rule.clone();
    }
    fs::write(path, serde_json::to_vec_pretty(&task).expect("task JSON")).expect("write task");
    let assets = task_directory.join("assets");
    fs::create_dir_all(&assets).expect("assets directory");
    fs::write(assets.join("mark.png"), crate::gate_522_c2a::mark_png()).expect("the template");
}

// The values of each warning of an answer, every one of which is the hint.
fn hints(warnings: &[Outcome]) -> Vec<Value> {
    warnings
        .iter()
        .map(|warning| {
            assert_eq!(warning.code().as_str(), UNCHECKED, "{warning:?}");
            assert_eq!(warning.category(), Category::Info);
            Value::Object(warning.values().clone())
        })
        .collect()
}

fn hint(page: &str, count: u32) -> Value {
    json!({"package_id": PACK, "page_id": page, "count": count})
}

// What `standard-pack check` tells of an installed root of the package alone, without `pages.json`;
// the root is checked in every case.
fn checked(rules: Value, anchors: Value) -> Vec<Value> {
    let temp = TempDir::new().expect("temporary directory");
    let root = temp.path().join("packages").join(GAME);
    write_pack(&root.join(PACK), &rules, &anchors);
    let index = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [{
            "package_id": PACK, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{PACK}"), "file_count": 4, "byte_count": 64
        }]
    });
    fs::write(root.join("bundle.json"), index.to_string()).expect("bundle index");
    let answer = check_standard_pack_root(StandardPackCheckRequest { root })
        .unwrap_or_else(|error| panic!("{rules}: {}: {}", error.code, error.message));
    assert_eq!(answer.status, "checked", "{rules}");
    hints(&answer.warnings)
}

// The same with `rule` for the page `home`, `page_b` told by its color, and no anchor.
fn home(rule: Value) -> Vec<Value> {
    checked(json!({"home": rule}), json!([]))
}

// A page that requires a template and a text alone is told of, by its id and how many targets it
// requires, and both tools go on: the root is checked and the bundle written.
#[test]
fn brightness_a_page_of_templates_and_texts_is_told_of_and_nothing_is_refused() {
    let rules = json!({"home": {"required": ["mark", "title"]}});
    assert_eq!(checked(rules.clone(), json!([])), [hint("home", 2)]);

    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    let table = json!({
        "schema_version": "actingcommand.applications.v1",
        "game": GAME,
        "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
    });
    fs::write(&applications, table.to_string()).expect("applications table");
    let packs_root = temp.path().join("sources");
    write_pack(&packs_root.join(PACK), &rules, &json!([]));
    let pages = temp.path().join("pages-source.json");
    let list = json!({
        "schema_version": "actingcommand.pages.v1",
        "game": GAME,
        "features": [PACK],
        "pages": [{"id": "home", "kind": "page"}, {"id": "page_b", "kind": "page"}]
    });
    fs::write(&pages, list.to_string()).expect("page list");
    let written = package_bundle(PackageBundleRequest {
        applications,
        packs_root,
        out: temp.path().join("bundle"),
        source: None,
        maintenance: None,
        root_files: StandardPackRootFiles {
            pages: Some(pages),
            ..StandardPackRootFiles::default()
        },
    })
    .unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert_eq!(hints(&written.warnings), [hint("home", 2)]);
}

// One required target that a darker screen fails is enough: a template with a color check or a
// floor, or a color probe of any of its three kinds. A `luma_floor` that sets no floor checks
// nothing, so the page is told of.
#[test]
fn brightness_one_required_target_that_checks_it_is_enough() {
    for target in [
        "mark/color",
        "mark/mean",
        "mark/contrast",
        "home_colour",
        "digest",
        "share",
    ] {
        let told = home(json!({"required": ["mark", "title", target]}));
        assert!(told.is_empty(), "{target}: {told:?}");
    }
    assert_eq!(
        home(json!({"required": ["mark/no_floor", "title"]})),
        [hint("home", 2)]
    );
}

// A color in an `any_of` group or among the forbidden targets does not count. A page told by such a
// group alone requires nothing and is not judged.
#[test]
fn brightness_any_of_groups_and_forbidden_targets_do_not_count() {
    for rule in [
        json!({"required": ["mark", "title"], "any_of": [["home_colour", "page_b_colour"]]}),
        json!({"required": ["mark", "title"], "forbidden": ["home_colour"]}),
    ] {
        assert_eq!(home(rule.clone()), [hint("home", 2)], "{rule}");
    }
    let told = home(json!({"any_of": [["mark", "title"]]}));
    assert!(told.is_empty(), "{told:?}");
}

// A page's anchor is one of its required targets: with a color check it is enough, without one it
// is counted beside the text.
#[test]
fn brightness_a_pages_anchor_is_a_required_target() {
    let rules = json!({"home": {"required": ["title"]}});
    let told = checked(rules.clone(), json!([mark("home", color_check())]));
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(
        checked(rules, json!([mark("home", json!({}))])),
        [hint("home", 2)]
    );
}

// A check that needs all its members counts when one of them does, and one that any member passes
// only when every member does.
#[test]
fn brightness_a_check_counts_by_its_mode() {
    for (check, expected) in [
        ("check/all_one", vec![]),
        ("check/all_none", vec![hint("home", 1)]),
        ("check/any_one", vec![hint("home", 1)]),
        ("check/any_every", vec![]),
    ] {
        assert_eq!(home(json!({"required": [check]})), expected, "{check}");
    }
}

// Two pages of one package are two hints, each with its own id and count, in page order.
#[test]
fn brightness_each_page_has_its_own_hint() {
    let rules = json!({
        "home": {"required": ["mark", "title"]},
        "page_b": {"required": ["title"]}
    });
    assert_eq!(
        checked(rules, json!([])),
        [hint("home", 2), hint("page_b", 1)]
    );
}
