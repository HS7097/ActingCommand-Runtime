// SPDX-License-Identifier: AGPL-3.0-only

//! One dedicated instance of the control pipe. The gate asks about one target at a time, by its digest,
//! whether it may be a port of this machine and the digest of its port alone; only the question number
//! comes back with the answer. Neither end reuses a failed line.

use super::{Line, Unanswered, os_number};
use crate::asked::DeviceQueries;
use crate::codes::AdbGateTrouble;
use crate::keep::untold;
use crate::start::installation_by_place;
use crate::words::{Answer, Ask, AskedDevice, DeviceOwnership, Trouble};
use actingcommand_contract::adb_child::ADB_GATE_FILE;
use actingcommand_host_metrics::process_image;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null;
use std::time::Instant;
use windows_sys::Win32::System::Pipes::{
    GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_NOWAIT, SetNamedPipeHandleState,
};

/// Even a question with a full-width number, all 64 bytes in three digits and `false`, 288 bytes, fits.
const FRAME: usize = 320;

/// A question as it is on the line: its number, and of the target ([`AskedDevice`]) its digest, whether it
/// may be a port of this machine and the digest of its port alone.
type Question = (u64, [u8; 32], bool, Option<[u8; 32]>);

enum Peer {
    Runtime,
    Gate,
}

fn silent() -> Trouble {
    untold(Unanswered::Silent)
}

fn refused() -> Trouble {
    Trouble::of(AdbGateTrouble::ChannelRefused)
        .with_os_error(os_number(&io::Error::last_os_error()))
}

/// Unlike a status check during replacement, both files must actually resolve.
fn same_file(one: &Path, other: &Path) -> bool {
    matches!((fs::canonicalize(one), fs::canonicalize(other)), (Ok(one), Ok(other)) if one == other)
}

impl Line {
    /// Authenticate this very pipe instance, not a claim in a message or an earlier connection.
    /// Writes on this line may fail but may never wait for the peer to drain its buffer.
    fn prepare(&self, peer: Peer, expected: &Path) -> Result<(), Trouble> {
        let pipe = self.pipe.as_raw_handle();
        let mut pid = 0;
        // SAFETY: the connected pipe is live and the output is writable.
        let found = unsafe {
            match peer {
                Peer::Runtime => GetNamedPipeClientProcessId(pipe, &mut pid),
                Peer::Gate => GetNamedPipeServerProcessId(pipe, &mut pid),
            }
        };
        if found == 0 {
            return Err(refused());
        }
        let image = process_image(pid).ok_or_else(silent)?;
        if !same_file(Path::new(&image.path), expected) {
            return Err(Trouble::of(AdbGateTrouble::OtherInstallation).with_process(pid));
        }
        // SAFETY: a live duplex byte pipe, one valid mode and no remote collection parameters.
        if unsafe { SetNamedPipeHandleState(pipe, &PIPE_NOWAIT, null(), null()) } == 0 {
            return Err(refused());
        }
        Ok(())
    }

    /// Prepare the gate's end, only for its own installation's Runtime.
    pub fn prepare_runtime(&self, protected_adb: &Path) -> Result<(), Trouble> {
        let root = installation_by_place(protected_adb).ok_or_else(silent)?;
        let gate = std::env::current_exe().map_err(|_| silent())?;
        if !self.read.is_empty() || !same_file(&gate, &root.join("tools").join(ADB_GATE_FILE)) {
            return Err(silent());
        }
        self.prepare(
            Peer::Runtime,
            &root.join("runtime").join("actingcommand-actingd.exe"),
        )
    }

    /// A timeout is idle only when not even part of a frame has arrived.
    fn frame<T: DeserializeOwned>(&mut self, until: Instant) -> Result<Option<T>, Trouble> {
        match self.line_up_to(Some(until), FRAME) {
            Ok(Some(text)) => serde_json::from_str(&text).map(Some).map_err(|_| silent()),
            Err(error) if error.kind() == ErrorKind::TimedOut && self.read.is_empty() => Ok(None),
            Ok(None) | Err(_) => Err(silent()),
        }
    }

    /// Tell only a verified gate that we can answer. An earlier gate cannot acknowledge this.
    pub(crate) fn device_queries(
        mut self,
        program: &Path,
        until: Instant,
    ) -> Result<Box<dyn DeviceQueries>, Trouble> {
        self.prepare(Peer::Gate, program)?;
        if Instant::now() >= until {
            return Err(silent());
        }
        self.say(&Ask::ServeDevices).map_err(|_| silent())?;
        if self.frame::<Answer>(until)? != Some(Answer::ServingDevices) || Instant::now() >= until {
            return Err(silent());
        }
        Ok(Box::new(Queries::Ready(self)))
    }

    /// Ask once. Any missing, late or out-of-turn answer ends the line.
    pub fn ask_device(
        mut self,
        number: u64,
        asked: AskedDevice,
        until: Instant,
    ) -> Option<(Self, DeviceOwnership)> {
        if Instant::now() >= until {
            return None;
        }
        let question: Question = (number, asked.token, asked.local_port, asked.same_port);
        self.say(&question).ok()?;
        let (answered, ownership) = self.frame::<(u64, DeviceOwnership)>(until).ok()??;
        (answered == number && Instant::now() < until && self.read.is_empty())
            .then_some((self, ownership))
    }
}

enum Queries {
    Ready(Line),
    Pending(Line, u64),
    Closed,
}

impl DeviceQueries for Queries {
    fn next(&mut self, until: Instant) -> Result<Option<AskedDevice>, Trouble> {
        let Self::Ready(mut line) = std::mem::replace(self, Self::Closed) else {
            return Err(silent());
        };
        let Some((number, token, local_port, same_port)) = line.frame::<Question>(until)? else {
            *self = Self::Ready(line);
            return Ok(None);
        };
        *self = Self::Pending(line, number);
        Ok(Some(AskedDevice {
            token,
            local_port,
            same_port,
        }))
    }

    fn answer(&mut self, ownership: DeviceOwnership) -> Result<(), Trouble> {
        let Self::Pending(mut line, number) = std::mem::replace(self, Self::Closed) else {
            return Err(silent());
        };
        line.say(&(number, ownership)).map_err(|_| silent())?;
        *self = Self::Ready(line);
        Ok(())
    }
}
