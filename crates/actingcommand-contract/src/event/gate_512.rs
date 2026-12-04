// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #512 (the coordinator's shape; Runtime 0.12.130; contracts/component-interfaces.md, the
// runtime-client row of revision 20): the event query's member `policy_task_prefix`.
// - A query without it serializes byte for byte as under revision 19 (the default query's exact
//   bytes, and a query with filters names no such member); one with it adds that member alone
//   and round-trips.
// - The rule: an empty prefix or one over 256 bytes is refused (`policy_task_prefix`), one of 256
//   bytes is taken; a prefix without an instance condition is refused
//   (`policy_task_prefix_instance`), with `instance_id` or a non-empty `instance_ids` taken; both
//   under `invalid_event_query_policy_task_prefix_filter`. The instance rule is checked last: a
//   query that also breaks another rule is refused by that rule's code.
// - A subscription takes no prefix (`invalid_runtime_subscription_request`), with or without an
//   instance; the same subscription without it is taken.

use super::*;
use crate::{ProjectionProfile, RuntimeSubscriptionRequest, SubscriptionCursor};
use serde_json::Value;

const PREFIX: &str = "neutral.daily.";
const REFUSED: &str = "invalid_event_query_policy_task_prefix_filter";
/// The default query as revision 19 serializes it.
const DEFAULT_QUERY: &str = r#"{"from_sequence":null,"to_sequence":null,"event_type":null,"minimum_severity":null,"source":null,"instance_id":null,"request_id":null,"correlation_id":null,"causation_id":null,"task_id":null,"run_id":null,"lease_id":null,"frame_id":null,"action_id":null,"recognition_id":null}"#;

fn instance() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// The code and the refused rule of `query`'s refusal; `None` when the query is taken.
fn refusal(query: &EventQuery) -> Option<(String, &'static str)> {
    query
        .validate()
        .err()
        .map(|error| (error.code().as_str().to_owned(), error.field()))
}

#[test]
fn t512_a_query_without_the_prefix_is_revision_19s_and_one_with_it_round_trips() {
    assert_eq!(
        serde_json::to_string(&EventQuery::default()).expect("the default query encodes"),
        DEFAULT_QUERY
    );
    let filtered = EventQuery {
        instance_id: Some(instance()),
        event_type: Some(EventType::CommandReceived),
        minimum_severity: Some(EventSeverity::Warning),
        ..EventQuery::default()
    };
    let without = serde_json::to_value(&filtered).expect("the query encodes");
    assert!(
        without.get("policy_task_prefix").is_none(),
        "a query without the prefix names no such member: {without}"
    );

    let prefixed = EventQuery {
        policy_task_prefix: Some(PREFIX.to_owned()),
        ..filtered
    };
    let mut with = serde_json::to_value(&prefixed).expect("the prefixed query encodes");
    let members = with.as_object_mut().expect("a query is an object");
    assert_eq!(
        members.remove("policy_task_prefix"),
        Some(Value::String(PREFIX.to_owned()))
    );
    assert_eq!(with, without, "the prefix adds its own member alone");
    let text = serde_json::to_string(&prefixed).expect("the prefixed query encodes");
    assert_eq!(
        serde_json::from_str::<EventQuery>(&text).expect("the prefixed query decodes"),
        prefixed
    );
}

#[test]
fn t512_a_prefix_is_non_empty_within_256_bytes_and_on_an_instance() {
    let on_instance = |prefix: String| EventQuery {
        instance_id: Some(instance()),
        policy_task_prefix: Some(prefix),
        ..EventQuery::default()
    };
    assert_eq!(MAX_EVENT_QUERY_POLICY_TASK_PREFIX_BYTES, 256);
    for (name, query, refused) in [
        (
            "an empty prefix",
            on_instance(String::new()),
            Some((REFUSED.to_owned(), "policy_task_prefix")),
        ),
        (
            "a prefix of 257 bytes",
            on_instance("n".repeat(257)),
            Some((REFUSED.to_owned(), "policy_task_prefix")),
        ),
        ("a prefix of 256 bytes", on_instance("n".repeat(256)), None),
        (
            "no instance",
            EventQuery {
                policy_task_prefix: Some(PREFIX.to_owned()),
                ..EventQuery::default()
            },
            Some((
                REFUSED.to_owned(),
                EVENT_QUERY_POLICY_TASK_PREFIX_INSTANCE_RULE,
            )),
        ),
        (
            "an empty instance set",
            EventQuery {
                instance_ids: Vec::new(),
                policy_task_prefix: Some(PREFIX.to_owned()),
                ..EventQuery::default()
            },
            Some((
                REFUSED.to_owned(),
                EVENT_QUERY_POLICY_TASK_PREFIX_INSTANCE_RULE,
            )),
        ),
        (
            "an instance set",
            EventQuery {
                instance_ids: vec![instance(), instance()],
                policy_task_prefix: Some(PREFIX.to_owned()),
                ..EventQuery::default()
            },
            None,
        ),
        (
            "no instance and bounds out of order",
            EventQuery {
                from_timestamp_unix_ms: Some(2),
                to_timestamp_unix_ms: Some(1),
                policy_task_prefix: Some(PREFIX.to_owned()),
                ..EventQuery::default()
            },
            Some(("invalid_event_query_bounds".to_owned(), "query")),
        ),
    ] {
        assert_eq!(refusal(&query), refused, "{name}");
    }
}

#[test]
fn t512_a_subscription_takes_no_prefix() {
    let subscription = |query: EventQuery| {
        RuntimeSubscriptionRequest::new(
            query,
            ProjectionProfile::Ui,
            SubscriptionCursor::default(),
            0,
            1,
        )
        .map(|_| ())
        .map_err(|error| error.code().as_str().to_owned())
    };
    let on_instance = EventQuery {
        instance_id: Some(instance()),
        ..EventQuery::default()
    };
    assert_eq!(subscription(on_instance.clone()), Ok(()));
    for query in [
        EventQuery {
            policy_task_prefix: Some(PREFIX.to_owned()),
            ..on_instance
        },
        EventQuery {
            policy_task_prefix: Some(PREFIX.to_owned()),
            ..EventQuery::default()
        },
    ] {
        assert_eq!(
            subscription(query),
            Err("invalid_runtime_subscription_request".to_owned())
        );
    }
}
