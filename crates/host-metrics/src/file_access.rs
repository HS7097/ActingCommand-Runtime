// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/install-cli.md`, "The Lab's rescue module", `vision place`): who may open a
//! file (its discretionary access control list), read from one file and given to a new one before the new
//! one holds a byte. A new file takes the access its folder hands down, which may be wider than the one a
//! person gave the file it is a copy of, so a copy of a file that holds a secret is made with this. Windows
//! alone, as its callers are.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorControl,
    PSECURITY_DESCRIPTOR, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED,
    SetKernelObjectSecurity, SetSecurityDescriptorControl,
};
use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;

/// The access control list of a file and whether it takes its folder's: the self-relative security
/// descriptor the system gives of these alone, in a buffer aligned as one has to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAccess(Vec<u64>);

/// What a call that answers zero for a failure answered.
fn checked(answer: i32) -> io::Result<()> {
    if answer == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// A zeroed buffer of at least `bytes` bytes.
fn buffer(bytes: u32) -> Vec<u64> {
    vec![0; (bytes as usize).div_ceil(size_of::<u64>())]
}

/// The access of the open `file`, which was opened for reading or writing.
pub fn access_of(file: &File) -> io::Result<FileAccess> {
    let mut needed = 0_u32;
    // SAFETY: a live handle and no buffer: the call only tells the size and answers a failure, as
    // documented; a size of 0 is found at the next call.
    unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            DACL_SECURITY_INFORMATION,
            null_mut(),
            0,
            &mut needed,
        )
    };
    let mut descriptor = buffer(needed);
    // SAFETY: a live handle and a buffer writable for `needed` bytes, aligned to 8 as a descriptor needs.
    checked(unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            DACL_SECURITY_INFORMATION,
            descriptor.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    })?;
    Ok(FileAccess(descriptor))
}

/// The new, empty file `path`, opened for writing, with `access` from before its first byte on: nobody
/// else can open it to read or write until the file returned is closed. A file already there is emptied
/// first and gets `access` too.
pub fn create_with_access(path: &Path, access: &FileAccess) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .access_mode(GENERIC_WRITE | WRITE_DAC)
        .share_mode(0)
        .open(path)?;
    // The usual case: both have what the folder hands down, and nothing is to be set.
    if access_of(&file)? != *access {
        give(&file, access)?;
    }
    Ok(file)
}

/// Gives the open `file` exactly `access`, entry for entry: what of it was the folder's stays marked so,
/// and is not worked out again from the folder the file is in, which could widen it.
fn give(file: &File, access: &FileAccess) -> io::Result<()> {
    let mut descriptor = access.0.clone();
    let pointer: PSECURITY_DESCRIPTOR = descriptor.as_mut_ptr().cast();
    let (mut control, mut revision) = (0_u16, 0_u32);
    // SAFETY: the descriptor the system wrote, in a buffer of its own, and two writable results.
    checked(unsafe { GetSecurityDescriptorControl(pointer, &mut control, &mut revision) })?;
    if control & SE_DACL_AUTO_INHERITED != 0 {
        // The system keeps that mark of a list only when it is asked for with it.
        // SAFETY: the same descriptor, in the same writable buffer.
        checked(unsafe {
            SetSecurityDescriptorControl(
                pointer,
                SE_DACL_AUTO_INHERIT_REQ,
                SE_DACL_AUTO_INHERIT_REQ,
            )
        })?;
    }
    // SAFETY: a live handle opened with WRITE_DAC and the same descriptor, which the call only reads.
    checked(unsafe {
        SetKernelObjectSecurity(file.as_raw_handle(), DACL_SECURITY_INFORMATION, pointer)
    })
}

/// Test builds only: an access that lets the current user in and nobody else, and takes nothing of the
/// folder's, as a person gives a file that is to be read by one user.
#[cfg(any(test, feature = "test-support"))]
pub fn only_the_current_user() -> io::Result<FileAccess> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    let user =
        crate::current_user_sid().map_err(|error| io::Error::from_raw_os_error(error as i32))?;
    let text = format!("D:P(A;;FA;;;{user})")
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let mut made: PSECURITY_DESCRIPTOR = null_mut();
    let mut size = 0_u32;
    // SAFETY: a NUL-terminated text and two writable results.
    checked(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            SDDL_REVISION_1,
            &mut made,
            &mut size,
        )
    })?;
    let mut descriptor = buffer(size);
    // SAFETY: the call made `size` bytes at `made`, copied once into a buffer that holds as many, then
    // freed once and not used after that.
    unsafe {
        std::ptr::copy_nonoverlapping(
            made.cast::<u8>(),
            descriptor.as_mut_ptr().cast::<u8>(),
            size as usize,
        );
        LocalFree(made);
    }
    Ok(FileAccess(descriptor))
}
