// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 FOCUS-READ (`runtime-client` 31; contracts/application-lifecycle.md, "The
// foreground gate"), the host's half, through the host's own request entry on a fake device:
// - h1: the device reports the instance's application as the resumed activity while a dialog's
//   window holds the focus of display 0 and the notification shade that of display 2: the answer
//   names both, the resumed activity as the gate reads it and every display as reported, and the
//   ledger does not move;
// - h2: an iOS handset has no adb: the read is Denied `application_foreground_unknown` caused by
//   `device_system_backend_missing` before anything is asked of it (no `acib` child starts);
// - h3: a read whose query fails (the resumed activity's, then the focus') is Failed
//   `application_foreground_unknown` (operation `read_foreground_view`) for that request alone:
//   no fact is written or invalidated (`application.foreground` and `device.connected` stay as
//   they were, and the ledger does not move), the Runtime goes on and the next read is answered.
// The packages and words are made up; nothing sleeps.

use super::gate_369_s6c::{head, send};
use super::gate_479_f3a::{ScriptedAcib, cause_of, host_of, ios_registration, prepared};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    APPLICATION_FOREGROUND_FACT_KEY, DisplayFocusView, ForegroundActivityView, ForegroundView,
    RuntimeFactRecord, RuntimeFactScope, WindowFocusKind,
};
use serde_json::json;

const ALIAS: &str = "neutral.instance";
const IOS_ALIAS: &str = "neutral.iphone";
/// The application the fake instance is assigned, which its device reports as resumed.
const GAME: &str = "neutral.application";
/// The package whose window holds display 0's focus over the resumed application.
const DIALOG: &str = "neutral.dialog.owner";
const DEVICE_CONNECTED: &str = "device.connected";
const VIEWED: &str = "request_foreground_view_completed";

fn read(host: &RuntimeHost, alias: &str, connection: u64) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::ForegroundView {
            instance_alias: alias.to_owned(),
        },
        connection,
    )
}

/// The focus the fake device reports: a dialog's window in front of display 0, the notification
/// shade in front of display 2.
fn focus() -> Vec<DisplayFocusView> {
    vec![
        DisplayFocusView {
            display_id: 0,
            focus: WindowFocusKind::Application,
            package: Some(DIALOG.to_owned()),
            window: None,
            user: Some(0),
        },
        DisplayFocusView {
            display_id: 2,
            focus: WindowFocusKind::SystemWindow,
            package: None,
            window: Some("NotificationShade".to_owned()),
            user: Some(0),
        },
    ]
}

/// A host of one fake instance `ALIAS` of id `instance_id` on `state`.
fn host_of_one(root: &TempDir, instance_id: InstanceId, state: &Arc<FakeState>) -> RuntimeHost {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(ALIAS, instance_id, Arc::clone(state))),
    )
    .expect("runtime host")
}

#[test]
fn focus_read_h1_the_answer_names_the_resumed_activity_and_each_displays_focus() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    *state.window_focus.lock().expect("window focus") = Some(Ok(focus()));
    let host = host_of_one(&root, instance_id(), &state);
    let before = head(&host);

    let receipt = read(&host, ALIAS, 5151);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(receipt.outcome().code().as_str(), VIEWED);
    let Some(RuntimeResult::ForegroundViewed { view }) = receipt.result() else {
        panic!("a foreground view: {receipt:?}");
    };
    assert_eq!(
        view,
        &ForegroundView {
            instance_alias: ALIAS.to_owned(),
            resumed: Some(ForegroundActivityView {
                package: GAME.to_owned(),
                user: None,
            }),
            displays: focus(),
        }
    );
    assert!(view.is_well_formed(), "{view:?}");
    assert_eq!(head(&host), before, "the read records nothing");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

#[test]
fn focus_read_h2_an_ios_handset_is_refused_before_anything_is_asked() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(prepared());
    let host = host_of(
        &root,
        vec![ios_registration(
            IOS_ALIAS,
            instance_id(),
            Arc::clone(&acib),
        )],
    );
    let launched = acib.launches();

    let refused = read(&host, IOS_ALIAS, 5152);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        HostCode::ApplicationForegroundUnknown.as_str()
    );
    assert!(
        cause_of(&refused, HostCode::DeviceSystemBackendMissing.as_str()).is_some(),
        "{refused:?}"
    );
    assert!(refused.result().is_none(), "{refused:?}");
    assert_eq!(acib.launches(), launched, "no acib child starts");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

#[test]
fn focus_read_h3_a_failed_query_fails_its_request_alone_and_touches_no_fact() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let instance = instance_id();
    let host = host_of_one(&root, instance, &state);
    let scope = RuntimeFactScope::Instance {
        instance_id: instance,
    };
    let observed_at_unix_ms = unix_ms_now().expect("wall clock");
    for (key, value) in [
        (
            APPLICATION_FOREGROUND_FACT_KEY,
            actingcommand_contract::FactValue::String(GAME.to_owned()),
        ),
        (
            DEVICE_CONNECTED,
            actingcommand_contract::FactValue::Boolean(true),
        ),
    ] {
        host.record_runtime_fact_for_test(RuntimeFactRecord {
            scope: scope.clone(),
            key: key.to_owned(),
            value,
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .expect("the gate's fact as the gate records it");
    }
    let facts = |host: &RuntimeHost| {
        [APPLICATION_FOREGROUND_FACT_KEY, DEVICE_CONNECTED].map(|key| {
            host.runtime_fact_for_test(&scope, key)
                .expect("the fact store reads")
        })
    };
    let facts_before = facts(&host);
    assert!(facts_before.iter().all(Option::is_some), "{facts_before:?}");
    let before = head(&host);

    // The resumed activity's query fails, then the focus' query.
    *state
        .foreground_error_once
        .lock()
        .expect("one-shot foreground error") = Some(DeviceError::fatal(
        "synthetic foreground query: adb device offline",
    ));
    let resumed_failed = read(&host, ALIAS, 5153);
    *state.window_focus.lock().expect("window focus") = Some(Err(DeviceError::fatal(
        "synthetic window focus query: dumpsys exited with status 1",
    )));
    let focus_failed = read(&host, ALIAS, 5154);
    for failed in [&resumed_failed, &focus_failed] {
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(
            failed.outcome().code().as_str(),
            HostCode::ApplicationForegroundUnknown.as_str(),
            "{failed:?}"
        );
        assert_eq!(
            failed.outcome().value("operation"),
            Some(&json!("read_foreground_view")),
            "{failed:?}"
        );
        assert!(failed.result().is_none(), "{failed:?}");
    }
    assert_eq!(head(&host), before, "nothing is written or invalidated");
    assert_eq!(
        facts(&host),
        facts_before,
        "the gate's facts stay as they were"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());

    *state.window_focus.lock().expect("window focus") = Some(Ok(focus()));
    let answered = read(&host, ALIAS, 5155);
    assert_eq!(
        answered.state(),
        RuntimeReceiptState::Completed,
        "{answered:?}"
    );
    assert_eq!(answered.outcome().code().as_str(), VIEWED);
    host.close().expect("close host");
}
