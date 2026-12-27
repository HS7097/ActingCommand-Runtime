// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): which process
//! the machine's adb server is, so that the host can tell after an external step that it is still
//! the one it was before.
//!
//! The server is the process that listens on its port ([`adb_server_port`]) on this machine
//! (`actingcommand_host_metrics::listening_process`). It is told from a later process of the same
//! id by its creation time, as the placement of the emulator host tells processes apart. No adb
//! command is run, nothing is started or ended and no socket is opened.
//!
//! Since 0.12.195 the port is the configuration's (`contracts/runtime-config.md`, "The `adb_gate`
//! section"), no more a variable of this process: the Runtime's start names it once
//! ([`use_adb_server_port`]), every adb child is given it in its own environment
//! (`actingcommand_contract::adb_child`), and the environment of this process, which the other
//! programs it starts may inherit, never holds it.

use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use std::sync::atomic::{AtomicU16, Ordering};

/// The port of the adb server this process's adb commands use.
static SERVER_PORT: AtomicU16 = AtomicU16::new(DEFAULT_ADB_SERVER_PORT);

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

/// The port of the adb server this process's own adb commands use: the one
/// [`use_adb_server_port`] named, adb's own default until then.
pub fn adb_server_port() -> u16 {
    SERVER_PORT.load(Ordering::Acquire)
}

/// Since 0.12.195: from now on every adb command of this process uses the adb server on `port`
/// (`adb_gate.server_port`). The Runtime's start calls it once, before anything of it runs adb, and
/// nothing else does.
pub fn use_adb_server_port(port: u16) {
    SERVER_PORT.store(port, Ordering::Release);
}

/// The system's own read: on Windows the table of listening TCP sockets; another platform runs no
/// external step and has no answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAdbServer;

impl AdbServerSystem for SystemAdbServer {
    /// On adb's own port the read is the one of before: the first process the system names for that
    /// number, since nothing changes there while the server was not moved. On a port of its own the
    /// server is the one process a connection to 127.0.0.1 reaches; two that share the place are none.
    fn listening(&self, port: u16) -> Result<Option<AdbServerProcess>, u32> {
        use crate::desktop::{DesktopSystem, SystemDesktop};
        use actingcommand_host_metrics::{LoopbackListener, listening_process, loopback_listener};
        let listener = if port == DEFAULT_ADB_SERVER_PORT {
            listening_process(port)?
        } else {
            match loopback_listener(port)? {
                LoopbackListener::Process(process_id) => Some(process_id),
                LoopbackListener::Nobody | LoopbackListener::Several => None,
            }
        };
        Ok(listener.map(|process_id| AdbServerProcess {
            process_id,
            created: SystemDesktop.process_created(process_id),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::AdbServerProcess;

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
