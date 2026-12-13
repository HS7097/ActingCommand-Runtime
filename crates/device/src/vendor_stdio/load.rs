// SPDX-License-Identifier: AGPL-3.0-only

//! FOREIGN-WRITE (FW2; test T5, the workspace guard): the one place in the process that changes
//! its standard streams.
//!
//! A vendor library loads while both Win32 standard slots hold the vendor sink's handle, in
//! `redirect_order::LOAD_SLOTS` order: each slot's value is read, each slot is pointed at the
//! sink, the library loads (a C runtime of its own copies the slots now), and each slot gets back
//! the value it held, on every path out of the load, a failed or panicking load included. FD1 and
//! FD2 are never touched. The caller holds the vendor gate, so no vendor call and no other load
//! runs meanwhile; another thread's own log line written in that moment lands in the sink. The
//! workspace guard of test T5 fails when any other file calls `SetStdHandle`, `_dup2` or
//! `freopen`.

use super::native_facts;
use super::redirect_order::{LOAD_SLOTS, StdStream};
use crate::{
    DeviceError, DeviceResult, MAX_VENDOR_STDIO_STEPS, StdioApi, StdioPhase, StdioReference,
    StdioReferenceFact, StdioStep,
};
use std::ffi::c_void;

const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(std_handle: u32) -> *mut c_void;
    fn SetStdHandle(std_handle: u32, handle: *mut c_void) -> i32;
}

#[link(name = "ucrt")]
unsafe extern "C" {
    fn _get_osfhandle(fd: i32) -> isize;
}

/// FW6: what one load did to the two slots, kept with its library: its steps (each slot read,
/// then pointed at the sink through the sink's descriptor, then given back) and the sink's handle
/// and file identity as the load put them into the slots.
#[derive(Debug, Clone, Default)]
pub(super) struct SlotRecord {
    steps: Vec<StdioStep>,
    sink: Option<StdioReferenceFact>,
}

impl SlotRecord {
    pub(super) fn steps(&self) -> &[StdioStep] {
        &self.steps
    }

    pub(super) fn sink(&self) -> Option<&StdioReferenceFact> {
        self.sink.as_ref()
    }

    fn push(&mut self, step: StdioStep) {
        if self.steps.len() < MAX_VENDOR_STDIO_STEPS {
            self.steps.push(step);
        }
    }
}

/// What the load answered, with the slots' record and whether both slots got their values back.
pub(super) struct Loaded<T> {
    pub(super) value: T,
    pub(super) record: SlotRecord,
    pub(super) given_back: DeviceResult<()>,
}

/// The two slots of one load: the value each held, and whether it still holds the sink.
struct Slots {
    saved: [Option<isize>; 2],
    pointed: [bool; 2],
    record: SlotRecord,
}

impl Slots {
    /// Reads the slot's value (`GetStdHandle`), the one it gets back.
    fn save(&mut self, stream: StdStream) {
        let which = slot(stream);
        let target = table_reference(stream);
        let handle = unsafe { GetStdHandle(which) } as isize;
        let error = (handle == -1).then(native_facts::win32_error);
        let mut step = native_facts::step(
            StdioPhase::Acquire,
            StdioApi::GetStdHandle,
            target,
            None,
            handle as i64,
            error.clone(),
        );
        let owner = native_facts::owned_fd(stream.fd(), standard_reference(stream));
        step.after = Some(native_facts::table_value(
            handle,
            error,
            target,
            Some(&owner),
        ));
        step.related = Some(owner);
        self.record.push(step);
        self.saved[stream.index()] = Some(handle);
    }

    /// Points the slot at the sink: the handle the sink's descriptor `sink` owns
    /// (`_get_osfhandle`), then `SetStdHandle`.
    fn point(&mut self, stream: StdStream, sink: i32) -> DeviceResult<()> {
        let which = slot(stream);
        let target = table_reference(stream);
        let handle = unsafe { _get_osfhandle(sink) };
        let error = (handle == -1).then(native_facts::crt_error);
        let mut step = native_facts::step(
            StdioPhase::Install,
            StdioApi::GetOsfhandle,
            StdioReference::CaptureStdout,
            None,
            handle as i64,
            error.clone(),
        );
        let owner = native_facts::owned_handle(sink, StdioReference::CaptureStdout, handle, error);
        step.after = Some(owner.clone());
        self.record.push(step);
        if self.record.sink.is_none() {
            self.record.sink = Some(owner.clone());
        }
        if handle == -1 {
            return Err(DeviceError::fatal(
                "failed to get the vendor sink's OS handle",
            ));
        }
        self.pointed[stream.index()] = true;
        let returned = unsafe { SetStdHandle(which, handle as *mut c_void) };
        let error = (returned == 0).then(native_facts::win32_error);
        let mut step = native_facts::step(
            StdioPhase::Install,
            StdioApi::SetStdHandle,
            target,
            Some(StdioReference::CaptureStdout),
            i64::from(returned),
            error,
        );
        step.after = Some(native_facts::table(which, target, Some(&owner)));
        self.record.push(step);
        if returned == 0 {
            return Err(DeviceError::fatal(format!(
                "failed to point the vendor {} slot at the sink",
                stream_name(stream)
            )));
        }
        Ok(())
    }

    /// Gives the slot back the value it held (`SetStdHandle`), once, when it was pointed at the
    /// sink.
    fn give_back(&mut self, stream: StdStream) -> DeviceResult<()> {
        if !std::mem::take(&mut self.pointed[stream.index()]) {
            return Ok(());
        }
        let Some(saved) = self.saved[stream.index()] else {
            return Ok(());
        };
        let which = slot(stream);
        let target = table_reference(stream);
        let before = native_facts::table(which, target, self.record.sink.as_ref());
        let returned = unsafe { SetStdHandle(which, saved as *mut c_void) };
        let error = (returned == 0).then(native_facts::win32_error);
        let mut step = native_facts::step(
            StdioPhase::Restore,
            StdioApi::SetStdHandle,
            target,
            Some(target),
            i64::from(returned),
            error,
        );
        step.before = Some(before);
        let owner = native_facts::owned_fd(stream.fd(), standard_reference(stream));
        step.after = Some(native_facts::table(which, target, Some(&owner)));
        step.related = Some(owner);
        self.record.push(step);
        if returned == 0 {
            return Err(DeviceError::fatal(format!(
                "failed to give the vendor {} slot its value back",
                stream_name(stream)
            )));
        }
        Ok(())
    }

    /// Gives back every slot still pointed at the sink; the first failure.
    fn give_back_all(&mut self) -> DeviceResult<()> {
        let mut failure = None;
        for stream in LOAD_SLOTS {
            if let Err(error) = self.give_back(stream) {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl Drop for Slots {
    /// A load that panicked: every slot still pointed at the sink gets its value back. Nothing can
    /// be reported from here; the panic is the load's failure.
    fn drop(&mut self) {
        let _unreported = self.give_back_all();
    }
}

/// FW2: runs `load` while both Win32 standard slots hold the handle the sink's descriptor `sink`
/// owns, and gives each slot back the value it held, on every path out. A slot that cannot be
/// pointed at the sink runs no load: a library's runtime would copy another value. The caller
/// holds the vendor gate.
pub(super) fn with_sink_in_slots<T>(
    sink: i32,
    load: impl FnOnce() -> T,
) -> DeviceResult<Loaded<T>> {
    let mut slots = Slots {
        saved: [None; 2],
        pointed: [false; 2],
        record: SlotRecord::default(),
    };
    for stream in LOAD_SLOTS {
        slots.save(stream);
    }
    for stream in LOAD_SLOTS {
        if let Err(error) = slots.point(stream, sink) {
            return Err(match slots.give_back_all() {
                Ok(()) => error,
                Err(failure) => {
                    DeviceError::fatal(format!("{}; {}", error.message(), failure.message()))
                }
            });
        }
    }
    let value = load();
    let given_back = slots.give_back_all();
    Ok(Loaded {
        value,
        record: std::mem::take(&mut slots.record),
        given_back,
    })
}

const fn slot(stream: StdStream) -> u32 {
    match stream {
        StdStream::Stdout => STD_OUTPUT_HANDLE,
        StdStream::Stderr => STD_ERROR_HANDLE,
    }
}

const fn stream_name(stream: StdStream) -> &'static str {
    match stream {
        StdStream::Stdout => "stdout",
        StdStream::Stderr => "stderr",
    }
}

const fn standard_reference(stream: StdStream) -> StdioReference {
    match stream {
        StdStream::Stdout => StdioReference::Stdout,
        StdStream::Stderr => StdioReference::Stderr,
    }
}

const fn table_reference(stream: StdStream) -> StdioReference {
    match stream {
        StdStream::Stdout => StdioReference::Win32Stdout,
        StdStream::Stderr => StdioReference::Win32Stderr,
    }
}
