// SPDX-License-Identifier: AGPL-3.0-only

//! Which process listens on a TCP port of this machine: the system's table of listening sockets
//! names the owner of each, IPv4 first, then IPv6. No socket is opened and nothing is started or
//! ended. The Runtime and its adb guard tell the machine's adb server by it (since 0.12.194, in the
//! device crate until 0.12.195), and the deploy check the one on the configured port
//! (`contracts/install-cli.md`, "Guards").
//!
//! And which process holds the client's end of a connection within this machine, by the system's
//! table of connections: the adb gate tells by it who asks (`contracts/runtime-config.md`, "The adb
//! gate").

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

/// The id of the process that listens on `port` of this machine now; `None` when none does, and on
/// an operating system other than Windows. The error is the system's number.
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
    use super::{IPV4_ROW, IPV6_ROW, TableRow, owner_of_port};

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
}
