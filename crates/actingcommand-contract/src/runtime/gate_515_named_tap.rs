// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 NAMED-TAP (`runtime-client` 31, which FOCUS-READ opened and no release has carried
// yet; contracts/application-lifecycle.md, "The foreground gate"): the optional request member
// `Input.named_application_id`.
// - n1: an `Input` without the member encodes byte for byte as under revision 30 (its token, its
//   action and nothing else) and revision 30's bytes decode into it; one with the member round-trips
//   it, alone and in its envelope, and names it once.
// - n2: only a plain tap names a package: a long tap, a swipe, a key, a text and a reset that name
//   one are `invalid_input_named_action`; a named package that is no Android package name is
//   `invalid_input_named_application`; a tap that names one validates, and so does every input that
//   names none.
// The packages are made up; no Runtime, no clock.

use super::*;

/// The package a tap names, made up.
const NAMED: &str = "com.example.dialog";

fn lease_token() -> LeaseToken {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    LeaseToken::new(
        *ids.mint_owner_epoch().expect("epoch").transport(),
        *ids.mint_lease_id().expect("lease").transport(),
        *ids.mint_instance_id().expect("instance").transport(),
        *ids.mint_holder_id().expect("holder").transport(),
        100,
    )
    .expect("lease token")
}

fn input(token: &LeaseToken, action: InputAction, named: Option<&str>) -> RuntimeOperation {
    RuntimeOperation::Input {
        token: token.clone(),
        action,
        frame: None,
        named_application_id: named.map(str::to_owned),
    }
}

/// `result` is the refusal `code`.
#[track_caller]
fn refused(result: RuntimeContractResult<()>, code: RuntimeContractCode) {
    assert_eq!(result.expect_err("refused").code(), code.code());
}

#[test]
fn named_tap_n1_an_input_without_the_member_is_revision_30s_and_one_with_it_round_trips() {
    let token = lease_token();
    let tap = InputAction::Tap { x: 120, y: 340 };
    let plain = input(&token, tap.clone(), None);
    let revision_30 = format!(
        r#"{{"operation":"input","token":{},"action":{}}}"#,
        serde_json::to_string(&token).expect("the token's bytes"),
        serde_json::to_string(&tap).expect("the action's bytes"),
    );
    assert_eq!(
        serde_json::to_string(&plain).expect("the input's bytes"),
        revision_30,
        "byte for byte revision 30's"
    );
    assert!(
        serde_json::from_str::<RuntimeOperation>(&revision_30).expect("revision 30's input")
            == plain
    );
    plain.validate().expect("an input that names nothing");

    let named = input(&token, tap, Some(NAMED));
    named.validate().expect("a plain tap that names a package");
    let text = serde_json::to_string(&named).expect("the named input's bytes");
    assert_eq!(
        text.matches(r#""named_application_id":"com.example.dialog""#)
            .count(),
        1,
        "{text}"
    );
    assert!(serde_json::from_str::<RuntimeOperation>(&text).expect("the named input") == named);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let envelope = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        named.clone(),
    )
    .expect("the envelope");
    let decoded: RuntimeRequest =
        serde_json::from_slice(&serde_json::to_vec(&envelope).expect("the envelope's bytes"))
            .expect("the envelope decodes");
    assert!(decoded.operation() == &named);
}

#[test]
fn named_tap_n2_only_a_plain_tap_names_a_package_and_only_an_android_package() {
    let token = lease_token();
    for action in [
        InputAction::LongTap {
            x: 1,
            y: 2,
            duration_ms: 500,
        },
        InputAction::Swipe {
            x1: 1,
            y1: 2,
            x2: 3,
            y2: 4,
            duration_ms: 100,
        },
        InputAction::Key {
            key: "back".to_owned(),
        },
        InputAction::Text {
            text: "neutral".to_owned(),
        },
        InputAction::Reset,
    ] {
        input(&token, action.clone(), None)
            .validate()
            .expect("the same input without a named package");
        refused(
            input(&token, action, Some(NAMED)).validate(),
            RuntimeContractCode::InvalidInputNamedAction,
        );
    }
    for package in [
        "",
        "dialog",
        "com..dialog",
        "1com.dialog",
        "com.example-dialog",
    ] {
        refused(
            input(&token, InputAction::Tap { x: 1, y: 2 }, Some(package)).validate(),
            RuntimeContractCode::InvalidInputNamedApplication,
        );
    }
    let overlong = format!("com.{}", "a".repeat(260));
    refused(
        input(&token, InputAction::Tap { x: 1, y: 2 }, Some(&overlong)).validate(),
        RuntimeContractCode::InvalidInputNamedApplication,
    );
}
