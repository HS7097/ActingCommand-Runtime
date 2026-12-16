// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
//! handset"): the device registry's half of an Android handset's Android user. An Android
//! handset's registration carries the user its package is installed for (`0` when its entry names
//! none) and an emulator's carries none; the foreground observation of an Android handset compares
//! the package and the user, so the same package under another user (a clone) is not the
//! instance's application, while an emulator's compares the package alone, as before. Nothing here
//! opens a backend or runs adb; the serials are neutral fakes, distinct from the other test
//! modules' so the process-wide label of each stays its own.

use super::*;
use actingcommand_contract::DeviceBoundVia;
use actingcommand_device::{ForegroundActivity, MaaTouchConfig};

const PACKAGE: &str = "com.example.app";
const OWNER: &str = "neutral.t3-owner";
const CLONE: &str = "neutral.t3-clone";
const EMULATOR: &str = "neutral.t3-emulator";

fn instance_id() -> InstanceId {
    *actingcommand_contract::IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// A registration of `PACKAGE` on `target`, with the adb backends.
fn registration(alias: &str, target: DeviceTarget) -> ExecutionBackendRegistration {
    let adb = AdbConfig {
        adb_path: "neutral-adb".to_owned(),
        ..AdbConfig::default()
    };
    ExecutionBackendRegistration::new(
        alias,
        instance_id(),
        PACKAGE,
        TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
            .with_requested(TouchBackendChoice::AdbShellInput),
        CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::Adb),
    )
    .expect("registration")
}

/// An Android handset `alias` bound to `serial`, as actingd registers one.
fn handset(alias: &str, serial: &str) -> ExecutionBackendRegistration {
    let serial = DeviceSerial::handset(serial, alias);
    let target = DeviceTarget {
        serial: Some(serial.clone()),
        port: 0,
        connect: false,
        ..DeviceTarget::default()
    };
    registration(alias, target).with_handset(HandsetEndpoint::Bound(HandsetBinding::new(
        serial,
        1_700_000_005_150,
        DeviceBoundVia::Cli,
    )))
}

/// The record Android reports in front: `PACKAGE` under `user`.
fn in_front(user: u32) -> Option<ForegroundActivity> {
    Some(ForegroundActivity {
        user,
        package: PACKAGE.to_owned(),
    })
}

/// An Android handset's registration carries its Android user, `0` when its entry names none and
/// a clone's (`999`) as named; an emulator carries none, even when its registration names one (only
/// an Android handset reads it).
#[test]
fn t3_an_android_handset_carries_its_user_and_an_emulator_none() {
    let emulator_target = DeviceTarget {
        host: "127.0.0.1".to_owned(),
        port: 16_515,
        serial: None,
        connect: true,
    };
    let registry = ExecutionBackendRegistry::new([
        handset(OWNER, "TESTSERIAL5151"),
        handset(CLONE, "TESTSERIAL5152").with_handset_application(HandsetApplication {
            user: 999,
            launch_component: Some(format!("{PACKAGE}/.MainActivity")),
        }),
        registration(EMULATOR, emulator_target).with_handset_application(HandsetApplication {
            user: 999,
            launch_component: None,
        }),
    ])
    .expect("registry");
    assert_eq!(registry.assigned_android_user(OWNER), Some(0));
    assert_eq!(registry.assigned_android_user(CLONE), Some(999));
    assert_eq!(registry.assigned_android_user(EMULATOR), None);
    for alias in [OWNER, CLONE, EMULATOR] {
        assert_eq!(
            registry.assigned_application_id(alias).as_deref(),
            Some(PACKAGE)
        );
    }
}

/// On an Android handset the foreground is the package under its user: the owner's application is
/// in front when `u0` is, not when a clone (`u999`) of the same package is, and the clone's the
/// other way round. On an emulator neither side carries a user, so the package alone decides, as
/// before.
#[test]
fn t3_a_clone_in_front_is_not_the_owners_application() {
    let owner = HandsetApplication::default();
    let clone = HandsetApplication {
        user: 999,
        launch_component: None,
    };
    for (application, front, expected) in [
        (&owner, 0, true),
        (&owner, 999, false),
        (&clone, 999, true),
        (&clone, 0, false),
    ] {
        let observation =
            android_foreground_observation(in_front(front), PACKAGE, Some(application));
        assert_eq!(observation.foreground.as_deref(), Some(PACKAGE));
        assert_eq!(observation.foreground_user, Some(front));
        assert_eq!(observation.assigned_user, Some(application.user));
        assert_eq!(
            observation.assigned_in_front(),
            expected,
            "user {} with u{front} in front",
            application.user
        );
        // The member whose application is in front, of the two: the owner or the clone.
        assert!(observation.shows(PACKAGE, Some(front)));
        assert!(!observation.shows(PACKAGE, Some(if front == 0 { 999 } else { 0 })));
    }

    // Another package in front is not the instance's application, whatever the user.
    let other = android_foreground_observation(
        Some(ForegroundActivity {
            user: 0,
            package: "com.example.other".to_owned(),
        }),
        PACKAGE,
        Some(&owner),
    );
    assert!(!other.assigned_in_front());

    // An emulator: no user on either side, the package alone, as before.
    for front in [0, 999] {
        let observation = android_foreground_observation(in_front(front), PACKAGE, None);
        assert_eq!(
            (observation.foreground_user, observation.assigned_user),
            (None, None)
        );
        assert!(observation.assigned_in_front(), "u{front}");
    }

    // No resumed activity: none in front, on either kind.
    for application in [Some(&owner), None] {
        let observation = android_foreground_observation(None, PACKAGE, application);
        assert_eq!(observation.foreground, None);
        assert_eq!(observation.foreground_user, None);
        assert!(!observation.assigned_in_front());
    }
}
