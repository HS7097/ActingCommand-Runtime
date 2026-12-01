// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 T (0.12.110; contracts/runtime-interface.md, "The prerequisite paths of a contained
// run"; `runtime-client` 17): the request member `ContainedTaskRequest.prerequisite_paths`.
// - `t_a_request_without_paths_is_todays_and_one_with_paths_round_trips`: a request without
//   paths, and the same request given none, encode byte for byte as revision 16's request and name
//   no `prerequisite_paths`, alone and in the run's envelope; a request with two paths round-trips
//   them in order as `{package_id, package_path}`, alone and in the run's envelope, and validates;
//   a path that is blank, holds a NUL or is longer than a contained task's path is
//   `invalid_contained_task_path`, given through the constructor and decoded from the wire alike;
//   an entry with another member does not decode.

use super::*;
use serde_json::{Value, json};

const PACKAGE: &str = "C:/ActingCommand/packs/neutral.trial";
const LEAD: &str = "C:/ActingCommand/packs/neutral.lead";
const FIRST: &str = "C:/ActingCommand/packs/neutral.first";
const ALIAS: &str = "neutral.trial";

/// The request a run start without `--prerequisite` builds: the package and a deadline.
fn todays() -> ContainedTaskRequest {
    ContainedTaskRequest::new(PACKAGE)
        .and_then(|request| request.with_response_deadline_ms(120_000))
        .expect("the request of today")
}

/// The run's envelope of `request`, as the Lab sends it.
fn run(ids: &IdentifierIssuer, request: ContainedTaskRequest) -> RuntimeRequest {
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder id"),
            request,
        ),
    )
    .expect("runtime request")
}

fn wire(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("JSON")
}

/// `result` is the refusal `code`.
#[track_caller]
fn refused<T: fmt::Debug>(result: RuntimeContractResult<T>, code: RuntimeContractCode) {
    assert_eq!(result.expect_err("refused").code(), code.code());
}

#[test]
fn t_a_request_without_paths_is_todays_and_one_with_paths_round_trips() {
    let today = todays();
    let given_none = today
        .clone()
        .with_prerequisite_paths(Vec::new())
        .expect("no paths");
    let bytes = serde_json::to_vec(&today).expect("JSON");
    assert_eq!(
        String::from_utf8(bytes.clone()).expect("UTF-8"),
        r#"{"package_path":"C:/ActingCommand/packs/neutral.trial","response_deadline_ms":120000}"#
    );
    assert_eq!(serde_json::to_vec(&given_none).expect("JSON"), bytes);
    assert_eq!(given_none, today);
    assert!(today.prerequisite_paths().is_empty());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let encoded = wire(&run(&ids, given_none));
    assert_eq!(
        encoded["operation"]["request"],
        json!({"package_path": PACKAGE, "response_deadline_ms": 120_000}),
        "{encoded}"
    );

    // Two paths, in the order given, alone and in the run's envelope.
    let paths = vec![
        ContainedTaskPrerequisitePath::new("neutral.lead", LEAD).expect("a path"),
        ContainedTaskPrerequisitePath::new("neutral.first", FIRST).expect("a path"),
    ];
    let given = todays()
        .with_prerequisite_paths(paths.clone())
        .expect("two paths");
    assert_eq!(given.prerequisite_paths(), paths.as_slice());
    let encoded = wire(&given);
    assert_eq!(
        encoded,
        json!({
            "package_path": PACKAGE,
            "response_deadline_ms": 120_000,
            "prerequisite_paths": [
                {"package_id": "neutral.lead", "package_path": LEAD},
                {"package_id": "neutral.first", "package_path": FIRST}
            ]
        })
    );
    let decoded: ContainedTaskRequest =
        serde_json::from_value(encoded).expect("the request decodes");
    decoded.validate().expect("the request validates");
    assert_eq!(decoded, given);
    let sent = run(&ids, given);
    let decoded: RuntimeRequest =
        serde_json::from_value(wire(&sent)).expect("the envelope decodes");
    decoded.validate().expect("the envelope validates");
    assert_eq!(decoded, sent);

    // A path a contained task's package path could not be, given and decoded.
    let code = RuntimeContractCode::InvalidContainedTaskPath;
    for path in [
        String::new(),
        "   ".to_owned(),
        "C:/packs/neutral\0lead".to_owned(),
        "p".repeat(MAX_CONTAINED_TASK_PATH_BYTES + 1),
    ] {
        refused(
            ContainedTaskPrerequisitePath::new("neutral.lead", path.clone()),
            code,
        );
        let mut encoded = wire(&todays());
        encoded["prerequisite_paths"] =
            json!([{"package_id": "neutral.lead", "package_path": path}]);
        let decoded: ContainedTaskRequest =
            serde_json::from_value(encoded).expect("the shape decodes");
        refused(decoded.validate(), code);
    }
    let mut encoded = wire(&todays());
    encoded["prerequisite_paths"] =
        json!([{"package_id": "neutral.lead", "package_path": LEAD, "sha256": "00"}]);
    assert!(
        serde_json::from_value::<ContainedTaskRequest>(encoded).is_err(),
        "an entry with another member does not decode"
    );
}
