// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-S2 (0.12.112; contracts/standard-pack-authoring.md, "What is derived",
// `feedback_stop`; contracts/selection-graph.md, "A second key for a passed-over end"): adopt
// derives a new rule's `feedback_stop` from the keys of a normal end its package's entry task
// declares. A mapping that declares `"uncertain": true` maps a select step's end on its
// `passed_over_key`, where whether a wanted name was there is not known, so its key is no normal
// end: over a list page mapped to `card_absent` and, uncertain, to `card_unsure`, and a detail page
// mapped to `card_found`, the derived stop is `any` of the rule's own end on `card_found` and on
// `card_absent`, its words name no other key, and the same mappings without the uncertain one give
// the same keys. Every name is made up.

use super::*;

const FOUND: &str = "card_found";
const ABSENT: &str = "card_absent";
const UNSURE: &str = "card_unsure";
const RULE: &str = "neutral.cards";

// The entry task's mappings: the detail page's and the list's, and the list's uncertain one where
// `uncertain`.
fn mappings(uncertain: bool) -> Vec<Value> {
    let mut declared = vec![
        json!({"outcome_key": FOUND, "effect": "no_designated_effect",
               "terminal_pages": ["detail"]}),
        json!({"outcome_key": ABSENT, "effect": "no_designated_effect",
               "terminal_pages": ["list"]}),
    ];
    if uncertain {
        declared.push(
            json!({"outcome_key": UNSURE, "effect": "no_designated_effect",
                             "terminal_pages": ["list"], "uncertain": true}),
        );
    }
    declared
}

// The keys of a normal end among `declared`.
fn keys_of(declared: &[Value]) -> Vec<String> {
    normal_end_keys(&declared.iter().collect::<Vec<_>>())
}

// An outcome predicate on the rule itself: its own run ended with `key`.
fn own_end(key: &str) -> Value {
    json!({
        "kind": "outcome",
        "task_id": RULE,
        "outcome_key": key,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true}
    })
}

#[test]
fn k1s2_adopt_derives_a_feedback_stop_without_the_uncertain_key() {
    let keys = keys_of(&mappings(true));
    assert_eq!(keys, [FOUND, ABSENT]);
    assert_eq!(
        keys_of(&mappings(false)),
        keys,
        "the same without the mapping"
    );

    let inputs = DeriveInputs {
        rules: Vec::new(),
        tier: Tier::Business,
        rule_id: RULE.to_owned(),
        normal_outcome_keys: keys,
        lower_bound_ms: 0,
    };
    assert_eq!(
        derive(&inputs, FEEDBACK_STOP),
        Some((
            json!({"kind": "any", "predicates": [own_end(FOUND), own_end(ABSENT)]}),
            DerivedFrom::Package
        ))
    );
    let how =
        derivation(&inputs, FEEDBACK_STOP, DerivedFrom::Package).expect("the derivation in words");
    assert!(
        how.contains(FOUND) && how.contains(ABSENT) && !how.contains(UNSURE),
        "{how}"
    );
}
