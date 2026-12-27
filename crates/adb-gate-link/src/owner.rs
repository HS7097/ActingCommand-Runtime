// SPDX-License-Identifier: AGPL-3.0-only

//! The security descriptor of the control channel: its access list, protected from inheritance, holds
//! one entry, the current user's. Another account of the machine, an administrator's too, opens
//! nothing.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, GetLengthSid,
    GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, NO_INHERITANCE,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
    SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `SECURITY_DESCRIPTOR_REVISION`, which windows-sys keeps in a module this crate does not turn on.
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// `done` of a call that answers 0 when it failed.
fn checked(done: i32) -> io::Result<()> {
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The current user's `TOKEN_USER`, in a buffer aligned for it.
pub(crate) struct CurrentUser(Vec<u64>);

impl CurrentUser {
    pub(crate) fn read() -> io::Result<Self> {
        let mut raw: HANDLE = ptr::null_mut();
        // SAFETY: the process's pseudo-handle needs no closing; `raw` is valid for the write.
        checked(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) })?;
        // SAFETY: the call succeeded, so `raw` is an open token handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut needed = 0_u32;
        // SAFETY: a null buffer of length 0 asks for the size alone, which `needed` receives; the call
        // then fails by design, and a size of 0 is seen at the second call.
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        let mut buffer = vec![0_u64; (needed as usize).div_ceil(size_of::<u64>())];
        // SAFETY: the buffer is writable for at least `needed` bytes and aligned to 8, as a TOKEN_USER
        // (a pointer and a u32) needs.
        checked(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        })?;
        Ok(Self(buffer))
    }

    /// The user's SID, which points into this buffer.
    pub(crate) fn sid(&self) -> PSID {
        // SAFETY: the buffer holds the TOKEN_USER the token wrote, aligned to 8; the copy's SID
        // pointer stays valid while `self` lives.
        let user = unsafe { ptr::read(self.0.as_ptr().cast::<TOKEN_USER>()) };
        user.User.Sid
    }
}

/// The descriptor and what it points at, kept as long as it is.
pub(crate) struct CurrentUserOnly {
    descriptor: Box<SECURITY_DESCRIPTOR>,
    _acl: Vec<u32>,
}

impl CurrentUserOnly {
    pub(crate) fn new() -> io::Result<Self> {
        let user = CurrentUser::read()?;
        let sid = user.sid();
        // SAFETY: `sid` is the token's SID, valid while `user` lives.
        let sid_bytes = unsafe { GetLengthSid(sid) } as usize;
        // The ACL's header, then one ACCESS_ALLOWED_ACE whose last member is the SID's first word.
        let acl_bytes =
            size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_bytes;
        let mut acl = vec![0_u32; acl_bytes.div_ceil(size_of::<u32>())];
        let acl_pointer = acl.as_mut_ptr().cast::<ACL>();
        // A few dozen bytes: the length fits a u32.
        let acl_length = (acl.len() * size_of::<u32>()) as u32;
        // SAFETY: `acl` is aligned to 4 and `acl_length` bytes long.
        checked(unsafe { InitializeAcl(acl_pointer, acl_length, ACL_REVISION) })?;
        // SAFETY: the ACL was initialised with room for exactly this entry; `sid` is valid (above).
        checked(unsafe {
            AddAccessAllowedAceEx(
                acl_pointer,
                ACL_REVISION,
                NO_INHERITANCE,
                FILE_ALL_ACCESS,
                sid,
            )
        })?;
        let mut descriptor = Box::new(SECURITY_DESCRIPTOR::default());
        let pointer: PSECURITY_DESCRIPTOR = (&raw mut *descriptor).cast();
        // SAFETY: the box holds a SECURITY_DESCRIPTOR, the absolute form the call initialises.
        checked(unsafe { InitializeSecurityDescriptor(pointer, SECURITY_DESCRIPTOR_REVISION) })?;
        // SAFETY: the descriptor is initialised; it keeps a pointer to the ACL in `acl`, which `Self`
        // keeps as long as the descriptor, and whose heap buffer no move of `acl` moves.
        checked(unsafe { SetSecurityDescriptorDacl(pointer, 1, acl_pointer, 0) })?;
        // SAFETY: the descriptor is initialised.
        checked(unsafe {
            SetSecurityDescriptorControl(pointer, SE_DACL_PROTECTED, SE_DACL_PROTECTED)
        })?;
        Ok(Self {
            descriptor,
            _acl: acl,
        })
    }

    /// Attributes that give a new object this descriptor, and a handle no child process inherits.
    pub(crate) fn attributes(&mut self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&raw mut *self.descriptor).cast(),
            bInheritHandle: 0,
        }
    }
}
