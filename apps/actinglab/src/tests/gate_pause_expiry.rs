// SPDX-License-Identifier: AGPL-3.0-only

// PAUSE-EXPIRY fix round 1 (`contracts/scheduling-pause.md`, "Persistence and expiry"; the
// coordinator's ruling: no tool borrows a pause that ends by itself, which would end in the middle
// of its work): `record start` borrows another party's pause of its instance only when that pause
// has no deadline. On the runtime client's scripted Runtime (loopback, the place of
// `gate_463_s17`), the status shows the instance paused by another party with a deadline: the
// start fails `scheduling_pause_held_until_deadline` (exit 1), its details the pause's reason and
// deadline and the instance; it sends no pause (the display read and the status read only), writes
// no session header and makes no recording directory. No device, no clock; made-up aliases.

use super::gate_392_da5cd::{DISPLAY_READ, display_known};
use super::gate_463_s17::{INSTANCE, Place, RECORD_ID, operations, status, wire};
use super::*;
use actingcommand_contract::{
    IdentifierIssuer, InstancePauseStage, InstancePauseState, RuntimeInstanceStatus,
    SchedulingPauseMode, SchedulingPauseReason,
};
use actingcommand_runtime_client::test_support::{ScriptedConnection, ScriptedRuntime};
use serde_json::json;

/// Another party's hold that ends by itself.
const HOLD: &str = "agent.hold";
/// Its deadline, on the Runtime's clock.
const DEADLINE: u64 = 1_700_000_060_000;

/// `alias`'s status, held by [`HOLD`] until [`DEADLINE`], as a Runtime of `runtime-client` 28
/// answers it on the Lab's connection.
fn held_until(alias: &str) -> RuntimeInstanceStatus {
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    RuntimeInstanceStatus::new(alias, instance_id, false, 0, false, false, false)
        .expect("instance status")
        .with_pause(Some(InstancePauseState {
            revision: 4,
            pause_reason: SchedulingPauseReason::new(HOLD).expect("a pause reason"),
            since_unix_ms: 1,
            stage: InstancePauseStage::Released,
            pause_mode: Some(SchedulingPauseMode::QuietOrLift),
            in_the_way: Vec::new(),
            expires_at_unix_ms: Some(DEADLINE),
        }))
        .expect("a paused instance's status")
}

#[test]
fn pause_expiry_a_recording_never_borrows_a_pause_with_a_deadline() {
    let _guard = env_lock();
    let place = Place::new();
    let runtime = ScriptedRuntime::start(&place.runtime(), |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(display_known(None))
                .request(status(owner_epoch, vec![held_until(INSTANCE)])),
        ]
    });

    let (code, refused) = place.start(RECORD_ID, &[]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "scheduling_pause_held_until_deadline",
        "{refused}"
    );
    let details = &refused["details"];
    assert_eq!(
        (
            &details["pause_reason"],
            &details["due_at_unix_ms"],
            &details["instance"]
        ),
        (&json!(HOLD), &json!(DEADLINE), &json!(INSTANCE)),
        "{refused}"
    );
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|message| message.contains("started nothing")),
        "{refused}"
    );
    // One connection: the display read and the status read; no pause was sent.
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(record.connections.len(), 1);
    assert_eq!(
        operations(&record.connections[0]),
        wire(&[DISPLAY_READ, "status"])
    );
    assert!(!place.header_path().exists(), "no session header");
    assert!(
        !place.recording_dir(RECORD_ID).exists(),
        "no recording directory"
    );
}
