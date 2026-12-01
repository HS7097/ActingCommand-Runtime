// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-S2 (0.12.112; `package` revision 39; contracts/selection-graph.md, "A second key
// for a passed-over end"; the coordinator's rulings of 12-01): a `scheduling_outcome` mapping may
// declare `"uncertain": true`. It reads back and serializes as declared; a list page mapped once of
// each kind is admitted; two mappings overlap (`mapping_overlap`) only when they share an effect
// condition and a page and both or neither declare it, so two uncertain mappings of one page under
// one condition are refused and two under two conditions are not; beside `busy` or `remedy` it is
// refused at the field `uncertain`; a mapping without it, or with it `false`, serializes byte for
// byte as before. Every name is made up.

use super::*;
use crate::outcome::Code;
use serde_json::json;

fn refused_field(declared: serde_json::Value) -> (Code, &'static str) {
    let declaration: SchedulingOutcomeDeclaration =
        serde_json::from_value(declared).expect("the declaration's shape reads");
    let error = declaration
        .validate()
        .expect_err("the declaration breaks a rule of uncertain");
    (error.code(), error.field())
}

// A mapping of `key` under no designated effect listing `pages`, with `extra` members.
fn mapping(key: &str, pages: &[&str], extra: serde_json::Value) -> serde_json::Value {
    let mut declared = json!({"outcome_key": key, "effect": "no_designated_effect",
                              "terminal_pages": pages});
    for (name, member) in extra.as_object().into_iter().flatten() {
        declared[name] = member.clone();
    }
    declared
}

#[test]
fn k1s2_an_uncertain_mapping_overlaps_its_own_kind_only_and_never_beside_busy_or_remedy() {
    let uncertain = || json!({"uncertain": true});
    let declared = json!({"mappings": [
        mapping("card_found", &["detail"], json!({})),
        mapping("card_absent", &["list"], json!({})),
        mapping("card_unsure", &["list"], uncertain()),
    ]});
    let declaration: SchedulingOutcomeDeclaration =
        serde_json::from_value(declared.clone()).expect("an uncertain mapping reads");
    declaration
        .validate()
        .expect("the list mapped once of each kind");
    let kinds = declaration
        .mappings()
        .iter()
        .map(SchedulingOutcomeMapping::uncertain)
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [false, false, true],
        "each mapping reads back its own"
    );
    assert_eq!(
        serde_json::to_value(&declaration).expect("declaration JSON"),
        declared,
        "the uncertain mapping serializes back as declared"
    );

    let overlap = (
        SanitizationCode::InvalidSchedulingOutcomeDeclaration.code(),
        "mapping_overlap",
    );
    assert_eq!(
        refused_field(json!({"mappings": [
            mapping("card_unsure", &["list"], uncertain()),
            mapping("card_doubt", &["shelf", "list"], uncertain()),
        ]})),
        overlap,
        "two uncertain mappings of one page under one condition"
    );
    assert_eq!(
        refused_field(json!({"mappings": [
            mapping("card_absent", &["list"], json!({})),
            mapping("card_gone", &["list"], json!({})),
        ]})),
        overlap,
        "two ordinary mappings of one page, as before"
    );
    let conditions: SchedulingOutcomeDeclaration = serde_json::from_value(json!({
        "designated_operation": "buy",
        "mappings": [
            mapping("card_unsure", &["list"], uncertain()),
            {"outcome_key": "card_unsure_after", "effect": "designated_effect_completed",
             "terminal_pages": ["list"], "uncertain": true}
        ]
    }))
    .expect("two conditions read");
    conditions
        .validate()
        .expect("one uncertain mapping of the list under each condition");

    let refused = (
        SanitizationCode::InvalidSchedulingOutcomeDeclaration.code(),
        "uncertain",
    );
    assert_eq!(
        refused_field(json!({"mappings": [
            mapping("card_unsure", &["list"], json!({"uncertain": true, "busy": true})),
        ]})),
        refused,
        "uncertain beside busy"
    );
    assert_eq!(
        refused_field(json!({"mappings": [
            mapping("card_unsure", &["list"], json!({"uncertain": true,
                "remedy": {"need": "need_a", "capabilities": ["cap_x"]}})),
        ]})),
        refused,
        "uncertain beside remedy"
    );

    let before = r#"{"mappings":[{"outcome_key":"card_absent","effect":"no_designated_effect","terminal_pages":["list"]}]}"#;
    let declaration: SchedulingOutcomeDeclaration =
        serde_json::from_str(before).expect("a mapping without uncertain");
    declaration.validate().expect("a valid declaration");
    assert!(
        !declaration.mappings()[0].uncertain(),
        "absent uncertain is false"
    );
    assert_eq!(
        serde_json::to_string(&declaration).expect("declaration JSON"),
        before,
        "a mapping without uncertain serializes byte for byte as before"
    );
    let written_false = r#"{"mappings":[{"outcome_key":"card_absent","effect":"no_designated_effect","terminal_pages":["list"],"uncertain":false}]}"#;
    let declaration: SchedulingOutcomeDeclaration =
        serde_json::from_str(written_false).expect("uncertain false reads");
    assert_eq!(
        serde_json::to_string(&declaration).expect("declaration JSON"),
        before,
        "false serializes as absent"
    );
}
