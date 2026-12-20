// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 APP-SYS (0.12.116; contracts/resource-declarations.md, "The applications table";
// contracts/component-interfaces.md, the `package` row 41; contracts/resource-verify.md, "The
// `package` revision"): a server's entry of a game root's `applications.json` may write
// `system_application_ids`, its application per device system. `resource validate` takes the
// member by the contract crate's one check and refuses a word of no system and a system written
// twice as it refuses the table's other faults, naming the place; a table without the member is
// valid as before. The revision table counts a table that writes the member as `package` 41, and
// one without it as nothing of its own; this build declares [3, 52], which holds 41 (the drag
// within a sought page and OCR-BAND raised it from 41, LINEAR-IDENTITY from 42, MAINT-HOLD from
// 43, LINEAR-AGAIN from 44, READ-LOUD from 45, Workflow #501 S3 from 46, an OCR region between two
// templates from 47, Workflow #522 S4b from 48, Workflow #463 SELECT-STAY from 49, Workflow #522
// S4d from 50, a drag's pause written as a range from 51). Every game, server and identifier is
// made up.

use super::*;
use actingcommand_contract::{SYSTEM_APPLICATION_IDS_PACKAGE_REVISION, package_edge_holds};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;

/// This build's own declaration of its interface ranges.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");

/// The applications table of game `neutral` whose server `test` writes `rows` as its
/// `system_application_ids` when given.
fn table(rows: Option<Value>) -> Value {
    let mut server = json!({"application_id": "com.example.neutral", "label": "Test"});
    if let Some(rows) = rows {
        server["system_application_ids"] = rows;
    }
    json!({
        "schema_version": "actingcommand.applications.v1",
        "game": "neutral",
        "servers": {"test": server}
    })
}

/// `resource validate` of a repository whose manifest declares game `neutral` and server `test`
/// and whose `applications.json` is `table`, the table its one changed path.
fn validate(table: &Value) -> CliResult {
    let temp = TempDir::new().expect("tempdir");
    let repo = temp.path();
    fs::write(
        repo.join("manifest.yaml"),
        "game: neutral\nsupported_servers: [test]\n",
    )
    .expect("the manifest");
    fs::write(
        repo.join("applications.json"),
        serde_json::to_vec_pretty(table).expect("the table's JSON"),
    )
    .expect("the table");
    run_cli(
        [
            "--json",
            "resource",
            "validate",
            "--repo",
            repo.to_str().expect("a UTF-8 path"),
            "--changed-path",
            "applications.json",
        ],
        true,
    )
}

/// The message of `result`'s refusal, which must be `resource_declaration_invalid` of the table.
fn refusal(result: &CliResult) -> String {
    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, "resource_declaration_invalid");
    assert_eq!(
        error.details.as_ref().expect("details")["declaration_file"],
        "applications.json",
        "{}",
        result.envelope_json()
    );
    error.message.clone()
}

#[test]
fn app_sys_l1_resource_validate_takes_the_rows_and_refuses_a_wrong_word_or_a_system_twice() {
    for (case, rows) in [
        ("no member", None),
        (
            "an ios row",
            Some(json!([{"system": "ios", "application_id": "com.example.Neutral-Phone"}])),
        ),
        (
            "both systems",
            Some(json!([
                {"system": "android", "application_id": "com.example.neutral.android"},
                {"system": "ios", "application_id": "com.example.Neutral-Phone"}
            ])),
        ),
    ] {
        let accepted = validate(&table(rows));
        assert_eq!(
            accepted.exit_code(),
            0,
            "{case}: {}",
            accepted.envelope_json()
        );
        assert_eq!(
            accepted.envelope.data.as_ref().expect("the report")["status"],
            "valid",
            "{case}"
        );
    }

    let wrong = refusal(&validate(&table(Some(json!([
        {"system": "windows", "application_id": "com.example.neutral"}
    ])))));
    assert!(
        wrong.contains("servers.test.system_application_ids[0].system \"windows\""),
        "{wrong}"
    );
    let twice = refusal(&validate(&table(Some(json!([
        {"system": "ios", "application_id": "com.example.Neutral-Phone"},
        {"system": "ios", "application_id": "com.example.Other-Phone"}
    ])))));
    assert!(
        twice.contains("servers.test.system_application_ids[1].system names the system of row 0"),
        "{twice}"
    );
    let underscore = refusal(&validate(&table(Some(json!([
        {"system": "ios", "application_id": "com.example.neutral_phone"}
    ])))));
    assert!(
        underscore.contains("servers.test.system_application_ids[0].application_id"),
        "{underscore}"
    );
}

/// The revision `content_revision` gives a zip that carries `table` as its `applications.json`.
fn revision_of(table: &Value) -> u64 {
    let zip = BTreeMap::from([(
        "applications.json".to_owned(),
        serde_json::to_vec(table).expect("the table's JSON"),
    )]);
    crate::resource_verify::revision::content_revision(&zip)
}

/// This build's own `package` range.
fn own_package_range() -> [u64; 2] {
    let declared: Value =
        serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON");
    match declared["speaks"]["package"].as_array().map(Vec::as_slice) {
        Some([min, max]) => [
            min.as_u64().expect("a minimum"),
            max.as_u64().expect("a maximum"),
        ],
        other => panic!("the build's package range: {other:?}"),
    }
}

#[test]
fn app_sys_l2_a_table_writing_the_member_needs_package_41_and_one_without_it_nothing() {
    let written = table(Some(
        json!([{"system": "ios", "application_id": "com.example.Phone"}]),
    ));
    assert_eq!(revision_of(&written), 41);
    assert_eq!(
        revision_of(&written),
        SYSTEM_APPLICATION_IDS_PACKAGE_REVISION
    );
    assert_eq!(
        revision_of(&table(Some(Value::Null))),
        41,
        "whatever the member holds"
    );
    assert_eq!(revision_of(&table(None)), 3, "a table without the member");

    // OCR-BAND raised the build's range to [3, 42], LINEAR-IDENTITY to [3, 43], MAINT-HOLD to
    // [3, 44], LINEAR-AGAIN to [3, 45], READ-LOUD to [3, 46], Workflow #501 S3 to [3, 47], an
    // OCR region between two templates to [3, 48], Workflow #522 S4b to [3, 49], Workflow #463
    // SELECT-STAY to [3, 50], Workflow #522 S4d to [3, 51], a drag's pause written as a range to
    // [3, 52]; 41 stays within it.
    let own = own_package_range();
    assert_eq!(own, [3, 52]);
    let needed = [
        SYSTEM_APPLICATION_IDS_PACKAGE_REVISION,
        SYSTEM_APPLICATION_IDS_PACKAGE_REVISION,
    ];
    assert!(package_edge_holds(own, needed));
    assert!(
        !package_edge_holds([3, 40], needed),
        "an installer of the earlier range refuses the zip at its package edge"
    );
    assert!(package_edge_holds([3, 40], [3, 3]));
}
