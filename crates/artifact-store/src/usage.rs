// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{StoreCode, StoreLocation};
use crate::kept::{self, KEPT_DIRECTORY};
use crate::{ArtifactStoreError, ArtifactStoreResult};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ArtifactEvictionIntentRecord, ArtifactKind, ArtifactMaterial, ProjectedArtifactReference,
};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// OS coordination only; retention policy and availability remain Ledger facts.
pub struct ArtifactUseGuard {
    _lock: Option<File>,
}

pub struct ArtifactDeleteGuard {
    root: PathBuf,
    reference: ProjectedArtifactReference,
    _lock: File,
    material: Option<File>,
    removal_attempted: bool,
}

impl ArtifactDeleteGuard {
    pub fn reference(&self) -> &ProjectedArtifactReference {
        &self.reference
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn material_present(&self) -> bool {
        self.material.is_some()
    }

    /// The Runtime's opaque Ledger permit calls this only after durable intent admission.
    /// The fixed and material locks remain held until the outcome has been committed.
    pub fn remove_after_durable_intent(
        &mut self,
        intent: &ArtifactEvictionIntentRecord,
    ) -> std::io::Result<()> {
        if self.removal_attempted
            || self.material.is_none()
            || intent.identity.artifact != self.reference
            || actingcommand_contract::ArtifactRetentionFact::EvictionIntent(intent.clone())
                .validate()
                .is_err()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "artifact deletion requires the original unconsumed material guard and intent",
            ));
        }
        self.removal_attempted = true;
        let key = self.reference.object_key().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "artifact object key required",
            )
        })?;
        let path =
            crate::store::safe_object_path(&self.root, key).map_err(std::io::Error::other)?;
        fs::remove_file(path)
    }
}

pub(crate) fn publication_guard(
    root: &Path,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<ArtifactUseGuard> {
    let lock = open_lock(root, reference, true)?;
    let Some(lock) = lock else {
        return Err(failure(
            StoreCode::ArtifactUseLockMissing.code(),
            "publication lock was not created",
        ));
    };
    lock.try_lock_shared()
        .map_err(|error| lock_failure(StoreCode::ArtifactUseLockFailed.code(), error))?;
    Ok(ArtifactUseGuard { _lock: Some(lock) })
}

pub(crate) fn reader_guard(
    root: &Path,
    reference: &ProjectedArtifactReference,
    material: &File,
) -> ArtifactStoreResult<ArtifactUseGuard> {
    let lock = open_lock(root, reference, false)?;
    if let Some(lock) = &lock {
        lock.try_lock_shared()
            .map_err(|error| lock_failure(StoreCode::ArtifactUseLockFailed.code(), error))?;
    }
    // Existing offline roots need no new lock file. The material lock also fences
    // a deleter that first creates the fixed lock while this reader is open.
    material
        .try_lock_shared()
        .map_err(|error| lock_failure(StoreCode::ArtifactUseLockFailed.code(), error))?;
    Ok(ArtifactUseGuard { _lock: lock })
}

/// A busy object is deferred; no deletion or Ledger callback occurs here.
pub fn try_artifact_delete_guard(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<Option<ArtifactDeleteGuard>> {
    let root = root
        .as_ref()
        .canonicalize()
        .map_err(|error| io_failure(StoreCode::ArtifactRootFailed.code(), error))?;
    let lock = open_lock(&root, reference, true)?.ok_or_else(|| {
        failure(
            StoreCode::ArtifactUseLockMissing.code(),
            "delete lock was not created",
        )
    })?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => {
            return Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error));
        }
    }
    let key = reference.object_key().ok_or_else(|| {
        failure(
            SharedCode::ArtifactObjectKeyMissing.code(),
            "object key required",
        )
    })?;
    let path = crate::store::safe_object_path(&root, key)?;
    let material = match OpenOptions::new().read(true).write(true).open(&path) {
        Ok(mut file) => {
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => {
                    return Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error));
                }
            }
            let material = ArtifactMaterial::read_from(
                &mut (&mut file).take(reference.byte_count.saturating_add(1)),
            )
            .map_err(|error| io_failure(SharedCode::ArtifactReadFailed.code(), error))?;
            if material.byte_count() != reference.byte_count
                || material.sha256() != reference.sha256
            {
                return Err(failure(
                    StoreCode::ArtifactHashMismatch.code(),
                    "exclusive material identity differs from the original Ledger reference",
                ));
            }
            Some(file)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        // Workflow #375 R5d: a file another program holds (os error 32 or 33) is busy, like a
        // held lock; any other error fails this guard without stopping the Runtime.
        Err(error) if is_busy_io(&error) => return Ok(None),
        Err(error) => {
            return Err(io_failure(SharedCode::ArtifactReadFailed.code(), error).non_fatal());
        }
    };
    Ok(Some(ArtifactDeleteGuard {
        root,
        reference: reference.clone(),
        _lock: lock,
        material,
        removal_attempted: false,
    }))
}

fn open_lock(
    root: &Path,
    reference: &ProjectedArtifactReference,
    create: bool,
) -> ArtifactStoreResult<Option<File>> {
    Ok(open_lock_file(root, reference, create)?.map(|(lock, _)| lock))
}

/// [`open_lock`] with the lock's path, for the frame cleaner, which deletes the lock once the
/// frame is gone from its object key (Workflow #411 A29).
fn open_lock_file(
    root: &Path,
    reference: &ProjectedArtifactReference,
    create: bool,
) -> ArtifactStoreResult<Option<(File, PathBuf)>> {
    reference
        .validate()
        .map_err(|error| failure(SharedCode::ArtifactReferenceInvalid.code(), error))?;
    let key = reference.object_key().ok_or_else(|| {
        failure(
            SharedCode::ArtifactObjectKeyMissing.code(),
            "object key required",
        )
    })?;
    let relative = Path::new(key);
    let name = relative.file_name().ok_or_else(|| {
        failure(
            StoreCode::ArtifactPathInvalid.code(),
            "object filename required",
        )
    })?;
    open_lock_named(root, name, create)
}

/// The use lock `artifact-use-locks\<name>.lock` of the object file `name`.
fn open_lock_named(
    root: &Path,
    name: &OsStr,
    create: bool,
) -> ArtifactStoreResult<Option<(File, PathBuf)>> {
    let directory = root.join("artifact-use-locks");
    if create {
        fs::create_dir_all(&directory)
            .map_err(|error| io_failure(StoreCode::ArtifactUseLockFailed.code(), error))?;
    }
    let directory_meta = match fs::symlink_metadata(&directory) {
        Ok(metadata) => metadata,
        Err(error) if !create && error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error)),
    };
    if !directory_meta.is_dir() || is_link(&directory_meta) {
        return Err(failure(
            StoreCode::ArtifactPathInvalid.code(),
            "artifact lock directory must not be a link",
        ));
    }
    let path = directory.join(name).with_extension("lock");
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_file() || is_link(&metadata) => {
            return Err(failure(
                StoreCode::ArtifactPathInvalid.code(),
                "artifact lock must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error)),
    }
    match OpenOptions::new()
        .read(true)
        .write(create)
        .create(create)
        .truncate(false)
        .open(&path)
    {
        Ok(file) => Ok(Some((file, path))),
        Err(error) if !create && error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error)),
    }
}

fn failure(code: Code, detail: impl ToString) -> ArtifactStoreError {
    ArtifactStoreError::new(
        code,
        StoreLocation::ArtifactMaterialUse.location(),
        detail.to_string(),
    )
}

fn io_failure(code: Code, error: std::io::Error) -> ArtifactStoreError {
    failure(code, format!("{:?}: {error}", error.kind())).with_io_error(&error)
}

fn lock_failure(code: Code, error: TryLockError) -> ArtifactStoreError {
    match error {
        // Workflow #375 R5d: the kind marks a held lock as busy, so a reader retries.
        TryLockError::WouldBlock => failure(code, "WouldBlock: artifact material is in use")
            .with_io_error(&std::io::Error::from(ErrorKind::WouldBlock)),
        TryLockError::Error(error) => io_failure(code, error),
    }
}

/// os error 32 (`ERROR_SHARING_VIOLATION`) or 33 (`ERROR_LOCK_VIOLATION`): another program
/// holds the file right now.
fn is_busy_io(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

/// Workflow #375 R5d: what the frame cleaner did with one frame at its object key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFileOutcome {
    /// The file was deleted, and its use lock with it.
    Removed,
    /// The file was renamed into its kept folder, and its use lock was deleted.
    Moved,
    /// Workflow #411 A29: the file was deleted, but its use lock could not be.
    RemovedLockLeft(FrameLockLeft),
    /// Workflow #411 A29: the file was renamed into its kept folder, but its use lock could not
    /// be deleted.
    MovedLockLeft(FrameLockLeft),
    /// No file at the object key: deleted by hand, removed or moved before, or never there.
    Absent,
    /// The file or its use lock is held right now (os error 32 or 33, or a held lock); the
    /// cleaner tries again in its next sweep.
    Busy,
}

impl FrameFileOutcome {
    /// Workflow #411 A29: the use lock a removal or a move left behind, if any.
    pub const fn lock_left(self) -> Option<FrameLockLeft> {
        match self {
            Self::RemovedLockLeft(left) | Self::MovedLockLeft(left) => Some(left),
            Self::Removed | Self::Moved | Self::Absent | Self::Busy => None,
        }
    }
}

/// Workflow #411 A29: why the use lock `artifact-use-locks\<name>.lock` of a removed or moved
/// frame could not be deleted. The frame's own outcome stands; the lock stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLockLeft {
    pub io_kind: ErrorKind,
    pub os_error: Option<i32>,
}

/// The cleaner's hold on one frame: its use lock, then the file opened for deletion only and
/// shared for deletion only, so no reader or writer opens it until the hold ends. The cleaner
/// never reads or hashes the file.
pub(crate) struct FrameHold {
    path: PathBuf,
    _file: File,
    _lock: File,
    /// Workflow #411 A29: the use lock's path, deleted once the frame left its object key.
    lock_path: PathBuf,
}

impl FrameHold {
    /// Workflow #411 A29: ends the hold of a frame that was removed or moved. Its use lock is
    /// deleted while the hold still has it, so no reader or writer holds it then; a lock that
    /// is already gone is fine. Returns why a lock that could not be deleted stays.
    fn release_done(self) -> Option<FrameLockLeft> {
        let deleted = fs::remove_file(&self.lock_path);
        drop(self);
        match deleted {
            Ok(()) => None,
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => Some(FrameLockLeft {
                io_kind: error.kind(),
                os_error: error.raw_os_error(),
            }),
        }
    }
}

pub(crate) enum Held {
    Frame(FrameHold),
    Absent,
    Busy,
}

/// Holds the frame at `<root>\<object key>`, and only there.
pub(crate) fn hold_frame(
    root: &Path,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<Held> {
    let key = reference.object_key().ok_or_else(|| {
        failure(
            SharedCode::ArtifactObjectKeyMissing.code(),
            "object key required",
        )
        .non_fatal()
    })?;
    let path = crate::store::safe_object_path(root, key).map_err(ArtifactStoreError::non_fatal)?;
    hold_path(path, || {
        open_lock_file(root, reference, true).map_err(ArtifactStoreError::non_fatal)
    })
}

/// Holds the frame file at `path` with the use lock `lock` opens: a stat first, then the lock
/// (try-only), then the file opened for deletion only.
fn hold_path(
    path: PathBuf,
    lock: impl FnOnce() -> ArtifactStoreResult<Option<(File, PathBuf)>>,
) -> ArtifactStoreResult<Held> {
    // A stat first: an absent frame takes no lock.
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Held::Absent),
        Err(error) if is_busy_io(&error) => return Ok(Held::Busy),
        Err(error) => {
            return Err(io_failure(StoreCode::ArtifactCleanupFailed.code(), error).non_fatal());
        }
    }
    let (lock, lock_path) = lock()?.ok_or_else(|| {
        failure(
            StoreCode::ArtifactUseLockMissing.code(),
            "delete lock was not created",
        )
        .non_fatal()
    })?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(Held::Busy),
        Err(TryLockError::Error(error)) if is_busy_io(&error) => return Ok(Held::Busy),
        Err(TryLockError::Error(error)) => {
            return Err(io_failure(StoreCode::ArtifactUseLockFailed.code(), error).non_fatal());
        }
    }
    match open_for_deletion(&path) {
        Ok(file) => Ok(Held::Frame(FrameHold {
            path,
            _file: file,
            _lock: lock,
            lock_path,
        })),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Held::Absent),
        Err(error) if is_busy_io(&error) => Ok(Held::Busy),
        Err(error) => Err(io_failure(StoreCode::ArtifactCleanupFailed.code(), error).non_fatal()),
    }
}

/// Opens the file for deletion only and shares it for deletion only: a program that has it
/// open, or opens it meanwhile, gets os error 32 (Windows).
fn open_for_deletion(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// The `DELETE` access right.
        const DELETE: u32 = 0x0001_0000;
        /// `FILE_SHARE_DELETE`.
        const FILE_SHARE_DELETE: u32 = 0x0000_0004;
        OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(FILE_SHARE_DELETE)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        OpenOptions::new().read(true).open(path)
    }
}

fn canonical_root(root: &Path) -> ArtifactStoreResult<PathBuf> {
    root.canonicalize()
        .map_err(|error| io_failure(StoreCode::ArtifactRootFailed.code(), error).non_fatal())
}

/// Workflow #375 R5d: the frame cleaner deletes the frame at `<root>\<object key>`, and never
/// anywhere else. Absent and busy are outcomes; any other failure is a non-fatal error that
/// carries its I/O kind and os error. Workflow #411 A29: a deleted frame's use lock is deleted
/// with it; a lock that could not be is `RemovedLockLeft`.
pub fn remove_frame_file(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<FrameFileOutcome> {
    let root = canonical_root(root.as_ref())?;
    let hold = match hold_frame(&root, reference)? {
        Held::Frame(hold) => hold,
        Held::Absent => return Ok(FrameFileOutcome::Absent),
        Held::Busy => return Ok(FrameFileOutcome::Busy),
    };
    let outcome = match fs::remove_file(&hold.path) {
        Ok(()) => {
            return Ok(match hold.release_done() {
                None => FrameFileOutcome::Removed,
                Some(left) => FrameFileOutcome::RemovedLockLeft(left),
            });
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(FrameFileOutcome::Absent),
        Err(error) if is_busy_io(&error) => Ok(FrameFileOutcome::Busy),
        Err(error) => Err(io_failure(StoreCode::ArtifactCleanupFailed.code(), error).non_fatal()),
    };
    drop(hold);
    outcome
}

/// The frame cleaner's reclamation of the diagnostic JSON objects of ended runs
/// (`contracts/ledger-store.md`, "Frame cleaner"): it deletes the object at `<root>\<object key>`,
/// and never anywhere else, with its use lock, as [`remove_frame_file`] deletes a frame: a stat
/// first, the use lock try-only, the file opened for deletion only; absent and busy are outcomes,
/// and a file that cannot be deleted keeps its lock (a non-fatal error with its I/O kind and os
/// error). Only a `diagnostic.json` reference whose object file is `artifact_<hex>.json` is
/// removed here; any other is refused (`artifact_path_invalid`) and nothing is touched.
pub fn remove_diagnostic_file(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<FrameFileOutcome> {
    let json_object = reference.kind == ArtifactKind::DiagnosticJson
        && reference
            .object_key()
            .and_then(|key| Path::new(key).file_name())
            .and_then(OsStr::to_str)
            .and_then(kept::json_object_id)
            .is_some();
    if !json_object {
        return Err(failure(
            StoreCode::ArtifactPathInvalid.code(),
            "only a diagnostic JSON object is removed here",
        )
        .non_fatal());
    }
    remove_frame_file(root, reference)
}

/// Workflow #375 R5d: the frame cleaner renames the frame at `<root>\<object key>` into
/// `<root>\kept\<date>\<leaf>\<file_name>`, creating the folder if needed. The frame goes
/// into this process's kept map before the rename and comes out again if the rename fails, so
/// a read here never misses it. When the rename finds no folder (a leaf deleted by hand right
/// after its creation) and the frame is still there, the folder is created again and the
/// rename tried once more. The caller bumps `kept\.moves` after a move. Workflow #411 A29: a
/// moved frame's use lock is deleted; a lock that could not be is `MovedLockLeft`.
pub fn move_frame_file(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
    date: &str,
    leaf: &str,
    file_name: &str,
) -> ArtifactStoreResult<FrameFileOutcome> {
    move_frame_file_with(root.as_ref(), reference, [date, leaf, file_name], || {})
}

pub(crate) fn move_frame_file_with(
    root: &Path,
    reference: &ProjectedArtifactReference,
    [date, leaf, file_name]: [&str; 3],
    before_rename: impl FnOnce(),
) -> ArtifactStoreResult<FrameFileOutcome> {
    let root = canonical_root(root)?;
    let key = reference.object_key().ok_or_else(|| {
        failure(
            SharedCode::ArtifactObjectKeyMissing.code(),
            "object key required",
        )
        .non_fatal()
    })?;
    let object_file = Path::new(key)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|name| kept::object_id(name).is_some())
        .ok_or_else(|| {
            failure(
                StoreCode::ArtifactPathInvalid.code(),
                "only an artifact_<hex>.png frame is kept",
            )
            .non_fatal()
        })?;
    let relative = Path::new(KEPT_DIRECTORY)
        .join(date)
        .join(leaf)
        .join(file_name);
    if relative.components().count() != 4 {
        return Err(failure(
            StoreCode::ArtifactPathInvalid.code(),
            "a kept path has four parts",
        )
        .non_fatal());
    }
    let destination = crate::store::safe_object_path(&root, relative.as_path())
        .map_err(ArtifactStoreError::non_fatal)?;
    let folder = destination
        .parent()
        .ok_or_else(|| {
            failure(StoreCode::ArtifactPathInvalid.code(), "kept folder missing").non_fatal()
        })?
        .to_path_buf();
    let hold = match hold_frame(&root, reference)? {
        Held::Frame(hold) => hold,
        Held::Absent => return Ok(FrameFileOutcome::Absent),
        Held::Busy => return Ok(FrameFileOutcome::Busy),
    };
    if let Err(error) = fs::create_dir_all(&folder) {
        return if is_busy_io(&error) {
            Ok(FrameFileOutcome::Busy)
        } else {
            Err(io_failure(StoreCode::ArtifactDirectoryFailed.code(), error).non_fatal())
        };
    }
    kept::remember(&root, object_file, destination.clone());
    before_rename();
    let mut renamed = fs::rename(&hold.path, &destination);
    if matches!(&renamed, Err(error) if error.kind() == ErrorKind::NotFound)
        && fs::symlink_metadata(&hold.path).is_ok()
    {
        // The folder was deleted between its creation and the rename: once more.
        renamed = fs::create_dir_all(folder.as_path())
            .and_then(|()| fs::rename(&hold.path, destination.as_path()));
    }
    let outcome = match renamed {
        Ok(()) => {
            return Ok(match hold.release_done() {
                None => FrameFileOutcome::Moved,
                Some(left) => FrameFileOutcome::MovedLockLeft(left),
            });
        }
        Err(error) => {
            kept::forget(&root, object_file);
            if error.kind() == ErrorKind::NotFound {
                Ok(FrameFileOutcome::Absent)
            } else if is_busy_io(&error) {
                Ok(FrameFileOutcome::Busy)
            } else {
                Err(io_failure(StoreCode::ArtifactCleanupFailed.code(), error).non_fatal())
            }
        }
    };
    drop(hold);
    outcome
}

/// #422 LN-7c Q (`rd-1026/ln7c/final-query.md` §1.2): what the frame cleaner did with one frame
/// file in `kept\`, and the folder it could not remove after it, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFrameRemoval {
    /// `Removed`, `RemovedLockLeft`, `Absent` or `Busy`.
    pub outcome: FrameFileOutcome,
    /// The emptied leaf or date folder that could not be removed (`kept/<date>[/<leaf>]`, relative
    /// to the state root), and why; a folder that is not empty, or gone, is not this.
    pub folder_left: Option<(String, FrameLockLeft)>,
}

/// #422 LN-7c Q (final-query §1.2, the evidence-frame rule): the frame cleaner deletes the kept
/// frame file `<root>\kept\<date>\<leaf>\<file_name>` (a `<HHmmss-fff>_artifact_<hex>.png` the
/// kept listing found), with its file handling at the object key: a stat first, the frame's use
/// lock try-only, the file opened for deletion only; absent and busy are outcomes, and any other
/// failure is a non-fatal error with its I/O kind and os error. After the file is gone, its leaf
/// and then its date folder are removed when they are empty, never recursively. `kept\.moves` is
/// not touched: a reader whose cached path vanished misses, as for a frame deleted by hand.
pub fn remove_kept_frame_file(
    root: impl AsRef<Path>,
    date: &str,
    leaf: &str,
    file_name: &str,
) -> ArtifactStoreResult<KeptFrameRemoval> {
    let root = canonical_root(root.as_ref())?;
    let object_file = file_name
        .split_once('_')
        .map(|(_, object)| object)
        .filter(|object| kept::object_id(object).is_some())
        .ok_or_else(|| {
            failure(
                StoreCode::ArtifactPathInvalid.code(),
                "only a kept frame file is removed",
            )
            .non_fatal()
        })?;
    let relative = Path::new(KEPT_DIRECTORY)
        .join(date)
        .join(leaf)
        .join(file_name);
    if relative.components().count() != 4 {
        return Err(failure(
            StoreCode::ArtifactPathInvalid.code(),
            "a kept path has four parts",
        )
        .non_fatal());
    }
    let path = crate::store::safe_object_path(&root, relative.as_path())
        .map_err(ArtifactStoreError::non_fatal)?;
    let lock = || {
        open_lock_named(&root, OsStr::new(object_file), true).map_err(ArtifactStoreError::non_fatal)
    };
    let done = |outcome| KeptFrameRemoval {
        outcome,
        folder_left: None,
    };
    let hold = match hold_path(path, lock)? {
        Held::Frame(hold) => hold,
        Held::Absent => return Ok(done(FrameFileOutcome::Absent)),
        Held::Busy => return Ok(done(FrameFileOutcome::Busy)),
    };
    let leaf_folder = hold.path.parent().map(Path::to_path_buf);
    let outcome = match fs::remove_file(&hold.path) {
        Ok(()) => match hold.release_done() {
            None => FrameFileOutcome::Removed,
            Some(left) => FrameFileOutcome::RemovedLockLeft(left),
        },
        Err(error) => {
            drop(hold);
            return if error.kind() == ErrorKind::NotFound {
                Ok(done(FrameFileOutcome::Absent))
            } else if is_busy_io(&error) {
                Ok(done(FrameFileOutcome::Busy))
            } else {
                Err(io_failure(StoreCode::ArtifactCleanupFailed.code(), error).non_fatal())
            };
        }
    };
    let mut removal = done(outcome);
    if let Some(leaf_folder) = leaf_folder {
        let leaf_entry = format!("{KEPT_DIRECTORY}/{date}/{leaf}");
        match remove_empty_folder(&leaf_folder) {
            Ok(true) => {
                if let Some(date_folder) = leaf_folder.parent()
                    && let Err(left) = remove_empty_folder(date_folder)
                {
                    removal.folder_left = Some((format!("{KEPT_DIRECTORY}/{date}"), left));
                }
            }
            Ok(false) => {}
            Err(left) => removal.folder_left = Some((leaf_entry, left)),
        }
    }
    Ok(removal)
}

/// os error 145 (`ERROR_DIR_NOT_EMPTY`).
const DIR_NOT_EMPTY: i32 = 145;
/// `ERROR_DELETE_PENDING`: an entry that is being deleted.
const DELETE_PENDING: i32 = 303;

/// Removes `folder` when it is empty, never recursively: `Ok(true)` when it was removed,
/// `Ok(false)` when it is not empty, gone, being deleted or held open by another program right
/// now (it stays as it is), and the error otherwise.
fn remove_empty_folder(folder: &Path) -> Result<bool, FrameLockLeft> {
    match fs::remove_dir(folder) {
        Ok(()) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            ) || matches!(error.raw_os_error(), Some(DIR_NOT_EMPTY | DELETE_PENDING))
                || is_busy_io(&error) =>
        {
            Ok(false)
        }
        Err(error) => Err(FrameLockLeft {
            io_kind: error.kind(),
            os_error: error.raw_os_error(),
        }),
    }
}

pub(crate) fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}
