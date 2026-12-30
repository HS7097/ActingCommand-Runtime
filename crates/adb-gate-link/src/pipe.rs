// SPDX-License-Identifier: AGPL-3.0-only

//! The control channel: a named pipe of this machine, one for each port a gate stands on, that only the
//! current user can open (`owner`) and no other machine reaches. The gate holds the name for as long
//! as it runs, so the name tells whether one is there, and a second gate of the port cannot take it.

mod devices;

use crate::owner::CurrentUserOnly;
use crate::words::{Answer, Ask};
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};

/// How much either side may write before the other one reads.
const BUFFER: u32 = 64 * 1024;

/// The longest line that is read; the counts of a gate whose tables are full stay well below it.
const LONGEST: usize = 8 * 1024 * 1024;

/// How long a wait with an end rests between two looks.
const LOOK: Duration = Duration::from_millis(10);

fn name_of(port: u16) -> String {
    format!(r"\\.\pipe\actingcommand-adb-gate-{port}")
}

/// The gate's end of the channel: the name, and the instance the next client gets.
pub struct Channel {
    name: Vec<u16>,
    next: OwnedHandle,
}

impl Channel {
    /// Takes the channel of the gate on `port`. While another process holds it the system refuses it
    /// (`PermissionDenied`).
    pub fn take(port: u16) -> io::Result<Self> {
        let name = name_of(port).encode_utf16().chain([0]).collect::<Vec<_>>();
        let next = instance(&name, true)?;
        Ok(Self { name, next })
    }

    /// Waits for the next client.
    pub fn accept(&mut self) -> io::Result<Line> {
        let next = self.next.as_raw_handle();
        // SAFETY: a live handle of a pipe's server, made for waiting calls, and no overlapped structure.
        if unsafe { ConnectNamedPipe(next, null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            // A client that came before the call is one; any other failure is of a client that is gone
            // already, whose instance serves the next one.
            if os_number(&error) != Some(ERROR_PIPE_CONNECTED) {
                // SAFETY: as above.
                unsafe { DisconnectNamedPipe(next) };
                return Err(error);
            }
        }
        let following = instance(&self.name, false)?;
        let client = std::mem::replace(&mut self.next, following);
        Ok(Line::of(File::from(client)))
    }
}

/// One more instance of the pipe `name`; the `first` one is refused when there is any already.
fn instance(name: &[u16], first: bool) -> io::Result<OwnedHandle> {
    let mut owner = CurrentUserOnly::new()?;
    let attributes = owner.attributes();
    let first = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    // SAFETY: a NUL-terminated name and attributes whose descriptor `owner` keeps past the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just made, is valid and has no other owner.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn os_number(error: &io::Error) -> Option<u32> {
    error
        .raw_os_error()
        .and_then(|number| u32::try_from(number).ok())
}

/// Why a gate did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// No process holds the channel.
    Nobody,
    /// The system does not open it to this process; the system's number.
    Refused(u32),
    /// The channel is held and no answer came in time, or its holder went away.
    Silent,
    /// The answer is none this build knows.
    Garbled,
}

/// One end of an open channel: a line of text at a time, each way.
pub struct Line {
    pipe: File,
    /// What was read and handed out by no call yet.
    read: Vec<u8>,
}

impl Line {
    fn of(pipe: File) -> Self {
        Self {
            pipe,
            read: Vec::new(),
        }
    }

    /// Opens the channel of the gate on `port`. The gate may learn who opened it and act as nobody.
    pub fn open(port: u16, until: Instant) -> Result<Self, Unanswered> {
        loop {
            let opened = OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(name_of(port));
            let error = match opened {
                Ok(pipe) => return Ok(Self::of(pipe)),
                Err(error) => error,
            };
            match os_number(&error) {
                Some(ERROR_FILE_NOT_FOUND) => return Err(Unanswered::Nobody),
                // The gate makes the next client's instance once it has taken one.
                Some(ERROR_PIPE_BUSY) if Instant::now() < until => thread::sleep(LOOK),
                Some(ERROR_PIPE_BUSY) => return Err(Unanswered::Silent),
                number => return Err(Unanswered::Refused(number.unwrap_or_default())),
            }
        }
    }

    /// Writes `said` as one line.
    pub fn say(&mut self, said: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(said)?;
        line.push(b'\n');
        self.pipe.write_all(&line)
    }

    /// The next line of the other end, `None` once it is closed. Past `until` the wait is given up
    /// (`TimedOut`); without one it lasts until something comes.
    pub fn line(&mut self, until: Option<Instant>) -> io::Result<Option<String>> {
        self.line_up_to(until, LONGEST)
    }

    fn line_up_to(&mut self, until: Option<Instant>, limit: usize) -> io::Result<Option<String>> {
        loop {
            if let Some(end) = self.read.iter().position(|byte| *byte == b'\n') {
                if end > limit {
                    return Err(ErrorKind::InvalidData.into());
                }
                let line = self.read.drain(..=end).collect::<Vec<_>>();
                return Ok(Some(String::from_utf8_lossy(&line[..end]).into_owned()));
            }
            if self.read.len() > limit {
                return Err(ErrorKind::InvalidData.into());
            }
            if until.is_some_and(|until| !self.something_comes(until)) {
                return Err(ErrorKind::TimedOut.into());
            }
            let mut chunk = [0; 4096];
            let size = chunk.len().min(limit + 1 - self.read.len());
            match self.pipe.read(&mut chunk[..size]) {
                Ok(0) => return Ok(None),
                Ok(read) => self.read.extend_from_slice(&chunk[..read]),
                Err(error)
                    if error.kind() == ErrorKind::BrokenPipe
                        || os_number(&error) == Some(ERROR_PIPE_NOT_CONNECTED) =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Whether a read would not wait before `until`: there is something to read, or the other end is
    /// closed, which the read then says.
    fn something_comes(&self, until: Instant) -> bool {
        loop {
            let mut available = 0_u32;
            // SAFETY: a live handle, no buffer, and a writable count.
            let looked = unsafe {
                PeekNamedPipe(
                    self.pipe.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            };
            if looked == 0 || available > 0 {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(LOOK);
        }
    }

    /// Asks the gate and gives its answer.
    pub fn ask(&mut self, ask: Ask, until: Instant) -> Result<Answer, Unanswered> {
        self.say(&ask).map_err(|_| Unanswered::Silent)?;
        match self.line(Some(until)) {
            Ok(Some(line)) => serde_json::from_str(&line).map_err(|_| Unanswered::Garbled),
            Ok(None) | Err(_) => Err(Unanswered::Silent),
        }
    }

    /// Waits until the other end is closed, at most until `until` where there is one; whether it is.
    pub fn ends(&mut self, until: Option<Instant>) -> bool {
        loop {
            match self.line(until) {
                Ok(Some(_)) => {}
                Ok(None) => return true,
                Err(error) => return error.kind() != ErrorKind::TimedOut,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Channel, Line, Unanswered};
    use crate::owner::CurrentUser;
    use crate::words::{Answer, Ask};
    use actingcommand_runtime_config::adb_gate::{AllowedProgram, Mode, Rules};
    use std::io::ErrorKind;
    use std::net::TcpListener;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;
    use std::thread;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
        GetKernelObjectSecurity, GetSecurityDescriptorDacl,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;

    /// A bound for what has to come at once; nothing here waits for its end.
    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    /// A port no gate of this machine stands on: one this test holds.
    fn port() -> (TcpListener, u16) {
        let held = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = held.local_addr().expect("its address").port();
        (held, port)
    }

    // The channel is one line each way, one gate at a time: a second one of the port cannot take it
    // while the first has it, a client is answered, and once the gate is gone its client sees the end
    // and nobody holds the channel.
    #[test]
    fn a_channel_has_one_gate_and_answers_line_by_line() {
        let ask = || Ask::JudgeBy {
            rules: Rules {
                mode: Mode::Observe,
                check_device_registration: false,
                allow: vec![AllowedProgram {
                    program: "C:/apps/speaker.exe".into(),
                    sha256: "ab".repeat(32),
                }],
            },
        };
        let (_held, port) = port();
        assert_eq!(Line::open(port, soon()).err(), Some(Unanswered::Nobody));
        let mut channel = Channel::take(port).expect("the channel");
        assert_eq!(
            Channel::take(port).err().map(|error| error.kind()),
            Some(ErrorKind::PermissionDenied)
        );
        let gate = thread::spawn(move || {
            let mut line = channel.accept().expect("a client");
            let asked = line.line(None).expect("a line").expect("an ask");
            assert_eq!(serde_json::from_str::<Ask>(&asked).expect("an ask"), ask());
            line.say(&Answer::Busy).expect("the client takes it");
            assert_eq!(line.line(Some(soon())).expect("text").as_deref(), Some("?"));
            line.say(&"no answer").expect("the client takes it");
        });
        let mut line = Line::open(port, soon()).expect("the gate's channel");
        assert_eq!(line.ask(ask(), soon()), Ok(Answer::Busy));
        assert_eq!(
            line.line(Some(Instant::now()))
                .err()
                .map(|error| error.kind()),
            Some(ErrorKind::TimedOut)
        );
        std::io::Write::write_all(&mut line.pipe, b"?\n").expect("the gate takes it");
        assert_eq!(
            line.line(Some(soon())).expect("a line").as_deref(),
            Some("\"no answer\"")
        );
        assert!(line.ends(Some(soon())));
        gate.join().expect("the gate");
        assert_eq!(Line::open(port, soon()).err(), Some(Unanswered::Nobody));
    }

    // The channel's access list, as the system keeps it, has one entry, which allows the current user;
    // whoever is not that user is allowed nothing.
    #[test]
    fn the_channel_opens_to_the_current_user_alone() {
        let (_held, port) = port();
        let channel = Channel::take(port).expect("the channel");
        let line = Line::open(port, soon()).expect("the current user opens it");
        for handle in [channel.next.as_raw_handle(), line.pipe.as_raw_handle()] {
            let mut descriptor = vec![0_u64; 512];
            let mut needed = 0_u32;
            // SAFETY: a live handle and a writable, aligned block of the size given.
            let read = unsafe {
                GetKernelObjectSecurity(
                    handle,
                    DACL_SECURITY_INFORMATION,
                    descriptor.as_mut_ptr().cast(),
                    4096,
                    &mut needed,
                )
            };
            assert_ne!(read, 0, "{}", std::io::Error::last_os_error());
            let (mut present, mut defaulted) = (0, 0);
            let mut list: *mut ACL = null_mut();
            // SAFETY: the descriptor the system wrote above and writable outputs.
            let found = unsafe {
                GetSecurityDescriptorDacl(
                    descriptor.as_mut_ptr().cast(),
                    &mut present,
                    &mut list,
                    &mut defaulted,
                )
            };
            assert!(found != 0 && present != 0 && !list.is_null());
            // SAFETY: the list lies in the descriptor, which lives on.
            assert_eq!(unsafe { (*list).AceCount }, 1);
            let mut entry = null_mut();
            // SAFETY: a list with one entry and a writable output.
            assert_ne!(unsafe { GetAce(list, 0, &mut entry) }, 0);
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            // SAFETY: the entry lies in the list. ACCESS_ALLOWED_ACE_TYPE is 0.
            assert_eq!(unsafe { (*entry).Header.AceType }, 0);
            // SAFETY: as above.
            assert_eq!(unsafe { (*entry).Mask }, FILE_ALL_ACCESS);
            let user = CurrentUser::read().expect("the current user");
            // SAFETY: the entry's SID begins at its last member; the user's lives as long as `user`.
            let same = unsafe {
                EqualSid(
                    (&raw mut (*entry).SidStart).cast::<core::ffi::c_void>(),
                    user.sid(),
                )
            };
            assert_ne!(same, 0, "the one entry is the current user's");
        }
    }
}
