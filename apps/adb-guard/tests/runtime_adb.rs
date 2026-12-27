// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.195 (`contracts/runtime-config.md`, "The `adb_gate` section"): what the Runtime's own
//! adb children are started with. The device layer starts `actingcommand-adb-guard-fake-adb` in place
//! of adb, which notes the values of adb's variables it was given; this process holds other values of
//! each, as a person's shell may have left them. The test stands here because the fake adb does. No
//! adb, no device and no adb server is reached.

#![cfg(windows)]

use actingcommand_device::{
    Adb, AdbConfig, AdbTrackDevices, TrackDevicesEvent, use_adb_server_port,
};
use std::fs;
use std::time::Duration;
use tempfile::TempDir;

const FAKE_ADB: &str = env!("CARGO_BIN_EXE_actingcommand-adb-guard-fake-adb");
const DEVICE: &str = "127.0.0.1:16384";
/// How long a command waits at most for the fake adb, which answers at once.
const WAIT: Duration = Duration::from_secs(60);
/// adb's variables as a person's shell may have left them to the Runtime's process.
const INHERITED: [(&str, &str); 5] = [
    ("ANDROID_SERIAL", "SERIAL01"),
    ("ADB_SERVER_SOCKET", "tcp:10.0.0.9:5037"),
    ("ANDROID_ADB_SERVER_ADDRESS", "10.0.0.9"),
    ("ANDROID_ADB_SERVER_PORT", "5038"),
    ("ADB_REJECT_KILL_SERVER", "0"),
];

// A command, a screenshot, a program left running on a device and the watch of the devices each
// start adb with the server's port and the switch that keeps a server from ending on another's
// request, and with none of the variables this process inherited: on adb's own port while no
// configuration named another, then on the one that was named. This process's own variables are as
// they were.
#[test]
fn every_adb_child_of_the_runtime_is_given_the_configured_port_and_the_switch() {
    let folder = TempDir::new().expect("a temporary folder");
    let log = folder.path().join("adb.log");
    let fake = [
        ("FAKE_ADB_LOG", log.to_str().expect("a text path")),
        ("FAKE_ADB_NO_INPUT", "1"),
        ("FAKE_ADB_EXIT", "0"),
    ];
    for (name, value) in INHERITED.into_iter().chain(fake) {
        // SAFETY: the one test of this program, before it starts any thread.
        unsafe { std::env::set_var(name, value) };
    }
    let adb = Adb::new(AdbConfig {
        adb_path: FAKE_ADB.to_owned(),
        command_timeout: WAIT,
    });
    for (named, port) in [(None, 5037_u16), (Some(25037), 25037)] {
        if let Some(port) = named {
            use_adb_server_port(port);
        }
        fs::write(&log, "").expect("an empty log");

        adb.run(&["version"]).expect("a command");
        adb.screencap(DEVICE, WAIT).expect("a screenshot");
        adb.shell_spawn(DEVICE, &["id"])
            .expect("a program on the device")
            .wait()
            .expect("its end");
        let mut watch = AdbTrackDevices::spawn(FAKE_ADB).expect("the watch");
        while let TrackDevicesEvent::List(_) = watch.next_event() {}
        watch.stopper().stop().expect("the watch's end");

        let expected = [
            "version".to_owned(),
            format!("-s {DEVICE} exec-out screencap -p"),
            format!("-s {DEVICE} shell id"),
            "track-devices".to_owned(),
        ]
        .map(|words| {
            format!(
                "{words} | ANDROID_SERIAL= ADB_SERVER_SOCKET= ANDROID_ADB_SERVER_ADDRESS= \
                 ANDROID_ADB_SERVER_PORT={port} ADB_REJECT_KILL_SERVER=1\n"
            )
        })
        .concat();
        assert_eq!(
            fs::read_to_string(&log).expect("the fake adb ran"),
            expected
        );
    }
    for (name, value) in INHERITED {
        assert_eq!(std::env::var(name).as_deref(), Ok(value), "{name}");
    }
}
