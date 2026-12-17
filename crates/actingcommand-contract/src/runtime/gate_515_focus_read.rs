// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 FOCUS-READ (`runtime-client` 31; contracts/application-lifecycle.md, "The
// foreground gate"; contracts/component-interfaces.md, the `runtime-client` row of revision 31):
// the request kind `ForegroundView` and its answer `ForegroundViewed`.
// - f1: the status read, which no part of this slice touches, encodes byte for byte as under
//   revision 30 (`{"operation":"status"}`), alone and in its envelope, and revision 30's bytes
//   decode into it; the new kind names the alias alone, round-trips, is a general read that records
//   nothing, is not on the UI list and completes with its own success code.
// - f2: the answer names the resumed activity and each display's focus (an application with its
//   package and user, a system window with its word and user, none with nothing), round-trips and
//   holds together, without a resumed activity too; no display at all (fix round 1), a focus that
//   names the wrong members, a display named twice, more displays than the bound, an empty package
//   and an unknown member do not.
// The packages and words are made up; no Runtime, no clock.

use super::*;
use serde_json::json;

const ALIAS: &str = "neutral.instance";

fn envelope(operation: RuntimeOperation) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        operation,
    )
    .expect("the envelope")
}

/// Whether `bytes` hold `part` somewhere.
fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

fn application(display_id: u32, package: &str, user: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::Application,
        package: Some(package.to_owned()),
        window: None,
        user: Some(user),
    }
}

fn system_window(display_id: u32, word: &str, user: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::SystemWindow,
        package: None,
        window: Some(word.to_owned()),
        user: Some(user),
    }
}

fn no_focus(display_id: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::NoFocus,
        package: None,
        window: None,
        user: None,
    }
}

fn view() -> ForegroundView {
    ForegroundView {
        instance_alias: ALIAS.to_owned(),
        resumed: Some(ForegroundActivityView {
            package: "com.example.game".to_owned(),
            user: Some(0),
        }),
        displays: vec![
            application(0, "com.example.dialog", 0),
            system_window(2, "NotificationShade", 0),
            no_focus(5),
        ],
    }
}

/// The fixture's view, changed by `change`.
fn changed(change: impl FnOnce(&mut ForegroundView)) -> ForegroundView {
    let mut changed = view();
    change(&mut changed);
    changed
}

#[test]
fn focus_read_f1_the_status_read_is_revision_30s_and_the_new_kind_names_the_alias_alone() {
    let status = RuntimeOperation::status();
    let revision_30: &[u8] = br#"{"operation":"status"}"#;
    assert_eq!(
        serde_json::to_vec(&status).expect("the status read's bytes"),
        revision_30,
        "byte for byte revision 30's"
    );
    assert!(
        serde_json::from_slice::<RuntimeOperation>(revision_30).expect("revision 30's read")
            == status
    );
    let status_envelope = serde_json::to_vec(&envelope(status)).expect("the envelope's bytes");
    assert!(
        holds(&status_envelope, br#""operation":{"operation":"status"}"#),
        "{}",
        String::from_utf8_lossy(&status_envelope)
    );
    assert!(
        !holds(&status_envelope, b"foreground"),
        "{}",
        String::from_utf8_lossy(&status_envelope)
    );

    let read = RuntimeOperation::ForegroundView {
        instance_alias: ALIAS.to_owned(),
    };
    let encoded = serde_json::to_value(&read).expect("the read encodes");
    assert_eq!(
        encoded,
        json!({"operation": "foreground_view", "instance_alias": ALIAS})
    );
    assert!(serde_json::from_value::<RuntimeOperation>(encoded).expect("the read decodes") == read);
    read.validate().expect("the read validates");
    assert!(
        RuntimeOperation::ForegroundView {
            instance_alias: String::new(),
        }
        .validate()
        .is_err(),
        "an empty alias is refused"
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(json!({
            "operation": "foreground_view",
            "instance_alias": ALIAS,
            "display_id": 0,
        }))
        .is_err(),
        "the kind takes no other member"
    );
    assert_eq!(read.kind(), RuntimeOperationKind::ForegroundView);
    let class = RuntimeOperationKind::ForegroundView.interface_class();
    assert_eq!(class.block, InterfaceBlock::General);
    assert_eq!(class.class, Some(InterfaceClass::Read));
    assert!(!class.g14_copied, "the read records nothing");
    assert!(!ui_allows(RuntimeOperationKind::ForegroundView));
    assert_eq!(
        RuntimeOperationKind::ForegroundView
            .success_code()
            .map(Code::as_str),
        Some("request_foreground_view_completed")
    );
}

#[test]
fn focus_read_f2_the_answer_names_the_resumed_activity_and_each_displays_focus() {
    let answer = RuntimeResult::ForegroundViewed { view: view() };
    let encoded = serde_json::to_value(&answer).expect("the answer encodes");
    assert_eq!(
        encoded,
        json!({
            "kind": "foreground_viewed",
            "view": {
                "instance_alias": ALIAS,
                "resumed": {"package": "com.example.game", "user": 0},
                "displays": [
                    {"display_id": 0, "focus": "application", "package": "com.example.dialog", "user": 0},
                    {"display_id": 2, "focus": "system_window", "window": "NotificationShade", "user": 0},
                    {"display_id": 5, "focus": "none"},
                ],
            },
        })
    );
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(encoded).expect("the answer decodes"),
        answer
    );
    assert!(view().is_well_formed());
    // An emulator's resumed activity carries no user; no resumed activity is an answer too, its
    // displays as read.
    let mut emulator = view();
    emulator.resumed = Some(ForegroundActivityView {
        package: "com.example.game".to_owned(),
        user: None,
    });
    assert!(emulator.is_well_formed());
    assert_eq!(
        serde_json::to_value(&emulator).expect("the view encodes")["resumed"],
        json!({"package": "com.example.game"})
    );
    let none_resumed = changed(|view| view.resumed = None);
    assert!(none_resumed.is_well_formed());

    let bound = u32::try_from(MAX_FOREGROUND_VIEW_DISPLAYS).expect("a small bound");
    let ill_formed = [
        // Fix round 1: no display read is no answer, with a resumed activity or without.
        changed(|view| view.displays = Vec::new()),
        changed(|view| {
            view.resumed = None;
            view.displays = Vec::new();
        }),
        changed(|view| view.displays[0].user = None),
        changed(|view| view.displays[1].package = Some("com.example.dialog".to_owned())),
        changed(|view| view.displays[2].user = Some(0)),
        changed(|view| view.displays.push(no_focus(0))),
        changed(|view| view.displays = (0..=bound).map(no_focus).collect()),
        changed(|view| {
            view.resumed = Some(ForegroundActivityView {
                package: String::new(),
                user: None,
            });
        }),
        changed(|view| {
            view.displays[1].window = Some("w".repeat(MAX_FOREGROUND_VIEW_NAME_BYTES + 1));
        }),
    ];
    for view in &ill_formed {
        assert!(!view.is_well_formed(), "{view:?}");
    }
    assert!(
        serde_json::from_value::<ForegroundView>(json!({
            "instance_alias": ALIAS,
            "displays": [],
            "focused_display": 0,
        }))
        .is_err(),
        "the view takes no other member"
    );
}
