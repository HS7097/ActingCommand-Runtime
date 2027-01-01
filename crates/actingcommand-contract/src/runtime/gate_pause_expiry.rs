// SPDX-License-Identifier: AGPL-3.0-only

// PAUSE-EXPIRY (`runtime-client` 28; contracts/scheduling-pause.md, "Operations and origin gate",
// "Persistence and expiry", "Status"): the request member `PauseScheduling.expires_at_unix_ms` and
// the status member `InstancePauseState.expires_at_unix_ms`.
// - c1: a pause without a deadline encodes byte for byte as under revision 27, in both modes and
//   both scopes, and decodes back into the same encoding; revision 27's encoding decodes into it.
// - c2: a deadline on an instance pause of a tool's hold validates, is written under
//   `expires_at_unix_ms` and round-trips; on the global scope it is
//   `invalid_scheduling_pause_expiry_scope`, on a person's pause (`stand`, or the mode absent)
//   `invalid_scheduling_pause_expiry_mode`; the bounds against the Runtime's clock are the
//   declarations of one minute and one day.
// - c3: an instance's pause without a deadline has no `expires_at_unix_ms` in a status, as under
//   revision 27; one with it carries the member and round-trips. Revision 49: asking for it
//   is independent of asking for the pending move; neither changes earlier request bytes.

use super::*;
use serde_json::{Value, json};

fn wire(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("JSON")
}

fn pause(
    scope: SchedulingPauseScope,
    pause_mode: SchedulingPauseMode,
    expires_at_unix_ms: Option<u64>,
) -> RuntimeOperation {
    RuntimeOperation::PauseScheduling {
        scope,
        pause_reason: SchedulingPauseReason::new("lab-hold").expect("pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode,
        expires_at_unix_ms,
    }
}

fn instance() -> SchedulingPauseScope {
    SchedulingPauseScope::Instance {
        instance_alias: "node.a".to_owned(),
    }
}

#[test]
fn pause_expiry_c1_a_pause_without_a_deadline_is_byte_for_byte_revision_27s() {
    for (scope, scope_wire) in [
        (
            instance(),
            json!({"kind": "instance", "instance_alias": "node.a"}),
        ),
        (SchedulingPauseScope::Global, json!({"kind": "global"})),
    ] {
        for (mode, mode_wire) in [
            (SchedulingPauseMode::Stand, "stand"),
            (SchedulingPauseMode::QuietOrLift, "quiet_or_lift"),
        ] {
            let operation = pause(scope.clone(), mode, None);
            operation.validate().expect("a valid pause");
            // Revision 27's members, and only them.
            assert_eq!(
                wire(&operation),
                json!({
                    "operation": "pause_scheduling",
                    "scope": scope_wire,
                    "pause_reason": "lab-hold",
                    "drain_timeout_ms": 1_000,
                    "pause_mode": mode_wire,
                })
            );
            let encoded = serde_json::to_string(&operation).expect("encodes");
            assert!(
                !encoded.contains("expires_at_unix_ms"),
                "no deadline member: {encoded}"
            );
            let decoded = serde_json::from_str::<RuntimeOperation>(&encoded).expect("decodes back");
            assert_eq!(
                serde_json::to_string(&decoded).expect("encodes again"),
                encoded,
                "byte for byte"
            );
            let RuntimeOperation::PauseScheduling {
                expires_at_unix_ms, ..
            } = decoded
            else {
                panic!("a pause: {decoded:?}");
            };
            assert_eq!(expires_at_unix_ms, None);
        }
    }
}

#[test]
fn pause_expiry_c2_only_a_tools_instance_hold_takes_a_deadline_and_it_round_trips() {
    assert_eq!(MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS, 60_000);
    assert_eq!(MAX_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS, 86_400_000);
    let hold = pause(
        instance(),
        SchedulingPauseMode::QuietOrLift,
        Some(1_700_000_060_000),
    );
    hold.validate().expect("a tool's hold with a deadline");
    assert_eq!(
        wire(&hold)["expires_at_unix_ms"],
        json!(1_700_000_060_000_u64)
    );
    let decoded = serde_json::from_value::<RuntimeOperation>(wire(&hold)).expect("decodes");
    assert_eq!(wire(&decoded), wire(&hold), "round-trips");
    let refused = |operation: RuntimeOperation| {
        operation
            .validate()
            .expect_err("refused")
            .code()
            .as_str()
            .to_owned()
    };
    assert_eq!(
        refused(pause(
            SchedulingPauseScope::Global,
            SchedulingPauseMode::QuietOrLift,
            Some(1_700_000_060_000),
        )),
        "invalid_scheduling_pause_expiry_scope"
    );
    assert_eq!(
        refused(pause(
            instance(),
            SchedulingPauseMode::Stand,
            Some(1_700_000_060_000),
        )),
        "invalid_scheduling_pause_expiry_mode"
    );
    // The mode absent is a person's pause.
    let absent_mode = serde_json::from_value::<RuntimeOperation>(json!({
        "operation": "pause_scheduling",
        "scope": {"kind": "instance", "instance_alias": "node.a"},
        "pause_reason": "lab-hold",
        "drain_timeout_ms": 1_000,
        "expires_at_unix_ms": 1_700_000_060_000_u64,
    }))
    .expect("decodes");
    assert_eq!(refused(absent_mode), "invalid_scheduling_pause_expiry_mode");
}

#[test]
fn pause_expiry_c3_a_status_pause_carries_its_deadline_only_when_it_has_one() {
    for (request, bytes) in [
        (RuntimeOperation::status(), r#"{"operation":"status"}"#),
        (
            RuntimeOperation::status_with_pending_move(),
            r#"{"operation":"status","with_pending_move":true}"#,
        ),
        (
            RuntimeOperation::status_with_pause_expiry(false),
            r#"{"operation":"status","with_pause_expiry":true}"#,
        ),
        (
            RuntimeOperation::status_with_pause_expiry(true),
            r#"{"operation":"status","with_pending_move":true,"with_pause_expiry":true}"#,
        ),
        (
            RuntimeOperation::status_with_handset_bindings(),
            r#"{"operation":"status","with_handset_bindings":true}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&request).expect("Status"), bytes);
        assert_eq!(
            serde_json::from_str::<RuntimeOperation>(bytes).expect("Status"),
            request
        );
    }
    let off = serde_json::from_value::<RuntimeOperation>(json!({
        "operation": "status", "with_pause_expiry": false, "with_handset_bindings": false
    }))
    .expect("the flag is off");
    assert_eq!(off, RuntimeOperation::status());
    let state = |expires_at_unix_ms: Option<u64>| InstancePauseState {
        revision: 2,
        pause_reason: SchedulingPauseReason::new("lab-hold").expect("reason"),
        since_unix_ms: 10,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::QuietOrLift),
        in_the_way: Vec::new(),
        expires_at_unix_ms,
    };
    let without = state(None);
    without.validate().expect("valid");
    assert_eq!(
        wire(&without),
        json!({
            "revision": 2,
            "pause_reason": "lab-hold",
            "since_unix_ms": 10,
            "stage": "released",
            "pause_mode": "quiet_or_lift",
        })
    );
    let with = state(Some(1_700_000_060_000));
    with.validate().expect("valid");
    assert_eq!(
        wire(&with)["expires_at_unix_ms"],
        json!(1_700_000_060_000_u64)
    );
    assert_eq!(
        serde_json::from_value::<InstancePauseState>(wire(&with)).expect("decodes"),
        with
    );
}
