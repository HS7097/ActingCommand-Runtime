// SPDX-License-Identifier: AGPL-3.0-only

// The named package of an input intent (`ledger` 18, Workflow #515 NAMED-TAP) is read only since
// 0.12.185 (the coordinator's rulings of 12-25 on the foreground gate;
// contracts/component-interfaces.md, the ledger row of revision 18): no writer makes the member any
// more, and a ledger that holds one still opens.
// - gone_l1: the intent a Runtime of 0.12.175 to 0.12.184 wrote of a named tap, with the focus user
//   and without it, decodes, validates and encodes to the same bytes, its package and user read; the
//   reader still refuses one whose package is no Android package name
//   (`invalid_input_provenance` at `named_application`); the intent written of the same tap now is
//   the same record without the member.
// The package is made up.

use super::sh1::{refused, written};
use super::*;
use crate::InputNamedApplication;
use crate::codes::SanitizationCode;

/// The package the tap named, made up.
const NAMED: &str = "com.example.dialog";

/// The stored payload of a named tap's intent: a tap at (120, 340) that named [`NAMED`], whose
/// window the Android user 10 held.
const STORED: &str = r#"{"family":"input","payload":{"kind":"intent","data":{"action":"input.tap","provenance":{"input_action":{"kind":"tap","x":120,"y":340},"named_application":{"application_id":"com.example.dialog","focus_user":10}},"audit":{}}}}"#;

#[test]
fn named_tap_gone_l1_an_intent_that_named_a_package_reads_checks_and_writes_back_the_same() {
    let without_user = STORED.replace(r#","focus_user":10"#, "");
    for (stored, focus_user) in [(STORED, Some(10)), (without_user.as_str(), None)] {
        let payload: EventPayload = serde_json::from_str(stored).expect("the record decodes");
        payload.validate().expect("the record validates");
        assert_eq!(
            serde_json::to_string(&payload).expect("the record encodes"),
            stored,
            "the same bytes"
        );
        let EventPayload::Input(InputPayload::Intent(intent)) = &payload else {
            panic!("an input intent: {payload:?}");
        };
        assert_eq!(
            intent
                .provenance()
                .and_then(|provenance| provenance.named_application.clone()),
            Some(InputNamedApplication {
                application_id: NAMED.to_owned(),
                focus_user,
            })
        );
    }

    let malformed = serde_json::from_str(&STORED.replace(NAMED, "dialog")).expect("a JSON record");
    let error = refused(malformed);
    assert_eq!(
        error.code(),
        SanitizationCode::InvalidInputProvenance.code()
    );
    assert_eq!(error.field(), "named_application");

    let now = written(
        InputPayloadDraft::intent_with_provenance(
            InputAction::Tap { x: 120, y: 340 },
            None,
            None,
            None,
            AuditInput::new(),
        )
        .into(),
    );
    assert_eq!(
        serde_json::to_string(&now).expect("the intent written now"),
        STORED.replace(
            r#","named_application":{"application_id":"com.example.dialog","focus_user":10}"#,
            ""
        ),
        "a new intent leaves the member out"
    );
}
