// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #375 R5d: frames kept for people in `<state root>\kept\<date>\<leaf>\<file>`.
//!
//! The frame cleaner moves an error or Lab frame there once it settles. `<file>` is the local
//! capture time `<HHmmss-fff>_` followed by the object's own file name, `artifact_<hex>.png`.
//! Nothing about a move is in the ledger and the object key stays, so a read that finds no file
//! at the object key looks the artifact id (the text after the first `_`, without `.png`) up in
//! a per-process map of the kept folders.
//!
//! - The map is keyed by the canonical state root, so roots and processes never share one.
//! - The mover (actingd's cleaner) puts each of its moves into its own map before the rename,
//!   and after the rename overwrites `kept\.moves` with its process start time and a move count.
//! - A miss walks the kept folders again when that counter changed, or at most once per 60 s
//!   for changes by hand; the first miss in a process always walks. Misses of deleted frames
//!   with no move cause no walk.
//! - A walk lists the date folders and their leaves below `kept\`, and the files in each leaf.
//!   It reads no file contents and never follows a reparse point. An entry that vanishes or is
//!   being deleted meanwhile, and a file where a folder is expected, are skipped; a name that
//!   does not end in `_artifact_<hex>.png` is ignored. `kept\` itself absent is an empty map;
//!   `kept\` that is a reparse point (a junction to another drive, say) or any other listing
//!   error fails the read (`artifact_kept_walk_failed`, model v4.3 note) and the previous map
//!   stays. Each walk replaces the map whole, and one root has one walk at a time: a reader that
//!   misses meanwhile waits and uses that walk's map, unless the move counter changed since that
//!   walk began, when it walks again.

use crate::codes::StoreCode;
use crate::codes::StoreLocation;
use crate::{ArtifactStoreError, ArtifactStoreResult};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The folder of kept frames, directly below the state root.
pub const KEPT_DIRECTORY: &str = "kept";
/// The move counter, `kept\.moves`.
const MOVES_FILE: &str = ".moves";
/// A miss walks again at most this often while the move counter is unchanged.
const REWALK_INTERVAL: Duration = Duration::from_secs(60);
/// `ERROR_DELETE_PENDING`: an entry that is being deleted.
const DELETE_PENDING: i32 = 303;

/// The mover's counter: its process start time and the number of its moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptMoves {
    started_unix_ms: u64,
    count: u64,
}

impl KeptMoves {
    /// The counter of a process that started at `started_unix_ms`, so a restart never repeats
    /// a value.
    pub const fn new(started_unix_ms: u64) -> Self {
        Self {
            started_unix_ms,
            count: 0,
        }
    }

    /// Counts one more move and overwrites `kept\.moves` with the new value (16 bytes), so
    /// other processes walk the kept folders again on their next miss. Called after a rename
    /// into `kept\`, which therefore exists.
    pub fn record_move(&mut self, root: &Path) -> std::io::Result<()> {
        self.count = self.count.saturating_add(1);
        let mut bytes = [0_u8; 16];
        bytes[..8].copy_from_slice(&self.started_unix_ms.to_le_bytes());
        bytes[8..].copy_from_slice(&self.count.to_le_bytes());
        fs::write(root.join(KEPT_DIRECTORY).join(MOVES_FILE), bytes)
    }
}

#[derive(Default)]
struct KeptMap {
    /// Artifact id → its kept file.
    paths: HashMap<String, PathBuf>,
    /// The move counter read just before the latest walk; `None` when it was unreadable.
    counter: Option<Vec<u8>>,
    walked_at: Option<Instant>,
    /// Completed walks.
    walks: u64,
    /// While a walk runs: the mover's own entries, put back into the walk's new map.
    during_walk: Option<Vec<(String, PathBuf)>>,
}

impl KeptMap {
    /// The cached kept file of `id`, if it is still there; a vanished one is dropped.
    fn present(&mut self, id: &str) -> Option<PathBuf> {
        let path = self.paths.get(id)?.clone();
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            return Some(path);
        }
        // A leaf deleted, renamed or copied by hand: the read counts as a miss.
        self.paths.remove(id);
        None
    }

    /// Whether a miss walks: the first miss in this process, a changed move counter, or no walk
    /// in the last 60 s.
    fn walk_due(&self, root: &Path) -> bool {
        let Some(walked_at) = self.walked_at else {
            return true;
        };
        if walked_at.elapsed() >= REWALK_INTERVAL {
            return true;
        }
        let counter = read_counter(root);
        counter.is_none() || counter != self.counter
    }
}

struct RootMap {
    map: Mutex<KeptMap>,
    walk: Mutex<()>,
}

fn root_map(root: &Path) -> Arc<RootMap> {
    static ROOTS: OnceLock<Mutex<HashMap<PathBuf, Arc<RootMap>>>> = OnceLock::new();
    let mut roots = relock(ROOTS.get_or_init(Mutex::default));
    Arc::clone(roots.entry(root.to_path_buf()).or_insert_with(|| {
        Arc::new(RootMap {
            map: Mutex::default(),
            walk: Mutex::new(()),
        })
    }))
}

/// A poisoned lock only means a panic elsewhere; the map is a cache that a walk rebuilds.
fn relock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The kept file of the object `object_file` (`artifact_<hex>.png`) of the canonical `root`,
/// after a read found nothing at its object key; `Ok(None)` when no kept folder holds it.
pub(crate) fn find(root: &Path, object_file: &str) -> ArtifactStoreResult<Option<PathBuf>> {
    let Some(id) = object_id(object_file) else {
        return Ok(None);
    };
    let shared = root_map(root);
    let walks = {
        let mut map = relock(&shared.map);
        if let Some(path) = map.present(id) {
            return Ok(Some(path));
        }
        if !map.walk_due(root) {
            return Ok(None);
        }
        map.walks
    };
    walk_and_find(root, &shared, id, walks)
}

/// Walks `root`'s kept folders for `id`, one walk per root at a time. `walks_seen` is the walk
/// count this reader saw when it decided to walk: if another reader's walk completed while it
/// waited, that walk's map answers, unless the move counter changed since that walk began.
fn walk_and_find(
    root: &Path,
    shared: &RootMap,
    id: &str,
    walks_seen: u64,
) -> ArtifactStoreResult<Option<PathBuf>> {
    let _walk = relock(&shared.walk);
    {
        let mut map = relock(&shared.map);
        if map.walks != walks_seen {
            if let Some(path) = map.present(id) {
                return Ok(Some(path));
            }
            let counter = read_counter(root);
            if counter.is_some() && counter == map.counter {
                return Ok(None);
            }
            // A move landed after that walk began: walk again.
        }
        map.during_walk = Some(Vec::new());
    }
    let counter = read_counter(root);
    let walked = walk(root);
    let mut map = relock(&shared.map);
    let own = map.during_walk.take().unwrap_or_default();
    let mut paths = walked?;
    for (own_id, path) in own {
        paths.insert(own_id, path);
    }
    map.paths = paths;
    map.counter = counter;
    map.walked_at = Some(Instant::now());
    map.walks = map.walks.saturating_add(1);
    Ok(map.present(id))
}

/// The mover's own entry, put in before its rename, so this process never misses its move.
pub(crate) fn remember(root: &Path, object_file: &str, path: PathBuf) {
    let Some(id) = object_id(object_file) else {
        return;
    };
    let shared = root_map(root);
    let mut map = relock(&shared.map);
    if let Some(own) = map.during_walk.as_mut() {
        own.push((id.to_owned(), path.clone()));
    }
    map.paths.insert(id.to_owned(), path);
}

/// Takes the mover's entry out again after a failed rename.
pub(crate) fn forget(root: &Path, object_file: &str) {
    let Some(id) = object_id(object_file) else {
        return;
    };
    let shared = root_map(root);
    let mut map = relock(&shared.map);
    if let Some(own) = map.during_walk.as_mut() {
        own.retain(|(own_id, _)| own_id != id);
    }
    map.paths.remove(id);
}

/// The artifact id of an object file name `artifact_<hex>.png`; any other object is never kept.
pub(crate) fn object_id(object_file: &str) -> Option<&str> {
    let id = object_file.strip_suffix(".png")?;
    let hex = id.strip_prefix("artifact_")?;
    (!hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(id)
}

/// The artifact id of a kept file name `<HHmmss-fff>_artifact_<hex>.png`: the text after the
/// first `_`, without `.png`.
fn kept_id(file_name: &str) -> Option<&str> {
    let (_, object_file) = file_name.split_once('_')?;
    object_id(object_file)
}

/// `kept\.moves` as bytes, empty when absent; `None` when unreadable, which counts as changed.
fn read_counter(root: &Path) -> Option<Vec<u8>> {
    match fs::read(root.join(KEPT_DIRECTORY).join(MOVES_FILE)) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

fn walk(root: &Path) -> ArtifactStoreResult<HashMap<String, PathBuf>> {
    let mut paths = HashMap::new();
    let kept = root.join(KEPT_DIRECTORY);
    match fs::symlink_metadata(&kept) {
        // Never followed, and never taken for an empty folder.
        Ok(metadata) if crate::usage::is_link(&metadata) => {
            return Err(kept_walk_failed(None, Some(KEPT_DIRECTORY)));
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(paths),
        Err(error) => return Err(kept_walk_failed(Some(&error), Some(KEPT_DIRECTORY))),
    }
    for date in entries(&kept, true)?
        .into_iter()
        .filter(|entry| entry.folder)
    {
        for leaf in entries(&date.path, false)?
            .into_iter()
            .filter(|entry| entry.folder)
        {
            for file in entries(&leaf.path, false)?
                .into_iter()
                .filter(|entry| entry.file)
            {
                if let Some(id) = file.name.to_str().and_then(kept_id) {
                    paths.entry(id.to_owned()).or_insert(file.path);
                }
            }
        }
    }
    Ok(paths)
}

struct Entry {
    path: PathBuf,
    name: OsString,
    folder: bool,
    file: bool,
    byte_count: u64,
}

/// One leaf folder `kept\<date>\<leaf>\` and the kept frame files in it, as the frame listing
/// reads them (Workflow #375 R5e).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptLeafListing {
    /// The date folder's name.
    pub date: String,
    /// The leaf folder's name.
    pub leaf: String,
    /// Its kept frame files, in file name order.
    pub files: Vec<KeptFileListing>,
}

/// One kept frame file of a leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFileListing {
    /// `<HHmmss-fff>_artifact_<hex>.png`.
    pub file_name: String,
    /// The object file name it holds, `artifact_<hex>.png`: the text after the first `_`.
    pub object_file: String,
    pub byte_count: u64,
}

/// The folder of the live objects, directly below the state root (`artifacts\<shard>\<file>`).
const OBJECT_DIRECTORY: &str = "artifacts";

/// Workflow #422 LN-7 (LEAN-L §3.5): the capture frames present in the live frame store under
/// `root`, by the canonical artifact id of their object file `artifacts\<shard>\artifact_<hex>.png`.
/// Frames in `kept\` are not live. It reads no file contents. A root without `artifacts\`, and a
/// shard folder that vanishes meanwhile, hold no frame; a name that is not an object file name is
/// skipped; any other listing error is returned. It is [`list_live_objects`] without the JSON
/// objects.
pub fn list_live_frames(root: &Path) -> std::io::Result<std::collections::BTreeSet<String>> {
    Ok(list_live_objects(root, false)?.frames)
}

/// One walk of the live store ([`list_live_objects`]): its capture frames, and its JSON objects
/// when they were asked for (none otherwise).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveObjectListing {
    /// `artifacts\<shard>\artifact_<hex>.png`, by artifact id.
    pub frames: std::collections::BTreeSet<String>,
    /// `artifacts\<shard>\artifact_<hex>.json`, by artifact id.
    pub json: std::collections::BTreeSet<String>,
    /// Since 0.12.205: every file the walk met in the shard folders, whatever its name.
    pub size: MaterialSize,
}

/// Since 0.12.205 (`contracts/capacity-admission.md`, "How much is stored and how long the disk
/// lasts"): how many files a walk met and the bytes they hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaterialSize {
    pub files: u64,
    pub bytes: u64,
    /// The files whose size could not be read: they are in neither number.
    pub unread_files: u64,
}

impl MaterialSize {
    fn add(&mut self, bytes: u64) {
        self.files = self.files.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
    }

    /// Counts what the walk met by what the disk says of it. It never fails: the walk is there for
    /// the names, and a size that cannot be read costs the sum one file and the walk nothing.
    fn meet(&mut self, metadata: std::io::Result<fs::Metadata>) {
        match metadata {
            Ok(metadata) if metadata.is_file() => self.add(metadata.len()),
            Ok(_) => {}
            // It is gone: there is nothing to count.
            Err(error) if vanished(&error) => {}
            Err(_) => self.unread_files = self.unread_files.saturating_add(1),
        }
    }

    /// The sum of this and `other`.
    pub const fn plus(self, other: Self) -> Self {
        Self {
            files: self.files.saturating_add(other.files),
            bytes: self.bytes.saturating_add(other.bytes),
            unread_files: self.unread_files.saturating_add(other.unread_files),
        }
    }

    /// The kept frame files of a listing ([`list_kept_folders`]), which carries their sizes.
    pub fn of_kept(leaves: &[KeptLeafListing]) -> Self {
        let mut size = Self::default();
        for file in leaves.iter().flat_map(|leaf| &leaf.files) {
            size.add(file.byte_count);
        }
        size
    }
}

/// The artifact id of an object file name `artifact_<hex>.json`, a JSON object of the live store
/// (a diagnostic, a manifest or a report; the ledger knows which).
pub(crate) fn json_object_id(object_file: &str) -> Option<&str> {
    let id = object_file.strip_suffix(".json")?;
    let hex = id.strip_prefix("artifact_")?;
    (!hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(id)
}

/// The frame cleaner's pass start (`contracts/ledger-store.md`, "Frame cleaner"): one walk of the
/// live store under `root` that lists its capture frames, as [`list_live_frames`] does, and, only
/// when `json` is set (the diagnostic JSON objects' key), its JSON objects
/// (`artifacts\<shard>\artifact_<hex>.json`), each by the canonical artifact id of its object file.
/// It reads no file contents and tells no JSON kind apart. A root without `artifacts\`, and a
/// shard folder that vanishes meanwhile, hold no object; a name that is neither object file name
/// is skipped; any other listing error is returned, the same with or without `json`.
///
/// Since 0.12.205 it sums the sizes of the files it meets ([`LiveObjectListing::size`]), so that
/// nobody walks the store once more to know how large it is. On Windows a folder's listing carries
/// each file's size with its name, and nothing more is asked of the disk for it. A file whose size
/// cannot be read is listed by its name all the same and never fails the walk: one that vanished is
/// not counted, any other is one of [`MaterialSize::unread_files`].
pub fn list_live_objects(root: &Path, json: bool) -> std::io::Result<LiveObjectListing> {
    list_live_objects_with(root, json, fs::DirEntry::metadata)
}

/// [`list_live_objects`], with what the disk says of a file's size from `metadata`.
fn list_live_objects_with(
    root: &Path,
    json: bool,
    metadata: impl Fn(&fs::DirEntry) -> std::io::Result<fs::Metadata>,
) -> std::io::Result<LiveObjectListing> {
    let mut listing = LiveObjectListing::default();
    let shards = match fs::read_dir(root.join(OBJECT_DIRECTORY)) {
        Ok(shards) => shards,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(listing),
        Err(error) => return Err(error),
    };
    for shard in shards {
        let shard = shard?;
        if !shard.file_type()?.is_dir() {
            continue;
        }
        let files = match fs::read_dir(shard.path()) {
            Ok(files) => files,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for file in files {
            let file = file?;
            listing.size.meet(metadata(&file));
            let name = file.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(id) = object_id(name) {
                listing.frames.insert(id.to_owned());
            } else if json && let Some(id) = json_object_id(name) {
                listing.json.insert(id.to_owned());
            }
        }
    }
    Ok(listing)
}

/// Workflow #375 R5e: every leaf below `kept\<date>\` with its kept frame files and their sizes,
/// by the rules of the readers' walk: `kept\` itself absent is no leaf; `kept\` that is a reparse
/// point, or any other listing error, fails (`artifact_kept_walk_failed`); a reparse point is never
/// followed; an entry that vanishes or is being deleted meanwhile is skipped. Files at the top
/// (`.moves`) and in date folders, names that are not UTF-8, and files that are not kept frame
/// files are skipped. It reads no file contents. Leaves are in date, then leaf name order.
pub fn list_kept_folders(root: &Path) -> ArtifactStoreResult<Vec<KeptLeafListing>> {
    let kept = root.join(KEPT_DIRECTORY);
    match fs::symlink_metadata(&kept) {
        Ok(metadata) if crate::usage::is_link(&metadata) => {
            return Err(kept_walk_failed(None, Some(KEPT_DIRECTORY)));
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(kept_walk_failed(Some(&error), Some(KEPT_DIRECTORY))),
    }
    let mut leaves = Vec::new();
    for date in entries(&kept, true)?
        .into_iter()
        .filter(|entry| entry.folder)
    {
        let Some(date_name) = date.name.to_str() else {
            continue;
        };
        for leaf in entries(&date.path, false)?
            .into_iter()
            .filter(|entry| entry.folder)
        {
            let Some(leaf_name) = leaf.name.to_str() else {
                continue;
            };
            let mut files = Vec::new();
            for file in entries(&leaf.path, false)?
                .into_iter()
                .filter(|entry| entry.file)
            {
                let Some(file_name) = file.name.to_str() else {
                    continue;
                };
                let Some((_, object_file)) = file_name.split_once('_') else {
                    continue;
                };
                if object_id(object_file).is_none() {
                    continue;
                }
                files.push(KeptFileListing {
                    file_name: file_name.to_owned(),
                    object_file: object_file.to_owned(),
                    byte_count: file.byte_count,
                });
            }
            files.sort_by(|left, right| left.file_name.cmp(&right.file_name));
            leaves.push(KeptLeafListing {
                date: date_name.to_owned(),
                leaf: leaf_name.to_owned(),
                files,
            });
        }
    }
    leaves.sort_by(|left, right| (&left.date, &left.leaf).cmp(&(&right.date, &right.leaf)));
    Ok(leaves)
}

/// The plain folders and files in `dir`, never a reparse point. Below `kept\`, a folder or an
/// entry that vanished or is being deleted is skipped; any other error fails the walk.
fn entries(dir: &Path, top: bool) -> ArtifactStoreResult<Vec<Entry>> {
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(error) if !top && vanished(&error) => return Ok(Vec::new()),
        Err(error) => {
            return Err(kept_walk_failed(
                Some(&error),
                top.then_some(KEPT_DIRECTORY),
            ));
        }
    };
    let mut found = Vec::new();
    for entry in listing {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) if vanished(&error) => continue,
            Err(error) => return Err(walk_failed(&error)),
        };
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if vanished(&error) => continue,
            Err(error) => return Err(walk_failed(&error)),
        };
        if crate::usage::is_link(&metadata) {
            continue;
        }
        found.push(Entry {
            path: entry.path(),
            name: entry.file_name(),
            folder: metadata.is_dir(),
            file: metadata.is_file(),
            byte_count: metadata.len(),
        });
    }
    Ok(found)
}

fn vanished(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::NotFound || error.raw_os_error() == Some(DELETE_PENDING)
}

fn walk_failed(error: &std::io::Error) -> ArtifactStoreError {
    kept_walk_failed(Some(error), None)
}

/// `artifact_kept_walk_failed`: the I/O error, if any, and the entry below the state root that
/// could not be listed when it is `kept` itself (a reparse point has no I/O error).
fn kept_walk_failed(error: Option<&std::io::Error>, entry: Option<&str>) -> ArtifactStoreError {
    let mut tokens = Vec::new();
    if let Some(entry) = entry {
        tokens.push(format!("entry={entry}"));
    }
    if let Some(error) = error {
        tokens.push(format!(
            "io_kind={}",
            actingcommand_contract::outcome::IoKind::from_error_kind(error.kind()).as_str()
        ));
        if let Some(code) = error.raw_os_error() {
            tokens.push(format!("os_error={code}"));
        }
    }
    let failed = ArtifactStoreError::new(
        StoreCode::ArtifactKeptWalkFailed.code(),
        StoreLocation::ReadProjectedArtifact.location(),
        tokens.join(" "),
    );
    let failed = match error {
        Some(error) => failed.with_io_error(error),
        None => failed,
    };
    failed.non_fatal()
}

#[cfg(test)]
mod tests;

/// Completed walks of `root` in this process.
#[cfg(test)]
pub(crate) fn walks(root: &Path) -> u64 {
    relock(&root_map(root).map).walks
}

/// Makes the latest walk of `root` 60 s old, as if a minute had passed.
#[cfg(test)]
pub(crate) fn age_walk(root: &Path) {
    let shared = root_map(root);
    let mut map = relock(&shared.map);
    map.walked_at = map
        .walked_at
        .and_then(|walked_at| walked_at.checked_sub(REWALK_INTERVAL));
}
