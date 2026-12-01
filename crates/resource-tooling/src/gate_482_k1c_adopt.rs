// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-C (0.12.112; contracts/standard-pack-schedule.md, "A stop on an uncertain end"):
// `standard-pack adopt` reads a package's uncertain keys from its entry task's mappings, those that
// declare `"uncertain": true`, and refuses a `feedback_stop` that names one of the adopted rule's
// outcome with `standard_pack_rule_stop_uncertain`, as `standard-pack check` refuses it: at the
// decision's `overrides.feedback_stop` where the decision gave the stop (under `not` as well), at
// the checkout's `schedule.json` as it would be written otherwise (another rule's stop on the
// adopted rule's end, or the rule's stop kept as written). Every name is made up.

use super::*;

const RULE: &str = "neutral.cards";
const OTHER: &str = "neutral.other";
const FOUND: &str = "card_found";
const ABSENT: &str = "card_absent";
const UNSURE: &str = "card_unsure";
const DECISION: &str = "decisions/cards.json";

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

// The place `pointer` (below the holder) of the rule at `holder_index`, `holder_id`, whose stop
// names the rule's `card_unsure`.
fn stop_on_unsure(holder_index: usize, holder_id: &str, pointer: &str) -> OutcomeKeyReference {
    OutcomeKeyReference {
        holder_index,
        holder_id: holder_id.to_owned(),
        member: OutcomeKeyMember::FeedbackStop,
        pointer: pointer.to_owned(),
        task_id: RULE.to_owned(),
        outcome_key: UNSURE.to_owned(),
    }
}

// The values of `error`'s outcome, which must be the new code's, a usage error naming the game,
// the rule, its package and the key.
fn refused_values(error: &LabError) -> Value {
    let code = SharedCode::StandardPackRuleStopUncertain.as_str();
    assert_eq!(error.code, code, "{}", error.message);
    assert_eq!(
        error.class,
        LabErrorClass::UsageValidation,
        "{}",
        error.message
    );
    let outcome = error
        .details
        .as_ref()
        .and_then(|details| details.get("outcome"))
        .unwrap_or_else(|| panic!("no details.outcome: {}", error.message))
        .clone();
    assert_eq!(outcome["code"], code, "{outcome}");
    let values = outcome["values"].clone();
    assert_eq!(values["game"], "neutral", "{values}");
    assert_eq!(values["task_id"], RULE, "{values}");
    assert_eq!(values["package_id"], RULE, "{values}");
    assert_eq!(values["outcome_key"], UNSURE, "{values}");
    values
}

// The list page mapped to `card_absent` and, uncertain, to `card_unsure`, the detail page to
// `card_found`, and a mapping that writes `uncertain` false: the one uncertain key is
// `card_unsure`; the same mappings without the uncertain one have none.
#[test]
fn k1c_adopt_reads_the_uncertain_keys_of_the_entry_tasks_mappings() {
    let mut declared = vec![
        json!({"outcome_key": FOUND, "effect": "no_designated_effect",
               "terminal_pages": ["detail"], "uncertain": false}),
        json!({"outcome_key": ABSENT, "effect": "no_designated_effect",
               "terminal_pages": ["list"]}),
    ];
    assert!(uncertain_end_keys(&declared.iter().collect::<Vec<_>>()).is_empty());
    declared.push(
        json!({"outcome_key": UNSURE, "effect": "no_designated_effect",
                             "terminal_pages": ["list"], "uncertain": true}),
    );
    assert_eq!(
        uncertain_end_keys(&declared.iter().collect::<Vec<_>>()),
        BTreeSet::from([UNSURE.to_owned()])
    );
}

// The adopted rule (index 1 of `schedule.json` as it would be written) whose decision gives a
// `feedback_stop` while its own end is not `card_unsure`: refused at the decision's member,
// `/overrides/feedback_stop/predicate/outcome_key`, its `path` the decision. Another rule's stop on
// the adopted rule's `card_unsure`, and the adopted rule's own stop where the decision gives none,
// are refused at the checkout's `schedule.json`, at the file's pointer.
#[test]
fn k1c_adopt_refuses_a_stop_on_its_own_uncertain_end_at_the_member_that_gave_it() {
    // The checkout's file as the decision is read against it: one rule, no pool.
    let hourly = json!({"kind": "clock", "schedule": {"kind": "interval",
                        "clock_source": {"kind": "local"}, "every_ms": 3600000, "anchor_ms": 0}});
    let schedule = parse_standard_pack_schedule(
        &serde_json::to_vec(&json!({
            "schema_version": "actingcommand.schedule.v1",
            "rules": [{
                "id": OTHER,
                "package_id": OTHER,
                "trigger": hourly,
                "feedback_stop": hourly
            }]
        }))
        .expect("schedule bytes"),
    )
    .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"));
    let decision = Decision::of_document(
        json!({
            "schema_version": PACK_DECISION_SCHEMA,
            "class": "business",
            "overrides": {"feedback_stop": {"kind": "not", "predicate": own_end(UNSURE)}}
        }),
        Path::new(DECISION),
        &schedule,
    )
    .unwrap_or_else(|error| panic!("the decision reads: {}", error.message));
    let repo = Path::new("checkout");
    let place = StopPlace {
        repo,
        game: "neutral",
        package_id: RULE,
        decision: Some(&decision),
        own_index: Some(1),
    };

    let own = stop_on_unsure(1, RULE, "/feedback_stop/predicate/outcome_key");
    let given = refused_values(&uncertain_stop_refused(&place, &own));
    assert_eq!(
        given["path"].as_str().map(Path::new),
        Some(Path::new(DECISION)),
        "{given}"
    );
    assert_eq!(
        given["json_pointer"], "/overrides/feedback_stop/predicate/outcome_key",
        "{given}"
    );

    let other = refused_values(&uncertain_stop_refused(
        &place,
        &stop_on_unsure(0, OTHER, "/feedback_stop/outcome_key"),
    ));
    assert_eq!(
        other["path"].as_str().map(Path::new),
        Some(repo.join("schedule.json").as_path()),
        "{other}"
    );
    assert_eq!(
        other["json_pointer"], "/rules/0/feedback_stop/outcome_key",
        "{other}"
    );

    let kept = StopPlace {
        decision: None,
        ..place
    };
    let kept = refused_values(&uncertain_stop_refused(&kept, &own));
    assert_eq!(
        kept["path"].as_str().map(Path::new),
        Some(repo.join("schedule.json").as_path()),
        "{kept}"
    );
    assert_eq!(
        kept["json_pointer"], "/rules/1/feedback_stop/predicate/outcome_key",
        "{kept}"
    );
}
