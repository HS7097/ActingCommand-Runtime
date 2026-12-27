// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S5 (since 0.12.193; `ledger` 20; the coordinator's rulings of
// 12-20, questions 4 and 5; contracts/live-view.md, "The two records of a view";
// contracts/component-interfaces.md, the ledger row of revision 20): the two records of a view.
// - c1: a command record of another action is byte for byte what revision 19 wrote, and names no
//   view.
// - c2: a view's open and its end are written as the contract spells them and read back to the same
//   bytes, each end word of the live view's list included; the two counts no Runtime keeps yet read
//   back when a record has them and are absent when it has none.
// - c3: the action, the end's kind and its words are closed and both records refuse a member they
//   do not have, so a reader of an earlier revision refuses them as this one refuses a word of a
//   later one; an open always names its view, numbered from 1, and no other record names one.
// - c4: the public projection, the payload a `ui` page carries, says the action and nothing else of
//   either record.
// The numbers are made up.

use super::sh1::{read_back, refused, with, without, written};
use super::*;
use crate::codes::SanitizationCode;
use crate::{ChannelBinding, ChannelVia, LiveViewEnd, LiveViewEnded, RuntimeChannel};
use serde_json::{Value, json};

const OPENED: &str = r#"{"family":"command","payload":{"kind":"received","data":{"action":"runtime.live_view","channel":"ui","view_id":7,"audit":{}}}}"#;

const ENDED: &str = r#"{"family":"runtime","payload":{"kind":"live_view_ended","data":{"view_id":7,"end":"closed","channel":"ui","frames_delivered":540,"frames_dropped":12,"audit":{}}}}"#;

/// The command record of an observation the Lab's MCP server handed over, as revision 19 wrote it.
const OBSERVED: &str = r#"{"family":"command","payload":{"kind":"received","data":{"action":"runtime.readonly_observe","channel":"lab","via":"mcp","audit":{}}}}"#;

fn parsed(record: &str) -> Value {
    serde_json::from_str(record).expect("a JSON record")
}

/// `record` decodes, validates and encodes to the same bytes.
fn same_bytes(record: &str) -> EventPayload {
    let payload: EventPayload = serde_json::from_str(record).expect("the record decodes");
    payload.validate().expect("the record validates");
    assert_eq!(
        serde_json::to_string(&payload).expect("the record encodes"),
        record
    );
    payload
}

fn ended_by(payload: &EventPayload) -> &LiveViewEndedPayload {
    let EventPayload::Runtime(RuntimePayload::LiveViewEnded(ended)) = payload else {
        panic!("a view's end: {payload:?}");
    };
    ended
}

#[test]
fn live_view_s5_c1_a_command_of_another_action_keeps_its_bytes_and_names_no_view() {
    let payload = same_bytes(OBSERVED);
    let EventPayload::Command(CommandPayload::Received(received)) = &payload else {
        panic!("a command received: {payload:?}");
    };
    assert_eq!(received.view_id(), None);
    let now = CommandPayloadDraft::received_on_channel(
        EventAction::RuntimeReadonlyObserve,
        Some(ChannelBinding {
            channel: RuntimeChannel::Lab,
            via: Some(ChannelVia::Mcp),
            initiator: None,
        }),
        AuditInput::new(),
    );
    assert_eq!(written(now.into()), parsed(OBSERVED));
}

#[test]
fn live_view_s5_c2_a_views_open_and_its_end_read_back_to_the_same_bytes() {
    let channel = Some(ChannelBinding::new(RuntimeChannel::Ui));
    assert_eq!(
        written(CommandPayloadDraft::live_view_opened(7, channel).into()),
        parsed(OPENED)
    );
    let opened = same_bytes(OPENED);
    assert_eq!(
        (opened.event_type(), opened.action()),
        (EventType::CommandReceived, EventAction::RuntimeLiveView)
    );
    let EventPayload::Command(CommandPayload::Received(received)) = &opened else {
        panic!("a command received: {opened:?}");
    };
    assert_eq!(
        (received.view_id(), received.channel(), received.via()),
        (Some(7), Some(RuntimeChannel::Ui), None)
    );

    let end = LiveViewEnded {
        view_id: 7,
        end: LiveViewEnd::Closed,
        channel,
        frames_delivered: 540,
        frames_dropped: 12,
        idle_captures: None,
        captures_failed: None,
    };
    assert_eq!(
        written(RuntimePayloadDraft::live_view_ended(end).into()),
        parsed(ENDED)
    );
    let payload = same_bytes(ENDED);
    assert_eq!(
        (
            payload.event_type(),
            payload.action(),
            payload.sensitivity()
        ),
        (
            EventType::RuntimeLifecycleObserved,
            EventAction::RuntimeLiveView,
            Sensitivity::Internal
        )
    );
    let ended = ended_by(&payload);
    assert_eq!((ended.view_id(), ended.end()), (7, LiveViewEnd::Closed));
    assert_eq!(ended.channel(), Some(RuntimeChannel::Ui));
    assert_eq!(
        (ended.frames_delivered(), ended.frames_dropped()),
        (540, 12)
    );
    assert_eq!(
        (ended.idle_captures(), ended.captures_failed()),
        (None, None)
    );

    for word in LiveViewEnd::ALL {
        let spelled = serde_json::to_value(word).expect("a word encodes");
        let payload = read_back(&with(parsed(ENDED), "end", spelled));
        assert_eq!(ended_by(&payload).end(), word);
    }
    // The members kept for the frames taken for an idle view; 0 is a count, not an absence.
    let counted = with(parsed(ENDED), "idle_captures", json!(3));
    let payload = read_back(&with(counted, "captures_failed", json!(0)));
    let ended = ended_by(&payload);
    assert_eq!(
        (ended.idle_captures(), ended.captures_failed()),
        (Some(3), Some(0))
    );
}

#[test]
fn live_view_s5_c3_a_word_or_a_member_outside_the_shapes_is_refused() {
    let undecodable = |record: String, what: &str| {
        assert!(
            serde_json::from_str::<EventPayload>(&record).is_err(),
            "{what} was taken: {record}"
        );
    };
    undecodable(
        OPENED.replace("runtime.live_view", "runtime.live_view_next"),
        "an action of a later revision",
    );
    undecodable(
        ENDED.replace("live_view_ended", "live_view_left"),
        "a runtime record of a later revision",
    );
    undecodable(
        ENDED.replace(r#""end":"closed""#, r#""end":"left""#),
        "an end of a later revision",
    );
    for record in [OPENED, ENDED] {
        undecodable(
            record.replace(r#""view_id":7"#, r#""view_id":7,"frame":1"#),
            "a member too many",
        );
    }
    for member in ["view_id", "end", "frames_delivered", "frames_dropped"] {
        undecodable(
            without(parsed(ENDED), member).to_string(),
            "an end without a member it always has",
        );
    }

    let requested = written(
        CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()).into(),
    );
    for (what, stored, field) in [
        (
            "an open that names no view",
            without(parsed(OPENED), "view_id"),
            "view_id",
        ),
        (
            "an open of a view numbered 0",
            with(parsed(OPENED), "view_id", json!(0)),
            "view_id",
        ),
        (
            "another command that names a view",
            with(parsed(OBSERVED), "view_id", json!(7)),
            "view_id",
        ),
        (
            "a frame request that names a view",
            with(requested, "view_id", json!(7)),
            "view_id",
        ),
        (
            "an end of a view numbered 0",
            with(parsed(ENDED), "view_id", json!(0)),
            "live_view_ended",
        ),
        (
            "an end handed over on another channel than the Lab's",
            with(parsed(ENDED), "via", json!("mcp")),
            "live_view_ended",
        ),
    ] {
        let error = refused(stored);
        assert_eq!(
            (error.code(), error.field()),
            (SanitizationCode::InvalidSanitizedPayload.code(), field),
            "{what}"
        );
    }
}

#[test]
fn live_view_s5_c4_a_public_page_says_the_action_and_nothing_else_of_either_record() {
    for (record, event_type) in [
        (OPENED, EventType::CommandReceived),
        (ENDED, EventType::RuntimeLifecycleObserved),
    ] {
        let projected = serde_json::to_value(same_bytes(record).public_projection())
            .expect("the projection encodes");
        assert_eq!(
            projected["payload"],
            json!({"event_type": event_type, "action": "runtime.live_view"})
        );
    }
}
