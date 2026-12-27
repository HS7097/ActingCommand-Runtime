// SPDX-License-Identifier: AGPL-3.0-only

//! Test helper of `tests/guard_process.rs`, `tests/external_step.rs` and `tests/runtime_adb.rs`:
//! stands for the real adb. It notes each start of it in the file `FAKE_ADB_LOG` names, one line: its
//! words, then, after ` | `, the values of adb's own variables it was given. It answers `devices` and
//! `forward --list` with the texts `FAKE_ADB_DEVICES` and `FAKE_ADB_FORWARDS`, every other command
//! with the text `FAKE_ADB_ANSWER` where one is given, else with `ran <the command>`, then hands its
//! standard input on once that ended (not while `FAKE_ADB_NO_INPUT` is set: a test's own standard
//! input may never end), and ends with the exit code `FAKE_ADB_EXIT`. It is no adb: it reaches no
//! device, no server and no network. Never shipped.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn main() {
    let words = std::env::args().skip(1).collect::<Vec<_>>();
    let line = words.join(" ");
    let adb = [
        "ANDROID_SERIAL",
        "ADB_SERVER_SOCKET",
        "ANDROID_ADB_SERVER_ADDRESS",
        "ANDROID_ADB_SERVER_PORT",
        "ADB_REJECT_KILL_SERVER",
    ]
    .map(|name| format!("{name}={}", variable(name)))
    .join(" ");
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(variable("FAKE_ADB_LOG"))
        .and_then(|mut log| log.write_all(format!("{line} | {adb}\n").as_bytes()))
        .expect("note the start");
    let answer = if words.first().is_some_and(|word| word == "devices") {
        variable("FAKE_ADB_DEVICES")
    } else if line.ends_with("forward --list") {
        variable("FAKE_ADB_FORWARDS")
    } else {
        std::env::var("FAKE_ADB_ANSWER").unwrap_or_else(|_| format!("ran {line}\n"))
    };
    let mut output = io::stdout();
    output
        .write_all(answer.as_bytes())
        .and_then(|()| output.flush())
        .expect("write the answer");
    let mut input = Vec::new();
    if std::env::var_os("FAKE_ADB_NO_INPUT").is_none() {
        io::stdin()
            .read_to_end(&mut input)
            .expect("read the standard input");
    }
    output
        .write_all(&input)
        .and_then(|()| output.flush())
        .expect("hand the standard input on");
    std::process::exit(variable("FAKE_ADB_EXIT").parse().unwrap_or(0));
}
