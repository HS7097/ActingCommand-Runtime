// SPDX-License-Identifier: AGPL-3.0-only

//! Which directory the tool writes to: an isolated copy of a state root that a person marked as
//! one, and nothing else. It must never run on the state root a Runtime uses, so everything here
//! only looks, and whatever it cannot tell it refuses. A [`MarkedCopy`] is made by [`MarkedCopy::check`]
//! alone, and the ledger's writer is opened for nothing else.
//!
//! - **No installation**: no record of one in the state root, no `install` folder in it, and no
//!   installation root above it. It is looked for first, by names alone: what is said of a state
//!   root in use then does not hold the marker's text, ready to be written there.
//! - **The marker** ([`MARKER_FILE`]) is written by hand; the tool never writes it. Its second
//!   line names the directory itself, so the marker of a directory copied or moved elsewhere no
//!   longer holds. In a directory without one no file is opened.
//! - **Files of its own**: what the ledger's writer opens is no link and has no second name. A
//!   database hard-linked into the copy to save the space is the other directory's database too, and
//!   nothing else would tell that a Runtime uses it: the locks lie in other files.
//! - **No live owner**: the owner journal is not locked, and the process its last record names as
//!   the owner does not run. A process that cannot be told apart counts as running.
//!
//! What the tool writes beside the copy, its output directory, may lie in no state root either
//! ([`check_output_place`]).

use crate::error::Refusal;
use actingcommand_contract::OWNER_JOURNAL_LIMIT;
use actingcommand_host_metrics::{ProcessProbe, probe_process};
use actingcommand_ledger::owner_journal::RuntimeOwnerRecord;
use actingcommand_runtime_database::{DATABASE_FILE, INTEGRITY_KEY_FILE};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The marker's name in the state root.
pub const MARKER_FILE: &str = "LEDGER-STRESS-COPY.txt";
/// The marker's first line; its second is the state root's own path.
pub const MARKER_SENTENCE: &str = "This directory is an isolated copy of a Runtime state root. The ledger stress tool may write to it.";
/// The owner journal of a state root (`contracts/owner-journal.md`).
const OWNER_FILE: &str = "owner.lock";
/// The lock the ledger's writer holds, without which no ledger opens.
const LEDGER_FOLDER: &str = "ledger";
const WRITER_LOCK: &str = "writer.lock";
/// The record of the installation that claimed a state root, and what a hand-over keeps of an
/// older one beside it (`contracts/state-root-installation.md`).
const INSTALLATION_RECORD: &str = "installation.json";
/// An installation root's folder, and the file in it that makes a directory one.
const INSTALL_FOLDER: &str = "install";
const INSTALLER_STATE: &str = "state.json";
/// What makes a directory a state root or an installation, each enough by itself.
const STATE_ROOT_SIGNS: [&[&str]; 6] = [
    &[DATABASE_FILE],
    &[INTEGRITY_KEY_FILE],
    &[OWNER_FILE],
    &[LEDGER_FOLDER, WRITER_LOCK],
    &[INSTALLATION_RECORD],
    &[INSTALL_FOLDER, INSTALLER_STATE],
];
const MARKER_LIMIT: u64 = 16 * 1024;
/// A process created later than this after the recorded start has the owner's number by chance, as
/// the Runtime's own take-over judges it.
const PID_REUSE_TOLERANCE_MS: u64 = 2_000;

/// A state root that was found to be a marked copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedCopy {
    root: PathBuf,
}

impl MarkedCopy {
    /// Looks at `state_root` and writes nothing, whatever it finds.
    pub fn check(state_root: &Path) -> Result<Self, Refusal> {
        let metadata = match fs::symlink_metadata(state_root) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(Refusal::NotADirectory {
                    path: state_root.to_path_buf(),
                });
            }
            Err(error) => return Err(unreadable(state_root, error)),
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(Refusal::NotADirectory {
                path: state_root.to_path_buf(),
            });
        }
        let root = state_root
            .canonicalize()
            .map_err(|error| unreadable(state_root, error))?;
        check_installation(&root)?;
        check_marker(&root)?;
        // Before the owner journal, whose lock is tried: it may be another directory's file.
        check_files(&root)?;
        check_owner(&root.join(OWNER_FILE))?;
        Ok(Self { root })
    }

    /// The same look at the same directory again, once the ledger's lock is held.
    pub fn check_again(&self) -> Result<(), Refusal> {
        Self::check(&self.root).map(|_| ())
    }

    /// Its resolved path.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Refuses an output directory inside the copy or in any other state root.
    pub fn check_output(&self, output: &Path) -> Result<(), Refusal> {
        if resolved_part(output)?.starts_with(&self.root) {
            return Err(Refusal::OutputInside {
                path: output.to_path_buf(),
            });
        }
        check_output_place(output)
    }
}

/// Refuses an output directory that is, or lies in, a state root or an installation, a Runtime's own
/// or a copy. Both its path as written and the resolved one are followed up: a link may lead into a
/// state root, and a folder of one may be a link out of it.
pub fn check_output_place(output: &Path) -> Result<(), Refusal> {
    let written = absolute(output)?;
    let resolved = resolved_part(output)?;
    for directory in written.ancestors().chain(resolved.ancestors()) {
        for parts in STATE_ROOT_SIGNS {
            let sign = directory.join(parts.iter().collect::<PathBuf>());
            match fs::symlink_metadata(&sign) {
                Ok(_) => {
                    return Err(Refusal::OutputInStateRoot {
                        path: output.to_path_buf(),
                        sign,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(unreadable(&sign, error)),
            }
        }
    }
    Ok(())
}

/// `output` from the root of its volume on, its links as they are.
fn absolute(output: &Path) -> Result<PathBuf, Refusal> {
    std::path::absolute(output).map_err(|error| unreadable(output, error))
}

/// The part of `output` that exists, resolved: an output directory is made when a run begins.
fn resolved_part(output: &Path) -> Result<PathBuf, Refusal> {
    for part in absolute(output)?.ancestors() {
        match part.canonicalize() {
            Ok(resolved) => return Ok(resolved),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(unreadable(part, error)),
        }
    }
    Err(unreadable(output, io::ErrorKind::NotFound.into()))
}

/// `path` as a person writes it, without the verbatim prefix Windows gives a resolved path.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn unreadable(path: &Path, error: io::Error) -> Refusal {
    Refusal::Unreadable {
        path: path.to_path_buf(),
        error,
    }
}

/// Every file the ledger's writer opens is there, where a state root always has it, and is this
/// directory's alone: no link, behind no link, and without a second name.
fn check_files(root: &Path) -> Result<(), Refusal> {
    let beside_database = |suffix: &str| root.join(format!("{DATABASE_FILE}{suffix}"));
    let files = [
        (root.join(DATABASE_FILE), true),
        (root.join(INTEGRITY_KEY_FILE), true),
        (root.join(LEDGER_FOLDER).join(WRITER_LOCK), true),
        (beside_database("-wal"), false),
        (beside_database("-shm"), false),
        (beside_database("-journal"), false),
        (root.join(WRITER_LOCK), false),
        (root.join(OWNER_FILE), false),
    ];
    for (path, always_there) in files {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {}
            Ok(_) => return Err(Refusal::LinkedElsewhere { path }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if always_there {
                    return Err(Refusal::MaterialMissing { path });
                }
                continue;
            }
            Err(error) => return Err(unreadable(&path, error)),
        }
        // A folder of the copy that is a link leads to somebody else's file.
        let resolved = path
            .canonicalize()
            .map_err(|error| unreadable(&path, error))?;
        if !resolved.starts_with(root) {
            return Err(Refusal::LinkedElsewhere { path });
        }
        let names = names_of(&path).map_err(|error| unreadable(&path, error))?;
        if names != 1 {
            return Err(Refusal::HardLinked { path, names });
        }
    }
    Ok(())
}

/// How many names (hard links) the file at `path` has on its volume. It is opened for its
/// attributes alone, which works whoever else has it open or locked.
#[cfg(windows)]
fn names_of(path: &Path) -> io::Result<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let file = fs::OpenOptions::new().access_mode(0).open(path)?;
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle stays open for the whole call, and the call writes only the local
    // structure it is given, which outlives it.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(information.nNumberOfLinks))
}

#[cfg(not(windows))]
fn names_of(path: &Path) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::symlink_metadata(path)?.nlink())
}

fn same_path(written: &str, actual: &str) -> bool {
    let key = |path: &str| {
        let path = if cfg!(windows) {
            path.replace('/', "\\").to_lowercase()
        } else {
            path.to_owned()
        };
        path.trim_end_matches(['\\', '/']).to_owned()
    };
    key(written) == key(actual)
}

fn check_marker(root: &Path) -> Result<(), Refusal> {
    let path = root.join(MARKER_FILE);
    let expected = plain(root);
    let found = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(Refusal::MarkerMissing { expected });
        }
        Err(error) => return Err(unreadable(&path, error)),
    };
    if !found.is_file() || found.file_type().is_symlink() {
        return Err(Refusal::MarkerInvalid { expected });
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(MARKER_LIMIT).read_to_end(&mut bytes))
        .map_err(|error| unreadable(&path, error))?;
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Err(Refusal::MarkerInvalid { expected });
    };
    let lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    match lines.as_slice() {
        [sentence, named] if *sentence == MARKER_SENTENCE => {
            if same_path(named, &expected) {
                Ok(())
            } else {
                Err(Refusal::MarkerOfAnotherDirectory {
                    named: (*named).to_owned(),
                    expected,
                })
            }
        }
        _ => Err(Refusal::MarkerInvalid { expected }),
    }
}

fn check_installation(root: &Path) -> Result<(), Refusal> {
    for entry in fs::read_dir(root).map_err(|error| unreadable(root, error))? {
        let entry = entry.map_err(|error| unreadable(root, error))?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == INSTALL_FOLDER || name.starts_with(INSTALLATION_RECORD) {
            return Err(Refusal::Installation { path: entry.path() });
        }
    }
    for above in root.ancestors().skip(1) {
        let installer = above.join(INSTALL_FOLDER).join(INSTALLER_STATE);
        match installer.try_exists() {
            Ok(false) => {}
            Ok(true) => return Err(Refusal::Installation { path: installer }),
            Err(error) => return Err(unreadable(&installer, error)),
        }
    }
    Ok(())
}

/// The Runtime's own reader of this journal cuts an unfinished last line off, which is a write, so
/// the last whole line is read here.
fn check_owner(path: &Path) -> Result<(), Refusal> {
    let live = |pid| Refusal::OwnerLive {
        path: path.to_path_buf(),
        pid,
    };
    let unknown = || Refusal::OwnerUnreadable {
        path: path.to_path_buf(),
    };
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Err(unknown()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(unreadable(path, error)),
    }
    let file = File::open(path).map_err(|error| unreadable(path, error))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(live(None)),
        Err(TryLockError::Error(error)) => return Err(unreadable(path, error)),
    }
    let mut bytes = Vec::new();
    (&file)
        .take(OWNER_JOURNAL_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(path, error))?;
    drop(file);
    if bytes.is_empty() {
        return Ok(());
    }
    if bytes.len() as u64 > OWNER_JOURNAL_LIMIT {
        return Err(unknown());
    }
    let whole = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .ok_or_else(unknown)?;
    let last = bytes[..whole]
        .rsplit(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let owner = serde_json::from_slice::<RuntimeOwnerRecord>(last).map_err(|_| unknown())?;
    if !owner.active {
        return Ok(());
    }
    match probe_process(owner.pid) {
        ProcessProbe::NotRunning => Ok(()),
        ProcessProbe::Running { created_at_unix_ms }
            if created_at_unix_ms
                > owner
                    .started_at_unix_ms
                    .saturating_add(PID_REUSE_TOLERANCE_MS) =>
        {
            Ok(())
        }
        ProcessProbe::Running { .. } | ProcessProbe::Unknown(_) => Err(live(Some(owner.pid))),
    }
}
