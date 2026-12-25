// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 NAMED-TAP's request member `Input.named_application_id` (`runtime-client` 31) is
// removed at `runtime-client` 37 (0.12.185; the owner's decision of 12-24; the coordinator's rulings
// of 12-25 on the foreground gate; contracts/component-interfaces.md, the `runtime-client` row of
// revision 37).
// - gone_n1: an `Input` that carries the member, whatever it holds, does not decode, alone or in its
//   envelope, so an earlier client's named tap ends the connection and is never taken as a tap that
//   names nothing; an `Input` without it is the bytes it was (its token and its action) and decodes.
// The package is made up; no Runtime, no clock.

use super::*;
use serde_json::{Value, json};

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

#[test]
fn named_tap_gone_n1_an_input_that_names_a_package_does_not_decode() {
    let token = lease_token();
    let action = InputAction::Tap { x: 120, y: 340 };
    let tap = RuntimeOperation::Input {
        token: token.clone(),
        action: action.clone(),
        frame: None,
    };
    assert_eq!(
        serde_json::to_string(&tap).expect("the input's bytes"),
        format!(
            r#"{{"operation":"input","token":{},"action":{}}}"#,
            serde_json::to_string(&token).expect("the token's bytes"),
            serde_json::to_string(&action).expect("the action's bytes"),
        ),
        "an input that names nothing keeps its bytes"
    );

    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let envelope = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        tap.clone(),
    )
    .expect("the envelope");
    let wire = serde_json::to_value(&envelope).expect("the envelope's wire shape");
    let decoded: RuntimeRequest =
        serde_json::from_value(wire.clone()).expect("the envelope without the member decodes");
    assert!(decoded.operation() == &tap);

    for named in [json!("com.example.dialog"), json!(""), Value::Null] {
        let mut operation = serde_json::to_value(&tap).expect("the input's wire shape");
        operation["named_application_id"] = named.clone();
        let error = serde_json::from_value::<RuntimeOperation>(operation)
            .expect_err("an input that carries the member does not decode");
        assert!(
            error
                .to_string()
                .contains("unknown field `named_application_id`"),
            "{named}: {error}"
        );

        let mut carrying = wire.clone();
        carrying["operation"]["named_application_id"] = named.clone();
        assert!(
            serde_json::from_value::<RuntimeRequest>(carrying).is_err(),
            "{named}: nor does its envelope"
        );
    }
}
