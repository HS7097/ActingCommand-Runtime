// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.195 (`contracts/runtime-config.md`, "The adb gate"): what a request to the machine's
//! one adb server is. Two programs judge such requests, the adb guard on the command line an
//! external program writes (`apps/adb-guard`) and the adb gate on the connection any program opens
//! (`apps/adb-gate`), and both ask this one classification, so that what one of them takes for a
//! request to the whole server the other does too. Who may ask what is each program's own.
//!
//! A request is the text a client of adb's protocol sends after its length. One for the server
//! begins with `host:`, or with `host-serial:`, `host-transport-id:`, `host-usb:` or `host-local:`
//! where it names a device; any other is a service of the device the connection chose before.
//!
//! The class alone does not identify the device. A direct client needs one unambiguous target
//! for each request, including the one behind a choice. Not re-exported at the crate root.

use crate::device_binding::device_serial_valid;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

crate::outcome_vocabulary! {
    /// What one request asks of adb, whoever asks it (vocabulary `adb_request`), which is also how
    /// the gate hands it on over its control channel.
    #[derive(serde::Serialize, serde::Deserialize)]
    pub enum AdbRequestClass: "adb_request" {
        /// Asks the server about itself: its version, its features, its status.
        #[serde(rename = "asks_the_server")]
        Server => "asks_the_server",
        /// Looks at the devices, at one device's state or at the port forwards.
        #[serde(rename = "looks_at_devices")]
        Devices => "looks_at_devices",
        /// Chooses the device of the next request on the same connection.
        #[serde(rename = "chooses_a_device")]
        Choice => "chooses_a_device",
        /// A service of the chosen device: a shell, a file transfer, a port of the device.
        #[serde(rename = "device_service")]
        DeviceService => "device_service",
        /// Restarts the chosen device or its adb in another mode: `root`, `tcpip`, `reboot`.
        #[serde(rename = "device_mode")]
        DeviceMode => "device_mode",
        /// Makes, ends or renews the connection of one device.
        #[serde(rename = "device_connection")]
        Connection => "device_connection",
        /// Makes or removes one port forward.
        #[serde(rename = "port_forward")]
        Forward => "port_forward",
        /// Touches the server every device is reached through: ends it, clears every device's port
        /// forwards or connections at once, or names the server's own port as an end of a forward.
        #[serde(rename = "whole_server")]
        WholeServer => "whole_server",
        /// An emulator says that it started.
        #[serde(rename = "emulator_report")]
        EmulatorReport => "emulator_report",
        /// A request to the server that is none of these.
        #[serde(rename = "unrecognised")]
        Unrecognised => "unrecognised",
    }
}

/// What a request to the server begins with when the request itself follows at once.
const DIRECT: [&str; 3] = ["host:", "host-usb:", "host-local:"];

/// What it begins with when a device's name stands before the request itself.
pub(crate) const BEHIND_A_SERIAL: &str = "host-serial:";

/// What it begins with when the number of a device's transport does.
pub(crate) const BEHIND_A_NUMBER: &str = "host-transport-id:";

/// Kinds of selector that have no port and do not give a device's own name.
const KINDS: [&str; 5] = ["usb:", "product:", "model:", "device:", "localfilesystem:"];

/// The class of `request`, a request of adb's protocol without its length. `server_ports` are the
/// ports of this machine by which the server is reached.
pub fn request_class(request: &[u8], server_ports: &[u16]) -> AdbRequestClass {
    let text = String::from_utf8_lossy(request);
    // adb reads some of its requests as C strings: what follows a NUL is lost on it.
    if let Some((read, _)) = text.split_once('\0')
        && class_of(read, server_ports) == AdbRequestClass::WholeServer
    {
        return AdbRequestClass::WholeServer;
    }
    class_of(&text, server_ports)
}

/// What one direct request is for. A device's name stays on this connection, out of records and
/// off the gate's control channel. A port forward also needs its local end's owner checked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RequestTarget<'a> {
    /// A read-only question that needs no particular device.
    Query,
    /// One device by name, to be looked up afresh, even after a choice of this same device.
    Device(&'a str),
    /// No single target can be established.
    Unknown,
}

/// The target of a request of the given class, after the whole-server check. Only a choice the
/// server took counts as selected. An explicit selector never falls back to that earlier choice.
pub fn request_target<'a>(
    request: &'a [u8],
    class: AdbRequestClass,
    selected: Option<&'a str>,
) -> RequestTarget<'a> {
    use RequestTarget::{Device, Query, Unknown};
    if matches!(
        class,
        AdbRequestClass::WholeServer | AdbRequestClass::Unrecognised
    ) {
        return Unknown;
    }
    let Ok(text) = std::str::from_utf8(request) else {
        return Unknown;
    };
    if text.is_empty() || text.contains('\0') {
        return Unknown;
    }
    let device = |name: Option<&'a str>| match name {
        Some(name) if canonical_device(name).is_some() => Device(name),
        _ => Unknown,
    };
    let (name, asked) = if let Some(asked) = text.strip_prefix("host:") {
        if matches!(
            asked,
            "version"
                | "host-features"
                | "server-status"
                | "mdns:check"
                | "mdns:services"
                | "devices"
                | "devices-l"
                | "list-forward"
                | "track-devices"
                | "track-devices-l"
                | "track-devices-proto-binary"
                | "track-devices-proto-text"
        ) {
            return Query;
        }
        if class == AdbRequestClass::Choice {
            return device(choice_name(asked));
        }
        if let Some(address) = asked
            .strip_prefix("connect:")
            .or_else(|| asked.strip_prefix("disconnect:"))
        {
            return device(address.contains(':').then_some(address));
        }
        (selected, asked)
    } else if let Some(named) = text.strip_prefix(BEHIND_A_SERIAL) {
        let Some(asked) = behind_a_serial(named) else {
            return Unknown;
        };
        (
            named
                .strip_suffix(asked)
                .and_then(|prefix| prefix.strip_suffix(':')),
            asked,
        )
    } else {
        // A transport id, a kind of connection or an unfamiliar host selector is not a serial.
        return match class {
            AdbRequestClass::DeviceService | AdbRequestClass::DeviceMode
                if !text.starts_with("host-") =>
            {
                device(selected)
            }
            _ => Unknown,
        };
    };
    // In particular, features asks about a device; host-features asks about the server.
    // A second selector or address behind a name makes it unclear which one is meant.
    match asked {
        "features" | "get-state" | "get-serialno" | "get-devpath" | "list-forward"
        | "reconnect" | "attach" | "detach" => device(name),
        _ if asked.starts_with("wait-for-") || class == AdbRequestClass::Forward => device(name),
        _ => Unknown,
    }
}

/// The two ways of choosing by name rather than leaving a choice to adb.
pub(crate) fn choice_name(asked: &str) -> Option<&str> {
    asked
        .strip_prefix("transport:")
        .or_else(|| asked.strip_prefix("tport:serial:"))
}

/// The gate and the Runtime compare only this digest. An unrecognised name is not evidence
/// that the device is outside the Runtime.
pub fn device_token(name: &str) -> Option<[u8; 32]> {
    Some(Sha256::digest(canonical_device(name)?.as_bytes()).into())
}

/// The [`device_token`] of 127.0.0.1 with the port of the device `name`, whatever host that names; none
/// where it names no port. Another name of a host is no evidence of another device: it may lead to this
/// machine by the system's own list of names, or be an address of this machine's on a network.
pub fn same_port_token(name: &str) -> Option<[u8; 32]> {
    let device = canonical_device(name)?;
    let (_, port) = device.rsplit_once(':')?;
    device_token(&format!("{}:{port}", Ipv4Addr::LOCALHOST))
}

/// Whether the device `name` may be reached through a port of this machine, as every emulator is,
/// told by its spelling alone. Only a plain serial, which a device on USB has, is taken for none: an
/// address that looks like another machine's may be this one's too or lead back to it, and the name
/// adb gives a device it found on the network has dots. A host's name without a port may read as a
/// plain serial does; which device of that host adb takes it for, its list of devices alone says.
pub fn may_be_local_port(name: &str) -> bool {
    name.contains([':', '.']) || name.starts_with("emulator-")
}

/// A USB serial is literal. For a TCP endpoint compare the host and the numeric port, not their
/// spelling. This never resolves a name or contacts a device.
fn canonical_device(name: &str) -> Option<Cow<'_, str>> {
    if !name.contains(':') {
        if !device_serial_valid(name) {
            return None;
        }
        // A local emulator's console serial names the adb port immediately after its console.
        if let Some(console) = name.strip_prefix("emulator-")
            && !console.is_empty()
            && console.bytes().all(|byte| byte.is_ascii_digit())
        {
            let port = console.parse::<u16>().ok()?.checked_add(1)?;
            return Some(Cow::Owned(
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)).to_string(),
            ));
        }
        return (!name.contains(['[', ']', ';'])
            && name.bytes().any(|byte| byte.is_ascii_alphanumeric())
            && !name.eq_ignore_ascii_case("localhost")
            && name.parse::<Ipv4Addr>().is_err())
        .then_some(Cow::Borrowed(name));
    }
    if name.len() > 320
        || KINDS.iter().any(|kind| name.starts_with(kind))
        || name.starts_with("udp:")
        || name.starts_with("vsock:")
    {
        return None;
    }
    let (host, port) = name.strip_prefix("tcp:").unwrap_or(name).rsplit_once(':')?;
    if !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let port = port.parse::<u16>().ok().filter(|port| *port != 0)?;
    let host = host.strip_suffix('.').unwrap_or(host);
    let ip = if host.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else if let Some(address) = host.strip_prefix('[') {
        IpAddr::V6(address.strip_suffix(']')?.parse::<Ipv6Addr>().ok()?).to_canonical()
    } else if let Ok(address) = host.parse::<Ipv4Addr>() {
        IpAddr::V4(address)
    } else {
        // Do not take a number in another spelling for a different host.
        if host.len() > 253
            || !host.bytes().any(|b| b.is_ascii_alphabetic())
            || !host.split('.').all(|part| {
                !part.is_empty()
                    && part.len() <= 63
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && !part.to_ascii_lowercase().starts_with("0x")
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
        return Some(Cow::Owned(format!("{}:{port}", host.to_ascii_lowercase())));
    };
    let ip = if ip.is_loopback() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        ip
    };
    Some(Cow::Owned(SocketAddr::new(ip, port).to_string()))
}

/// Whether the server answers `request`, one that chooses a device, with eight bytes behind its
/// `OKAY`: the number of the transport it chose.
pub fn transport_id_follows(request: &[u8]) -> bool {
    DIRECT.iter().any(|prefix| {
        request
            .strip_prefix(prefix.as_bytes())
            .is_some_and(|asked| asked.starts_with(b"tport:"))
    })
}

fn class_of(text: &str, server_ports: &[u16]) -> AdbRequestClass {
    if let Some(asked) = DIRECT.iter().find_map(|prefix| text.strip_prefix(prefix)) {
        return host_class(asked, server_ports).unwrap_or(AdbRequestClass::Unrecognised);
    }
    if let Some(named) = text.strip_prefix(BEHIND_A_SERIAL) {
        return named_class(named, behind_a_serial(named), server_ports);
    }
    if let Some(named) = text.strip_prefix(BEHIND_A_NUMBER) {
        return named_class(named, behind_a_number(named), server_ports);
    }
    device_class(text, server_ports)
}

/// The class of a request with a device's name or number before it: `named` is the two, `asked` the
/// request as adb parts it from the name, `None` where adb finds none.
///
/// No name hides a request to the whole server. One that adb cannot part counts as such, and so does
/// one with such a request behind any other of its colons, in case another version of adb parts it
/// there; but for a port forward's, whose text behind its `;` is its other end.
fn named_class(named: &str, asked: Option<&str>, server_ports: &[u16]) -> AdbRequestClass {
    let Some(asked) = asked else {
        return AdbRequestClass::WholeServer;
    };
    let other_end = forward_ends(asked).and_then(|_| asked.find(';'));
    let until = other_end.map_or(named.len(), |at| named.len() - asked.len() + at);
    let hides_one = named[..until].match_indices(':').any(|(at, _)| {
        host_class(&named[at + 1..], server_ports) == Some(AdbRequestClass::WholeServer)
    });
    if hides_one {
        return AdbRequestClass::WholeServer;
    }
    host_class(asked, server_ports).unwrap_or(AdbRequestClass::Unrecognised)
}

/// The request behind a device's name in `named`, parted as adb parts them (`parse_host_service`):
/// the name is one part, of any characters but a colon, with the kind of name or the protocol before
/// it where it has one, an address in brackets as it stands, and the port behind it when that is all
/// digits. `None` where adb finds no request.
pub(crate) fn behind_a_serial(named: &str) -> Option<&str> {
    let asked = if let Some(name) = KINDS.iter().find_map(|kind| named.strip_prefix(kind)) {
        name.split_once(':')?.1
    } else {
        let name = named
            .strip_prefix("tcp:")
            .or_else(|| named.strip_prefix("udp:"))
            .unwrap_or(named);
        let name = name.strip_prefix("vsock:").unwrap_or(name);
        let bracketed = name
            .strip_prefix('[')
            .and_then(|address| address.split_once(']'));
        let behind = match bracketed {
            Some((_, behind)) => behind.strip_prefix(':')?,
            None => name.split_once(':')?.1,
        };
        match behind.split_once(':') {
            Some((port, asked)) if port.bytes().all(|byte| byte.is_ascii_digit()) => asked,
            _ => behind,
        }
    };
    (!asked.is_empty()).then_some(asked)
}

/// The request behind the number of a transport in `named`; `None` where adb finds none.
pub(crate) fn behind_a_number(named: &str) -> Option<&str> {
    let (number, asked) = named.split_once(':')?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    (is_number && !asked.is_empty()).then_some(asked)
}

/// The class of a request to the server itself; `None` for one that is not known.
fn host_class(asked: &str, server_ports: &[u16]) -> Option<AdbRequestClass> {
    let begins = |words: &[&str]| words.iter().any(|word| asked.starts_with(word));
    if let Some(ends) = forward_ends(asked) {
        return Some(if name_server_port(ends, server_ports) {
            AdbRequestClass::WholeServer
        } else {
            AdbRequestClass::Forward
        });
    }
    match asked {
        "kill" | "killforward-all" | "disconnect:" | "reconnect-offline" => {
            Some(AdbRequestClass::WholeServer)
        }
        "version" | "features" | "host-features" | "server-status" => Some(AdbRequestClass::Server),
        "devices" | "devices-l" | "list-forward" | "get-state" | "get-serialno" | "get-devpath" => {
            Some(AdbRequestClass::Devices)
        }
        "reconnect" | "attach" | "detach" => Some(AdbRequestClass::Connection),
        // adb takes every word that begins so for a choice.
        _ if begins(&["transport", "tport:"]) => Some(AdbRequestClass::Choice),
        _ if begins(&["track-devices", "wait-for-"]) => Some(AdbRequestClass::Devices),
        _ if begins(&["mdns:"]) => Some(AdbRequestClass::Server),
        _ if begins(&["connect:", "disconnect:", "pair:"]) => Some(AdbRequestClass::Connection),
        _ if begins(&["emulator:"]) => Some(AdbRequestClass::EmulatorReport),
        _ => None,
    }
}

/// The class of a service of the chosen device. A `reverse:` is the device's own list of forwards,
/// so clearing that list touches no other device; an end of one that names the server's port does.
fn device_class(text: &str, server_ports: &[u16]) -> AdbRequestClass {
    if let Some(asked) = text.strip_prefix("reverse:") {
        return if forward_ends(asked).is_some_and(|ends| name_server_port(ends, server_ports)) {
            AdbRequestClass::WholeServer
        } else {
            AdbRequestClass::DeviceService
        };
    }
    match text.split(':').next().unwrap_or_default() {
        "root" | "unroot" | "remount" | "tcpip" | "usb" | "reboot" | "disable-verity"
        | "enable-verity" => AdbRequestClass::DeviceMode,
        _ => AdbRequestClass::DeviceService,
    }
}

/// The ends a request to make one port forward (`<local>;<remote>`) or to remove one (`<local>`)
/// names; `None` for any other request.
fn forward_ends(asked: &str) -> Option<&str> {
    asked
        .strip_prefix("killforward:")
        .or_else(|| asked.strip_prefix("forward:"))
}

/// Whether one of `ends` may be a port of the server's own.
fn name_server_port(ends: &str, server_ports: &[u16]) -> bool {
    ends.split(';')
        .any(|end| may_be_server_port(end, server_ports))
}

/// Whether `end`, an end of a port forward or a reverse, on either side, may be the adb server's own
/// port, one of `server_ports`. adb keeps the server's listener in the list of the forwards, under
/// the name `tcp:<port>`: a removal of that name takes it away, which stops the server for
/// everyone, adb's list of forwards never shows it, and a `reverse` to it hands every device to the
/// chosen one. The port is compared as the number adb reads (`tcp:05037`, `tcp:localhost:5037`), and
/// a TCP end whose last part is no plain decimal number, with a host before it or without one, or
/// whose parts before it are no host, may be it to adb, so it counts as it.
fn may_be_server_port(end: &str, server_ports: &[u16]) -> bool {
    // Wherever it stands: a word of adb's own request (`norebind:`) may come before it.
    let spelled = end.to_ascii_lowercase();
    let Some((_, place)) = spelled.split_once("tcp:") else {
        return false;
    };
    // The port is the last part, with a host before it or without one: decimal digits alone, since
    // adb reads a number and leaves what follows it (`tcp:localhost:5037x`).
    let port = place.rsplit(':').next().unwrap_or_default();
    !port.bytes().all(|byte| byte.is_ascii_digit())
        || place.split(':').any(|part| match part.parse::<u16>() {
            Ok(port) => server_ports.contains(&port),
            Err(_) => !is_host(part),
        })
}

/// Whether `part`, in lowercase, reads as a host's name or address and as no number.
fn is_host(part: &str) -> bool {
    !part.starts_with("0x")
        && part.contains(|c: char| c == '.' || c.is_ascii_alphabetic())
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}
