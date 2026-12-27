// SPDX-License-Identifier: AGPL-3.0-only

// Test-only: the adb gate, S0 (since 0.12.195; `contracts/runtime-config.md`, "The `adb_gate`
// section"; `contracts/install-cli.md`, "Guards"): the guard `adb` asks the adb server of the
// configuration's port, and the deploy check's adb is started as every adb child is.
//
// - `on_adbs_own_port_the_guard_judges_as_it_did`: without the section, and with 5037 named, the
//   guard passes while an `adb.exe` of the root runs, whatever listens on the port, and answers the
//   values it answered before; without one it is `not_evaluated` with the values of before; no
//   listener is asked for.
// - `on_another_port_the_guard_judges_the_process_that_listens_there`: only the root's `adb.exe`
//   listening on that port is the server; the probes ask that port; a port or a listener that
//   cannot be read is told.
// - `the_checks_adb_is_given_the_port_and_the_switch_and_nothing_inherited`: the system's own host
//   starts a program that prints adb's variables, from a process that holds other values of each.

use super::fixture::FakeHost;
use super::guards::{GuardResult, GuardRow, adb};
use super::host::{Host, RunningImage, SystemHost};
use super::state::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The process id of the root's adb in these tests.
const ADB_PID: u32 = 61;
const MOVED: u16 = 25_037;

fn paths(root: &TempDir) -> Paths {
    Paths::resolve(root.path()).expect("the root")
}

/// The configuration of one emulator, with this `adb_gate` section when one is given.
fn config(adb_gate: Option<Value>) -> Value {
    let mut config = json!({"instances": [{"alias": "alpha", "port": 16_384}]});
    if let Some(section) = adb_gate {
        config["adb_gate"] = section;
    }
    config
}

/// A fake host whose processes under the root are its adb, when `running`.
fn host(root: &TempDir, running: bool) -> FakeHost {
    let host = FakeHost::new(&root.path().join("work"));
    if running {
        host.processes.borrow_mut().push(RunningImage {
            pid: ADB_PID,
            path: r"C:\neutral\tools\platform-tools\adb.exe".to_owned(),
            mcp_serve: false,
            parent_pid: None,
        });
    }
    host
}

fn judged(host: &FakeHost, root: &TempDir, config: &Value) -> GuardRow {
    let settings =
        actingcommand_runtime_config::install::settings(config).expect("the install settings");
    adb(host, &paths(root), config, &settings)
}

/// The path of the root's adb as an answer names it.
fn adb_path(root: &TempDir) -> String {
    let paths = paths(root);
    format!("{}\\tools\\platform-tools\\adb.exe", paths.plain)
}

const PROBE: &str = "-s 127.0.0.1:16384 shell echo ok";

#[test]
fn on_adbs_own_port_the_guard_judges_as_it_did() {
    let root = TempDir::new().expect("a root");
    for section in [None, Some(json!({})), Some(json!({"server_port": 5037}))] {
        let config = config(section);
        // Nothing of the listeners is known to this host: the running image is what counts.
        let running = host(&root, true);
        let passed = judged(&running, &root, &config);
        assert_eq!(passed.result, GuardResult::Pass, "{config}");
        assert_eq!(
            passed.values,
            json!({"instances": [{"alias": "alpha", "port": 16_384, "result": "ok"}]})
        );
        assert_eq!(*running.adb_runs.borrow(), [(PROBE.to_owned(), 5037)]);
        assert!(running.ports_asked.borrow().is_empty());

        let stopped = host(&root, false);
        let refused = judged(&stopped, &root, &config);
        assert_eq!(refused.result, GuardResult::NotEvaluated, "{config}");
        assert_eq!(
            refused.values,
            json!({"server": "not_running", "path": adb_path(&root)})
        );
        assert!(stopped.adb_runs.borrow().is_empty());
        assert!(stopped.ports_asked.borrow().is_empty());
    }
}

#[test]
fn on_another_port_the_guard_judges_the_process_that_listens_there() {
    let root = TempDir::new().expect("a root");
    let moved = config(Some(json!({"server_port": MOVED})));

    let own = host(&root, true);
    own.listeners.borrow_mut().insert(MOVED, ADB_PID);
    assert_eq!(judged(&own, &root, &moved).result, GuardResult::Pass);
    assert_eq!(*own.adb_runs.borrow(), [(PROBE.to_owned(), MOVED)]);
    assert_eq!(*own.ports_asked.borrow(), [MOVED]);

    // The root's adb on adb's own port alone, another program on this one, which is named, one the
    // system says no more of than its id, nobody at all.
    const OTHER: &str = r"C:\neutral\other.exe";
    for (listening, listener) in [
        (Some((5037, ADB_PID)), None),
        (Some((MOVED, 9)), Some(json!({"pid": 9, "program": OTHER}))),
        (Some((MOVED, 10)), Some(json!({"pid": 10}))),
        (None, None),
    ] {
        let elsewhere = host(&root, true);
        elsewhere.processes.borrow_mut().push(RunningImage {
            pid: 9,
            path: OTHER.to_owned(),
            mcp_serve: false,
            parent_pid: None,
        });
        elsewhere.listeners.borrow_mut().extend(listening);
        let refused = judged(&elsewhere, &root, &moved);
        assert_eq!(refused.result, GuardResult::NotEvaluated, "{listening:?}");
        let mut expected = json!({"server": "not_running", "path": adb_path(&root), "port": MOVED});
        if let Some(listener) = listener {
            expected["listener"] = listener;
        }
        assert_eq!(refused.values, expected, "{listening:?}");
        assert!(elsewhere.adb_runs.borrow().is_empty(), "{listening:?}");
    }

    let unread = host(&root, true);
    unread.listeners_unread.set(true);
    let refused = judged(&unread, &root, &moved);
    assert_eq!(refused.result, GuardResult::NotEvaluated);
    assert!(
        refused.values["failure"]
            .to_string()
            .contains("process_probe_failed")
    );

    let no_port = config(Some(json!({"server_port": 0})));
    let asked = host(&root, true);
    let refused = judged(&asked, &root, &no_port);
    assert_eq!(refused.result, GuardResult::NotEvaluated);
    assert!(
        refused.values["failure"]
            .to_string()
            .contains("adb_gate.server_port")
    );
    assert!(asked.adb_runs.borrow().is_empty());
}

/// Set in the process the last test starts itself in again.
#[cfg(windows)]
const AGAIN: &str = "ACTINGCOMMAND_TEST_ADB_PORT_AGAIN";

/// A program at `folder` that prints those of adb's variables it was given, one line each, as
/// `cmd`'s `set` does (which prints other variables of the same beginning too).
#[cfg(windows)]
fn printing_adb(folder: &Path) -> PathBuf {
    let program = folder.join("adb.cmd");
    std::fs::write(
        &program,
        "@echo off\r\nset ANDROID_\r\nset ADB_\r\nexit /b 0\r\n",
    )
    .expect("the program");
    program
}

#[cfg(windows)]
#[test]
fn the_checks_adb_is_given_the_port_and_the_switch_and_nothing_inherited() {
    const THIS: &str = "install::gate_adb_port::\
                        the_checks_adb_is_given_the_port_and_the_switch_and_nothing_inherited";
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
        let ran = SystemHost::of(None)
            .run_adb_program(&program, &["version".into()], port, 60_000)
            .unwrap_or_else(|not_ran| panic!("the program runs: {not_ran:?}"));
        assert_eq!(ran.exit_code, Some(0));
        let printed = String::from_utf8_lossy(&ran.stdout).into_owned();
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
