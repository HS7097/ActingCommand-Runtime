// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.198 (`contracts/linear-steps.md`, "External steps", "The adb gate"): what the program of
//! an external step may ask of adb, to which the step lends one device. One table, and two programs go
//! by it: the adb guard on the command line such a program writes (`apps/adb-guard`), and the adb gate
//! on the connection it opens past the guard (`apps/adb-gate`), each refusal by the same word
//! ([`AdbRefusal`]). What a request is, is `adb_request`'s to say, for this table and for everyone else.
//! The guard's own list of commands is shorter still: it lets nothing through that is refused here.
//!
//! What passes: a request for the lent device by its very name, or behind a choice of it; the server's
//! version and features, an adb's first questions; and the lists of devices and of port forwards, of
//! which the lent device's rows alone are handed on. What is refused: another device and one adb would
//! choose, the device's restarts, the connection of any device but one to the lent one, whatever touches
//! the whole server, and every request that is not known here.
//!
//! It also has the names by which the gate knows the program of a step whatever file it runs: the job
//! the Runtime starts it in is one of [`STEP_JOBS`] by [`step_job_name`].
//!
//! Pure: text in, judgment out. Not re-exported at the crate root.

use crate::adb_request::{
    AdbRequestClass, BEHIND_A_NUMBER, BEHIND_A_SERIAL, behind_a_number, behind_a_serial,
    choice_name, request_class,
};
use crate::external_adb::AdbRefusal;

/// How many of the jobs of external steps have a name that every session of the machine sees, more than run
/// at once on any: the gate looks each name up for every connection.
pub const MACHINE_WIDE_STEP_JOBS: u32 = 64;

/// How many the gate knows by name: behind the machine-wide ones as many of one session alone, for where
/// the system gives none of those.
pub const STEP_JOBS: u32 = 2 * MACHINE_WIDE_STEP_JOBS;

/// The name of the job numbered `number`, below [`STEP_JOBS`], of the user whose SID is `user`: the names
/// of one user's steps are no other's, whose jobs are not theirs to open.
pub fn step_job_name(user: &str, number: u32) -> String {
    let (seen_in, own) = match number.checked_sub(MACHINE_WIDE_STEP_JOBS) {
        None => ("Global", number),
        Some(own) => ("Local", own),
    };
    format!(r"{seen_in}\actingcommand-external-step-{user}-{own}")
}

/// The one device a step lends.
#[derive(Debug, Clone, Copy)]
pub struct LentDevice<'a> {
    /// As adb names it. An emulator's name on adb is its `HOST:PORT`, so it is the address `connect:`
    /// takes too.
    pub name: &'a str,
    /// The ports of this machine by which the adb server is reached.
    pub server_ports: &'a [u16],
}

/// How a request passes. The two about a port forward pass only where adb's list of forwards allows it,
/// which is for whoever judges to look up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LentRequest {
    /// As it is.
    Passes,
    /// Of its answer, a list, the lent device's rows alone are handed on ([`own_rows`]).
    OwnRows,
    /// It makes the port forward with this local end: only while no other device holds that end, since
    /// adb gives it away whoever holds it ([`held`]).
    ForwardMade(String),
    /// It removes the port forward with this local end: only one the step's own program made and the
    /// lent device alone holds.
    ForwardRemoved(String),
}

/// How a request names the device it is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Naming {
    Lent,
    Other,
    /// By what adb would choose one: the way it is connected, or a number.
    Chosen,
    Nobody,
}

impl LentDevice<'_> {
    /// Whether `request`, one of adb's protocol without its length, passes, and how; `chosen` where the
    /// connection chose the lent device before it. A request that is not known is told as that,
    /// whatever else is wrong with it.
    pub fn judge(&self, request: &[u8], chosen: bool) -> Result<LentRequest, AdbRefusal> {
        let text = String::from_utf8_lossy(request);
        let class = request_class(request, self.server_ports);
        let Some((naming, asked)) = self.parted(&text, chosen) else {
            return judge_service(&text, class, chosen);
        };
        let choice = asked.starts_with("transport") || asked.starts_with("tport:");
        let (form, for_a_device) = if choice {
            (Some(LentRequest::Passes), false)
        } else {
            self.asked_of_the_server(asked)?
        };
        match naming {
            Naming::Other => return Err(AdbRefusal::DeviceNotLent),
            Naming::Chosen => return Err(AdbRefusal::OptionNotAllowed),
            Naming::Lent | Naming::Nobody => {}
        }
        let passes = form
            .filter(|_| class != AdbRequestClass::WholeServer)
            .ok_or(AdbRefusal::FormNotAllowed)?;
        if choice {
            return self.judge_choice(asked).map(|()| passes);
        }
        if for_a_device && naming == Naming::Nobody {
            return Err(AdbRefusal::DeviceNotNamed);
        }
        Ok(passes)
    }

    /// How `text`, a request to the server, names its device, and what it asks behind that; `None` for
    /// a service of the device the connection chose.
    fn parted<'t>(&self, text: &'t str, chosen: bool) -> Option<(Naming, &'t str)> {
        if let Some(asked) = text.strip_prefix("host:") {
            let naming = if chosen { Naming::Lent } else { Naming::Nobody };
            return Some((naming, asked));
        }
        if let Some(named) = text.strip_prefix(BEHIND_A_SERIAL) {
            let own = named
                .strip_prefix(self.name)
                .and_then(|behind| behind.strip_prefix(':'));
            return Some(match own {
                Some(asked) => (Naming::Lent, asked),
                None => (Naming::Other, behind_a_serial(named).unwrap_or_default()),
            });
        }
        if let Some(named) = text.strip_prefix(BEHIND_A_NUMBER) {
            return Some((Naming::Chosen, behind_a_number(named).unwrap_or_default()));
        }
        text.strip_prefix("host-usb:")
            .or_else(|| text.strip_prefix("host-local:"))
            .map(|asked| (Naming::Chosen, asked))
    }

    /// How `asked` passes, a request to the server that chooses no device, `None` in a form that does
    /// not; and whether it has to name the lent device.
    fn asked_of_the_server(&self, asked: &str) -> Result<(Option<LentRequest>, bool), AdbRefusal> {
        Ok(match asked {
            "version" | "host-features" => (Some(LentRequest::Passes), false),
            "devices" | "devices-l" => (Some(LentRequest::OwnRows), false),
            "list-forward" => (Some(LentRequest::OwnRows), true),
            "features" | "get-state" | "get-serialno" | "get-devpath" => {
                (Some(LentRequest::Passes), true)
            }
            "killforward-all" => (None, true),
            _ if asked.starts_with("wait-for-") => (Some(LentRequest::Passes), true),
            _ => {
                if let Some(address) = asked.strip_prefix("connect:") {
                    if address != self.name {
                        return Err(AdbRefusal::DeviceNotLent);
                    }
                    (Some(LentRequest::Passes), false)
                } else if let Some(local) = asked.strip_prefix("killforward:") {
                    let removed =
                        plain_end(local).then(|| LentRequest::ForwardRemoved(local.to_owned()));
                    (removed, true)
                } else if let Some(ends) = asked.strip_prefix("forward:") {
                    let made =
                        made_ends(ends).map(|local| LentRequest::ForwardMade(local.to_owned()));
                    (made, true)
                } else {
                    return Err(AdbRefusal::CommandNotAllowed);
                }
            }
        })
    }

    /// Whether `asked` chooses the lent device.
    fn judge_choice(&self, asked: &str) -> Result<(), AdbRefusal> {
        match (choice_name(asked), asked) {
            (Some(name), _) if name == self.name => Ok(()),
            (Some(_), _) => Err(AdbRefusal::DeviceNotLent),
            (None, "transport-any" | "tport:any") => Err(AdbRefusal::DeviceNotNamed),
            (None, _) => Err(AdbRefusal::OptionNotAllowed),
        }
    }
}

/// Whether `text`, a service of the class `class` of the device the connection chose, passes. What a
/// shell runs on the device is the program's.
fn judge_service(
    text: &str,
    class: AdbRequestClass,
    chosen: bool,
) -> Result<LentRequest, AdbRefusal> {
    if class == AdbRequestClass::DeviceMode {
        return Err(AdbRefusal::CommandNotAllowed);
    }
    let form = text.strip_prefix("reverse:").is_none_or(|asked| {
        asked == "list-forward"
            || asked.strip_prefix("killforward:").is_some_and(plain_end)
            || asked
                .strip_prefix("forward:")
                .is_some_and(|ends| made_ends(ends).is_some())
    });
    if class == AdbRequestClass::WholeServer || !form {
        return Err(AdbRefusal::FormNotAllowed);
    }
    if !chosen {
        return Err(AdbRefusal::DeviceNotNamed);
    }
    Ok(LentRequest::Passes)
}

/// The end of `ends`, those of a request to make one port forward or one `reverse`, that it is known by;
/// `None` where one of them is no plain word.
fn made_ends(ends: &str) -> Option<&str> {
    let ends = ends.strip_prefix("norebind:").unwrap_or(ends);
    let (local, remote) = ends.split_once(';')?;
    (plain_end(local) && plain_end(remote)).then_some(local)
}

/// Whether `end` is a word an end of a port forward or a reverse may be: not empty, none that begins as
/// an option, none with white space (adb's list parts its columns by it) or a `;` (adb parts its own
/// request by it).
pub fn plain_end(end: &str) -> bool {
    !(end.is_empty()
        || end.starts_with('-')
        || end.contains(|c: char| c == ';' || c.is_whitespace() || c.is_control()))
}

/// The first word of a row, the device it is about.
fn row_device(line: &[u8]) -> &[u8] {
    line.split(u8::is_ascii_whitespace)
        .next()
        .unwrap_or_default()
}

/// Of a list of adb's the heading its client writes, the empty lines and the rows of `device`, each byte
/// as adb wrote it: programs read the list by its form (`<serial>\tdevice`).
pub fn own_rows(list: &[u8], device: &str) -> Vec<u8> {
    list.split_inclusive(|byte| *byte == b'\n')
        .filter(|line| {
            line.starts_with(b"List of devices")
                || line.iter().all(u8::is_ascii_whitespace)
                || row_device(line) == device.as_bytes()
        })
        .flatten()
        .copied()
        .collect()
}

/// Whether, in adb's list of port forwards (`<serial> <local> <remote>` a row), a device that `by`
/// takes holds the local end `local`.
pub fn held(list: &[u8], local: &str, by: impl Fn(&str) -> bool) -> bool {
    String::from_utf8_lossy(list).lines().any(|line| {
        let mut parts = line.split_whitespace();
        parts.next().is_some_and(&by) && parts.next() == Some(local)
    })
}

/// The local end adb gave a port forward made with the end `local`, `told` what it said of it: adb names
/// a TCP end by the port it bound, which it says (the one `tcp:0` left to the system too), and any other
/// by its own word.
pub fn made_end(local: &str, told: &[u8]) -> String {
    match String::from_utf8_lossy(told).trim().parse::<u16>() {
        Ok(port) => format!("tcp:{port}"),
        Err(_) => local.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{LentDevice, LentRequest, MACHINE_WIDE_STEP_JOBS, STEP_JOBS, step_job_name};
    use crate::adb_request::{
        RequestTarget, device_token, request_class, request_target, same_port_token,
    };
    use crate::external_adb::AdbRefusal;
    use std::collections::BTreeSet;

    const LENT: &str = "127.0.0.1:16384";
    const PORTS: [u16; 2] = [25037, 5037];

    fn judged(request: &str, chosen: bool) -> Result<LentRequest, AdbRefusal> {
        let lent = LentDevice {
            name: LENT,
            server_ports: &PORTS,
        };
        lent.judge(request.as_bytes(), chosen)
    }

    // What the lent device is asked for by its name, and behind a choice of it, passes; so do the
    // questions an adb begins with. Of the two lists the lent device's rows are handed on, and a port
    // forward is told by its local end.
    #[test]
    fn what_is_for_the_lent_device_passes() {
        use RequestTarget::{Device, Query};
        for request in [
            "host:version",
            "host:host-features",
            "host:connect:127.0.0.1:16384",
            "host:transport:127.0.0.1:16384",
            "host:tport:serial:127.0.0.1:16384",
            "host-serial:127.0.0.1:16384:features",
            "host-serial:127.0.0.1:16384:get-state",
            "host-serial:127.0.0.1:16384:get-serialno",
            "host-serial:127.0.0.1:16384:wait-for-any-device",
        ] {
            assert_eq!(judged(request, false), Ok(LentRequest::Passes), "{request}");
        }
        for request in [
            "shell,v2,raw:reboot",
            "exec:screencap -p",
            "sync:",
            "tcp:5037",
            "localabstract:tool",
            "reverse:list-forward",
            "reverse:forward:localabstract:tool;tcp:27183",
            "reverse:forward:norebind:localabstract:tool;tcp:27183",
            "reverse:killforward:localabstract:tool",
            "host:get-state",
        ] {
            assert_eq!(judged(request, true), Ok(LentRequest::Passes), "{request}");
        }
        for request in [
            "host:devices",
            "host:devices-l",
            "host-serial:127.0.0.1:16384:list-forward",
        ] {
            assert_eq!(judged(request, false), Ok(LentRequest::OwnRows));
        }
        for (request, expected) in [
            (
                "host-serial:127.0.0.1:16384:forward:tcp:1717;localabstract:tool",
                LentRequest::ForwardMade("tcp:1717".to_owned()),
            ),
            (
                "host-serial:127.0.0.1:16384:forward:norebind:tcp:0;tcp:8000",
                LentRequest::ForwardMade("tcp:0".to_owned()),
            ),
            (
                "host-serial:127.0.0.1:16384:killforward:tcp:1717",
                LentRequest::ForwardRemoved("tcp:1717".to_owned()),
            ),
        ] {
            assert_eq!(judged(request, false), Ok(expected), "{request}");
        }

        // The gate uses the same spelling for a direct client. An explicit target replaces the
        // previous choice for this request; a service on the connection uses the choice itself.
        for (request, expected) in [
            ("host:version", Query),
            ("host:host-features", Query),
            ("host:devices-l", Query),
            ("host:track-devices", Query),
            ("host:list-forward", Query),
            ("host:transport:SERIAL01", Device("SERIAL01")),
            ("host:tport:serial:SERIAL01", Device("SERIAL01")),
            ("host-serial:SERIAL01:features", Device("SERIAL01")),
            ("host-serial:[::1]:16384:get-state", Device("[::1]:16384")),
            ("host:connect:localhost:16416", Device("localhost:16416")),
            ("host:disconnect:localhost:16416", Device("localhost:16416")),
            ("host:features", Device(LENT)),
            ("shell:id", Device(LENT)),
        ] {
            let frame = request.as_bytes();
            assert!(
                request_target(frame, request_class(frame, &PORTS), Some(LENT)) == expected,
                "{request}"
            );
        }
        let token = device_token(LENT).expect("the device's endpoint");
        for name in [
            "LOCALHOST:016384",
            "[::1]:16384",
            "tcp:127.0.0.1:16384",
            "emulator-16383",
        ] {
            assert_eq!(device_token(name), Some(token));
            assert_eq!(same_port_token(name), Some(token));
        }
        // Another name of a host is another device by itself, and has the same port.
        for name in [
            "workstation:16384",
            "Phone.Example.:016384",
            "192.0.2.7:16384",
            "[2001:db8::7]:16384",
        ] {
            assert_ne!(device_token(name), Some(token), "{name}");
            assert_eq!(same_port_token(name), Some(token), "{name}");
        }
        assert_ne!(same_port_token("192.0.2.7:16385"), Some(token));
        for name in ["SERIAL01", "workstation", "phone.example", "localhost"] {
            assert_eq!(same_port_token(name), None, "{name}");
        }
        assert_ne!(device_token("localhost:16416"), Some(token));
        assert_ne!(device_token("SERIAL01"), device_token("serial01"));
    }

    // Everything else is refused, by the guard's words: another device, whatever its name begins with;
    // no device, or one adb would choose; what touches the whole server or is not known, whatever device
    // it names; and a form that reaches past the lent device.
    #[test]
    fn everything_else_is_refused_by_the_guards_words() {
        use AdbRefusal::{
            CommandNotAllowed, DeviceNotLent, DeviceNotNamed, FormNotAllowed, OptionNotAllowed,
        };
        for (request, refusal) in [
            ("host:transport:127.0.0.1:16416", DeviceNotLent),
            ("host:transport:127.0.0.1:163840", DeviceNotLent),
            ("host:tport:serial:SERIAL01", DeviceNotLent),
            ("host-serial:127.0.0.1:16416:get-state", DeviceNotLent),
            (
                "host-serial:SERIAL01:transport:127.0.0.1:16384",
                DeviceNotLent,
            ),
            ("host-serial:SERIAL01:killforward-all", DeviceNotLent),
            ("host:connect:127.0.0.1:16416", DeviceNotLent),
            ("host:connect:localhost:16384", DeviceNotLent),
            ("host:transport-any", DeviceNotNamed),
            ("host:tport:any", DeviceNotNamed),
            ("host-serial:127.0.0.1:16384:transport-any", DeviceNotNamed),
            ("host:get-state", DeviceNotNamed),
            ("host:features", DeviceNotNamed),
            ("host:list-forward", DeviceNotNamed),
            ("host:forward:tcp:1717;tcp:1", DeviceNotNamed),
            ("shell:id", DeviceNotNamed),
            ("host:transport-usb", OptionNotAllowed),
            ("host:tport:local", OptionNotAllowed),
            ("host:transport-id:3", OptionNotAllowed),
            ("host-usb:get-state", OptionNotAllowed),
            ("host-transport-id:3:get-state", OptionNotAllowed),
            ("host:kill", CommandNotAllowed),
            ("host:kill\0and more", CommandNotAllowed),
            ("host-serial:127.0.0.1:16384:kill", CommandNotAllowed),
            ("host-serial:127.0.0.1:16416:kill", CommandNotAllowed),
            ("host:disconnect:", CommandNotAllowed),
            ("host:disconnect:127.0.0.1:16384", CommandNotAllowed),
            ("host-serial:127.0.0.1:16384:reconnect", CommandNotAllowed),
            ("host:reconnect-offline", CommandNotAllowed),
            ("host:pair:123456:127.0.0.1:37000", CommandNotAllowed),
            ("host:track-devices", CommandNotAllowed),
            ("host:server-status", CommandNotAllowed),
            ("host:mdns:services", CommandNotAllowed),
            ("host:emulator:5555", CommandNotAllowed),
            ("host:made-up", CommandNotAllowed),
            (
                "host-serial:127.0.0.1:16384:5555:get-state",
                CommandNotAllowed,
            ),
            ("root:", CommandNotAllowed),
            ("tcpip:5555", CommandNotAllowed),
            ("reboot:", CommandNotAllowed),
            (
                "host-serial:127.0.0.1:16384:killforward-all",
                FormNotAllowed,
            ),
            (
                "host-serial:127.0.0.1:16384:killforward:tcp:25037",
                FormNotAllowed,
            ),
            (
                "host-serial:127.0.0.1:16384:forward:tcp:1717;tcp:5037",
                FormNotAllowed,
            ),
            (
                "host-serial:127.0.0.1:16384:forward:tcp:1717",
                FormNotAllowed,
            ),
            ("reverse:killforward-all", FormNotAllowed),
            (
                "reverse:forward:localabstract:tool;tcp:5037",
                FormNotAllowed,
            ),
        ] {
            assert_eq!(judged(request, false), Err(refusal), "{request:?}");
        }
        for (request, refusal) in [
            ("host:kill", CommandNotAllowed),
            ("root:", CommandNotAllowed),
            ("host:transport:127.0.0.1:16416", DeviceNotLent),
            ("host-serial:127.0.0.1:16416:get-state", DeviceNotLent),
            ("reverse:killforward-all", FormNotAllowed),
        ] {
            assert_eq!(judged(request, true), Err(refusal), "{request:?}");
        }

        // No ambiguous new choice, invalid name or second target inherits the earlier one.
        for request in [
            "host:transport-any",
            "host:tport:usb",
            "host:transport-id:3",
            "host-transport-id:3:get-state",
            "host-local:features",
            "host-serial:model:123:get-state",
            "host:transport:product:123",
            "host-serial:SERIAL01:transport:SERIAL02",
            "host-serial:SERIAL01:connect:localhost:16416",
            "host:connect:localhost",
            "host:disconnect:",
            "host:made-up",
            "host:transport:SERIAL01\0",
            "host:transport:SERIAL 01",
            "host:transport:127.0.0.1:0",
            "host:tport:serial:localhost:65536",
            "host:transport:emulator-65535",
            "host:tport:serial:emulator-65536",
        ] {
            let frame = request.as_bytes();
            assert!(
                request_target(frame, request_class(frame, &PORTS), Some(LENT))
                    == RequestTarget::Unknown,
                "{request:?}"
            );
        }
        for frame in [&b"shell:id"[..], b"host:features", b"host:transport:\xff"] {
            assert!(
                request_target(frame, request_class(frame, &PORTS), None) == RequestTarget::Unknown
            );
        }
    }

    // Every number is a name of its own, of its user's alone: the first ones are the machine's, seen in
    // every session, the others the session's.
    #[test]
    fn every_job_of_a_step_has_a_name_of_its_own() {
        let names = ["S-1-5-21-1", "S-1-5-21-2"]
            .iter()
            .flat_map(|user| (0..STEP_JOBS).map(move |number| step_job_name(user, number)))
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), 2 * STEP_JOBS as usize);
        for (number, name) in [
            (0, r"Global\actingcommand-external-step-S-1-5-21-1-0"),
            (
                MACHINE_WIDE_STEP_JOBS,
                r"Local\actingcommand-external-step-S-1-5-21-1-0",
            ),
        ] {
            assert_eq!(step_job_name("S-1-5-21-1", number), name);
        }
    }
}
