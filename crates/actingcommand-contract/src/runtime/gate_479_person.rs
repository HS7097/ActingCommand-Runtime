// SPDX-License-Identifier: AGPL-3.0-only

// #479 PERSON fix round 1 (0.12.116; contracts/scheduling-pause.md, "Resume"; `runtime-client`
// 19): the request member `ResumeScheduling.person_dealt_with`.
// - `person_a_resume_without_the_word_is_revision_18s_and_one_with_it_round_trips`: a resume
//   without the word, of one instance and of every instance, with an expectation and without,
//   encodes as revision 18's request did, naming no `person_dealt_with`, alone and in its
//   envelope; the word written `false` decodes to the same request; a resume with the word encodes
//   it `true` beside the scope, round-trips and validates, alone and in its envelope; and a
//   member the operation does not know still does not decode.

use super::*;
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";

fn instance() -> SchedulingPauseScope {
    SchedulingPauseScope::Instance {
        instance_alias: ALIAS.to_owned(),
    }
}

fn resume(
    scope: SchedulingPauseScope,
    expected: Option<SchedulingPauseExpectation>,
    person_dealt_with: bool,
) -> RuntimeOperation {
    RuntimeOperation::ResumeScheduling {
        scope,
        expected,
        person_dealt_with,
    }
}

/// The envelope of `operation`, as the Lab sends it.
fn envelope(ids: &IdentifierIssuer, operation: RuntimeOperation) -> RuntimeRequest {
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        operation,
    )
    .expect("runtime request")
}

fn wire(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("JSON")
}

#[test]
fn person_a_resume_without_the_word_is_revision_18s_and_one_with_it_round_trips() {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let expected = SchedulingPauseExpectation {
        owner_epoch: *ids.mint_owner_epoch().expect("owner epoch").transport(),
        revision: 3,
    };
    // Without the word: the request of revision 18, member for member.
    for (scope, expected) in [
        (instance(), None),
        (instance(), Some(expected)),
        (SchedulingPauseScope::Global, None),
    ] {
        let operation = resume(scope.clone(), expected, false);
        let mut revision_18 = json!({"operation": "resume_scheduling", "scope": wire(&scope)});
        if let Some(expected) = expected {
            revision_18["expected"] = wire(&expected);
        }
        let encoded = wire(&operation);
        assert_eq!(encoded, revision_18, "{encoded}");
        assert!(encoded.get("person_dealt_with").is_none(), "{encoded}");
        let mut written_false = revision_18.clone();
        written_false["person_dealt_with"] = json!(false);
        let decoded: RuntimeOperation =
            serde_json::from_value(written_false).expect("the word written false decodes");
        assert_eq!(decoded, operation);
        let sent = envelope(&ids, operation);
        let in_envelope = wire(&sent);
        assert!(
            in_envelope
                .get("operation")
                .is_some_and(|operation| operation.get("person_dealt_with").is_none()),
            "{in_envelope}"
        );
        let decoded: RuntimeRequest =
            serde_json::from_value(in_envelope).expect("the envelope decodes");
        decoded.validate().expect("the envelope validates");
        assert_eq!(decoded, sent);
    }

    // With the word: written beside the scope, round-tripped and valid.
    let operation = resume(instance(), Some(expected), true);
    let encoded = wire(&operation);
    assert_eq!(
        encoded,
        json!({
            "operation": "resume_scheduling",
            "scope": wire(&instance()),
            "expected": wire(&expected),
            "person_dealt_with": true
        })
    );
    let decoded: RuntimeOperation = serde_json::from_value(encoded).expect("the word decodes");
    decoded.validate().expect("the operation validates");
    assert_eq!(decoded, operation);
    let sent = envelope(&ids, operation);
    let decoded: RuntimeRequest =
        serde_json::from_value(wire(&sent)).expect("the envelope decodes");
    decoded.validate().expect("the envelope validates");
    assert_eq!(decoded, sent);

    // A member the operation does not know still does not decode.
    let mut unknown = wire(&resume(instance(), None, true));
    unknown["person_dealt"] = json!(true);
    assert!(
        serde_json::from_value::<RuntimeOperation>(unknown).is_err(),
        "an unknown member does not decode"
    );
}
