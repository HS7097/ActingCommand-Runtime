// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): the guard itself,
//! started as an external program starts the adb it was handed, with the variables the Runtime gives
//! that program. Behind it stands `actingcommand-adb-guard-fake-adb`, which notes each start of it in a
//! file: what the real adb would have been asked. No adb, no device and no server is reached.

#![cfg(windows)]

use actingcommand_contract::external_adb::{
    ADB_GUARD_ADB_ENV, ADB_GUARD_DEVICE_ENV, ADB_GUARD_REFUSALS_ENV, ADB_GUARD_SERVER_PORT_ENV,
    AdbRefusal, RefusedAdbCommand,
};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

const LENT: &str = "127.0.0.1:16384";
const DEVICES: &str = "List of devices attached\n127.0.0.1:16416\tdevice\n\
                       127.0.0.1:16384\tdevice\nSERIAL01\toffline\n\n";
const FORWARDS: &str = "127.0.0.1:16416 tcp:1717 localabstract:tool\n\
                        127.0.0.1:16384 tcp:1718 localabstract:tool\n";
/// How long the last test waits at most for the real adb to end with the guard.
const WAIT: Duration = Duration::from_secs(60);

/// A step's working directory: the file the fake adb notes its starts in, and the guard's refusals.
struct Step(TempDir);

impl Step {
    fn new() -> Self {
        Self(TempDir::new().expect("a temporary folder"))
    }

    fn log(&self) -> PathBuf {
        self.0.path().join("adb.log")
    }

    fn refusals(&self) -> PathBuf {
        self.0.path().join("adb-guard-nonce.txt")
    }

    /// The guard with `words`, as a program of this step starts it; the program's own choice of a
    /// device and a server is in its environment.
    fn guard(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_actingcommand-adb-guard"));
        command
            .args(words)
            .env(
                ADB_GUARD_ADB_ENV,
                env!("CARGO_BIN_EXE_actingcommand-adb-guard-fake-adb"),
            )
            .env(ADB_GUARD_DEVICE_ENV, LENT)
            .env(ADB_GUARD_SERVER_PORT_ENV, "5037")
            .env(ADB_GUARD_REFUSALS_ENV, self.refusals())
            .env("ANDROID_SERIAL", "SERIAL01")
            .env("ADB_SERVER_SOCKET", "tcp:10.0.0.9:5037")
            .env("ANDROID_ADB_SERVER_ADDRESS", "10.0.0.9")
            .env("ANDROID_ADB_SERVER_PORT", "5038")
            .env("FAKE_ADB_LOG", self.log())
            .env("FAKE_ADB_DEVICES", DEVICES)
            .env("FAKE_ADB_FORWARDS", FORWARDS)
            .env("FAKE_ADB_EXIT", "7")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, words: &[&str]) -> Output {
        self.guard(words).output().expect("the guard runs")
    }

    /// What the real adb was started with, in order; none when it never was.
    fn asked(&self) -> Vec<String> {
        fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(|line| line.split(" | ").next().unwrap_or_default().to_owned())
            .collect()
    }

    /// What the guard left for the Runtime, in order.
    fn told(&self) -> Vec<RefusedAdbCommand> {
        fs::read_to_string(self.refusals())
            .unwrap_or_default()
            .lines()
            .map(|line| RefusedAdbCommand::of_line(line).expect("one of the guard's lines"))
            .collect()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("text")
}

// Each command of the list reaches the real adb with the words as they came, its output and its exit
// code come back, and nothing is told; the real adb is on the Runtime's server and has none of the
// program's own choices.
#[test]
fn an_allowed_command_reaches_adb_as_it_came_and_its_answer_comes_back() {
    let commands: [&[&str]; 9] = [
        &["-s", LENT, "shell", "input tap 1 2"],
        &["-s", LENT, "exec-out", "screencap -p"],
        &["-s", LENT, "push", "a tool", "/data/local/tmp/tool"],
        &["-s", LENT, "pull", "/sdcard/a", "a"],
        &["-s", LENT, "get-state"],
        &["-s", LENT, "wait-for-device"],
        &["-s", LENT, "reverse", "localabstract:tool", "tcp:27183"],
        &["connect", LENT],
        &["version"],
    ];
    for words in commands {
        let step = Step::new();
        let output = step.run(words);
        let line = words.join(" ");
        assert_eq!(output.status.code(), Some(7), "{line}");
        assert_eq!(text(&output.stdout), format!("ran {line}\n"));
        assert_eq!(text(&output.stderr), "", "{line}");
        assert_eq!(
            fs::read_to_string(step.log()).expect("the fake adb ran"),
            format!(
                "{line} | ANDROID_SERIAL= ADB_SERVER_SOCKET= ANDROID_ADB_SERVER_ADDRESS= \
                 ANDROID_ADB_SERVER_PORT=5037\n"
            )
        );
        assert!(!step.refusals().exists(), "{line}");
    }
}

// The standard input goes through too, as a tool's commands to its own server on the device do.
#[test]
fn an_allowed_command_takes_the_programs_standard_input() {
    let step = Step::new();
    let mut guard = step
        .guard(&["-s", LENT, "shell", "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the guard runs");
    guard
        .stdin
        .take()
        .expect("its standard input")
        .write_all(b"line one\nline two\n")
        .expect("write to it");
    let output = guard.wait_with_output().expect("its end");
    assert_eq!(
        text(&output.stdout),
        format!("ran -s {LENT} shell cat\nline one\nline two\n")
    );
}

// Each class that is refused: the real adb is never started, the guard ends with an exit code that
// is not 0 and one line on standard error, and the Runtime's file holds adb's word for the command
// and the class, nothing of what else the program wrote.
#[test]
fn a_refused_command_never_reaches_adb_and_is_told_by_its_word_and_class() {
    use AdbRefusal::{
        CommandNotAllowed, DeviceNotLent, DeviceNotNamed, FormNotAllowed, OptionNotAllowed,
    };
    let refused: [(&[&str], &'static str, AdbRefusal); 13] = [
        (&["kill-server"], "kill-server", CommandNotAllowed),
        (&["start-server"], "start-server", CommandNotAllowed),
        (&["reconnect", "offline"], "reconnect", CommandNotAllowed),
        (
            &["-s", LENT, "install", "secret.apk"],
            "install",
            CommandNotAllowed,
        ),
        (&["disconnect", LENT], "disconnect", CommandNotAllowed),
        (&["-s", LENT, "tcpip", "5555"], "tcpip", CommandNotAllowed),
        (&["-s", LENT, "root"], "root", CommandNotAllowed),
        (&["secret-command", "x"], "other", CommandNotAllowed),
        (&["-s", "SERIAL01", "shell", "id"], "shell", DeviceNotLent),
        (&["connect", "127.0.0.1:16416"], "connect", DeviceNotLent),
        (&["shell", "id"], "shell", DeviceNotNamed),
        (&["-P", "5038", "version"], "version", OptionNotAllowed),
        (
            &["-s", LENT, "forward", "--remove-all"],
            "forward",
            FormNotAllowed,
        ),
    ];
    let step = Step::new();
    for (index, (words, word, refusal)) in refused.into_iter().enumerate() {
        let output = step.run(words);
        assert_eq!(output.status.code(), Some(1), "{words:?}");
        assert_eq!(text(&output.stdout), "", "{words:?}");
        let said = text(&output.stderr);
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(!said.contains("secret"), "{said}");
        let told = step.told();
        assert_eq!(told.len(), index + 1, "{words:?}");
        assert_eq!(told[index], RefusedAdbCommand { word, refusal });
    }
    assert!(step.asked().is_empty(), "adb was never started");
}

// The device list comes back in adb's own form with the lent device's row alone, and its exit code;
// a program asks for it without `-s`.
#[test]
fn the_device_list_shows_the_lent_device_alone() {
    let step = Step::new();
    let output = step.run(&["devices"]);
    assert_eq!(
        text(&output.stdout),
        format!("List of devices attached\n{LENT}\tdevice\n\n")
    );
    assert_eq!(output.status.code(), Some(7));
    let without = step
        .guard(&["devices"])
        .env(
            "FAKE_ADB_DEVICES",
            "List of devices attached\nSERIAL01\tdevice\n\n",
        )
        .output()
        .expect("the guard runs");
    assert_eq!(text(&without.stdout), "List of devices attached\n\n");
    assert_eq!(step.asked(), ["devices", "devices"]);
    assert!(step.told().is_empty());
}

// A port forward whose local end another device holds is not taken over or taken away: the guard
// only read the list. One that nobody or the lent device holds goes through.
#[test]
fn a_port_forward_of_another_device_is_left_alone() {
    let forwards = |step: &Step, words: &[&str]| {
        step.guard(words)
            .env("FAKE_ADB_EXIT", "0")
            .output()
            .expect("the guard runs")
            .status
            .code()
    };
    let step = Step::new();
    for words in [
        ["-s", LENT, "forward", "--remove", "tcp:1717"],
        ["-s", LENT, "forward", "tcp:1717", "localabstract:tool"],
    ] {
        assert_eq!(forwards(&step, &words), Some(1), "{words:?}");
    }
    assert_eq!(step.asked(), ["forward --list", "forward --list"]);
    assert_eq!(
        step.told(),
        [RefusedAdbCommand {
            word: "forward",
            refusal: AdbRefusal::DeviceNotLent,
        }; 2]
    );
    for local in ["tcp:1718", "tcp:1719"] {
        let step = Step::new();
        let words = ["-s", LENT, "forward", local, "localabstract:tool"];
        assert_eq!(forwards(&step, &words), Some(0), "{local}");
        assert_eq!(step.asked(), ["forward --list".to_owned(), words.join(" ")]);
        assert!(step.told().is_empty(), "{local}");
    }
    // A list that does not come says nothing of whose the end is.
    let step = Step::new();
    let output = step.run(&["-s", LENT, "forward", "tcp:1719", "localabstract:tool"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(step.asked(), ["forward --list"]);
}

// Started by no step, so without the Runtime's variables, it refuses what it would allow.
#[test]
fn without_the_runtimes_variables_everything_is_refused() {
    let step = Step::new();
    for name in [
        ADB_GUARD_ADB_ENV,
        ADB_GUARD_DEVICE_ENV,
        ADB_GUARD_SERVER_PORT_ENV,
        ADB_GUARD_REFUSALS_ENV,
    ] {
        let output = step
            .guard(&["version"])
            .env_remove(name)
            .output()
            .expect("the guard runs");
        assert_eq!(output.status.code(), Some(1), "{name}");
    }
    assert!(step.asked().is_empty());
}

// A program that ends the adb it started ends the real one with it: the pipe the real one holds
// comes to its end while its standard input stays open.
#[test]
fn a_guard_that_is_ended_ends_the_real_adb() {
    let step = Step::new();
    let mut guard = step
        .guard(&["-s", LENT, "shell", "tool"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the guard runs");
    let input = guard.stdin.take().expect("its standard input");
    let mut output = BufReader::new(guard.stdout.take().expect("its standard output"));
    let mut first = String::new();
    output.read_line(&mut first).expect("the real adb's answer");
    assert_eq!(first, format!("ran -s {LENT} shell tool\n"));

    guard.kill().expect("end the guard");
    guard.wait().expect("its end");
    let (ended, end) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut rest = Vec::new();
        let read = output.read_to_end(&mut rest).map(|_| rest);
        // The test waits for it, or has failed already.
        let _ = ended.send(read);
    });
    let rest = end
        .recv_timeout(WAIT)
        .expect("the real adb ended with the guard")
        .expect("the pipe's end");
    assert_eq!(rest, b"");
    drop(input);
    reader.join().expect("the reader");
}
