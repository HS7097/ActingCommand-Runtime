// SPDX-License-Identifier: AGPL-3.0-only

// Test-only: the adb gate, S0 (since 0.12.195; `contracts/runtime-config.md`, "The `adb_gate`
// section"): the adb a `devices` call lists with asks the adb server of the configuration's port, and
// is started as every adb child is.
//
// - `a_listing_and_a_bind_ask_the_configurations_adb_server`: the port of the selected configuration
//   and of a candidate, adb's own where the section, the configuration or a readable file of it is
//   not there; a value that is no port refuses the call naming its key, and no adb runs.
// - `the_labs_adb_is_given_the_port_and_the_switch_and_nothing_inherited`: the real run starts a
//   program that prints adb's variables, from a process that holds other values of each.

use crate::devices::{self, AcibCall, AcibRun, AdbRun, Against, Bind, ListRequest};
use actingcommand_contract::DeviceBoundVia;
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const ALIAS: &str = "node.phone";
const LISTING: &str = "List of devices attached\nTESTSERIAL0001 device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
const MOVED: u16 = 25_037;

/// The ports the adb runs of `call` were given, in order, and the call's answer.
fn ports_of<T>(call: impl FnOnce(&dyn Fn(&Path, u16) -> AdbRun) -> T) -> (Vec<u16>, T) {
    let ports = RefCell::new(Vec::new());
    let run = |_: &Path, server_port: u16| {
        ports.borrow_mut().push(server_port);
        AdbRun::Printed(LISTING.to_owned())
    };
    let answer = call(&run);
    (ports.into_inner(), answer)
}

fn no_acib(_: &Path, _: &AcibCall) -> AcibRun {
    AcibRun::NotStarted(std::io::Error::from(std::io::ErrorKind::NotFound))
}

/// Writes a configuration of one handset with this `adb_gate` section, when one is given, to `file`.
fn write_configuration(file: &Path, state_root: &Path, adb_gate: Option<Value>) {
    let mut config = json!({
        "state_root": state_root,
        "instances": [{"alias": ALIAS, "device": {"kind": "handset", "transport": "usb"}}],
    });
    if let Some(section) = adb_gate {
        config["adb_gate"] = section;
    }
    fs::write(file, config.to_string()).expect("the configuration");
}

/// A listing against `against` with the tools of `install`.
fn listed(against: &Against, install: &Path) -> (Vec<u16>, Result<Value, Outcome>) {
    let request = ListRequest {
        against,
        root: Some(install),
        key_salt: None,
        unlocated: None,
    };
    ports_of(|run| devices::list_with_acib(&request, None, run, &no_acib))
}

#[test]
fn a_listing_and_a_bind_ask_the_configurations_adb_server() {
    let install = TempDir::new().expect("install root");
    let state = TempDir::new().expect("state root");
    let selected = install.path().join("actingd.config.json");
    let candidate = install.path().join("candidate.json");
    let state_root = Against::StateRoot(state.path().to_path_buf());
    let bind = |run: &dyn Fn(&Path, u16) -> AdbRun| {
        let request = Bind {
            alias: ALIAS,
            handle: "usb:7",
            via: DeviceBoundVia::Cli,
        };
        devices::bind(state.path(), Some(install.path()), &request, run)
    };

    // No configuration to read: adb's own port, and the listing answers.
    let (ports, answer) = listed(&state_root, install.path());
    assert_eq!(ports, [5037]);
    answer.expect("the listing");
    let (ports, answer) = listed(&Against::Unnamed, install.path());
    assert_eq!(ports, [5037]);
    answer.expect("the listing");

    for (section, port) in [
        (None, 5037),
        (Some(json!({"server_port": 5037})), 5037),
        (Some(json!({"server_port": MOVED})), MOVED),
    ] {
        write_configuration(&selected, state.path(), section.clone());
        write_configuration(&candidate, state.path(), section);
        for against in [&state_root, &Against::Candidate(candidate.clone())] {
            let (ports, answer) = listed(against, install.path());
            assert_eq!(ports, [port]);
            answer.expect("the listing");
        }
        let (ports, answer) = ports_of(bind);
        assert_eq!(ports, [port]);
        answer.expect("the bind");
    }

    // A value that is no port: the call says so and no adb runs.
    let no_port = Some(json!({"server_port": 0}));
    write_configuration(&selected, state.path(), no_port.clone());
    write_configuration(&candidate, state.path(), no_port);
    for (ports, answer) in [
        listed(&state_root, install.path()),
        listed(&Against::Candidate(candidate), install.path()),
        ports_of(bind),
    ] {
        assert!(ports.is_empty(), "{ports:?}");
        let refused = answer.expect_err("no port");
        assert_eq!(refused.code().as_str(), "config_value_invalid");
        assert_eq!(
            refused.value("config_key"),
            Some(&json!("adb_gate.server_port"))
        );
    }
}

/// Set in the process the last test starts itself in again.
#[cfg(windows)]
const AGAIN: &str = "ACTINGCOMMAND_TEST_ADB_PORT_AGAIN";

/// A program at `folder` that prints those of adb's variables it was given, one line each, as
/// `cmd`'s `set` does (which prints other variables of the same beginning too).
#[cfg(windows)]
fn printing_adb(folder: &Path) -> PathBuf {
    let program = folder.join("adb.cmd");
    fs::write(
        &program,
        "@echo off\r\nset ANDROID_\r\nset ADB_\r\nexit /b 0\r\n",
    )
    .expect("the program");
    program
}

#[cfg(windows)]
#[test]
fn the_labs_adb_is_given_the_port_and_the_switch_and_nothing_inherited() {
    const THIS: &str =
        "gate_adb_port::the_labs_adb_is_given_the_port_and_the_switch_and_nothing_inherited";
    if std::env::var_os(AGAIN).is_none() {
        let again = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", THIS])
            .env(AGAIN, "1")
            .env("ANDROID_SERIAL", "SERIAL01")
            .env("ADB_SERVER_SOCKET", "tcp:10.0.0.9:5037")
            .env("ANDROID_ADB_SERVER_ADDRESS", "10.0.0.9")
            .env("ANDROID_ADB_SERVER_PORT", "5038")
            .env("ADB_REJECT_KILL_SERVER", "0")
            .output()
            .expect("this test once more");
        let printed = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && printed.contains("1 passed"),
            "{printed}{}",
            String::from_utf8_lossy(&again.stderr)
        );
        return;
    }
    let folder = TempDir::new().expect("a folder");
    let program = printing_adb(folder.path());
    for port in [5037, MOVED] {
        let AdbRun::Printed(printed) = devices::run_adb(&program, port) else {
            panic!("the program runs to its end");
        };
        let mut given = printed
            .lines()
            .map(str::trim)
            .filter(|line| {
                line.split('=')
                    .next()
                    .is_some_and(actingcommand_contract::adb_child::is_adb_variable)
            })
            .collect::<Vec<_>>();
        given.sort_unstable();
        assert_eq!(
            given,
            [
                "ADB_REJECT_KILL_SERVER=1".to_owned(),
                format!("ANDROID_ADB_SERVER_PORT={port}"),
            ]
        );
    }
}
