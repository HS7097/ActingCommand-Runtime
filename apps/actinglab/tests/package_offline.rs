// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::{
    MAX_READONLY_OBSERVATION_ARTIFACT_BYTES, MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::validate_lab_package_bytes;
use actingcommand_pack_containment::DEFAULT_MAX_COMPRESSED_BYTES;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;
use zip::{ZipArchive, ZipWriter, write::FileOptions};

#[test]
fn package_dry_run_binds_inputs_and_writes_a_deterministic_offline_bundle() {
    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    let first = fixture.run(&[], "first.result.zip");
    assert_success(&first, "would_click");

    let first_path = fixture.temp.path().join("first.result.zip");
    let record = read_result_record(&first_path);
    assert_eq!(
        record["schema_version"],
        "actingcommand.offline-simulation.v1"
    );
    assert_eq!(record["mode"], "offline_simulation");
    assert_eq!(record["executed"], false);
    assert_eq!(record["production_global_ledger_written"], false);
    // Workflow #336 PKG-S4 (option 丙): the record names its package by `package_id`, no digest.
    assert_eq!(record["package_label"], "neutral.semantic.task");
    assert!(record.get("package_sha256").is_none());
    let decision_fingerprint = record["decision_fingerprint"].as_str().unwrap();
    assert_eq!(decision_fingerprint.len(), 64);
    assert!(
        decision_fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    );
    assert_eq!(
        record["simulation"]["decision_fingerprint"],
        decision_fingerprint
    );
    assert_eq!(
        envelope_data(&first)["decision_fingerprint"],
        decision_fingerprint
    );
    // Workflow #336 PKG-S1: the simulation result names its package by `package_id` only.
    assert!(record["simulation"].get("package_sha256").is_none());
    assert_eq!(record["simulation"]["entry_count"], 6);
    assert_eq!(record["simulation"]["task_count"], 1);
    assert_eq!(record["simulation"]["capture_count"], 1);
    assert_eq!(
        record["simulation"]["post_admission_ocr"],
        json!({
            "declared": false,
            "executed": false,
            "pending_real_execution": false
        })
    );
    assert_eq!(record["loaded"]["validation"]["status"], "valid");
    assert_eq!(record["loaded"]["task_count"], 1);
    assert_eq!(record["loaded"]["entries"].as_array().unwrap().len(), 6);
    assert_eq!(
        record["loaded"]["validation"]["resources"]["navigation"],
        "resources/navigation/neutral.test.navigation.json"
    );
    let runtime_head = record["runtime_head"].as_str().unwrap();
    assert_eq!(runtime_head.len(), 40);
    assert!(runtime_head.bytes().all(|byte| byte.is_ascii_hexdigit()));

    let second = fixture.run(&[], "second.result.zip");
    assert_success(&second, "would_click");
    let second_path = fixture.temp.path().join("second.result.zip");
    assert_eq!(
        fs::read(first_path).unwrap(),
        fs::read(second_path).unwrap()
    );
    assert_eq!(
        envelope_data(&first)["result_zip_sha256"],
        envelope_data(&second)["result_zip_sha256"]
    );
}

// Workflow #336 PKG-S4 (forced compromise T-01; M-PKG v1.1 §4.5): `package dry-run` reads its
// package by its path as PKG-S1's loader does, so a content directory, which it refused with
// `missing package entry: resources/manifest.json` before, is simulated like a package file;
// no digest is given or reported.
#[test]
fn s4_package_dry_run_simulates_a_content_directory() {
    let temp = TempDir::new().unwrap();
    let package = temp.path().join("neutral.semantic.source");
    let control = json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": "neutral.semantic.source",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 10,
        "timeout_ms": 100,
        "max_steps": 2
    });
    let probe = |id: &str, expected: [u8; 3]| {
        json!({
            "id": id,
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "neutral content directory fixture",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("home_red", [255, 0, 0]), probe("terminal_blue", [0, 0, 255])],
        "page_rules": {
            "home": {"required": ["home_red"]},
            "terminal": {"required": ["terminal_blue"]}
        },
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [{
            "id": "open_terminal",
            "purpose": "exercise the content-directory dry run",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let file = package.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }
    let fixture = temp.path().join("fixture.png");
    fs::write(&fixture, home_frame(true)).unwrap();
    let out = temp.path().join("content-directory.result.zip");

    let output = run_actinglab(
        &temp,
        [
            OsString::from("--json"),
            OsString::from("package"),
            OsString::from("dry-run"),
            OsString::from("--package"),
            package.as_os_str().to_owned(),
            OsString::from("--fixture"),
            fixture.as_os_str().to_owned(),
            OsString::from("--out"),
            out.as_os_str().to_owned(),
        ],
    );

    assert_success(&output, "would_click");
    assert_eq!(
        envelope_data(&output)["package_label"],
        "neutral.semantic.source"
    );
    let record = read_result_record(&out);
    assert_eq!(record["package_label"], "neutral.semantic.source");
    assert!(record.get("package_sha256").is_none());
}

// Workflow #522 BOOK-B6 (`contracts/resource-readings.md`, "Bookings", "The Lab's checks"): the dry
// run of a package that books lists its bookings as declared, pending a real run, in its answer, in
// its result file and in the details of a refused decision; nothing is booked or added up, and the
// decision and its fingerprint are those of the same package without them, whose answer and result
// have no such member.
#[test]
fn book_b6_d1_package_dry_run_lists_the_bookings_a_real_run_books() {
    let bookings = json!([
        {"id": "spent", "fact_key": "resource.neutral_a", "direction": "consume", "amount": 30,
         "per": {"operation_id": "open_terminal"}, "on_outcomes": ["done"], "max_runs": 8},
        {"id": "got", "fact_key": "inventory.neutral_b", "direction": "gain", "amount": 5,
         "per": "run", "on_outcomes": ["done"], "max_runs": 4}
    ]);
    let pending = json!({"executed": false, "pending_real_execution": true, "bookings": bookings});
    let temp = TempDir::new().unwrap();

    let (output, out) = dry_run_booker(&temp, "books", Some(&bookings), home_frame(true));
    assert_success(&output, "would_click");
    assert_eq!(envelope_data(&output)["resource_bookings"], pending);
    let mut books = read_result_record(&out)["simulation"].clone();
    assert_eq!(books["resource_bookings"], pending);
    assert_eq!(
        books["post_admission_ocr"],
        json!({"declared": false, "executed": false, "pending_real_execution": true})
    );

    let (output, out) = dry_run_booker(&temp, "plain", None, home_frame(true));
    assert_success(&output, "would_click");
    let answer = envelope_data(&output);
    assert!(answer.get("resource_bookings").is_none(), "{answer}");
    let plain = read_result_record(&out)["simulation"].clone();
    books.as_object_mut().unwrap().remove("resource_bookings");
    books["post_admission_ocr"]["pending_real_execution"] = json!(false);
    assert_eq!(books, plain);

    let (output, out) = dry_run_booker(
        &temp,
        "refused",
        Some(&bookings),
        solid_frame_1x1([255, 0, 0]),
    );
    assert_refusal_receipt(&output, &out, "display_map_unresolved");
    assert_eq!(envelope(&output)["details"]["resource_bookings"], pending);
}

/// The dry run, in the directory `case` of `temp`, of a content directory of one tap from `home` to
/// `terminal` that ends `done` and declares `bookings` when given, over `fixture_png`: its output
/// and the path of its result file.
fn dry_run_booker(
    temp: &TempDir,
    case: &str,
    bookings: Option<&Value>,
    fixture_png: Vec<u8>,
) -> (Output, PathBuf) {
    let case = temp.path().join(case);
    let package = case.join("neutral.semantic.booker");
    let probe = |id: &str, expected: [u8; 3]| {
        json!({
            "id": id,
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "neutral booking fixture",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("home_red", [255, 0, 0]), probe("terminal_blue", [0, 0, 255])],
        "page_rules": {
            "home": {"required": ["home_red"]},
            "terminal": {"required": ["terminal_blue"]}
        },
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [{
            "id": "open_terminal",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }],
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "done", "effect": "no_designated_effect",
             "terminal_pages": ["terminal"]}
        ]}
    });
    if let Some(bookings) = bookings {
        task["resource_bookings"] = bookings.clone();
    }
    for (path, value) in [
        (
            "control.json",
            json!({
                "schema_version": "Lab-1y.control.v2",
                "package_id": "neutral.semantic.booker",
                "execution_mode": "navigable_route",
                "game": "neutral",
                "server": "test",
                "resolution": {"width": 2, "height": 1},
                "entry_task_id": "task",
                "capture_interval_ms": 10,
                "step_timeout_ms": 600,
                "timeout_ms": 8000,
                "max_steps": 2
            }),
        ),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let file = package.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }
    let fixture = case.join("fixture.png");
    fs::write(&fixture, fixture_png).unwrap();
    let out = case.join("result.zip");
    let output = run_actinglab(
        temp,
        [
            OsString::from("--json"),
            OsString::from("package"),
            OsString::from("dry-run"),
            OsString::from("--package"),
            package.as_os_str().to_owned(),
            OsString::from("--fixture"),
            fixture.as_os_str().to_owned(),
            OsString::from("--out"),
            out.as_os_str().to_owned(),
        ],
    );
    (output, out)
}

#[test]
fn package_dry_run_admits_schema_0_7_through_the_formal_parser() {
    let fixture = TestFixture::new(
        PackageOptions {
            operation_schema: "0.7",
            post_admission_ocr: true,
            click_kind: "rect",
            drag_fields: DragFields::Canonical,
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    let output = fixture.run(&[], "schema-0.7.zip");
    assert_success(&output, "would_click");

    let record = read_result_record(&fixture.temp.path().join("schema-0.7.zip"));
    assert_eq!(record["executed"], false);
    assert_eq!(record["production_global_ledger_written"], false);
}

#[test]
fn package_dry_run_defers_declared_ocr_without_provider_and_reports_it_explicitly() {
    let operator = TestFixture::new(
        PackageOptions {
            operation_schema: "0.7",
            post_admission_ocr: true,
            post_admission_ocr_page: "home",
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    let operator_output = operator.run(&[], "operator.result.zip");
    assert_success(&operator_output, "would_click");
    assert_eq!(
        envelope_data(&operator_output)["decision"]["operation_label"],
        "open_terminal"
    );
    assert_deferred_post_admission_ocr(&envelope_data(&operator_output)["post_admission_ocr"]);
    let operator_record = read_result_record(&operator.temp.path().join("operator.result.zip"));
    assert_deferred_post_admission_ocr(&operator_record["simulation"]["post_admission_ocr"]);

    let terminal = TestFixture::new(
        PackageOptions {
            operation_schema: "0.7",
            post_admission_ocr: true,
            ..PackageOptions::default()
        },
        terminal_frame(),
    );
    let terminal_output = terminal.run(&[], "terminal.result.zip");
    assert_success(&terminal_output, "would_complete");
    assert_deferred_post_admission_ocr(&envelope_data(&terminal_output)["post_admission_ocr"]);
    let terminal_record = read_result_record(&terminal.temp.path().join("terminal.result.zip"));
    assert_deferred_post_admission_ocr(&terminal_record["simulation"]["post_admission_ocr"]);
}

// Workflow #396 LAB-3: this actinglab runs outside an installation, so it has no OCR model. The
// replay of a package with an OCR target keeps its decision and its exit code, and reports the
// OCR state as unavailable under lab_ocr_unavailable without failing.
#[test]
fn package_dry_run_without_an_ocr_model_keeps_its_decision_and_reports_ocr_unavailable() {
    let fixture = TestFixture::new(
        PackageOptions {
            operation_schema: "0.7",
            post_admission_ocr: true,
            post_admission_ocr_page: "home",
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    let output = fixture.run(&[], "no-ocr-model.result.zip");
    assert_success(&output, "would_click");
    let data = envelope_data(&output);
    assert_eq!(data["decision"]["operation_label"], "open_terminal");
    let ocr = &data["ocr"];
    assert_eq!(ocr["available"], false);
    assert_eq!(ocr["execution_provider"], "cpu");
    let outcome = &ocr["unavailable"]["outcome"];
    assert_eq!(outcome["code"], "lab_ocr_unavailable");
    assert_eq!(outcome["category"], "error");
    assert_eq!(outcome["causes"][0]["code"], "lab_ocr_vision_unconfigured");
}

// Defect: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5553755777
#[test]
fn package_dry_run_admits_fields_and_defers_ocr_through_typed_runtime_validation() {
    let source = package(PackageOptions {
        operation_schema: "0.7",
        post_admission_ocr: true,
        ..PackageOptions::default()
    });
    let mut archive = ZipArchive::new(Cursor::new(source)).unwrap();
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_owned();
        let value: Value = serde_json::from_reader(&mut entry).unwrap();
        entries.push((name, value));
    }
    let task_index = entries
        .iter()
        .position(|(name, _)| name == "resources/operations/task/task.json")
        .unwrap();
    let pack_index = entries
        .iter()
        .position(|(name, _)| name == "resources/recognition/neutral.test.pack.json")
        .unwrap();
    let mut count_target = entries[pack_index].1["targets"][3].clone();
    count_target["id"] = json!("fixture/count");
    entries[pack_index].1["targets"]
        .as_array_mut()
        .unwrap()
        .push(count_target);
    let task = &mut entries[task_index].1;
    let dictionary = task["post_admission_ocr"]["truth_set"].clone();
    task["schema_version"] = json!("0.8");
    task["post_admission_ocr"] = json!({
        "mode": "fields_v1", "page_ids": ["home", "terminal"],
        "fields": [
            {"id":"name","group":"item","target_id":"fixture/ocr","required":true,
             "privacy":"personal","trim":"whitespace_v1",
             "value":{"type":"dictionary_entry","dictionary":dictionary}},
            {"id":"count","group":"item","target_id":"fixture/count","required":true,
             "privacy":"public","trim":"whitespace_v1",
             "value":{"type":"unsigned_integer","min":0,"max":u64::MAX}}
        ],
        "limits":{"max_frames":2,"max_items":16,"max_string_bytes":64,
                  "max_total_bytes":4096,"max_truth_entries":16},
        "outcome_key":"fields_recorded"
    });
    task["scheduling_outcome"] = json!({"mappings":[{
        "outcome_key":"fields_recorded","effect":"no_designated_effect",
        "terminal_pages":["terminal"]
    }]});
    let encode = |entries: &[(String, Value)]| {
        zip_entries(
            &entries
                .iter()
                .map(|(name, value)| (name.as_str(), value.clone()))
                .collect::<Vec<_>>(),
        )
    };
    for (zero_input, at_terminal, decision) in [
        (false, false, "would_click"),
        (false, true, "would_complete"),
        (true, false, "would_complete"),
    ] {
        let mut valid = entries.clone();
        if zero_input {
            let task = &mut valid[task_index].1;
            task["operations"] = json!([]);
            task["target_page"] = json!("home");
            task["post_admission_ocr"]["page_ids"] = json!(["home"]);
            task["scheduling_outcome"]["mappings"][0]["terminal_pages"] = json!(["home"]);
        }
        let frame = if at_terminal {
            terminal_frame()
        } else {
            home_frame(true)
        };
        let fixture = TestFixture::from_bytes(encode(&valid), frame);
        let output = fixture.run(&[], "fields.result.zip");
        assert_success(&output, decision);
        assert_deferred_post_admission_ocr(&envelope_data(&output)["post_admission_ocr"]);
        let record = read_result_record(&fixture.temp.path().join("fields.result.zip"));
        assert_deferred_post_admission_ocr(&record["simulation"]["post_admission_ocr"]);
        assert_eq!(record["loaded"]["validation"]["status"], "valid");
        assert!(
            record["loaded"]["validation"]
                .get("externally_verified")
                .is_none()
        );
        assert_eq!(
            record["loaded"]["validation"]["resources"]["operation_count"],
            usize::from(!zero_input)
        );
        assert_eq!(record["simulation"]["capture_count"], 1);
        assert_eq!(record["executed"], false);
        assert_eq!(record["production_global_ledger_written"], false);
        assert!(record.get("official_ocr_fields_projection").is_none());
    }
    for case in 0..10 {
        let mut invalid = entries.clone();
        let task = &mut invalid[task_index].1;
        match case {
            0 => task["post_admission_ocr"]["fields"][0]["target_id"] = json!("missing"),
            // Workflow #336 PKG-S2 (model M-PKG v1.1 §4.3, D5): a dictionary pin is ignored,
            // whatever its value; the reference without its path is refused.
            1 => {
                task["post_admission_ocr"]["fields"][0]["value"]["dictionary"]
                    .as_object_mut()
                    .unwrap()
                    .remove("path");
            }
            2 => {
                task["post_admission_ocr"]["fields"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("privacy");
            }
            3 => task["post_admission_ocr"]["fields"][0]["privacy"] = json!("unknown"),
            4 => {
                task.as_object_mut().unwrap().remove("post_admission_ocr");
            }
            5 => task["post_admission_ocr"]["unexpected"] = json!(true),
            6 => {
                task.as_object_mut().unwrap().remove("scheduling_outcome");
            }
            7 => task["operations"] = json!([]),
            8 => task["scheduling_outcome"]["designated_operation"] = json!("missing"),
            _ => {
                task["post_admission_ocr"]["fields"][1]["value"] =
                    json!({"type":"unsigned_integer","min":2,"max":1});
            }
        }
        let fixture = TestFixture::from_bytes(encode(&invalid), home_frame(true));
        let output = fixture.run(&[], "invalid-fields.zip");
        assert_error_code(&output, "package_invalid");
        assert!(!fixture.temp.path().join("invalid-fields.zip").exists());
    }
    // Workflow #336 PKG-S1 (model M-PKG v1.1 S1-T4): a well-formed dictionary SHA-256 that names
    // other bytes is admitted and the run is evaluated as usual; the pin is compared with nothing.
    let mut unrelated_pin = entries.clone();
    let task = &mut unrelated_pin[task_index].1;
    task["post_admission_ocr"]["fields"][0]["value"]["dictionary"]["sha256"] =
        json!("0".repeat(64));
    let fixture = TestFixture::from_bytes(encode(&unrelated_pin), home_frame(true));
    let output = fixture.run(&[], "unrelated-pin.zip");
    assert_success(&output, "would_click");
    assert_deferred_post_admission_ocr(&envelope_data(&output)["post_admission_ocr"]);
    let mut required = entries.clone();
    let pages_index = required
        .iter()
        .position(|(name, _)| name == "resources/recognition/neutral.test.pages.json")
        .unwrap();
    required[pages_index].1["pages"][0]["required"] = json!([]);
    required[pages_index].1["pages"][0]["any_of"] = json!([["page/home"]]);
    let task = &mut required[task_index].1;
    task["entry_page"] = json!("neutral/home");
    task["post_admission_ocr"]["page_ids"] = json!(["terminal"]);
    task["scheduling_outcome"]["designated_operation"] = task["operations"][0]["id"].clone();
    task["scheduling_outcome"]["mappings"][0]["effect"] = json!("designated_effect_completed");
    for at_terminal in [false, true] {
        let fixture = TestFixture::from_bytes(
            encode(&required),
            if at_terminal {
                terminal_frame()
            } else {
                home_frame(true)
            },
        );
        let output = fixture.run(&[], "required-entry.zip");
        if at_terminal {
            assert_refusal_receipt(
                &output,
                &fixture.temp.path().join("required-entry.zip"),
                "contained_task_home_entry_not_matched",
            );
        } else {
            assert_success(&output, "would_click");
        }
        let record = read_result_record(&fixture.temp.path().join("required-entry.zip"));
        assert_eq!(record["simulation"]["capture_count"], 1);
        assert_deferred_post_admission_ocr(&record["simulation"]["post_admission_ocr"]);
        assert_eq!(record["executed"], false);
        assert_eq!(record["production_global_ledger_written"], false);
        assert!(record.get("official_ocr_fields_projection").is_none());
    }
}

#[test]
fn package_adapter_accepts_legacy_drag_field_aliases() {
    let bytes = package(PackageOptions {
        operation_schema: "0.7",
        post_admission_ocr: true,
        click_kind: "rect",
        drag_fields: DragFields::LegacyAliases,
        ..PackageOptions::default()
    });
    let loaded = validate_lab_package_bytes("legacy-drag-aliases.zip", &bytes).unwrap();
    assert_eq!(loaded.task_count, 1);
}

#[test]
fn package_dry_run_rejects_incomplete_or_ambiguous_canonical_drag_fields() {
    for (name, drag_fields) in [
        ("missing-from", DragFields::MissingFrom),
        ("missing-to", DragFields::MissingTo),
        ("canonical-and-aliases", DragFields::CanonicalAndAliases),
    ] {
        let fixture = TestFixture::new(
            PackageOptions {
                operation_schema: "0.7",
                post_admission_ocr: true,
                click_kind: "rect",
                drag_fields,
                ..PackageOptions::default()
            },
            home_frame(true),
        );
        assert_error_code(&fixture.run(&[], &format!("{name}.zip")), "package_invalid");
    }
}

#[test]
fn package_dry_run_rejects_malformed_schema_0_7_in_the_formal_parser() {
    let fixture = TestFixture::new(
        PackageOptions {
            operation_schema: "0.7",
            post_admission_ocr: true,
            malformed_post_admission_ocr: true,
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    let output = fixture.run(&[], "malformed-schema-0.7.zip");
    assert_error_code(&output, "package_invalid");
    let error = envelope(&output);
    let message = error["message"].as_str().expect("declaration error");
    assert!(message.contains("/post_admission_ocr/unexpected"));
    assert!(message.contains("UnknownField"));
    assert!(
        !fixture
            .temp
            .path()
            .join("malformed-schema-0.7.zip")
            .exists()
    );
}

#[test]
fn package_dry_run_reports_complete_no_op_and_recovery_closure() {
    let complete = TestFixture::new(PackageOptions::default(), terminal_frame());
    assert_success(&complete.run(&[], "complete.zip"), "would_complete");

    let no_op = TestFixture::new(
        PackageOptions {
            execution_mode: "recognize_only",
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    assert_success(&no_op.run(&[], "noop.zip"), "no_op");

    let recovery = TestFixture::new(
        PackageOptions {
            recovery: true,
            include_recovery_task: true,
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    let output = recovery.run(&[], "recovery.zip");
    assert_success(&output, "would_click");
    let record = read_result_record(&recovery.temp.path().join("recovery.zip"));
    assert_eq!(record["loaded"]["task_count"], 2);
    assert_eq!(record["simulation"]["task_count"], 2);
}

#[test]
fn package_dry_run_emits_typed_receipts_for_runtime_refusals() {
    let unknown = TestFixture::new(
        PackageOptions {
            step_timeout_ms: 1,
            ..PackageOptions::default()
        },
        solid_frame([0, 0, 0], [0, 0, 0]),
    );
    assert_refusal_receipt(
        &unknown.run_with_fixture_count(16, "unknown.zip"),
        &unknown.temp.path().join("unknown.zip"),
        "contained_task_page_unknown",
    );

    let exhausted = TestFixture::new(
        PackageOptions {
            step_timeout_ms: 60_000,
            ..PackageOptions::default()
        },
        solid_frame([0, 0, 0], [0, 0, 0]),
    );
    assert_refusal_receipt(
        &exhausted.run(&[], "exhausted.zip"),
        &exhausted.temp.path().join("exhausted.zip"),
        "offline_fixture_exhausted",
    );

    let conflict = TestFixture::new(
        PackageOptions {
            conflicting_page: true,
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    assert_refusal_receipt(
        &conflict.run(&[], "conflict.zip"),
        &conflict.temp.path().join("conflict.zip"),
        "contained_task_recognition_conflict",
    );

    let guard = TestFixture::new(PackageOptions::default(), home_frame(false));
    assert_refusal_receipt(
        &guard.run(&[], "guard.zip"),
        &guard.temp.path().join("guard.zip"),
        "contained_task_guard_refused",
    );

    let mismatch = TestFixture::new(PackageOptions::default(), solid_frame_1x1([255, 0, 0]));
    assert_refusal_receipt(
        &mismatch.run(&[], "mismatch.zip"),
        &mismatch.temp.path().join("mismatch.zip"),
        // Workflow #392 DA-2a: the display adapter's frame gate refuses a 1x1 frame of the
        // package (no pure scale, no declaration).
        "display_map_unresolved",
    );
}

#[test]
fn package_dry_run_rejects_invalid_package_inputs() {
    let corrupt = TestFixture::from_bytes(b"not a zip".to_vec(), home_frame(true));
    assert_failure(&corrupt.run(&[], "corrupt.zip"));

    for (name, options) in [
        (
            "old-schema",
            PackageOptions {
                control_schema: "Lab-1y.control.v0",
                ..PackageOptions::default()
            },
        ),
        (
            "dangling-resource",
            PackageOptions {
                dangling_resource: true,
                ..PackageOptions::default()
            },
        ),
        (
            "missing-guard",
            PackageOptions {
                include_guard: false,
                ..PackageOptions::default()
            },
        ),
        (
            "missing-recovery",
            PackageOptions {
                recovery: true,
                ..PackageOptions::default()
            },
        ),
    ] {
        let fixture = TestFixture::new(options, home_frame(true));
        assert_failure(&fixture.run(&[], &format!("{name}.zip")));
    }

    let unsupported = TestFixture::new(
        PackageOptions {
            click_kind: "unsupported",
            ..PackageOptions::default()
        },
        home_frame(true),
    );
    assert_error_code(
        &unsupported.run(&[], "unsupported-primitive.zip"),
        "package_invalid",
    );
}

#[test]
fn package_dry_run_rejects_missing_inputs_and_device_scope() {
    let temp = TempDir::new().unwrap();
    let missing_zip = run_actinglab(&temp, ["--json", "package", "dry-run"]);
    assert_failure(&missing_zip);

    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    let missing_fixture = run_actinglab(
        &fixture.temp,
        [
            OsString::from("--json"),
            OsString::from("package"),
            OsString::from("dry-run"),
            OsString::from("--zip"),
            fixture.package_path.as_os_str().to_owned(),
            OsString::from("--out"),
            OsString::from("missing-fixture.zip"),
        ],
    );
    assert_error_code(&missing_fixture, "offline_fixture_missing");

    for (name, extra) in [
        ("instance", vec!["--instance", "neutral-instance"]),
        ("instances-empty", vec!["--instances", ""]),
        ("capture", vec!["--capture-backend", "adb"]),
        ("input", vec!["--touch-backend", "maatouch"]),
        ("runtime", vec!["--runtime-endpoint", "http://127.0.0.1:9"]),
        ("global-dry-run", vec!["--dry-run"]),
    ] {
        let output = fixture.run(&extra, &format!("{name}.zip"));
        assert_error_code(&output, "offline_device_scope_forbidden");
    }
    let mut capability_attempt = fixture.args("unsupported.zip");
    capability_attempt.extend([OsString::from("--send-input"), OsString::from("true")]);
    assert_error_code(
        &run_actinglab(&fixture.temp, capability_attempt),
        "offline_device_scope_forbidden",
    );

    let alias_dir = fixture.temp.path().join("alias");
    fs::create_dir(&alias_dir).unwrap();
    let colliding_out = alias_dir.join("..").join("package.zip");
    let output = run_actinglab(
        &fixture.temp,
        [
            OsString::from("--json"),
            OsString::from("package"),
            OsString::from("dry-run"),
            OsString::from("--zip"),
            fixture.package_path.as_os_str().to_owned(),
            OsString::from("--fixture"),
            fixture.fixture_path.as_os_str().to_owned(),
            OsString::from("--out"),
            colliding_out.into_os_string(),
        ],
    );
    assert_error_code(&output, "offline_output_conflicts_with_input");
}

#[test]
fn package_dry_run_enforces_finite_regular_input_budgets() {
    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    let maximum_fixtures = usize::from(MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES);
    for count in [maximum_fixtures - 1, maximum_fixtures] {
        let out_name = format!("fixture-count-{count}.zip");
        assert_success(
            &fixture.run_with_fixture_count(count, &out_name),
            "would_click",
        );
    }
    let too_many_out = fixture.temp.path().join("fixture-count-too-many.zip");
    assert_error_code(
        &fixture.run_with_fixture_count(maximum_fixtures + 1, "fixture-count-too-many.zip"),
        "offline_fixture_count_exceeded",
    );
    assert!(!too_many_out.exists());

    let oversized_package = fixture.temp.path().join("oversized-package.zip");
    fs::File::create(&oversized_package)
        .unwrap()
        .set_len(DEFAULT_MAX_COMPRESSED_BYTES + 1)
        .unwrap();
    assert_bounded_input_failure(
        &fixture,
        &oversized_package,
        std::slice::from_ref(&fixture.fixture_path),
        "oversized-package-result.zip",
        "offline_package_too_large",
    );

    let oversized_fixture = fixture.temp.path().join("oversized-fixture.png");
    fs::File::create(&oversized_fixture)
        .unwrap()
        .set_len(MAX_READONLY_OBSERVATION_ARTIFACT_BYTES + 1)
        .unwrap();
    assert_bounded_input_failure(
        &fixture,
        &fixture.package_path,
        &[oversized_fixture],
        "oversized-fixture-result.zip",
        "offline_fixture_too_large",
    );

    let fixture_directory = fixture.temp.path().join("fixture-directory");
    fs::create_dir(&fixture_directory).unwrap();
    assert_bounded_input_failure(
        &fixture,
        &fixture.package_path,
        &[fixture_directory],
        "fixture-directory-result.zip",
        "offline_fixture_not_regular_file",
    );

    let oversized_pixels = fixture.temp.path().join("oversized-pixels.png");
    let maximum_pixels = MAX_READONLY_OBSERVATION_ARTIFACT_BYTES / 4;
    fs::write(
        &oversized_pixels,
        png_header(u32::try_from(maximum_pixels + 1).unwrap(), 1),
    )
    .unwrap();
    assert_bounded_input_failure(
        &fixture,
        &fixture.package_path,
        &[oversized_pixels],
        "oversized-pixels-result.zip",
        "offline_fixture_decoded_pixels_exceeded",
    );
}

#[test]
fn package_dry_run_cannot_be_false_greened_by_version() {
    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    for (name, version_index) in [("before", 1usize), ("between", 2), ("after", 3)] {
        let out_name = format!("version-{name}.zip");
        let out = fixture.temp.path().join(&out_name);
        let mut args = fixture.args(&out_name);
        args.insert(version_index, OsString::from("--version"));
        let output = run_actinglab(&fixture.temp, args);
        assert!(!output.status.success());
        let result = envelope(&output);
        // Workflow #434 LAB-2b: the line names no command; `package dry-run`'s refusal, not
        // `version`'s answer (`lab_operation_completed`, exit 0).
        assert_eq!(result["outcome"]["category"], "error");
        assert_eq!(result["outcome"]["code"], "validation_failed");
        assert!(!out.exists(), "{} unexpectedly created", out.display());
    }
}

#[test]
fn package_dry_run_rejects_empty_values_and_duplicate_singletons() {
    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));

    for (name, flag, value) in [
        ("duplicate-zip", "--zip", fixture.package_path.as_os_str()),
        ("duplicate-out", "--out", OsStr::new("duplicate-out.zip")),
    ] {
        let mut args = fixture.args(&format!("{name}.zip"));
        args.extend([OsString::from(flag), value.to_owned()]);
        assert_error_code(
            &run_actinglab(&fixture.temp, args),
            "offline_argument_invalid",
        );
    }

    let mut empty_out = fixture.args("empty-out.zip");
    *empty_out.last_mut().unwrap() = OsString::new();
    assert_error_code(
        &run_actinglab(&fixture.temp, empty_out),
        "offline_argument_invalid",
    );
}

#[test]
fn package_dry_run_never_overwrites_existing_or_hard_linked_inputs() {
    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    let package_before = fs::read(&fixture.package_path).unwrap();
    let fixture_before = fs::read(&fixture.fixture_path).unwrap();

    for (name, input) in [
        ("package-alias.zip", &fixture.package_path),
        ("fixture-alias.png", &fixture.fixture_path),
    ] {
        let alias = fixture.temp.path().join(name);
        fs::hard_link(input, &alias).unwrap();
        let output = fixture.run(&[], name);
        assert_error_code(&output, "offline_output_already_exists");
    }
    assert_eq!(fs::read(&fixture.package_path).unwrap(), package_before);
    assert_eq!(fs::read(&fixture.fixture_path).unwrap(), fixture_before);

    let first = fixture.run(&[], "existing-result.zip");
    assert_success(&first, "would_click");
    let existing = fixture.temp.path().join("existing-result.zip");
    let existing_before = fs::read(&existing).unwrap();
    let second = fixture.run(&[], "existing-result.zip");
    assert_error_code(&second, "offline_output_already_exists");
    assert_eq!(fs::read(existing).unwrap(), existing_before);
}

#[test]
fn production_entry_boundaries_remain_explicit() {
    let temp = TempDir::new().unwrap();
    let lab = run_actinglab(&temp, ["--json", "--dry-run", "lab", "run"]);
    assert_error_code(&lab, "explicit_offline_entry_required");

    let fixture = TestFixture::new(PackageOptions::default(), home_frame(true));
    let package_run = run_actinglab(
        &fixture.temp,
        [
            OsString::from("--json"),
            OsString::from("--instance"),
            OsString::from("neutral-instance"),
            OsString::from("package"),
            OsString::from("run"),
            OsString::from("--zip"),
            fixture.package_path.as_os_str().to_owned(),
        ],
    );
    assert_error_code(&package_run, "lab_lease_required");

    let operation_run = run_actinglab(&temp, ["--json", "operation", "run"]);
    assert_error_code(&operation_run, "lab_lease_required");

    let capabilities = run_actinglab(&temp, ["--json", "capabilities"]);
    assert!(capabilities.status.success());
    let capability_data = envelope_data(&capabilities);
    let command = capability_data["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["command"] == "package dry-run")
        .unwrap();
    assert_eq!(command["needs"], json!(["offline"]));
    assert_eq!(command["status"], "available");
    assert_eq!(command["executed"], false);
    assert_eq!(
        command["limits"],
        json!({
            "package_compressed_bytes": 512_u64 * 1024 * 1024,
            "fixture_count": 60,
            "fixture_bytes": 64_u64 * 1024 * 1024,
            "fixture_decoded_pixels": 16_777_216,
            "fixture_aggregate_resident_bytes": 256_u64 * 1024 * 1024
        })
    );

    let lab_run = capability(&capability_data, "lab run");
    assert_eq!(lab_run["needs"], json!(["device"]));
    assert_eq!(lab_run["status"], "unverified");

    let operation_run = capability(&capability_data, "operation run");
    assert_eq!(
        operation_run["needs"],
        json!(["running_runtime", "device", "lab_lease"])
    );
    assert_eq!(operation_run["status"], "unavailable");
    assert_eq!(operation_run["reason_code"], "lab_lease_required");
}

struct TestFixture {
    temp: TempDir,
    package_path: PathBuf,
    fixture_path: PathBuf,
}

impl TestFixture {
    fn new(options: PackageOptions, fixture_png: Vec<u8>) -> Self {
        Self::from_bytes(package(options), fixture_png)
    }

    fn from_bytes(package_bytes: Vec<u8>, fixture_png: Vec<u8>) -> Self {
        let temp = TempDir::new().unwrap();
        let package_path = temp.path().join("package.zip");
        let fixture_path = temp.path().join("fixture.png");
        fs::write(&package_path, &package_bytes).unwrap();
        fs::write(&fixture_path, fixture_png).unwrap();
        Self {
            temp,
            package_path,
            fixture_path,
        }
    }

    fn run(&self, extra: &[&str], out_name: &str) -> Output {
        let mut args = extra.iter().map(OsString::from).collect::<Vec<_>>();
        args.extend(self.args(out_name));
        run_actinglab(&self.temp, args)
    }

    fn run_with_fixture_count(&self, count: usize, out_name: &str) -> Output {
        run_actinglab(
            &self.temp,
            dry_run_args(
                &self.package_path,
                &vec![self.fixture_path.clone(); count],
                &self.temp.path().join(out_name),
            ),
        )
    }

    fn args(&self, out_name: &str) -> Vec<OsString> {
        let out = self.temp.path().join(out_name);
        vec![
            OsString::from("--json"),
            OsString::from("package"),
            OsString::from("dry-run"),
            OsString::from("--zip"),
            self.package_path.as_os_str().to_owned(),
            OsString::from("--fixture"),
            self.fixture_path.as_os_str().to_owned(),
            OsString::from("--out"),
            out.as_os_str().to_owned(),
        ]
    }
}

fn dry_run_args(package: &Path, fixtures: &[PathBuf], out: &Path) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--json"),
        OsString::from("package"),
        OsString::from("dry-run"),
        OsString::from("--zip"),
        package.as_os_str().to_owned(),
    ];
    for fixture in fixtures {
        args.extend([OsString::from("--fixture"), fixture.as_os_str().to_owned()]);
    }
    args.extend([OsString::from("--out"), out.as_os_str().to_owned()]);
    args
}

fn assert_bounded_input_failure(
    fixture: &TestFixture,
    package: &Path,
    fixtures: &[PathBuf],
    out_name: &str,
    expected_code: &str,
) {
    let out = fixture.temp.path().join(out_name);
    let output = run_actinglab(&fixture.temp, dry_run_args(package, fixtures, &out));
    assert_error_code(&output, expected_code);
    assert!(!out.exists(), "{} unexpectedly exists", out.display());
}

fn run_actinglab<I, S>(temp: &TempDir, args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_actinglab"))
        .args(args)
        .env("ACTINGLAB_CONFIG_PATH", temp.path().join("config.json"))
        .output()
        .expect("run actinglab")
}

fn envelope(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse CLI JSON: {error}\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

/// The result's members: Workflow #434 LAB-2b, flat beside the line's own `outcome`.
fn envelope_data(output: &Output) -> Value {
    envelope(output)
}

fn capability<'a>(data: &'a Value, command: &str) -> &'a Value {
    data["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["command"] == command)
        .unwrap()
}

fn assert_success(output: &Output, decision_status: &str) {
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope = envelope(output);
    assert_eq!(envelope["outcome"]["category"], "success");
    assert_eq!(envelope["status"], "offline_simulation");
    assert_eq!(envelope["executed"], false);
    assert_eq!(envelope["decision"]["status"], decision_status);
    assert_eq!(envelope["production_global_ledger_written"], false);
}

fn assert_deferred_post_admission_ocr(status: &Value) {
    assert_eq!(
        status,
        &json!({
            "declared": true,
            "executed": false,
            "pending_real_execution": true
        })
    );
}

fn assert_failure(output: &Output) {
    assert!(
        !output.status.success(),
        "expected failure, stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope = envelope(output);
    assert_eq!(envelope["outcome"]["category"], "error");
    assert!(
        envelope["outcome"]["code"]
            .as_str()
            .is_some_and(|code| !code.is_empty()),
        "failure did not expose a stable error code: {envelope}"
    );
}

fn assert_error_code(output: &Output, expected: &str) {
    assert_failure(output);
    assert_eq!(envelope(output)["outcome"]["code"], expected);
}

fn assert_refusal_receipt(output: &Output, path: &Path, expected: &str) {
    assert_error_code(output, expected);
    let response = envelope(output);
    let details = &response["details"];
    assert_eq!(details["status"], "refused");
    assert_eq!(details["decision"]["status"], "refused");
    assert_eq!(details["decision"]["code"], expected);
    assert_eq!(details["executed"], false);
    assert_eq!(details["production_global_ledger_written"], false);
    let fingerprint = details["decision_fingerprint"]
        .as_str()
        .expect("refusal decision fingerprint");
    assert_eq!(fingerprint.len(), 64);
    assert!(fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit()));

    let record = read_result_record(path);
    assert_eq!(record["decision_fingerprint"], fingerprint);
    assert_eq!(record["simulation"]["decision_fingerprint"], fingerprint);
    assert_eq!(record["simulation"]["decision"]["status"], "refused");
    assert_eq!(record["simulation"]["decision"]["code"], expected);
    assert_eq!(record["executed"], false);
    assert_eq!(record["production_global_ledger_written"], false);
}

fn read_result_record(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(), 1);
    let mut entry = archive.by_name("offline-simulation.json").unwrap();
    let mut json = String::new();
    entry.read_to_string(&mut json).unwrap();
    serde_json::from_str(&json).unwrap()
}

#[derive(Clone, Copy)]
struct PackageOptions {
    control_schema: &'static str,
    operation_schema: &'static str,
    post_admission_ocr: bool,
    post_admission_ocr_page: &'static str,
    malformed_post_admission_ocr: bool,
    execution_mode: &'static str,
    click_kind: &'static str,
    include_guard: bool,
    conflicting_page: bool,
    dangling_resource: bool,
    recovery: bool,
    include_recovery_task: bool,
    step_timeout_ms: u64,
    drag_fields: DragFields,
}

#[derive(Clone, Copy)]
enum DragFields {
    None,
    Canonical,
    LegacyAliases,
    MissingFrom,
    MissingTo,
    CanonicalAndAliases,
}

impl Default for PackageOptions {
    fn default() -> Self {
        Self {
            control_schema: "Lab-1y.control.v1",
            operation_schema: "0.6",
            post_admission_ocr: false,
            post_admission_ocr_page: "terminal",
            malformed_post_admission_ocr: false,
            execution_mode: "navigable_route",
            click_kind: "point",
            include_guard: true,
            conflicting_page: false,
            dangling_resource: false,
            recovery: false,
            include_recovery_task: false,
            step_timeout_ms: 10,
            drag_fields: DragFields::None,
        }
    }
}

fn package(options: PackageOptions) -> Vec<u8> {
    let recognition_schema = if options.post_admission_ocr {
        "0.6"
    } else {
        "0.3"
    };
    let control = json!({
        "schema_version": options.control_schema,
        "package_id": "neutral.semantic.task",
        "execution_mode": options.execution_mode,
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": options.step_timeout_ms,
        "timeout_ms": 100,
        "max_steps": 2
    });
    let mut operation = json!({
        "id": "open_terminal",
        "purpose": "exercise shared planning semantics",
        "from": "home",
        "to": "terminal",
        "click": {"kind": options.click_kind, "x": 1, "y": 0}
    });
    if options.click_kind == "rect" {
        operation["click"]["width"] = json!(1);
        operation["click"]["height"] = json!(1);
    }
    if options.include_guard {
        operation["guard"] = json!({
            "page_id": "home",
            "target_id": "guard/ready",
            "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
            "color_probe": "guard/ready"
        });
    }
    if options.dangling_resource {
        operation["verify_template"] = json!("assets/missing.png");
    }
    let mut operations = vec![operation];
    if !matches!(options.drag_fields, DragFields::None) {
        let mut click = json!({"kind": "drag", "duration_ms": 200});
        match options.drag_fields {
            DragFields::None => unreachable!(),
            DragFields::Canonical => {
                click["from_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
                click["to_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
            }
            DragFields::LegacyAliases => {
                click["from"] = json!({"x":1,"y":0,"width":1,"height":1});
                click["to"] = json!({"x":1,"y":0,"width":1,"height":1});
            }
            DragFields::MissingFrom => {
                click["to_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
            }
            DragFields::MissingTo => {
                click["from_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
            }
            DragFields::CanonicalAndAliases => {
                click["from_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
                click["to_rect"] = json!({"x":1,"y":0,"width":1,"height":1});
                click["from"] = json!({"x":1,"y":0,"width":1,"height":1});
                click["to"] = json!({"x":1,"y":0,"width":1,"height":1});
            }
        }
        operations.push(json!({
            "id": "drag_terminal",
            "purpose": "exercise canonical drag fields",
            "from": "terminal",
            "to": "terminal",
            "click": click,
            "unguarded_trusted_coordinate": true
        }));
    }
    let mut task = json!({
        "schema_version": options.operation_schema,
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "goal": "neutral fixture",
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "operations": operations
    });
    let mut manifest = json!({"schema_version":"0.3","entry_task_id":"task"});
    let mut recognition_targets = vec![
        json!({"type":"color","id":"page/home","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]}),
        json!({"type":"color","id":"page/terminal","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]}),
        json!({"type":"color","id":"guard/ready","region":{"x":1,"y":0,"width":1,"height":1},"expected":[0,255,0]}),
    ];
    let mut truth = None;
    if options.post_admission_ocr {
        let truth_value = json!({
            "schema_version": "actingcommand.ocr-truth-set.v1",
            "items": ["synthetic truth"]
        });
        let mut truth_bytes = serde_json::to_vec(&truth_value).unwrap();
        truth_bytes.push(b'\n');
        let truth_sha256 = sha256_hex(&truth_bytes);
        task["scheduling_outcome"] = json!({
            "mappings": [{
                "outcome_key": "comparison_recorded",
                "effect": "no_designated_effect",
                "terminal_pages": ["terminal"]
            }]
        });
        task["post_admission_ocr"] = json!({
            "page_id": options.post_admission_ocr_page,
            "target_id": "fixture/ocr",
            "truth_set": {"path": "truth.json", "sha256": truth_sha256},
            "normalization": "trim_lowercase_v1",
            "comparison": "exact_set_v1",
            "limits": {
                "max_frames": 2,
                "max_items": 16,
                "max_string_bytes": 64,
                "max_total_bytes": 4096,
                "max_truth_entries": 16
            },
            "outcome_key": "comparison_recorded"
        });
        if options.malformed_post_admission_ocr {
            task["post_admission_ocr"]["unexpected"] = json!(true);
        }
        recognition_targets.push(json!({
            "type": "ocr",
            "id": "fixture/ocr",
            "region": {"x":0,"y":0,"width":1,"height":1},
            "languages": ["en"],
            "timeout_ms": 1000,
            "match_mode": "exact",
            "expected": ["synthetic truth"],
            "case_sensitive": false,
            "minimum_confidence": 0.0,
            "model_ref": "PP-OCRv6_medium",
            "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        }));
        manifest["files"] = json!([{
            "path": "operations/task/truth.json",
            "bytes": truth_bytes.len(),
            "sha256": truth_sha256
        }]);
        truth = Some(truth_value);
    }
    if options.recovery {
        task["recovery"] = json!({"kind": "return_home", "task_id": "return_home"});
    }
    let mut pages = vec![
        json!({"id":"neutral/home","required":["page/home"],"optional":[],"forbidden":[]}),
        json!({"id":"neutral/terminal","required":["page/terminal"],"optional":[],"forbidden":[]}),
    ];
    if options.conflicting_page {
        pages.push(
            json!({"id":"neutral/duplicate","required":["page/home"],"optional":[],"forbidden":[]}),
        );
    }
    let mut entries = vec![
        ("control.json", control),
        ("resources/manifest.json", manifest),
        ("resources/operations/task/task.json", task),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": recognition_schema,
                "game": "neutral",
                "server": "test",
                "coordinate_space": {"width": 2, "height": 1},
                "defaults": {"color_max_distance": 0.0},
                "targets": recognition_targets
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version":"0.3","pages":pages}),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({
                "schema_version": "0.3",
                "game": "neutral",
                "navigation": [],
                "destructive_actions": []
            }),
        ),
    ];
    if let Some(truth) = truth {
        entries.push(("resources/operations/task/truth.json", truth));
    }
    if options.include_recovery_task {
        entries.push((
            "resources/operations/return_home/task.json",
            json!({
                "schema_version": "0.6",
                "task_id": "return_home",
                "game": "neutral",
                "server_scope": ["test"],
                "goal": "recovery closure fixture",
                "coordinate_space": {"width": 2, "height": 1},
                "target_page": "home",
                "operations": [{
                    "id": "return_home",
                    "purpose": "prove referenced task closure",
                    "from": "terminal",
                    "to": "home",
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true
                }]
            }),
        ));
    }
    zip_entries(&entries)
}

fn zip_entries(entries: &[(&str, Value)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in entries {
        zip.start_file(*path, options).unwrap();
        serde_json::to_writer(&mut zip, value).unwrap();
        zip.write_all(b"\n").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn home_frame(guard_passes: bool) -> Vec<u8> {
    solid_frame(
        [255, 0, 0],
        if guard_passes { [0, 255, 0] } else { [0, 0, 0] },
    )
}

fn terminal_frame() -> Vec<u8> {
    solid_frame([0, 0, 255], [0, 0, 0])
}

fn solid_frame(left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
    frame_png(2, 1, [left, right].concat())
}

fn solid_frame_1x1(color: [u8; 3]) -> Vec<u8> {
    frame_png(1, 1, color.to_vec())
}

fn frame_png(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::AdbScreencap,
    )
    .unwrap()
    .png_for_artifact()
    .unwrap()
}

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut png = vec![0_u8; 24];
    png[..8].copy_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    png[8..12].copy_from_slice(&13_u32.to_be_bytes());
    png[12..16].copy_from_slice(b"IHDR");
    png[16..20].copy_from_slice(&width.to_be_bytes());
    png[20..24].copy_from_slice(&height.to_be_bytes());
    png
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
