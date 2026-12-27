// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.198 (`contracts/linear-steps.md`, "External steps", "The adb gate"): in which external step's
//! job a process of this machine is, by the names those jobs have
//! (`actingcommand_contract::adb_lent::step_job_name`), and the user whose names they are. The adb gate tells
//! by it which programs an external step started. Windows alone, as the steps are.
//!
//! A job is opened to be asked that one question and held no longer: it ends its processes with its last
//! handle, which is not to be one of these.

use actingcommand_contract::adb_lent::{STEP_JOBS, step_job_name};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_HANDLE, GetLastError, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::JobObjects::{IsProcessInJob, OpenJobObjectW};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// The one right to a job the question needs.
const JOB_OBJECT_QUERY: u32 = 0x0004;

/// The number of this thread's last failed call.
fn last_error() -> u32 {
    // SAFETY: reads this thread's last error.
    unsafe { GetLastError() }
}

/// What a call that opens something gave: the handle, or the system's number.
fn held(opened: HANDLE) -> Result<OwnedHandle, u32> {
    if opened.is_null() {
        return Err(last_error());
    }
    // SAFETY: the handle was just opened, is valid and has no other owner.
    Ok(unsafe { OwnedHandle::from_raw_handle(opened) })
}

/// The SID of the user this process runs as, as text; else the system's number.
pub fn current_user_sid() -> Result<String, u32> {
    let mut token: HANDLE = null_mut();
    // SAFETY: this process's pseudo handle, query access and a writable handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(last_error());
    }
    let token = held(token)?;
    let mut needed = 0_u32;
    // SAFETY: no buffer: the call only tells the size and answers a failure, as documented; a size of 0
    // is found at the next call.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed) };
    let mut buffer = vec![0_u64; (needed as usize).div_ceil(size_of::<u64>())];
    // SAFETY: a live token handle and a buffer writable for `needed` bytes, aligned to 8 as a TOKEN_USER
    // needs.
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if read == 0 {
        return Err(last_error());
    }
    // SAFETY: the buffer holds the TOKEN_USER the token wrote, aligned for it.
    let user = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read() };
    let mut text = null_mut::<u16>();
    // SAFETY: the token's SID, which lies in the buffer, and a writable pointer.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
        return Err(last_error());
    }
    // SAFETY: the text the call made, which ends with a NUL, freed once and not used after that.
    unsafe {
        let mut length = 0;
        while text.add(length).read() != 0 {
            length += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(sid)
    }
}

/// The external step's job numbered `number` of the user `user`, opened to be asked who is in it.
fn open(user: &str, number: u32) -> Result<OwnedHandle, u32> {
    let name = step_job_name(user, number)
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    // SAFETY: a NUL-terminated name.
    held(unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, 0, name.as_ptr()) })
}

/// The number of the external step's job of the current user's that the process `process_id` is in, also
/// from a job of its own below that one; `None` for a process of none. The error is the system's number,
/// where it does not say of each such job there is.
pub fn step_job(process_id: u32) -> Result<Option<u32>, u32> {
    let user = current_user_sid()?;
    // SAFETY: takes no pointers.
    let process = held(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) })?;
    let mut untold = None;
    for number in 0..STEP_JOBS {
        let job = match open(&user, number) {
            Ok(job) => job,
            // Nothing has the name, or something that is no job.
            Err(ERROR_FILE_NOT_FOUND | ERROR_INVALID_HANDLE) => continue,
            Err(error) => {
                untold = Some(error);
                continue;
            }
        };
        let mut inside = 0;
        // SAFETY: two live handles opened for it and a writable result.
        let told =
            unsafe { IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &mut inside) };
        if told == 0 {
            untold = Some(last_error());
        } else if inside != 0 {
            return Ok(Some(number));
        }
    }
    untold.map_or(Ok(None), Err)
}

/// Whether the system shows this process the current user's external step's job `number`; else the
/// system's number.
pub fn sees_step_job(number: u32) -> Result<(), u32> {
    open(&current_user_sid()?, number).map(drop)
}
