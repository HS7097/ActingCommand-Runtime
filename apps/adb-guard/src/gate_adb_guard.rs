// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.194 (contracts/linear-steps.md, "External steps", "The adb guard"): the guard's list by
// itself: every line it lets through and how, every class it refuses and the word it tells, and what
// it hands on of adb's two lists. No program is started; the process test (`tests/guard_process.rs`)
// runs the guard itself.

use crate::allow::{Allowed, Lent, held, judge, made, made_end, made_line, own_rows, subcommand};
use actingcommand_contract::external_adb::{AdbRefusal, RefusedAdbCommand};

const LENT: &str = "127.0.0.1:16384";
const OTHER: &str = "127.0.0.1:16416";

fn judged(line: &str) -> Result<Allowed, RefusedAdbCommand> {
    judged_at(line, 5037)
}

/// The judgment of `line` where the adb server listens on `server_port`; a refusal after it would
/// be told by the same word.
fn judged_at(line: &str, server_port: u16) -> Result<Allowed, RefusedAdbCommand> {
    let words = line.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let lent = Lent {
        device: LENT,
        server_port,
    };
    let judgment = judge(&words, &lent);
    if let Err(refused) = &judgment
        && !words.iter().any(|word| word == "wait-for-device")
    {
        assert_eq!(subcommand(&words, &lent), refused.word, "{line}");
    }
    judgment
}

#[track_caller]
fn refused(line: &str, word: &str, refusal: AdbRefusal) {
    let Err(said) = judged(line) else {
        panic!("{line}: allowed");
    };
    assert_eq!((said.word, said.refusal), (word, refusal), "{line}");
}

// Each command of the list on the lent device, and the ones that need none, run; the server the
// Runtime uses may be spelled out. `version` alone asks no server; behind `wait-for-device`, which
// does, it is one of the others.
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
        "-s 127.0.0.1:16384 wait-for-device version",
        "connect 127.0.0.1:16384",
        "-H localhost -P 5037 -s 127.0.0.1:16384 shell id",
    ] {
        assert_eq!(judged(line), Ok(Allowed::Forwarded), "{line}");
    }
    for line in [
        "version",
        "-H 127.0.0.1 version",
        "-L tcp:5037 version",
        "-L tcp:localhost:5037 version",
    ] {
        assert_eq!(judged(line), Ok(Allowed::WithoutServer), "{line}");
    }
    for line in ["devices", "devices -l", "-s 127.0.0.1:16384 devices"] {
        assert_eq!(judged(line), Ok(Allowed::DeviceList), "{line}");
    }
    assert_eq!(
        judged("-s 127.0.0.1:16384 forward --list"),
        Ok(Allowed::ForwardList)
    );
    for (line, local, removed) in [
        (
            "-s 127.0.0.1:16384 forward tcp:1717 localabstract:tool",
            3,
            false,
        ),
        (
            "-s 127.0.0.1:16384 forward --no-rebind tcp:1717 localabstract:tool",
            4,
            false,
        ),
        ("-s 127.0.0.1:16384 forward --remove tcp:1717", 4, true),
        (
            "-s 127.0.0.1:16384 wait-for-device forward tcp:1717 tcp:1",
            4,
            false,
        ),
    ] {
        let allowed = if removed {
            Allowed::ForwardRemoved { local }
        } else {
            Allowed::ForwardMade { local }
        };
        assert_eq!(judged(line), Ok(allowed), "{line}");
        assert_eq!(line.split(' ').nth(local), Some("tcp:1717"), "{line}");
    }
}

// No form of `forward` or `reverse` names the adb server's port, on either side and however it is
// spelled: adb keeps the server's own listener among the forwards, so a removal of it by name would
// stop the server for everyone. A TCP end whose port is no plain decimal number, behind a host or
// without one, is refused whatever the number is. Every other end goes through: another port, the
// one the system is to choose, a port behind a host, and the names that are no TCP port at all.
#[test]
fn no_forward_and_no_reverse_names_the_adb_servers_port() {
    for (form, word) in [
        ("--remove END", "forward"),
        ("END localabstract:tool", "forward"),
        ("tcp:1717 END", "forward"),
        ("--no-rebind END tcp:1", "forward"),
        ("--no-rebind tcp:1717 END", "forward"),
        ("--remove END", "reverse"),
        ("END tcp:8000", "reverse"),
        ("localabstract:tool END", "reverse"),
        ("--no-rebind END tcp:8000", "reverse"),
        ("--no-rebind localabstract:tool END", "reverse"),
    ] {
        let line = |end: &str| format!("-s {LENT} {word} {}", form.replace("END", end));
        for end in [
            "tcp:5037",
            "tcp:05037",
            "tcp:+5037",
            "tcp:0x13ad",
            "tcp:4294972333",
            "tcp:localhost:5037",
            "tcp:127.0.0.1:5037",
            "tcp:[::1]:5037",
            // adb reads the number a port begins with, whatever comes after it.
            "tcp:localhost:5037x",
            "tcp:127.0.0.1:5037.0",
            "tcp:localhost:1718x",
            "tcp:localhost:+1718",
            "tcp:localhost:",
            "tcp:5037x",
            "tcp:+1718",
            "tcp:localhost",
            "TCP:5037",
            "norebind:tcp:5037",
            "tcp:1718;tcp:5037",
            "tcp:5037\r",
            "",
        ] {
            refused(&line(end), word, AdbRefusal::FormNotAllowed);
        }
        for end in [
            "tcp:0",
            "tcp:5038",
            "tcp:50370",
            "tcp:localhost:1718",
            "tcp:127.0.0.1:1718",
            "localabstract:tool-5037",
            "localfilesystem:/data/local/tmp/tool",
            "jdwp:5037",
        ] {
            assert!(judged(&line(end)).is_ok(), "{}", line(end));
        }
        // The port is the one the Runtime's server listens on and, since 0.12.198, adb's own beside it,
        // where the gate stands then and leads to the server.
        assert!(judged_at(&line("tcp:5039"), 5038).is_ok());
        assert!(judged_at(&line("tcp:5038"), 5038).is_err());
        assert!(judged_at(&line("tcp:5037"), 5038).is_err());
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

// Since 0.12.198: the guard on the command line and the gate on the connection say the same of the same
// thing, each refusal by the same word: every line here is judged as the request adb makes of it is by
// the table the gate goes by, with the server on adb's own port and, as where there is a gate, on another.
#[test]
fn the_gates_table_says_the_same_of_what_adb_asks_for_a_line() {
    use actingcommand_contract::adb_lent::LentDevice;
    let own = |command: &str| format!("-s {LENT} {command}");
    let named = |asked: &str| format!("host-serial:{LENT}:{asked}");
    let line = |line: &str| line.to_owned();
    // Behind a choice of the lent device, or the first request of its connection.
    for (line, request, chosen) in [
        (own("shell id"), line("shell,v2,raw:id"), true),
        (own("exec-out screencap"), line("exec:screencap"), true),
        (own("push a b"), line("sync:"), true),
        (own("reverse --list"), line("reverse:list-forward"), true),
        (own("get-state"), named("get-state"), false),
        (own("wait-for-device"), named("wait-for-any-device"), false),
        (own("forward --list"), named("list-forward"), false),
        (
            own("forward tcp:1717 localabstract:tool"),
            named("forward:tcp:1717;localabstract:tool"),
            false,
        ),
        (
            own("forward --remove tcp:1717"),
            named("killforward:tcp:1717"),
            false,
        ),
        (line("devices -l"), line("host:devices-l"), false),
        (line("version"), line("host:version"), false),
        (
            format!("connect {LENT}"),
            format!("host:connect:{LENT}"),
            false,
        ),
        (
            format!("-s {OTHER} shell id"),
            format!("host:tport:serial:{OTHER}"),
            false,
        ),
        (
            format!("-s {OTHER} get-state"),
            format!("host-serial:{OTHER}:get-state"),
            false,
        ),
        (
            format!("connect {OTHER}"),
            format!("host:connect:{OTHER}"),
            false,
        ),
        (line("shell id"), line("host:tport:any"), false),
        (line("get-state"), line("host:get-state"), false),
        (line("forward --list"), line("host:list-forward"), false),
        (line("-d shell id"), line("host:tport:usb"), false),
        (line("-t 3 shell id"), line("host:transport-id:3"), false),
        (line("kill-server"), line("host:kill"), false),
        (line("disconnect"), line("host:disconnect:"), false),
        (own("reconnect"), named("reconnect"), false),
        (line("track-devices"), line("host:track-devices"), false),
        (line("server-status"), line("host:server-status"), false),
        (own("root"), line("root:"), true),
        (own("tcpip 5555"), line("tcpip:5555"), true),
        (own("reboot"), line("reboot:"), true),
        (own("forward --remove-all"), named("killforward-all"), false),
        (
            own("forward --remove tcp:5037"),
            named("killforward:tcp:5037"),
            false,
        ),
        (
            own("reverse --remove-all"),
            line("reverse:killforward-all"),
            true,
        ),
        (
            own("reverse localabstract:tool tcp:5037"),
            line("reverse:forward:localabstract:tool;tcp:5037"),
            true,
        ),
    ] {
        for server_port in [5037, 25037] {
            // The gate's own port is adb's.
            let table = LentDevice {
                name: LENT,
                server_ports: &[server_port, 5037],
            };
            assert_eq!(
                judged_at(&line, server_port)
                    .err()
                    .map(|refused| refused.refusal),
                table.judge(request.as_bytes(), chosen).err(),
                "{line}, {request}, {server_port}"
            );
        }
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
    let by_another = |list: &[u8], local: &str| held(list, local, |holder| holder != LENT);
    assert!(by_another(forwards, "tcp:1717"));
    assert!(!by_another(forwards, "tcp:1718"));
    assert!(!by_another(forwards, "tcp:1719"));
    assert!(!by_another(b"", "tcp:1717"));
    let by_the_lent = |local: &str| held(forwards, local, |holder| holder == LENT);
    assert!(by_the_lent("tcp:1718"));
    assert!(!by_the_lent("tcp:1717"));
    assert!(!by_the_lent("tcp:1719"));
    assert_eq!(
        own_rows(forwards, LENT),
        b"127.0.0.1:16384 tcp:1718 localabstract:tool\n"
    );
}

// What the step made: the end adb gave the forward, which is the port it printed (the one `tcp:0`
// left to the system among them) or, where it printed none, the end as written; noted in a line that
// is no refusal and that names that very end alone.
#[test]
fn a_forward_the_step_made_is_noted_by_the_end_adb_gave_it() {
    assert_eq!(made_end("tcp:0", b"41234\r\n"), "tcp:41234");
    assert_eq!(made_end("tcp:01717", b"1717\n"), "tcp:1717");
    assert_eq!(made_end("tcp:1717", b""), "tcp:1717");
    assert_eq!(made_end("localabstract:tool", b"\n"), "localabstract:tool");

    let line = made_line("tcp:41234");
    assert_eq!(RefusedAdbCommand::of_line(&line), None);
    let refusal = RefusedAdbCommand {
        word: "forward",
        refusal: AdbRefusal::DeviceNotLent,
    };
    let notes = [refusal.line(), line].concat();
    assert!(made(&notes, "tcp:41234"));
    assert!(!made(&notes, "tcp:4123"));
    assert!(!made(&notes, "device_not_lent"));
    assert!(!made("", "tcp:41234"));
}
