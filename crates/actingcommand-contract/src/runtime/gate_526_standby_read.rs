// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 standby read (`runtime-client` 53; contracts/runtime-config.md, "Reading the standby
// state"): the request member `Status.with_standby` and the status members
// `RuntimeInstanceStatus.standby` and `RuntimeControlPlaneStatus.standby_unread`.
// - sr_c1: every `Status` of before encodes to the bytes it had, false is omitted, and a status read
//   without the member is byte for byte what it was; the standby is asked for with the pending move
//   and the pause deadlines in any combination.
// - sr_c2: every word of the rest and of its place, the standby package and the move set aside, a
//   plan with and without a time, and the member the device rests on, each in its wire form and read
//   back; a member or a word the contract does not know is refused.
// - sr_c3: a status that asked and got none says why in one member, `standby_unread`, with no
//   instance's `standby`, every other byte what it was; it reads back, and a word the contract does
//   not know is refused.

use super::*;
use serde_json::{Value, json};

fn instance(alias: &str) -> RuntimeInstanceStatus {
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeInstanceStatus::new(
        alias,
        *issuer.mint_instance_id().expect("instance id").transport(),
        false,
        0,
        false,
        false,
        false,
    )
    .expect("instance status")
}

/// A standby of which nothing but `rest` is known.
fn standby(rest: StandbyRest) -> InstanceStandby {
    InstanceStandby {
        rest,
        set_aside: None,
        plan: None,
        device: None,
    }
}

fn on(package_id: &str) -> StandbyPlace {
    StandbyPlace::Standby {
        package_id: package_id.to_owned(),
    }
}

#[test]
fn sr_c1_a_status_that_does_not_ask_is_byte_for_byte_what_it_was() {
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
        (
            RuntimeOperation::status_with_standby(false, false),
            r#"{"operation":"status","with_standby":true}"#,
        ),
        (
            RuntimeOperation::status_with_standby(true, false),
            r#"{"operation":"status","with_pending_move":true,"with_standby":true}"#,
        ),
        (
            RuntimeOperation::status_with_standby(false, true),
            r#"{"operation":"status","with_pause_expiry":true,"with_standby":true}"#,
        ),
        (
            RuntimeOperation::status_with_standby(true, true),
            r#"{"operation":"status","with_pending_move":true,"with_pause_expiry":true,"with_standby":true}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&request).expect("Status"), bytes);
        assert_eq!(
            serde_json::from_str::<RuntimeOperation>(bytes).expect("Status"),
            request
        );
    }
    assert_eq!(
        serde_json::from_value::<RuntimeOperation>(
            json!({"operation": "status", "with_standby": false})
        )
        .expect("the flag is off"),
        RuntimeOperation::status()
    );

    let owner_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let plain =
        RuntimeControlPlaneStatus::new(owner_epoch, vec![instance("node.a"), instance("node.b")])
            .expect("a status");
    let bytes = serde_json::to_string(&plain).expect("a status");
    let id = |index: usize| {
        serde_json::to_string(&plain.instances()[index].instance_id()).expect("instance id")
    };
    let row = |alias: &str, id: String| {
        format!(
            concat!(
                r#"{{"instance_alias":"{}","instance_id":{},"lease_active":false,"#,
                r#""queued_request_count":0,"takeover_cooldown_active":false,"#,
                r#""destructive_step_active":false,"preempt_requested":false,"#,
                r#""emulator_state":{{"state":"unknown"}}}}"#
            ),
            alias, id
        )
    };
    assert_eq!(
        bytes,
        format!(
            r#"{{"owner_epoch":{},"instances":[{},{}]}}"#,
            serde_json::to_string(&owner_epoch).expect("owner epoch"),
            row("node.a", id(0)),
            row("node.b", id(1)),
        ),
        "the members of before and no other"
    );

    // Asked for, each instance carries its own; without them the answer is the one of before.
    let standbys = BTreeMap::from([
        (
            plain.instances()[0].instance_id(),
            standby(StandbyRest::Missed),
        ),
        (
            plain.instances()[1].instance_id(),
            standby(StandbyRest::NotResting),
        ),
    ]);
    let asked = plain.clone().with_standby(standbys);
    asked.validate().expect("a status with its standbys");
    let shown = asked
        .instances()
        .iter()
        .map(|instance| instance.standby().map(|standby| standby.rest.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        shown,
        [Some(StandbyRest::Missed), Some(StandbyRest::NotResting)]
    );
    assert_ne!(asked, plain);
    assert_eq!(
        serde_json::to_string(&asked.with_standby(BTreeMap::new())).expect("a status"),
        bytes
    );
}

#[test]
fn sr_c2_each_state_of_a_standby_has_its_own_wire_form() {
    let plan = StandbyPlan {
        evaluated_at_unix_ms: 1_000,
        next_work_unix_ms: Some(9_000),
    };
    let cases: [(InstanceStandby, Value); 9] = [
        (
            standby(StandbyRest::NotResting),
            json!({"rest": {"state": "not_resting"}}),
        ),
        (
            standby(StandbyRest::Moving),
            json!({"rest": {"state": "moving"}}),
        ),
        (
            standby(StandbyRest::Resting {
                place: StandbyPlace::ReturnHome,
            }),
            json!({"rest": {"state": "resting", "place": {"kind": "return_home"}}}),
        ),
        (
            standby(StandbyRest::Resting {
                place: on("neutral.standby"),
            }),
            json!({"rest": {"state": "resting",
                "place": {"kind": "standby", "package_id": "neutral.standby"}}}),
        ),
        (
            InstanceStandby {
                plan: Some(plan),
                ..standby(StandbyRest::Rested {
                    place: on("neutral.standby"),
                })
            },
            json!({
                "rest": {"state": "rested",
                    "place": {"kind": "standby", "package_id": "neutral.standby"}},
                "plan": {"evaluated_at_unix_ms": 1_000, "next_work_unix_ms": 9_000},
            }),
        ),
        (
            standby(StandbyRest::Missed),
            json!({"rest": {"state": "missed"}}),
        ),
        (
            InstanceStandby {
                set_aside: Some(StandbyPackageSetAside {
                    package_id: "neutral.standby".to_owned(),
                    failures: 2,
                    until_unix_ms: 5_000,
                }),
                plan: Some(StandbyPlan {
                    next_work_unix_ms: None,
                    ..plan
                }),
                ..standby(StandbyRest::Rested {
                    place: StandbyPlace::ReturnHome,
                })
            },
            json!({
                "rest": {"state": "rested", "place": {"kind": "return_home"}},
                "set_aside": {"package_id": "neutral.standby", "failures": 2, "until_unix_ms": 5_000},
                "plan": {"evaluated_at_unix_ms": 1_000},
            }),
        ),
        (
            InstanceStandby {
                device: Some(StandbyDevice {
                    rests_on: "node.b".to_owned(),
                    set_aside: Some(StandbyMoveSetAside {
                        failures: 1,
                        until_unix_ms: Some(7_000),
                    }),
                }),
                ..standby(StandbyRest::NotResting)
            },
            json!({
                "rest": {"state": "not_resting"},
                "device": {"rests_on": "node.b",
                    "set_aside": {"failures": 1, "until_unix_ms": 7_000}},
            }),
        ),
        (
            InstanceStandby {
                device: Some(StandbyDevice {
                    rests_on: "node.b".to_owned(),
                    set_aside: Some(StandbyMoveSetAside {
                        failures: 3,
                        until_unix_ms: None,
                    }),
                }),
                ..standby(StandbyRest::NotResting)
            },
            json!({
                "rest": {"state": "not_resting"},
                "device": {"rests_on": "node.b", "set_aside": {"failures": 3}},
            }),
        ),
    ];
    for (shown, wire) in cases {
        assert_eq!(serde_json::to_value(&shown).expect("a standby"), wire);
        assert_eq!(
            serde_json::from_value::<InstanceStandby>(wire).expect("read back"),
            shown
        );
    }
    for unknown in [
        json!({"rest": {"state": "asleep"}}),
        json!({"rest": {"state": "resting"}}),
        json!({"rest": {"state": "rested", "place": {"kind": "elsewhere"}}}),
        json!({"rest": {"state": "missed"}, "since_unix_ms": 1}),
        json!({"set_aside": {"package_id": "neutral.standby", "failures": 1, "until_unix_ms": 1}}),
    ] {
        assert!(
            serde_json::from_value::<InstanceStandby>(unknown.clone()).is_err(),
            "{unknown}"
        );
    }
}

#[test]
fn sr_c3_a_status_without_the_standbys_it_was_asked_for_says_why_once() {
    let owner_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let plain =
        RuntimeControlPlaneStatus::new(owner_epoch, vec![instance("node.a"), instance("node.b")])
            .expect("a status");
    assert_eq!(plain.standby_unread(), None);
    let told = BTreeMap::from([(
        plain.instances()[0].instance_id(),
        standby(StandbyRest::NotResting),
    )]);
    let unread = plain
        .clone()
        .with_standby(told.clone())
        .with_standby_unread(StandbyUnread::IdleCheckBusy);
    unread.validate().expect("a status without its standbys");
    assert_eq!(unread.standby_unread(), Some(StandbyUnread::IdleCheckBusy));
    assert!(
        unread
            .instances()
            .iter()
            .all(|instance| instance.standby().is_none())
    );
    assert_ne!(unread, plain);

    let mut wire = serde_json::to_value(&plain).expect("a status");
    wire["standby_unread"] = json!("idle_check_busy");
    assert_eq!(serde_json::to_value(&unread).expect("a status"), wire);
    assert_eq!(
        serde_json::from_value::<RuntimeControlPlaneStatus>(wire.clone()).expect("read back"),
        unread
    );
    wire["standby_unread"] = json!("asleep");
    assert!(serde_json::from_value::<RuntimeControlPlaneStatus>(wire).is_err());

    assert_eq!(
        unread.with_standby(told).standby_unread(),
        None,
        "a status that has them says nothing of the kind"
    );
}
