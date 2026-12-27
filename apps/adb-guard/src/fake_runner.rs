// SPDX-License-Identifier: AGPL-3.0-only

//! Test helper of `tests/external_step.rs`: stands for the program of a `lent` external step. Its
//! arguments are the adb it was handed, the device's address and its working directory. It answers
//! the Runtime's greeting, waits for the `begin`, then does what such programs do with their adb: it
//! stops the adb server, twice, and runs one command on its device. What it was handed, the names of
//! adb's own variables it was given, in which external step's job the system says it runs (since 0.12.198)
//! and how each command ended it writes to `seen.txt` in its working directory, one line each, and exits
//! with 0.
//! The adb behind the guard is `actingcommand-adb-guard-fake-adb`, whose notes go to `adb.log` there.
//! Anything that goes otherwise ends it with a panic, whose text is its error output. Never shipped.

use actingcommand_contract::adb_child::is_adb_variable;
use actingcommand_contract::external_proxy::{
    PROTOCOL, Ready, decode_begin, decode_hello, read_frame,
};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn main() {
    let words = std::env::args().skip(1).collect::<Vec<_>>();
    let [adb, device, work_dir] = words.as_slice() else {
        panic!("three arguments: {words:?}");
    };
    let work_dir = Path::new(work_dir);

    let mut input = io::stdin().lock();
    let greeting = read_frame(&mut input)
        .expect("read the greeting")
        .expect("a greeting");
    let hello = decode_hello(&greeting).expect("the greeting's form");
    let mut output = io::stdout().lock();
    Ready {
        protocol: PROTOCOL,
        nonce: hello.nonce,
        adapter_name: "neutral adapter".to_owned(),
        adapter_version: "1.0".to_owned(),
        engine_version: "neutral engine 2".to_owned(),
    }
    .encode()
    .expect("the reply's form")
    .write_to(&mut output)
    .and_then(|()| output.flush())
    .expect("write the reply");
    let begin = read_frame(&mut input)
        .expect("read the begin")
        .expect("a begin");
    decode_begin(&begin).expect("the begin's form");

    let mut given = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| is_adb_variable(name))
        .collect::<Vec<_>>();
    given.sort();
    // As the adb gate asks the system of a program that connects to it.
    #[cfg(windows)]
    let job = actingcommand_host_metrics::step_job(std::process::id());
    #[cfg(not(windows))]
    let job = Ok::<Option<u32>, u32>(None);
    let mut seen = format!(
        "handed {adb}\ngiven [{}]\nin the step's job {job:?}\n",
        given.join(" ")
    );
    for words in [
        &["kill-server"][..],
        &["-s", device.as_str(), "shell", "getprop tool"][..],
        &["kill-server"][..],
    ] {
        // Its standard output is the protocol's, so the adb's is taken here.
        let ended = Command::new(adb)
            .args(words)
            .env("FAKE_ADB_LOG", work_dir.join("adb.log"))
            .env("FAKE_ADB_EXIT", "0")
            .stdin(Stdio::null())
            .output()
            .expect("run the adb it was handed");
        seen.push_str(&format!(
            "{} ended {:?} said {:?}\n",
            words.join(" "),
            ended.status.code(),
            String::from_utf8_lossy(&ended.stdout)
        ));
    }
    fs::write(work_dir.join("seen.txt"), seen).expect("write what it saw");
}
