// SPDX-License-Identifier: AGPL-3.0-only

//! The real adb's process, bound to the guard's: on Windows a job of its own that ends whatever it
//! holds when its last handle closes, which is when the guard ends, however it ends. Without it a
//! program that ends the adb it started would end the guard alone and leave the real one holding
//! its pipes. The job nests in the step's own.

use std::io;
use std::process::{Child, Command};

/// Starts `command` in a job; the job lives as long as the value beside the child. A child that
/// could not be put into it is ended, unless it has ended by itself already.
pub(crate) fn start(command: &mut Command) -> io::Result<(Job, Child)> {
    let job = Job::new()?;
    let mut child = command.spawn()?;
    if let Err(error) = job.hold(&child)
        && child.try_wait()?.is_none()
    {
        child.kill()?;
        child.wait()?;
        return Err(error);
    }
    Ok((job, child))
}

#[cfg(windows)]
pub(crate) struct Job(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Job {
    fn new() -> io::Result<Self> {
        use std::mem::size_of;
        use std::ptr::null;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        // SAFETY: no security attributes and no name: a new, unnamed job.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // From here on its drop closes the handle.
        let job = Self(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: a live job handle and a structure of the size given.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<std::ffi::c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn hold(&self, child: &Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        // SAFETY: a live job handle and the live handle of the child, with every access.
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: a handle `CreateJobObjectW` returned, closed exactly once.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// No job outside Windows, where the Runtime runs no external step.
#[cfg(not(windows))]
pub(crate) struct Job;

#[cfg(not(windows))]
impl Job {
    fn new() -> io::Result<Self> {
        Ok(Self)
    }

    fn hold(&self, _child: &Child) -> io::Result<()> {
        Ok(())
    }
}
