// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 APP-SYS (0.12.116; contracts/resource-declarations.md, "The applications table";
// contracts/component-interfaces.md, the `package` row 41): the one rule of the application a
// server declares for a device system, the one check of `system_application_ids` and what a
// bundle's revision table reads of the file. Every game, server and identifier is made up.

use super::*;
use serde_json::{Value, json};

const SERVER: &str = "neutral-server";
/// The entry's own `application_id`.
const BASE: &str = "neutral.application";
/// An iOS bundle identifier of the form only iOS takes (a `-`).
const PHONE: &str = "neutral.Application-Phone";
/// An Android package name other than [`BASE`].
const ANDROID_ROW: &str = "neutral.application.android";

/// A table whose one server's entry is `entry`.
fn table(entry: Value) -> Value {
    json!({
        "schema_version": "actingcommand.applications.v1",
        "game": "neutral-game",
        "servers": {SERVER: entry}
    })
}

/// The entry of [`SERVER`] with [`BASE`] and, when given, `system_application_ids`.
fn entry(rows: Option<Value>) -> Value {
    let mut entry = json!({"application_id": BASE, "label": "Neutral"});
    if let Some(rows) = rows {
        entry["system_application_ids"] = rows;
    }
    entry
}

/// What the table `table` declares for [`SERVER`] on Android and on iOS.
fn both(table: &Value) -> [Result<&str, DeclaredApplicationIssue>; 2] {
    [DeviceSystem::Android, DeviceSystem::Ios]
        .map(|system| server_application_id(table, SERVER, system))
}

/// The issue the table with `rows` as the member answers, for both systems alike.
fn refused(rows: Value) -> SystemApplicationIdsIssue {
    let table = table(entry(Some(rows)));
    let [android, ios] = both(&table);
    assert_eq!(android, ios, "{table}");
    match android {
        Err(DeclaredApplicationIssue::Rows(issue)) => issue,
        other => panic!("{table}: {other:?}"),
    }
}

// The brief's first test: without the member both systems take `application_id`, and a table that
// declares none for the server answers `Undeclared` for both, as the readers answered before.
#[test]
fn app_sys_c1_without_the_member_both_systems_take_application_id() {
    assert_eq!(both(&table(entry(None))), [Ok(BASE), Ok(BASE)]);
    for (case, table) in [
        (
            "no entry of the server",
            json!({"servers": {"neutral-other": entry(None)}}),
        ),
        ("no servers", json!({"game": "neutral-game"})),
        ("no application_id", table(json!({"label": "Neutral"}))),
        ("a blank one", table(json!({"application_id": "   "}))),
        ("a number", table(json!({"application_id": 7}))),
    ] {
        assert_eq!(
            both(&table),
            [
                Err(DeclaredApplicationIssue::Undeclared),
                Err(DeclaredApplicationIssue::Undeclared)
            ],
            "{case}"
        );
    }
}

// The brief's second test: an `ios` row is the iOS instance's and the Android instance keeps
// `application_id`; an `android` row is the Android instance's; with both, each its own.
#[test]
fn app_sys_c2_each_system_takes_its_own_row_and_a_system_without_one_application_id() {
    let ios = table(entry(Some(
        json!([{"system": "ios", "application_id": PHONE}]),
    )));
    assert_eq!(both(&ios), [Ok(BASE), Ok(PHONE)]);
    let android = table(entry(Some(
        json!([{"application_id": ANDROID_ROW, "system": "android"}]),
    )));
    assert_eq!(both(&android), [Ok(ANDROID_ROW), Ok(BASE)]);
    let rows = json!([
        {"system": "ios", "application_id": PHONE},
        {"system": "android", "application_id": ANDROID_ROW}
    ]);
    assert_eq!(
        check_system_application_ids(SERVER, &rows),
        Ok(vec![
            (DeviceSystem::Ios, PHONE),
            (DeviceSystem::Android, ANDROID_ROW)
        ])
    );
    assert_eq!(
        both(&table(entry(Some(rows)))),
        [Ok(ANDROID_ROW), Ok(PHONE)]
    );
    // A row answers even when the entry's own `application_id` is missing.
    let without_base = table(json!({"system_application_ids": [
        {"system": "ios", "application_id": PHONE}
    ]}));
    assert_eq!(
        both(&without_base),
        [Err(DeclaredApplicationIssue::Undeclared), Ok(PHONE)]
    );
}

// The brief's third point: a word that is neither `android` nor `ios`, and a system written
// twice, are refused with their place (the table's own path and a JSON pointer), whatever system
// is asked for; so is every other break of the member's rules.
#[test]
fn app_sys_c3_a_wrong_word_or_a_system_written_twice_is_refused_at_its_place() {
    let wrong = refused(json!([
        {"system": "ios", "application_id": PHONE},
        {"system": "windows", "application_id": BASE}
    ]));
    assert_eq!(
        wrong.problem,
        SystemApplicationIdsProblem::SystemUnknown {
            found: "\"windows\"".to_owned()
        }
    );
    assert_eq!(
        wrong.place(),
        "servers.neutral-server.system_application_ids[1].system"
    );
    assert_eq!(
        wrong.json_pointer(),
        "/servers/neutral-server/system_application_ids/1/system"
    );
    assert_eq!(
        wrong.to_string(),
        "servers.neutral-server.system_application_ids[1].system \"windows\" is neither android nor ios"
    );

    let twice = refused(json!([
        {"system": "ios", "application_id": PHONE},
        {"system": "ios", "application_id": "neutral.Other-Phone"}
    ]));
    assert_eq!(
        twice.problem,
        SystemApplicationIdsProblem::SystemTwice { first: 0 }
    );
    assert_eq!(
        twice.json_pointer(),
        "/servers/neutral-server/system_application_ids/1/system"
    );

    // Each other rule, with where it names.
    for (case, rows, pointer, problem) in [
        (
            "not a list",
            json!({"system": "ios"}),
            "/servers/neutral-server/system_application_ids",
            SystemApplicationIdsProblem::NotRows,
        ),
        (
            "null",
            Value::Null,
            "/servers/neutral-server/system_application_ids",
            SystemApplicationIdsProblem::NotRows,
        ),
        (
            "no row",
            json!([]),
            "/servers/neutral-server/system_application_ids",
            SystemApplicationIdsProblem::NotRows,
        ),
        (
            "three rows",
            json!([
                {"system": "ios", "application_id": PHONE},
                {"system": "android", "application_id": BASE},
                {"system": "android", "application_id": BASE}
            ]),
            "/servers/neutral-server/system_application_ids",
            SystemApplicationIdsProblem::NotRows,
        ),
        (
            "a row that is no object",
            json!(["ios"]),
            "/servers/neutral-server/system_application_ids/0",
            SystemApplicationIdsProblem::RowNotObject,
        ),
        (
            "an unknown member",
            json!([{"system": "ios", "application_id": PHONE, "label": "Phone"}]),
            "/servers/neutral-server/system_application_ids/0/label",
            SystemApplicationIdsProblem::MemberUnknown,
        ),
        (
            "no system",
            json!([{"application_id": PHONE}]),
            "/servers/neutral-server/system_application_ids/0/system",
            SystemApplicationIdsProblem::MemberMissing,
        ),
        (
            "no application_id",
            json!([{"system": "ios"}]),
            "/servers/neutral-server/system_application_ids/0/application_id",
            SystemApplicationIdsProblem::MemberMissing,
        ),
        (
            "a word in capitals",
            json!([{"system": "IOS", "application_id": PHONE}]),
            "/servers/neutral-server/system_application_ids/0/system",
            SystemApplicationIdsProblem::SystemUnknown {
                found: "\"IOS\"".to_owned(),
            },
        ),
        (
            "an Android id of the iOS form",
            json!([{"system": "android", "application_id": PHONE}]),
            "/servers/neutral-server/system_application_ids/0/application_id",
            SystemApplicationIdsProblem::ApplicationIdInvalid {
                system: DeviceSystem::Android,
                found: format!("\"{PHONE}\""),
            },
        ),
        (
            "an iOS id with `_`",
            json!([{"system": "ios", "application_id": "neutral.application_phone"}]),
            "/servers/neutral-server/system_application_ids/0/application_id",
            SystemApplicationIdsProblem::ApplicationIdInvalid {
                system: DeviceSystem::Ios,
                found: "\"neutral.application_phone\"".to_owned(),
            },
        ),
        (
            "an undotted id",
            json!([{"system": "ios", "application_id": "neutral"}]),
            "/servers/neutral-server/system_application_ids/0/application_id",
            SystemApplicationIdsProblem::ApplicationIdInvalid {
                system: DeviceSystem::Ios,
                found: "\"neutral\"".to_owned(),
            },
        ),
    ] {
        let issue = refused(rows);
        assert_eq!(issue.json_pointer(), pointer, "{case}");
        assert_eq!(issue.problem, problem, "{case}");
        assert!(issue.to_string().starts_with(&issue.place()), "{case}");
    }

    // 255 bytes is the longest identifier a row takes.
    let longest = format!("neutral.{}", "a".repeat(255 - "neutral.".len()));
    let rows = json!([{"system": "android", "application_id": longest}]);
    assert_eq!(
        check_system_application_ids(SERVER, &rows),
        Ok(vec![(DeviceSystem::Android, longest.as_str())])
    );
    let longer = format!("{longest}a");
    let issue = refused(json!([{"system": "android", "application_id": longer}]));
    assert!(
        matches!(
            issue.problem,
            SystemApplicationIdsProblem::ApplicationIdInvalid { .. }
        ),
        "{issue}"
    );
}

// The `package` row 41: a table that writes the member in any server's entry, whatever it holds,
// needs 41; one without it, or a file that does not read, none of its own.
#[test]
fn app_sys_c4_a_table_writing_the_member_needs_package_41_and_one_without_it_none() {
    let bytes = |table: &Value| serde_json::to_vec(table).expect("the table's JSON");
    let written = table(entry(Some(
        json!([{"system": "ios", "application_id": PHONE}]),
    )));
    assert!(applications_write_system_ids(&bytes(&written)));
    let held_null = table(entry(Some(Value::Null)));
    assert!(applications_write_system_ids(&bytes(&held_null)));
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend(bytes(&written));
    assert!(applications_write_system_ids(&marked));
    assert!(!applications_write_system_ids(&bytes(&table(entry(None)))));
    let elsewhere = json!({
        "servers": {SERVER: entry(None)},
        "system_application_ids": [{"system": "ios", "application_id": PHONE}]
    });
    assert!(!applications_write_system_ids(&bytes(&elsewhere)));
    assert!(!applications_write_system_ids(b"{ not JSON"));
}
