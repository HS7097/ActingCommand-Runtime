// SPDX-License-Identifier: AGPL-3.0-only

//! Who is on the other end of a connection: the process that holds it, by the system's own table of
//! connections, and the program that process runs, by its file's path and SHA-256.
//!
//! The protected adb is told by its file alone: whoever started it, it is the protected one, and no
//! parent of the process is looked at. A program that cannot be told is never taken for one that
//! passes: its process ended, it cannot be opened, it is younger than the connection (so the id is
//! another's by now), or its file cannot be read.
//!
//! The adb server itself runs the protected adb too and does not pass: it connects to the gate only
//! for a device that has a way back to the gate's port, which would reach every other device by it.
//! It is told as the process that listens on the server's port; where nobody can say which that is,
//! who would pass is a stranger.
//!
//! An external step of the Runtime's and whatever it starts (since 0.12.198) must pass those checks
//! too, and even the protected adb in such a step is bound by its loan. The Runtime starts it in a job
//! with one of a few names (`actingcommand_contract::adb_lent::step_job_name`), which a gate in another
//! session sees too, and the system says whether a process is in such a job: none leaves it, and one whose
//! parent is gone is in it still.

use crate::loans::{self, Loan};
use crate::record::KEPT;
pub(crate) use actingcommand_adb_gate_link::is_adb;
use actingcommand_adb_gate_link::{AllowedProgram, Mode, Rules};
use actingcommand_host_metrics::LoopbackListener;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

/// The SHA-256 of a file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Digest(pub(crate) [u8; 32]);

impl Digest {
    /// The digest `text` writes in 64 hexadecimal digits.
    pub(crate) fn read(text: &str) -> Option<Self> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let mut digest = [0; 32];
        for (at, byte) in digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
        }
        Some(Self(digest))
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

/// A program the gate's start names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedProgram {
    pub(crate) path: PathBuf,
    pub(crate) digest: Digest,
}

impl NamedProgram {
    /// The program `allowed` names for the list; `None` where the gate could not tell one by it, or
    /// where it is an adb, of which the protected one alone passes.
    pub(crate) fn listed(allowed: &AllowedProgram) -> Option<Self> {
        let digest = Digest::read(&allowed.sha256)?;
        let path = Some(&allowed.program).filter(|path| path.is_absolute() && !is_adb(path))?;
        Some(Self {
            path: path.clone(),
            digest,
        })
    }

    fn allowed(&self) -> AllowedProgram {
        AllowedProgram {
            program: self.path.clone(),
            sha256: self.digest.to_string(),
        }
    }
}

/// The mutable rules change together. A request takes a snapshot before any file or pipe I/O.
#[derive(Debug, Clone)]
pub(crate) struct Policy {
    pub(crate) mode: Mode,
    pub(crate) check_device_registration: bool,
    pub(crate) listed: Arc<[NamedProgram]>,
}

impl Policy {
    pub(crate) fn lists(&self, machine: &dyn Machine, program: &NamedProgram) -> bool {
        self.listed.iter().any(|named| {
            named.digest == program.digest
                && machine.resolved(&named.path).as_ref() == Some(&program.path)
        })
    }

    pub(crate) fn rules(&self) -> Rules {
        Rules {
            mode: self.mode,
            check_device_registration: self.check_device_registration,
            allow: self.listed.iter().map(NamedProgram::allowed).collect(),
        }
    }
}

/// The protected adb and the current rules for direct clients.
#[derive(Debug)]
pub(crate) struct Known {
    /// The one adb.
    pub(crate) protected: NamedProgram,
    policy: Mutex<Policy>,
}

impl Known {
    pub(crate) fn new(protected: NamedProgram, listed: Vec<NamedProgram>) -> Self {
        Self {
            protected,
            policy: Mutex::new(Policy {
                mode: Mode::default(),
                check_device_registration: true,
                listed: listed.into(),
            }),
        }
    }

    pub(crate) fn policy(&self) -> MutexGuard<'_, Policy> {
        self.policy.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One connection to the gate, by which the system's table tells who holds its other end.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Connection {
    pub(crate) client: SocketAddrV4,
    pub(crate) gate: SocketAddrV4,
    /// When the gate took it, in the system's 100 ns units since 1601 ([`now`]).
    pub(crate) accepted_at: u64,
}

/// A running process: the file it runs, as the system says it, and its creation time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunningProcess {
    pub(crate) image: PathBuf,
    pub(crate) created_at: u64,
}

/// The processes that listen, by their ids, each with the ports it listens on.
pub(crate) type Ports = BTreeMap<u32, BTreeSet<u16>>;

/// What the gate asks the system; the program's is [`SystemMachine`] and a test passes its own.
/// None of it says who started a process, but that an external step did ([`Self::step_job`]).
pub(crate) trait Machine: Send + Sync {
    /// The id of the process that holds the client's end of `connection` now. The error is the
    /// system's number.
    fn owner(&self, connection: &Connection) -> Result<Option<u32>, u32>;
    /// The process `id`; `None` when it does not run or cannot be opened.
    fn process(&self, id: u32) -> Option<RunningProcess>;
    /// Who listens where a connection to `port` of 127.0.0.1 arrives now. The error is the system's
    /// number.
    fn listener(&self, port: u16) -> Result<LoopbackListener, u32>;
    /// The number of the external step's job the process `id` is in; `None` for a process of none. The
    /// error is the system's number, where it does not say of each such job there is.
    fn step_job(&self, id: u32) -> Result<Option<u32>, u32>;
    /// Whether the system shows the gate the external step's job `job`; else the system's number.
    fn sees_step_job(&self, job: u32) -> Result<(), u32>;
    /// adb's list of port forwards, asked of the server on `server_port` now; `None` when it does not
    /// come.
    fn forwards(&self, server_port: u16) -> Option<Vec<u8>>;
    /// Its list of devices (`<serial>\t<state>` a row), asked and answered likewise.
    fn devices(&self, server_port: u16) -> Option<Vec<u8>>;
    /// Every process that listens on a TCP port now, at whatever address. The error is the system's
    /// number.
    fn listening(&self) -> Result<Ports, u32>;
    /// The processes whose program goes by adb's own name, those that cannot be opened too; `None` when
    /// the system does not say.
    fn named_as_adb(&self) -> Option<BTreeSet<u32>>;
    /// The command line the process `id` was started with; `None` when it does not run, cannot be opened
    /// or its command line cannot be read.
    fn command_line(&self, id: u32) -> Option<String>;
    /// The one spelling of the file at `path`, with every link followed; `None` when it is not there
    /// or cannot be reached.
    fn resolved(&self, path: &Path) -> Option<PathBuf>;
    /// The SHA-256 of the file at `path`; `None` when it cannot be read.
    fn digest(&self, path: &Path) -> Option<Digest>;
    /// The SHA-256 the installation of this software at `root` lists for its adb; `None` where there is
    /// no installation, and where its manifest cannot be read or lists none.
    fn listed_adb(&self, root: &Path) -> Option<Digest>;
    /// Ends the process `id`, but only where `still` holds once the process is held, so that its id is
    /// no other's until it ended: `still` looks at everything it is ended for once more.
    fn end(&self, id: u32, still: &dyn Fn() -> bool) -> Result<(), NotEnded>;
}

/// Why a process was not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotEnded {
    /// It does not run any more and ended by itself; nothing was done.
    Gone,
    /// Something it was to be ended for does not hold any more; nothing was done.
    Changed,
    /// The system refused, or the process did not end in time; the system's number.
    Refused(u32),
}

/// The program on the other end, as far as it was told: its file as the system names it, and the
/// SHA-256 of that file.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Program {
    pub(crate) path: Option<PathBuf>,
    pub(crate) digest: Option<Digest>,
}

/// Why the program on the other end could not be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Untold {
    /// The system's table could not be read; the system's number.
    Table(u32),
    /// No process holds the other end, or another one than a moment ago.
    Ended,
    /// The process does not run any more, or may not be opened.
    Unopened,
    /// The process is younger than the connection: its id was another's before.
    Younger,
    /// Its file could not be found or read.
    File,
    /// It may be the adb server itself: the system's table of listening sockets could not be read;
    /// the system's number.
    Listeners(u32),
    /// It may be the adb server itself: no process listens on the server's port.
    NoServer,
    /// It may be the adb server itself: more than one process listens on the server's port.
    SeveralServers,
    /// It may be a program of an external step: the system did not say whether it is in the job of one;
    /// the system's number.
    StepJobs(u32),
}

impl fmt::Display for Untold {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table(error) => write!(
                formatter,
                "the system's table of connections could not be read, os error {error}"
            ),
            Self::Ended => formatter.write_str("no process holds the connection any more"),
            Self::Unopened => formatter.write_str("its process ended or cannot be opened"),
            Self::Younger => formatter.write_str("its process is younger than the connection"),
            Self::File => formatter.write_str("its file cannot be read"),
            Self::Listeners(error) => write!(
                formatter,
                "the system's table of listening sockets, by which the adb server itself is told, \
                 could not be read, os error {error}"
            ),
            Self::NoServer => formatter.write_str(
                "no process listens on the adb server's port, by which the adb server itself is told",
            ),
            Self::SeveralServers => formatter.write_str(
                "more than one process listens on the adb server's port, by which the adb server \
                 itself is told",
            ),
            Self::StepJobs(error) => write!(
                formatter,
                "the system did not say whether an external step started it, os error {error}"
            ),
        }
    }
}

/// What is wrong with the file at the protected adb's place, so that nobody passes as it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unusable {
    /// It is not there, or cannot be read.
    Missing,
    /// It is there with another SHA-256 than the expected one.
    OtherBytes,
}

/// What the program on the other end is to the gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It is the protected adb: that file, with the expected bytes.
    Protected,
    /// A direct client's actual file at acceptance. Its permission is checked anew for each request.
    Direct(NamedProgram),
    /// It is an adb at another place, while the protected one is there to be used.
    OtherAdb,
    /// It is an adb, at the protected place or at another, while nobody passes as the protected one.
    NoProtectedAdb(Unusable),
    /// It is the adb server itself: its process listens on the server's port.
    TheServer,
    /// It is a program of the external step whose job has this number.
    OfAStep(u32),
    Untold(Untold),
}

#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pub(crate) program: Program,
    pub(crate) standing: Standing,
    /// What the step lends whose program it is ([`Standing::OfAStep`]); gone where nobody says what, once
    /// the step is over, and for every other program.
    pub(crate) loan: Weak<Loan>,
}

/// Tells who is on the other end of `connection`, the adb server listening on `server_port`. What a step
/// lends is the gate's to add.
pub(crate) fn tell(
    machine: &dyn Machine,
    known: &Known,
    server_port: u16,
    connection: &Connection,
) -> Peer {
    let behind = match process_behind(machine, server_port, connection) {
        Ok(behind) => behind,
        Err(untold) => {
            return Peer {
                program: Program::default(),
                standing: Standing::Untold(untold),
                loan: Weak::new(),
            };
        }
    };
    let file = machine.resolved(&behind.image);
    let digest = file.as_deref().and_then(|file| machine.digest(file));
    let by_file = match (file, digest) {
        (Some(file), Some(digest)) => standing(machine, known, file, digest),
        _ => Standing::Untold(Untold::File),
    };
    let standing = match (by_file, behind.is_the_server, behind.step_job) {
        (_, Ok(true), _) => Standing::TheServer,
        (denied @ (Standing::OtherAdb | Standing::NoProtectedAdb(_) | Standing::Untold(_)), ..) => {
            denied
        }
        (_, Err(untold), _) | (_, _, Err(untold)) => Standing::Untold(untold),
        (_, _, Ok(Some(job))) => Standing::OfAStep(job),
        (program, _, _) => program,
    };
    Peer {
        program: Program {
            path: Some(behind.image),
            digest,
        },
        standing,
        loan: Weak::new(),
    }
}

/// The process on the other end: the file it runs, whether it is the one that listens on the adb
/// server's port, and in which external step's job it is, or why nobody can say either.
struct Behind {
    image: PathBuf,
    is_the_server: Result<bool, Untold>,
    step_job: Result<Option<u32>, Untold>,
}

/// The process on the other end. It is read between two looks at the table: while the same id holds
/// this very connection at both, that process ran all the while and the id was no other's.
fn process_behind(
    machine: &dyn Machine,
    server_port: u16,
    connection: &Connection,
) -> Result<Behind, Untold> {
    let owner = || match machine.owner(connection) {
        Ok(owner) => owner.ok_or(Untold::Ended),
        Err(error) => Err(Untold::Table(error)),
    };
    let id = owner()?;
    let process = machine.process(id).ok_or(Untold::Unopened)?;
    if process.created_at > connection.accepted_at {
        return Err(Untold::Younger);
    }
    let is_the_server = match machine.listener(server_port) {
        Ok(LoopbackListener::Process(listener)) => Ok(listener == id),
        Ok(LoopbackListener::Nobody) => Err(Untold::NoServer),
        Ok(LoopbackListener::Several) => Err(Untold::SeveralServers),
        Err(error) => Err(Untold::Listeners(error)),
    };
    let step_job = machine.step_job(id).map_err(Untold::StepJobs);
    if owner()? != id {
        return Err(Untold::Ended);
    }
    Ok(Behind {
        image: process.image,
        is_the_server,
        step_job,
    })
}

fn standing(machine: &dyn Machine, known: &Known, file: PathBuf, digest: Digest) -> Standing {
    let protected = machine.resolved(&known.protected.path).as_ref() == Some(&file);
    if protected && digest == known.protected.digest {
        Standing::Protected
    } else if is_adb(&file) || digest == known.protected.digest || protected {
        unusable(machine, &known.protected).map_or(Standing::OtherAdb, Standing::NoProtectedAdb)
    } else {
        Standing::Direct(NamedProgram { path: file, digest })
    }
}

/// What is wrong with the file at the place of `protected`, the protected adb; `None` when it is
/// there with the bytes it is expected to have.
pub(crate) fn unusable(machine: &dyn Machine, protected: &NamedProgram) -> Option<Unusable> {
    let digest = machine
        .resolved(&protected.path)
        .and_then(|file| machine.digest(&file));
    match digest {
        None => Some(Unusable::Missing),
        Some(digest) => (digest != protected.digest).then_some(Unusable::OtherBytes),
    }
}

/// How long a process that is ended has to be gone, in milliseconds.
const ENDING_MS: u32 = 5_000;

/// Now, in the system's 100 ns units since 1601, as the creation times of processes are; 0 for a
/// clock before 1970, which makes every process younger.
pub(crate) fn now() -> u64 {
    /// 1970-01-01T00:00:00Z in those units.
    const UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_nanos() / 100)
                .unwrap_or(u64::MAX)
                .saturating_add(UNIX_EPOCH_100NS)
        })
}

/// What a file was when its digest was taken: which file of which volume, how long, and when it was
/// made, written and changed in any way. While all of it is the same the bytes are too. Its length and
/// the time it was written alone do not tell: a file that is put in another's place may bring that
/// time along, and one made under a name that was free for a moment is given the creation time of the
/// file before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Written {
    volume: u32,
    file: u64,
    length: u64,
    created: i64,
    written: i64,
    changed: i64,
}

impl Written {
    fn read(file: &File) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
            GetFileInformationByHandleEx,
        };
        let mut which = BY_HANDLE_FILE_INFORMATION::default();
        let mut times = FILE_BASIC_INFO::default();
        // SAFETY: a live handle and a writable structure.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut which) != 0 }
            // SAFETY: as above, with the size of the structure the class writes.
            && unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileBasicInfo,
                    (&raw mut times).cast(),
                    size_of::<FILE_BASIC_INFO>() as u32,
                ) != 0
            };
        if !read {
            return Err(io::Error::last_os_error());
        }
        let whole = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
        Ok(Self {
            volume: which.dwVolumeSerialNumber,
            file: whole(which.nFileIndexHigh, which.nFileIndexLow),
            length: whole(which.nFileSizeHigh, which.nFileSizeLow),
            created: times.CreationTime,
            written: times.LastWriteTime,
            changed: times.ChangeTime,
        })
    }
}

/// This machine. It keeps the digest of each file it read, since every single command of an adb
/// is a process and a connection of its own.
#[derive(Default)]
pub(crate) struct SystemMachine {
    digests: Mutex<BTreeMap<PathBuf, (Written, Digest)>>,
}

impl SystemMachine {
    fn read_digest(&self, path: &Path) -> io::Result<Digest> {
        let mut file = File::open(path)?;
        let written = Written::read(&file)?;
        let known = self
            .digests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
            .copied();
        if let Some((then, digest)) = known
            && then == written
        {
            return Ok(digest);
        }
        let mut hasher = Sha256::new();
        io::copy(&mut file, &mut hasher)?;
        let digest = Digest(hasher.finalize().into());
        let mut digests = self.digests.lock().unwrap_or_else(PoisonError::into_inner);
        // A full one starts anew: a file that was in it is only read again.
        if digests.len() >= KEPT {
            digests.clear();
        }
        digests.insert(path.to_owned(), (written, digest));
        Ok(digest)
    }
}

impl Machine for SystemMachine {
    fn owner(&self, connection: &Connection) -> Result<Option<u32>, u32> {
        actingcommand_host_metrics::connection_owner(connection.client, connection.gate)
    }

    fn process(&self, id: u32) -> Option<RunningProcess> {
        actingcommand_host_metrics::process_image(id).map(|process| RunningProcess {
            image: PathBuf::from(process.path),
            created_at: process.created_at_windows_100ns,
        })
    }

    fn listener(&self, port: u16) -> Result<LoopbackListener, u32> {
        actingcommand_host_metrics::loopback_listener(port)
    }

    fn step_job(&self, id: u32) -> Result<Option<u32>, u32> {
        actingcommand_host_metrics::step_job(id)
    }

    fn sees_step_job(&self, job: u32) -> Result<(), u32> {
        actingcommand_host_metrics::sees_step_job(job)
    }

    // Why it did not come is told by what becomes of the request it was asked for.
    fn forwards(&self, server_port: u16) -> Option<Vec<u8>> {
        loans::list(server_port, loans::FORWARDS).ok().flatten()
    }

    fn devices(&self, server_port: u16) -> Option<Vec<u8>> {
        loans::list(server_port, loans::DEVICES).ok().flatten()
    }

    fn listening(&self) -> Result<Ports, u32> {
        actingcommand_host_metrics::listening_ports()
    }

    // A list that cannot be taken is the caller's to tell.
    fn named_as_adb(&self) -> Option<BTreeSet<u32>> {
        let named = actingcommand_host_metrics::processes_named("adb.exe").ok()?;
        Some(named.into_iter().map(|process| process.pid).collect())
    }

    fn command_line(&self, id: u32) -> Option<String> {
        actingcommand_host_metrics::process_command_line(id)
    }

    // Both failures are the caller's to tell: the program is then one that could not be told.
    fn resolved(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn digest(&self, path: &Path) -> Option<Digest> {
        self.read_digest(path).ok()
    }

    fn listed_adb(&self, root: &Path) -> Option<Digest> {
        actingcommand_adb_gate_link::listed_adb(root)
            .as_deref()
            .and_then(Digest::read)
    }

    fn end(&self, id: u32, still: &dyn Fn() -> bool) -> Result<(), NotEnded> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::{
            ERROR_INVALID_PARAMETER, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
            TerminateProcess, WaitForSingleObject,
        };
        // SAFETY: reads this thread's last error, right after the call that failed.
        let refused = || NotEnded::Refused(unsafe { GetLastError() });
        // SAFETY: takes no pointers.
        let handle = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                id,
            )
        };
        if handle.is_null() {
            return Err(match refused() {
                // As the system says it of an id no process has.
                NotEnded::Refused(ERROR_INVALID_PARAMETER) => NotEnded::Gone,
                refused => refused,
            });
        }
        // SAFETY: the handle was just opened, is valid and has no other owner.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // While the handle is open the id is no other process's, so what is looked at from here on is
        // what is ended.
        if !still() {
            return Err(NotEnded::Changed);
        }
        // SAFETY: a live handle opened for it.
        if unsafe { TerminateProcess(handle.as_raw_handle(), 1) } == 0 {
            let refused = refused();
            // The system refuses it of one that has ended too.
            // SAFETY: a live handle opened for it, and no wait.
            let ended = unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } == WAIT_OBJECT_0;
            return Err(if ended { NotEnded::Gone } else { refused });
        }
        // SAFETY: a live handle opened for it; the wait has an end.
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), ENDING_MS) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(NotEnded::Refused(WAIT_TIMEOUT)),
            _ => Err(refused()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Machine, NotEnded, SystemMachine};
    use std::fs::{self, File};

    // A process that ended by itself before it could be held is told apart from one the system does not
    // let go, and nothing is looked at once more for it. The id is one the system gives no process.
    #[test]
    fn a_process_that_is_gone_is_not_one_that_cannot_be_ended() {
        let never = || -> bool { panic!("there is nothing to look at") };
        assert_eq!(
            SystemMachine::default().end(u32::MAX - 3, &never),
            Err(NotEnded::Gone)
        );
    }

    // The digest a file was kept with is not another file's: one put in its place, as an update puts
    // it there, is read anew though it has the same length and the same times, which the system itself
    // hands from one to the other.
    #[test]
    fn a_file_put_in_place_of_another_is_read_anew() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = folder.path().join("adb.exe");
        let machine = SystemMachine::default();
        let read = || machine.read_digest(&place).expect("a digest");
        fs::write(&place, b"the first").expect("the first file");
        let written = fs::metadata(&place)
            .and_then(|metadata| metadata.modified())
            .expect("its time");
        let first = read();
        assert_eq!(read(), first);

        let staged = folder.path().join("staged");
        fs::write(&staged, b"the other").expect("another of its length");
        File::options()
            .write(true)
            .open(&staged)
            .and_then(|file| file.set_modified(written))
            .expect("the same time");
        fs::rename(&place, folder.path().join("aside")).expect("the first put aside");
        fs::rename(&staged, &place).expect("the other in its place");
        assert_ne!(read(), first);
        assert_eq!(
            fs::metadata(&place)
                .and_then(|metadata| metadata.modified())
                .expect("its time"),
            written
        );
    }
}
