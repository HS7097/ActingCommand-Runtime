// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.194 (contracts/linear-steps.md, "External steps", "The adb guard"): the guard's list by
// itself: every line it lets through and how, every class it refuses and the word it tells, and what
// it hands on of adb's two lists. No program is started; the process test (`tests/guard_process.rs`)
// runs the guard itself.

use crate::allow::{Allowed, Lent, held_by_another, judge, own_rows};
use actingcommand_contract::external_adb::{AdbRefusal, RefusedAdbCommand};

const LENT: &str = "127.0.0.1:16384";
const OTHER: &str = "127.0.0.1:16416";

fn judged(line: &str) -> Result<Allowed, RefusedAdbCommand> {
    let words = line.split(' ').map(str::to_owned).collect::<Vec<_>>();
    judge(
        &words,
        &Lent {
            device: LENT,
            server_port: 5037,
        },
    )
}

#[track_caller]
fn refused(line: &str, word: &str, refusal: AdbRefusal) {
    let Err(said) = judged(line) else {
        panic!("{line}: allowed");
    };
    assert_eq!((said.word, said.refusal), (word, refusal), "{line}");
}

// Each command of the list on the lent device, and the ones that need none, run; the server the
// Runtime uses may be spelled out.
#[test]
fn every_command_of_the_list_runs_on_the_lent_device() {
    for line in [
        "-s 127.0.0.1:16384 shell getprop ro.build.version.sdk",
        "-s 127.0.0.1:16384 shell",
        "-s 127.0.0.1:16384 exec-out screencap -p",
        "-s 127.0.0.1:16384 push tool /data/local/tmp/tool",
        "-s 127.0.0.1:16384 pull /sdcard/a a",
        "-s 127.0.0.1:16384 get-state",
        "-s 127.0.0.1:16384 wait-for-device",
        "-s 127.0.0.1:16384 wait-for-device shell id",
        "-s 127.0.0.1:16384 reverse --list",
        "-s 127.0.0.1:16384 reverse --remove localabstract:tool",
        "-s 127.0.0.1:16384 reverse localabstract:tool tcp:27183",
        "-s 127.0.0.1:16384 reverse --no-rebind localabstract:tool tcp:27183",
        "version",
        "connect 127.0.0.1:16384",
        "-H localhost -P 5037 -s 127.0.0.1:16384 shell id",
        "-H 127.0.0.1 version",
        "-L tcp:5037 version",
        "-L tcp:localhost:5037 version",
    ] {
        assert_eq!(judged(line), Ok(Allowed::Forwarded), "{line}");
    }
    for line in ["devices", "devices -l", "-s 127.0.0.1:16384 devices"] {
        assert_eq!(judged(line), Ok(Allowed::DeviceList), "{line}");
    }
    assert_eq!(
        judged("-s 127.0.0.1:16384 forward --list"),
        Ok(Allowed::ForwardList)
    );
    for (line, local) in [
        ("-s 127.0.0.1:16384 forward tcp:1717 localabstract:tool", 3),
        (
            "-s 127.0.0.1:16384 forward --no-rebind tcp:1717 localabstract:tool",
            4,
        ),
        ("-s 127.0.0.1:16384 forward --remove tcp:1717", 4),
        (
            "-s 127.0.0.1:16384 wait-for-device forward tcp:1717 tcp:1",
            4,
        ),
    ] {
        assert_eq!(judged(line), Ok(Allowed::Forward { local }), "{line}");
        assert_eq!(line.split(' ').nth(local), Some("tcp:1717"), "{line}");
    }
}

// What touches the server, another transport, the device's privileges or its applications is refused
// for the lent device too, and is told by adb's word for it; a word adb does not have is told as
// `other`. Behind `wait-for-device`, which adb lets a command follow, it is refused the same.
#[test]
fn every_other_command_is_refused_whatever_device_it_names() {
    for word in [
        "kill-server",
        "start-server",
        "reconnect",
        "tcpip",
        "usb",
        "root",
        "unroot",
        "remount",
        "disable-verity",
        "enable-verity",
        "install",
        "install-multiple",
        "uninstall",
        "emu",
        "disconnect",
        "nodaemon",
        "server",
        "fork-server",
        "reboot",
        "pair",
        "exec-in",
        "sync",
        "track-devices",
    ] {
        for line in [
            word.to_owned(),
            format!("{word} {LENT}"),
            format!("-s {LENT} {word}"),
            format!("-s {OTHER} {word}"),
            format!("-a {word}"),
            format!("-s {LENT} wait-for-device {word}"),
            format!("wait-for-device {word}"),
        ] {
            refused(&line, word, AdbRefusal::CommandNotAllowed);
        }
    }
    for line in [
        "-s 127.0.0.1:16384 made-up secret",
        "wait-for-any-recovery",
        "--version",
        "",
        "-s 127.0.0.1:16384",
    ] {
        let said = judged(line).expect_err(line);
        assert_eq!(said.word, "other", "{line}");
    }
}

// The device: another one's `-s`, and `connect` to another address, `device_not_lent`; none named,
// `device_not_named`, also where adb would choose (`-d`, `-e`, `-t`: no option of the list).
#[test]
fn a_command_for_another_device_or_for_none_is_refused() {
    for command in ["shell", "exec-out", "push", "pull", "get-state"] {
        refused(
            &format!("-s {OTHER} {command} x"),
            command,
            AdbRefusal::DeviceNotLent,
        );
        refused(
            &format!("-s {LENT} -s {OTHER} {command} x"),
            command,
            AdbRefusal::DeviceNotLent,
        );
        refused(&format!("{command} x"), command, AdbRefusal::DeviceNotNamed);
        for option in ["-d", "-e", "-t 1"] {
            refused(
                &format!("{option} {command} x"),
                command,
                AdbRefusal::OptionNotAllowed,
            );
        }
    }
    refused(
        "wait-for-device",
        "wait-for-device",
        AdbRefusal::DeviceNotNamed,
    );
    refused(
        "wait-for-device version",
        "wait-for-device",
        AdbRefusal::DeviceNotNamed,
    );
    refused("forward --list", "forward", AdbRefusal::DeviceNotNamed);
    refused("reverse --list", "reverse", AdbRefusal::DeviceNotNamed);
    refused(
        &format!("connect {OTHER}"),
        "connect",
        AdbRefusal::DeviceNotLent,
    );
    refused(
        "connect localhost:16384",
        "connect",
        AdbRefusal::DeviceNotLent,
    );
    refused(
        &format!("-s {OTHER} devices"),
        "devices",
        AdbRefusal::DeviceNotLent,
    );
}

// A server elsewhere, an option of no list, and a form that reaches past the lent device.
#[test]
fn another_server_and_a_form_outside_the_list_are_refused() {
    for option in [
        "-H 10.0.0.9",
        "-P 5038",
        "-L tcp:5038",
        "-L tcp:10.0.0.9:5037",
        "-L local:adb",
        "-a",
        "--made-up",
        "-P5037",
        "-s127.0.0.1:16384",
    ] {
        refused(
            &format!("{option} version"),
            "version",
            AdbRefusal::OptionNotAllowed,
        );
    }
    for (line, word) in [
        ("-s 127.0.0.1:16384 forward --remove-all", "forward"),
        ("-s 127.0.0.1:16384 reverse --remove-all", "reverse"),
        ("-s 127.0.0.1:16384 forward", "forward"),
        ("-s 127.0.0.1:16384 forward --made-up tcp:1", "forward"),
        ("connect", "connect"),
        ("connect 127.0.0.1:16384 127.0.0.1:16416", "connect"),
        ("devices --made-up", "devices"),
        ("version extra", "version"),
        (
            "-s 127.0.0.1:16384 wait-for-device wait-for-device",
            "wait-for-device",
        ),
    ] {
        refused(line, word, AdbRefusal::FormNotAllowed);
    }
}

// The device list keeps adb's own form, by which programs read it: the heading, the lent device's
// row as adb wrote it and the empty line at the end, whatever adb's line ends are; every other row
// is gone, one whose name only begins like the lent one's too. A lent device that is not in the list
// leaves the heading alone.
#[test]
fn the_device_list_keeps_its_heading_and_the_lent_row_alone() {
    let list = "List of devices attached\r\n127.0.0.1:16416\tdevice\r\n\
                127.0.0.1:16384\tdevice\r\n127.0.0.1:163840\toffline\r\nSERIAL01\tdevice\r\n\r\n";
    assert_eq!(
        String::from_utf8(own_rows(list.as_bytes(), LENT)).expect("text"),
        "List of devices attached\r\n127.0.0.1:16384\tdevice\r\n\r\n"
    );
    let long = "List of devices attached\n127.0.0.1:16384        device product:p transport_id:1\n\
                127.0.0.1:16416        device product:p transport_id:2\n\n";
    assert_eq!(
        String::from_utf8(own_rows(long.as_bytes(), LENT)).expect("text"),
        "List of devices attached\n127.0.0.1:16384        device product:p transport_id:1\n\n"
    );
    let without = "List of devices attached\n127.0.0.1:16416\tdevice\n\n";
    assert_eq!(
        String::from_utf8(own_rows(without.as_bytes(), LENT)).expect("text"),
        "List of devices attached\n\n"
    );
}

// Whose a port forward is: another device's only when a row of another names that very local end.
#[test]
fn a_forward_is_another_devices_when_its_row_says_so() {
    let forwards = b"127.0.0.1:16416 tcp:1717 localabstract:tool\n\
                     127.0.0.1:16384 tcp:1718 localabstract:tool\n";
    assert!(held_by_another(forwards, LENT, "tcp:1717"));
    assert!(!held_by_another(forwards, LENT, "tcp:1718"));
    assert!(!held_by_another(forwards, LENT, "tcp:1719"));
    assert!(!held_by_another(b"", LENT, "tcp:1717"));
    assert_eq!(
        own_rows(forwards, LENT),
        b"127.0.0.1:16384 tcp:1718 localabstract:tool\n"
    );
}
