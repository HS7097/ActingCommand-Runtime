// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): which process
//! the machine's adb server is, so that the host can tell after an external step that it is still
//! the one it was before.
//!
//! The server is the process that listens on its port ([`adb_server_port`]) on this machine: the
//! system's table of listening TCP sockets names the owner of each, IPv4 first, then IPv6. It is
//! told from a later process of the same id by its creation time, as the placement of the emulator
//! host tells processes apart. No adb command is run, nothing is started or ended and no socket is
//! opened.

use std::ffi::OsString;

/// The port of adb's server when nothing says otherwise.
const DEFAULT_ADB_SERVER_PORT: u16 = 5037;

/// The variable adb reads its server's port from.
const ADB_SERVER_PORT_VARIABLE: &str = "ANDROID_ADB_SERVER_PORT";

/// The process that is the adb server at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdbServerProcess {
    pub process_id: u32,
    /// When it was created, in the system's 100 ns units since 1601; `None` when it could not be
    /// opened to read it (another user's process).
    pub created: Option<u64>,
}

impl AdbServerProcess {
    /// Whether `later` is this same process: the same id and, where both creation times were read,
    /// the same creation time.
    pub fn is_same(&self, later: &Self) -> bool {
        self.process_id == later.process_id
            && match (self.created, later.created) {
                (Some(before), Some(after)) => before == after,
                _ => true,
            }
    }
}

/// The read of the adb server's process; the program's is [`SystemAdbServer`] and a test passes
/// its own.
pub trait AdbServerSystem {
    /// The process that listens on `port` now; `None` when none does. The error is the system's
    /// number.
    fn listening(&self, port: u16) -> Result<Option<AdbServerProcess>, u32>;
}

/// The port of the adb server this process's own adb commands use: adb's variable
/// `ANDROID_ADB_SERVER_PORT` of this process, which each of them inherits, else 5037.
pub fn adb_server_port() -> u16 {
    server_port(std::env::var_os(ADB_SERVER_PORT_VARIABLE))
}

fn server_port(written: Option<OsString>) -> u16 {
    written
        .as_deref()
        .and_then(|text| text.to_str())
        .and_then(|text| text.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_ADB_SERVER_PORT)
}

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

/// The owner of the first row of `table` whose local port is `port`. The table is the number of its
/// rows, then the rows; a port is in network byte order in the low half of its word.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner_of_port(table: &[u32], row: TableRow, port: u16) -> Option<u32> {
    let (count, rows) = table.split_first()?;
    rows.chunks_exact(row.words)
        .take(usize::try_from(*count).unwrap_or(usize::MAX))
        .find(|words| {
            let [first, second, ..] = words[row.port].to_le_bytes();
            u16::from_be_bytes([first, second]) == port
        })
        .map(|words| words[row.owner])
}

/// The system's own read: on Windows the table of listening TCP sockets; another platform runs no
/// external step and has no answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAdbServer;

impl AdbServerSystem for SystemAdbServer {
    #[cfg(windows)]
    fn listening(&self, port: u16) -> Result<Option<AdbServerProcess>, u32> {
        use crate::desktop::{DesktopSystem, SystemDesktop};
        let owner = match owner_of_port(&os::listeners(os::IPV4)?, IPV4_ROW, port) {
            Some(owner) => Some(owner),
            None => owner_of_port(&os::listeners(os::IPV6)?, IPV6_ROW, port),
        };
        Ok(owner.map(|process_id| AdbServerProcess {
            process_id,
            created: SystemDesktop.process_created(process_id),
        }))
    }

    #[cfg(not(windows))]
    fn listening(&self, _port: u16) -> Result<Option<AdbServerProcess>, u32> {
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
        GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER,
    };

    /// `AF_INET` and `AF_INET6`.
    pub(super) const IPV4: u32 = 2;
    pub(super) const IPV6: u32 = 23;
    /// How many times the table is asked for when it grows between two calls.
    const READS: usize = 5;

    /// The table of the listening TCP sockets of `family` with their owners, in words.
    pub(super) fn listeners(family: u32) -> Result<Vec<u32>, u32> {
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
                    TCP_TABLE_OWNER_PID_LISTENER,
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
        AdbServerProcess, IPV4_ROW, IPV6_ROW, OsString, TableRow, owner_of_port, server_port,
    };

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

    // The owner of the port's row, in both families; no row of the port is no server, and the
    // unused room behind the table's rows is none of them.
    #[test]
    fn the_server_is_the_owner_of_its_ports_listener() {
        for row in [IPV4_ROW, IPV6_ROW] {
            let listeners = table(row, &[(80, 4), (5037, 812), (5038, 9)]);
            assert_eq!(owner_of_port(&listeners, row, 5037), Some(812));
            assert_eq!(owner_of_port(&listeners, row, 5039), None);
            assert_eq!(owner_of_port(&listeners, row, 0), None);
        }
        assert_eq!(owner_of_port(&[], IPV4_ROW, 5037), None);
    }

    // The same id with another creation time is another process; one whose creation time was not
    // read both times is judged by its id.
    #[test]
    fn a_process_is_told_from_a_later_one_of_its_id_by_its_creation_time() {
        let server = |process_id, created| AdbServerProcess {
            process_id,
            created,
        };
        assert!(server(7, Some(1)).is_same(&server(7, Some(1))));
        assert!(!server(7, Some(1)).is_same(&server(7, Some(2))));
        assert!(!server(7, Some(1)).is_same(&server(8, Some(1))));
        assert!(server(7, None).is_same(&server(7, Some(2))));
    }

    #[test]
    fn the_port_is_adbs_variable_or_its_default() {
        assert_eq!(server_port(None), 5037);
        assert_eq!(server_port(Some(OsString::from("5038"))), 5038);
        for unread in ["", "0", "adb", "70000"] {
            assert_eq!(server_port(Some(OsString::from(unread))), 5037, "{unread}");
        }
    }

    // The system's table, on Windows: a socket this test listens on is this process's own, with
    // its creation time, and once it is closed it no longer is. No adb runs or is asked.
    #[cfg(windows)]
    #[test]
    fn the_system_names_the_owner_of_a_listener_of_this_test() {
        use super::{AdbServerSystem, SystemAdbServer};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a local listener");
        let port = listener.local_addr().expect("its address").port();
        let own = SystemAdbServer
            .listening(port)
            .expect("the system's table")
            .expect("this test listens");
        assert_eq!(own.process_id, std::process::id());
        assert!(own.created.is_some());
        drop(listener);
        let after = SystemAdbServer.listening(port).expect("the system's table");
        assert!(after.is_none_or(|other| other.process_id != std::process::id()));
    }
}
