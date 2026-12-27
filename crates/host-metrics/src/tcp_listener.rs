// SPDX-License-Identifier: AGPL-3.0-only

//! Which process listens on a TCP port of this machine: the system's table of listening sockets
//! names the owner of each, IPv4 first, then IPv6. No socket is opened and nothing is started or
//! ended. The Runtime and its adb guard tell the machine's adb server by it (since 0.12.194, in the
//! device crate until 0.12.195), and the deploy check the one on the configured port
//! (`contracts/install-cli.md`, "Guards").
//!
//! A port alone does not say who a client reaches: another program may listen on the same number at
//! another of this machine's addresses. [`loopback_listener`] therefore tells who listens where a
//! connection to 127.0.0.1 arrives, as adb's clients connect; the adb gate and, once the adb server
//! is on a port of its own, the deploy check and the Runtime go by it. The gate looks for other
//! programs' adb servers among every process that listens at all ([`listening_ports`]).
//!
//! And which process holds the client's end of a connection within this machine, by the system's
//! table of connections: the adb gate tells by it who asks (`contracts/runtime-config.md`, "The adb
//! gate").

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddrV4};

/// The words of one row of the system's table: how many there are, and which hold the port and the
/// owner.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy)]
struct TableRow {
    words: usize,
    port: usize,
    owner: usize,
}

/// A row of IPv4: state, local address, local port, remote address, remote port, owner.
#[cfg_attr(not(windows), allow(dead_code))]
const IPV4_ROW: TableRow = TableRow {
    words: 6,
    port: 2,
    owner: 5,
};

/// A row of IPv6: local address (four words), its scope, local port, remote address (four words),
/// its scope, remote port, state, owner.
#[cfg_attr(not(windows), allow(dead_code))]
const IPV6_ROW: TableRow = TableRow {
    words: 14,
    port: 5,
    owner: 13,
};

/// Where a row of either table holds its local address: one word of IPv4, four of IPv6.
#[cfg_attr(not(windows), allow(dead_code))]
const IPV4_ADDRESS: usize = 1;
#[cfg_attr(not(windows), allow(dead_code))]
const IPV6_ADDRESS: usize = 0;

/// The port a word of the table holds, in network byte order in its low half.
#[cfg_attr(not(windows), allow(dead_code))]
fn table_port(word: u32) -> u16 {
    let [first, second, ..] = word.to_le_bytes();
    u16::from_be_bytes([first, second])
}

/// The owner of the first row of `table` whose local port is `port`. The table is the number of its
/// rows, then the rows; a port is in network byte order in the low half of its word.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner_of_port(table: &[u32], row: TableRow, port: u16) -> Option<u32> {
    let (count, rows) = table.split_first()?;
    rows.chunks_exact(row.words)
        .take(usize::try_from(*count).unwrap_or(usize::MAX))
        .find(|words| table_port(words[row.port]) == port)
        .map(|words| words[row.owner])
}

/// The owners of the rows of `table` whose local port is `port` and whose local address is
/// `address`, which stands in a row from the word `at` on.
#[cfg_attr(not(windows), allow(dead_code))]
fn owners_at(table: &[u32], row: TableRow, port: u16, at: usize, address: &[u32]) -> BTreeSet<u32> {
    let Some((count, rows)) = table.split_first() else {
        return BTreeSet::new();
    };
    rows.chunks_exact(row.words)
        .take(usize::try_from(*count).unwrap_or(usize::MAX))
        .filter(|words| table_port(words[row.port]) == port && words[at..].starts_with(address))
        .map(|words| words[row.owner])
        .collect()
}

/// Who listens where a connection to one port of 127.0.0.1 arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackListener {
    /// No process does.
    Nobody,
    /// The process of this id, and no other.
    Process(u32),
    /// More than one process shares the place, so nobody can say which one a client reaches.
    Several,
}

/// The listener `ipv4` and, where that names none, `ipv6` give for `port`: a socket bound to
/// 127.0.0.1 itself goes before one bound to every address, and one bound to another address of the
/// machine is none.
#[cfg_attr(not(windows), allow(dead_code))]
fn at_loopback(
    ipv4: &[u32],
    ipv6: impl FnOnce() -> Result<Vec<u32>, u32>,
    port: u16,
) -> Result<LoopbackListener, u32> {
    let told = |owners: &BTreeSet<u32>| match (owners.len(), owners.first()) {
        (1, Some(owner)) => Some(LoopbackListener::Process(*owner)),
        (0, _) => None,
        _ => Some(LoopbackListener::Several),
    };
    let loopback = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
    for address in [loopback, 0] {
        if let Some(listener) = told(&owners_at(ipv4, IPV4_ROW, port, IPV4_ADDRESS, &[address])) {
            return Ok(listener);
        }
    }
    let every_address = owners_at(&ipv6()?, IPV6_ROW, port, IPV6_ADDRESS, &[0; 4]);
    Ok(told(&every_address).unwrap_or(LoopbackListener::Nobody))
}

/// Since 0.12.196: who listens where a connection to 127.0.0.1:`port` arrives now; nobody on an
/// operating system other than Windows. The error is the system's number.
pub fn loopback_listener(port: u16) -> Result<LoopbackListener, u32> {
    #[cfg(windows)]
    {
        at_loopback(&os::listeners(os::IPV4)?, || os::listeners(os::IPV6), port)
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        Ok(LoopbackListener::Nobody)
    }
}

/// The owner of the row of `table`, the system's IPv4 connections, that goes from `client` to
/// `server`; `None` without such a row, and for one that no process holds any more.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner_of_connection(table: &[u32], client: SocketAddrV4, server: SocketAddrV4) -> Option<u32> {
    let address = |ip: &Ipv4Addr| u32::from_ne_bytes(ip.octets());
    let (count, rows) = table.split_first()?;
    rows.as_chunks::<{ IPV4_ROW.words }>()
        .0
        .iter()
        .take(usize::try_from(*count).unwrap_or(usize::MAX))
        .find(|words| {
            words[1] == address(client.ip())
                && table_port(words[2]) == client.port()
                && words[3] == address(server.ip())
                && table_port(words[4]) == server.port()
        })
        .map(|words| words[IPV4_ROW.owner])
        .filter(|owner| *owner != 0)
}

/// The id of the process that listens on `port` of this machine now, at whatever address, the first
/// the system names; `None` when none does, and on an operating system other than Windows. The error
/// is the system's number. Whom a client on this machine reaches is [`loopback_listener`]'s.
pub fn listening_process(port: u16) -> Result<Option<u32>, u32> {
    #[cfg(windows)]
    {
        Ok(
            match owner_of_port(&os::listeners(os::IPV4)?, IPV4_ROW, port) {
                Some(owner) => Some(owner),
                None => owner_of_port(&os::listeners(os::IPV6)?, IPV6_ROW, port),
            },
        )
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        Ok(None)
    }
}

/// Adds the owners of the rows of `table` to `listening`, each with the local ports of its rows.
#[cfg_attr(not(windows), allow(dead_code))]
fn add_ports(table: &[u32], row: TableRow, listening: &mut BTreeMap<u32, BTreeSet<u16>>) {
    let Some((count, rows)) = table.split_first() else {
        return;
    };
    for words in rows
        .chunks_exact(row.words)
        .take(usize::try_from(*count).unwrap_or(usize::MAX))
    {
        listening
            .entry(words[row.owner])
            .or_default()
            .insert(table_port(words[row.port]));
    }
}

/// Since 0.12.198: every process that listens on a TCP port of this machine now, with the ports it
/// listens on, at whatever address; none on an operating system other than Windows. The error is the
/// system's number.
pub fn listening_ports() -> Result<BTreeMap<u32, BTreeSet<u16>>, u32> {
    #[cfg(windows)]
    {
        let mut listening = BTreeMap::new();
        add_ports(&os::listeners(os::IPV4)?, IPV4_ROW, &mut listening);
        add_ports(&os::listeners(os::IPV6)?, IPV6_ROW, &mut listening);
        Ok(listening)
    }
    #[cfg(not(windows))]
    {
        Ok(BTreeMap::new())
    }
}

/// Since 0.12.195: the id of the process that holds the end `client` of the TCP connection from
/// `client` to `server`, both of this machine, now; `None` when none does, and on an operating
/// system other than Windows. The error is the system's number.
pub fn connection_owner(client: SocketAddrV4, server: SocketAddrV4) -> Result<Option<u32>, u32> {
    #[cfg(windows)]
    {
        Ok(owner_of_connection(&os::connections()?, client, server))
    }
    #[cfg(not(windows))]
    {
        let _ = (client, server);
        Ok(None)
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, TCP_TABLE_CLASS, TCP_TABLE_OWNER_PID_CONNECTIONS,
        TCP_TABLE_OWNER_PID_LISTENER,
    };

    /// `AF_INET` and `AF_INET6`.
    pub(super) const IPV4: u32 = 2;
    pub(super) const IPV6: u32 = 23;
    /// How many times the table is asked for when it grows between two calls.
    const READS: usize = 5;

    /// The table of the listening TCP sockets of `family` with their owners, in words.
    pub(super) fn listeners(family: u32) -> Result<Vec<u32>, u32> {
        rows(family, TCP_TABLE_OWNER_PID_LISTENER)
    }

    /// The table of the IPv4 TCP connections with their owners, in words; its rows are those of the
    /// listening sockets.
    pub(super) fn connections() -> Result<Vec<u32>, u32> {
        rows(IPV4, TCP_TABLE_OWNER_PID_CONNECTIONS)
    }

    fn rows(family: u32, class: TCP_TABLE_CLASS) -> Result<Vec<u32>, u32> {
        let mut table: Vec<u32> = Vec::new();
        for _ in 0..READS {
            let mut bytes = u32::try_from(table.len() * size_of::<u32>()).unwrap_or(u32::MAX);
            // SAFETY: a word-aligned, writable block of `bytes` bytes (none and no pointer at the
            // first call, which only tells the size) and a writable size.
            let answer = unsafe {
                GetExtendedTcpTable(
                    if table.is_empty() {
                        null_mut()
                    } else {
                        table.as_mut_ptr().cast::<c_void>()
                    },
                    &mut bytes,
                    0,
                    family,
                    class,
                    0,
                )
            };
            match answer {
                NO_ERROR => return Ok(table),
                ERROR_INSUFFICIENT_BUFFER => {
                    // With room for the rows that come between the two calls.
                    let words = (bytes as usize).div_ceil(size_of::<u32>()) + 256;
                    table = vec![0; words];
                }
                error => return Err(error),
            }
        }
        Err(ERROR_INSUFFICIENT_BUFFER)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        IPV4_ADDRESS, IPV4_ROW, IPV6_ADDRESS, IPV6_ROW, LoopbackListener, TableRow, add_ports,
        at_loopback, owner_of_port,
    };
    use std::collections::{BTreeMap, BTreeSet};
    use std::net::Ipv4Addr;

    /// `port` as the system's table writes it.
    fn table_port(port: u16) -> u32 {
        let [high, low] = port.to_be_bytes();
        u32::from_le_bytes([high, low, 0, 0])
    }

    fn table(row: TableRow, listeners: &[(u16, u32)]) -> Vec<u32> {
        let mut table = vec![u32::try_from(listeners.len()).expect("a small count")];
        for (port, owner) in listeners {
            let mut words = vec![0; row.words];
            words[row.port] = table_port(*port);
            words[row.owner] = *owner;
            table.extend(words);
        }
        // The room past the rows is not read as rows.
        table.extend(vec![0; row.words]);
        table
    }

    // The owner of the port's row, in both families; no row of the port is no listener, and the
    // unused room behind the table's rows is none of them.
    #[test]
    fn the_owner_of_a_ports_row_is_the_ports_listener() {
        for row in [IPV4_ROW, IPV6_ROW] {
            let listeners = table(row, &[(80, 4), (5037, 812), (5038, 9)]);
            assert_eq!(owner_of_port(&listeners, row, 5037), Some(812));
            assert_eq!(owner_of_port(&listeners, row, 5039), None);
            assert_eq!(owner_of_port(&listeners, row, 0), None);
        }
        assert_eq!(owner_of_port(&[], IPV4_ROW, 5037), None);
    }

    // Every owner with all the ports it listens on, those of both families together; the unused room
    // behind the table's rows is nobody's.
    #[test]
    fn every_process_that_listens_is_told_with_its_ports() {
        let mut listening = BTreeMap::new();
        let ipv4 = table(IPV4_ROW, &[(80, 4), (5037, 812), (5038, 812)]);
        add_ports(&ipv4, IPV4_ROW, &mut listening);
        add_ports(
            &table(IPV6_ROW, &[(5037, 812), (9, 5)]),
            IPV6_ROW,
            &mut listening,
        );
        add_ports(&[], IPV4_ROW, &mut listening);
        let expected = [
            (4, BTreeSet::from([80])),
            (5, BTreeSet::from([9])),
            (812, BTreeSet::from([5037, 5038])),
        ];
        assert_eq!(listening, BTreeMap::from(expected));
    }

    // The system names this test with each port it listens on.
    #[cfg(windows)]
    #[test]
    fn the_system_names_the_ports_this_test_listens_on() {
        let listeners = [(); 2]
            .map(|()| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port"));
        let listening = super::listening_ports().expect("the system's tables");
        let ports = &listening[&std::process::id()];
        for listener in &listeners {
            let port = listener.local_addr().expect("its address").port();
            assert!(ports.contains(&port), "{port}: {ports:?}");
        }
    }

    /// One listener of the port 5037, of the process `owner`, at an address of IPv4.
    fn ipv4_table(listeners: &[(Ipv4Addr, u32)]) -> Vec<u32> {
        let mut table = vec![u32::try_from(listeners.len()).expect("a small count")];
        for (address, owner) in listeners {
            let mut words = [0; IPV4_ROW.words];
            words[IPV4_ADDRESS] = u32::from_ne_bytes(address.octets());
            words[IPV4_ROW.port] = table_port(5037);
            words[IPV4_ROW.owner] = *owner;
            table.extend(words);
        }
        table
    }

    fn ipv6_table(address: [u32; 4], owner: u32) -> Vec<u32> {
        let mut words = [0; IPV6_ROW.words];
        words[IPV6_ADDRESS..][..4].copy_from_slice(&address);
        words[IPV6_ROW.port] = table_port(5037);
        words[IPV6_ROW.owner] = owner;
        [&[1][..], &words].concat()
    }

    // Who a client of 127.0.0.1 reaches: the socket bound to that very address, whatever listens on
    // the same port at another address and whichever row comes first; without one the socket bound to
    // every address, of IPv4 before IPv6; never one bound to another address alone. Two processes at
    // one place are told as that, and a table that cannot be read is an error.
    #[test]
    fn the_listener_of_the_loopback_address_is_told_from_others_of_its_port() {
        let elsewhere = Ipv4Addr::new(192, 168, 1, 5);
        let every = Ipv4Addr::UNSPECIFIED;
        let here = Ipv4Addr::LOCALHOST;
        let no_ipv6 = || Ok(vec![0]);
        for (listeners, expected) in [
            (
                &[(elsewhere, 1), (here, 2)][..],
                LoopbackListener::Process(2),
            ),
            (&[(every, 3), (here, 2)][..], LoopbackListener::Process(2)),
            (
                &[(elsewhere, 1), (every, 3)][..],
                LoopbackListener::Process(3),
            ),
            (&[(elsewhere, 1)][..], LoopbackListener::Nobody),
            (&[(here, 2), (here, 2)][..], LoopbackListener::Process(2)),
            (&[(here, 2), (here, 4)][..], LoopbackListener::Several),
            (&[][..], LoopbackListener::Nobody),
        ] {
            assert_eq!(
                at_loopback(&ipv4_table(listeners), no_ipv6, 5037),
                Ok(expected),
                "{listeners:?}"
            );
        }
        assert_eq!(
            at_loopback(&ipv4_table(&[(here, 2)]), no_ipv6, 5038),
            Ok(LoopbackListener::Nobody)
        );
        for (address, expected) in [
            ([0; 4], LoopbackListener::Process(9)),
            ([0, 0, 0, 1_u32.to_be()], LoopbackListener::Nobody),
        ] {
            assert_eq!(
                at_loopback(
                    &ipv4_table(&[(elsewhere, 1)]),
                    || Ok(ipv6_table(address, 9)),
                    5037
                ),
                Ok(expected)
            );
        }
        assert_eq!(at_loopback(&ipv4_table(&[]), || Err(5), 5037), Err(5));
    }
}
