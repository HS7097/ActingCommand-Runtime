// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #378 (the value tables of `frame_retention_remove_failed` and
//! `frame_retention_lock_remove_failed`): a kept evidence frame whose removal fails, and one whose
//! use lock stays after its removal, warn with the kept folder as `entry`
//! (`contracts/ledger-store.md`, "Frame cleaner"), and the Warning's record form holds it. A test
//! build checks a record form against the embedded catalog as it is written and panics on a key
//! the code does not declare, so each test fails while its code's value table lacks `entry`.

use super::*;

/// An error frame a first pass moved into its kept folder and an agent then confirmed reading:
/// the next pass removes it.
fn confirmed_kept_frame(root: &mut Root, retention: &mut FrameRetention) -> usize {
    let frame = root.frame(FrameRetentionClass::Error, None, Some(ERROR_LEAF), true);
    let mut fake = root.answers();
    let (report, warnings) = sweep(retention, root, &mut fake);
    assert_eq!(report.expect("the first pass").moved, 1);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(root.kept(frame).is_file());
    root.frames[frame].confirmed = true;
    frame
}

/// The record form of the one Warning, of `code`, names the kept folder.
fn assert_recorded_with_its_folder(warnings: &[FrameRetentionWarning], code: HostCode) {
    let folder = format!("{KEPT_DIRECTORY}/{DATE}/{ERROR_LEAF}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = &warnings[0];
    assert_eq!(warning.code, code);
    let record = serde_json::to_value(warning.outcome()).expect("the record form");
    assert_eq!(record["code"], code.as_str());
    assert_eq!(record["values"]["entry"], folder.as_str());
}

#[test]
fn kept_entry_a_kept_frame_that_cannot_be_removed_is_recorded_with_its_folder() {
    let mut root = Root::new();
    let mut retention = cleaner();
    let frame = confirmed_kept_frame(&mut root, &mut retention);
    let listing = root.kept_listing();
    // A folder stands where the kept file was listed: it cannot be opened for deletion or
    // deleted.
    let kept = root.kept(frame);
    std::fs::remove_file(&kept).expect("the kept file goes");
    std::fs::create_dir(&kept).expect("a folder in its place");
    let (report, warnings) = sweep_with(&mut retention, &root, &mut root.answers(), listing);
    let report = report.expect("the pass that removes");
    assert_eq!((report.deleted, report.failed), (0, 1));
    assert!(kept.is_dir(), "it stays");
    assert_recorded_with_its_folder(&warnings, HostCode::FrameRetentionRemoveFailed);
}

#[cfg(windows)]
#[test]
fn kept_entry_a_use_lock_left_after_a_kept_frame_is_recorded_with_its_folder() {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, without `FILE_SHARE_DELETE`.
    const SHARE_READ_WRITE: u32 = 0x0000_0001 | 0x0000_0002;
    let mut root = Root::new();
    let mut retention = cleaner();
    let frame = confirmed_kept_frame(&mut root, &mut retention);
    // Another program has the frame's use lock open without delete sharing.
    let lock = root.path.join("artifact-use-locks").join(format!(
        "{}.lock",
        crate::failure_identity::identifier_text(&root.id(frame))
    ));
    std::fs::create_dir_all(lock.parent().expect("lock folder")).expect("lock folder");
    std::fs::write(&lock, b"").expect("use lock");
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .open(&lock)
        .expect("holder");
    let listing = root.kept_listing();
    let (report, warnings) = sweep_with(&mut retention, &root, &mut root.answers(), listing);
    let report = report.expect("the pass that removes");
    assert_eq!((report.deleted, report.failed), (1, 0));
    assert!(!root.kept(frame).exists(), "the kept frame is removed");
    assert!(lock.is_file(), "its use lock stays");
    assert_recorded_with_its_folder(&warnings, HostCode::FrameRetentionLockRemoveFailed);
    drop(holder);
}
