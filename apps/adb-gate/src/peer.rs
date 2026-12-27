// SPDX-License-Identifier: AGPL-3.0-only

//! Who is on the other end of a connection: the process that holds it, by the system's own table of
//! connections, and the program that process runs, by its file's path and SHA-256.
//!
//! The protected adb is told by its file alone: whoever started it, it is the protected one, and no
//! parent of the process is looked at. A program that cannot be told is never taken for one that
//! passes: its process ended, it cannot be opened, it is younger than the connection (so the id is
//! another's by now), or its file cannot be read.

use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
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

/// The programs that pass.
#[derive(Debug)]
pub(crate) struct Known {
    /// The one adb.
    pub(crate) protected: NamedProgram,
    /// The programs that speak to the adb server themselves and may.
    pub(crate) listed: Vec<NamedProgram>,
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
#[derive(Debug, Clone)]
pub(crate) struct RunningProcess {
    pub(crate) image: PathBuf,
    pub(crate) created_at: u64,
}

/// What the gate asks the system; the program's is [`SystemMachine`] and a test passes its own.
/// None of it says who started a process.
pub(crate) trait Machine: Send + Sync {
    /// The id of the process that holds the client's end of `connection` now. The error is the
    /// system's number.
    fn owner(&self, connection: &Connection) -> Result<Option<u32>, u32>;
    /// The process `id`; `None` when it does not run or cannot be opened.
    fn process(&self, id: u32) -> Option<RunningProcess>;
    /// The one spelling of the file at `path`, with every link followed; `None` when it is not there
    /// or cannot be reached.
    fn resolved(&self, path: &Path) -> Option<PathBuf>;
    /// The SHA-256 of the file at `path`; `None` when it cannot be read.
    fn digest(&self, path: &Path) -> Option<Digest>;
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
        }
    }
}

/// What the program on the other end is to the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It is the protected adb: that file, with the expected bytes.
    Protected,
    /// It is on the list of the programs that speak to the server themselves.
    Listed,
    /// It is an adb at another place, or the file at the protected place with other bytes.
    OtherAdb,
    /// It is neither an adb nor on the list.
    NotListed,
    Untold(Untold),
}

#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pub(crate) program: Program,
    pub(crate) standing: Standing,
}

/// Tells who is on the other end of `connection`.
pub(crate) fn tell(machine: &dyn Machine, known: &Known, connection: &Connection) -> Peer {
    let image = match image_behind(machine, connection) {
        Ok(image) => image,
        Err(untold) => {
            return Peer {
                program: Program::default(),
                standing: Standing::Untold(untold),
            };
        }
    };
    let file = machine.resolved(&image);
    let digest = file.as_deref().and_then(|file| machine.digest(file));
    let standing = match (file, digest) {
        (Some(file), Some(digest)) => standing(machine, known, &file, digest),
        _ => Standing::Untold(Untold::File),
    };
    Peer {
        program: Program {
            path: Some(image),
            digest,
        },
        standing,
    }
}

/// The file the process on the other end runs. The process is read between two looks at the table:
/// while the same id holds this very connection at both, that process ran all the while and the
/// id was no other's.
fn image_behind(machine: &dyn Machine, connection: &Connection) -> Result<PathBuf, Untold> {
    let owner = || match machine.owner(connection) {
        Ok(owner) => owner.ok_or(Untold::Ended),
        Err(error) => Err(Untold::Table(error)),
    };
    let id = owner()?;
    let process = machine.process(id).ok_or(Untold::Unopened)?;
    if process.created_at > connection.accepted_at {
        return Err(Untold::Younger);
    }
    if owner()? != id {
        return Err(Untold::Ended);
    }
    Ok(process.image)
}

fn standing(machine: &dyn Machine, known: &Known, file: &Path, digest: Digest) -> Standing {
    let is = |named: &NamedProgram| {
        named.digest == digest && machine.resolved(&named.path).as_deref() == Some(file)
    };
    if is(&known.protected) {
        Standing::Protected
    } else if is_adb(file)
        || digest == known.protected.digest
        || machine.resolved(&known.protected.path).as_deref() == Some(file)
    {
        Standing::OtherAdb
    } else if known.listed.iter().any(is) {
        Standing::Listed
    } else {
        Standing::NotListed
    }
}

/// Whether the file at `path` goes by adb's own name.
pub(crate) fn is_adb(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("adb"))
}

/// Whether the protected adb is there with the bytes it is expected to have.
pub(crate) fn is_there(machine: &dyn Machine, named: &NamedProgram) -> bool {
    machine
        .resolved(&named.path)
        .and_then(|file| machine.digest(&file))
        == Some(named.digest)
}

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

/// What a file was when its digest was taken; a file that is still that long and was not written
/// since has the same bytes.
type Written = (u64, SystemTime);

/// This machine. It keeps the digest of each file it read, since every single command of an adb
/// is a process and a connection of its own.
#[derive(Default)]
pub(crate) struct SystemMachine {
    digests: Mutex<BTreeMap<PathBuf, (Written, Digest)>>,
}

impl SystemMachine {
    fn read_digest(&self, path: &Path) -> io::Result<Digest> {
        let metadata = fs::metadata(path)?;
        let written = (metadata.len(), metadata.modified()?);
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
        io::copy(&mut File::open(path)?, &mut hasher)?;
        let digest = Digest(hasher.finalize().into());
        self.digests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_owned(), (written, digest));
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

    // Both failures are the caller's to tell: the program is then one that could not be told.
    fn resolved(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn digest(&self, path: &Path) -> Option<Digest> {
        self.read_digest(path).ok()
    }
}
