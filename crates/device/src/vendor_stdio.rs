// SPDX-License-Identifier: AGPL-3.0-only

//! The vendor capture library's standard output (FOREIGN-WRITE, the coordinator's ruling of
//! 2026-12-13).
//!
//! - FW1: the library is loaded once for its path in the process and stays loaded until the
//!   process ends ([`vendor_library`]); a worker's close lets go of it and unloads nothing.
//! - FW2: its load is the one moment the process changes its standard streams (`load.rs`): both
//!   Win32 standard slots hold the handle of the vendor sink, a file the process opens for
//!   appending, never inheritable, and never closes, and each slot gets back the value it held
//!   once the library is loaded. A C runtime of the library's own that copies the slots while it
//!   loads keeps writing into the sink, whatever handles the process opens and closes later.
//! - FW3: FD1, FD2 and the two slots are never changed otherwise; the logs the process was started
//!   with stay open and in place.
//! - FW4: one vendor call at a time passes the process-wide gate (Workflow #411 A36a), and a load
//!   waits there too. A call's text is what the sink grew by between the call's begin and its end,
//!   read by offset through a handle of its own, at most [`VENDOR_STDIO_TEXT_LIMIT`] bytes, its
//!   last; the bytes before them are counted.
//! - FW5: past its bound (1 MiB) the sink is cut back to empty when a call ends, inside the gate.
//! - FW6: a session's close checks that the handle its library's load put into the slots is still
//!   the sink (its file identity), in the session's facts.
//! - Fix round 1 (the coordinator's ruling of 2026-12-13, X1 to X8): a cut back that fails fails
//!   no call and no load, and is tried again when the next call ends (X1); a library taken again
//!   whose file at its path is no longer the one it loaded is a warning, once per state of the
//!   file (X3); the sink in the system's temporary directory is deleted when the process ends
//!   (X4); a close that finds the sink moved is a warning too (X5); the sink's three handles must
//!   be one file (X7). The warnings wait in the process until the host takes them
//!   ([`take_vendor_output_warnings`]) and writes each as its daemon lines and a Warning record.

use crate::{DeviceError, DeviceResourceCloseOutcome, DeviceResult};
use actingcommand_contract::outcome::Outcome;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

#[cfg(test)]
mod gate_411_a36a;
// #503 OPEN-CAUSE (0.12.110): a vendor call's refusal names the wait that expired, and a paired
// open's probe step names it `vendor_stdio_busy`.
#[cfg(all(test, windows))]
mod gate_503_oc;
// FOREIGN-WRITE tests T2 to T4.
#[cfg(test)]
mod gate_foreign_write;
// FOREIGN-WRITE (FW2): the only place that changes the process's standard streams.
#[cfg(windows)]
mod load;
#[cfg(windows)]
mod native_facts;
#[cfg(any(windows, test))]
mod redirect_order;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VendorStdioCapture {
    pub stdout: String,
    pub stderr: String,
}

impl VendorStdioCapture {
    pub fn is_empty(&self) -> bool {
        self.stdout.is_empty() && self.stderr.is_empty()
    }
}

/// FW4: the text one vendor call, or a library's load, wrote into the sink. Both standard slots
/// held the one sink, so the text is the capture's `stdout` and its `stderr` stays empty.
/// `dropped` counts the bytes before the text that the bound left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct VendorCallText {
    pub(crate) capture: VendorStdioCapture,
    pub(crate) dropped: u64,
}

/// FW4 (Workflow #191 H): the most text one vendor call keeps, its last bytes; a Nemu worker's log
/// keeps at most as much between two frames.
pub(crate) const VENDOR_STDIO_TEXT_LIMIT: usize = 64 * 1024;

/// FW5: past this many bytes the sink is cut back to empty when a vendor call ends.
#[cfg(windows)]
const VENDOR_SINK_BOUND: u64 = 1024 * 1024;

/// FW4: the part of the sink one call wrote, `(from, dropped)`: the call began when the sink was
/// `start` bytes long and ends at `end`; at most its last `limit` bytes are read, from `from`, and
/// the `dropped` bytes before them are counted. A sink shorter than `start` was cut back
/// meanwhile, so the call's part begins at its start.
#[cfg(any(windows, test))]
fn call_window(start: u64, end: u64, limit: u64) -> (u64, u64) {
    let start = if end < start { 0 } else { start };
    let from = end.saturating_sub(limit).max(start);
    (from, from - start)
}

/// FW2, FW6: what the daemon's start found and opened: whether the process's standard output and
/// standard error are valid handles (`file`, `pipe`, `char`; `absent`, `invalid`, `unknown`), and
/// whether the vendor sink opened. Its text is the start's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorOutputStart {
    stdout: &'static str,
    stderr: &'static str,
    sink: Result<(), String>,
}

impl std::fmt::Display for VendorOutputStart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "stdout={} stderr={} sink=",
            self.stdout, self.stderr
        )?;
        match &self.sink {
            Ok(()) => formatter.write_str("open"),
            Err(reason) => write!(formatter, "unavailable ({reason})"),
        }
    }
}

/// FW2, FW5, FW6: the daemon's start, under its owner lock and before any device opens. It reads
/// whether the process's two standard handles are valid and opens the vendor sink, the file
/// `vendor-output.log` in `state_root`, emptied: nothing reads it across restarts. A sink this
/// cannot open is the answer's reason and (X4) the warning `vendor_output_sink_in_temp`; a library
/// loaded later then opens one in the system's temporary directory, as a process other than the
/// daemon does.
pub fn open_vendor_output_sink(state_root: &Path) -> VendorOutputStart {
    #[cfg(windows)]
    {
        imp::open_daemon_sink(state_root)
    }
    #[cfg(not(windows))]
    {
        let _ = state_root;
        VendorOutputStart {
            stdout: "unknown",
            stderr: "unknown",
            sink: Err("the vendor library runs on Windows only".to_owned()),
        }
    }
}

/// Workflow #434 LAB-5B5 (`lab vendor-stdio-selftest`), FOREIGN-WRITE's way: a sink of its own in
/// the system's temporary directory, both Win32 standard slots pointed at it as a library's load
/// points them (`load.rs`), the two diagnostic lines written through the slots meanwhile, the
/// slots given back, and the lines read back from the sink. Both slots hold one sink, so both
/// lines are the capture's `stdout`. The sink's file is deleted afterwards; its write handle stays
/// open until the process ends, as every sink's (FW2).
pub fn vendor_stdio_session_diagnostic() -> DeviceResult<VendorStdioCapture> {
    #[cfg(windows)]
    {
        imp::selftest()
    }
    #[cfg(not(windows))]
    {
        Ok(VendorStdioCapture::default())
    }
}

#[cfg(windows)]
fn write_vendor_stdio_diagnostic_noise() -> DeviceResult<()> {
    imp::write_win32_handle(imp::STD_OUTPUT_HANDLE, b"nemu dll init stdout diagnostic\n")?;
    imp::write_win32_handle(imp::STD_ERROR_HANDLE, b"nemu dll init stderr diagnostic\n")
}

/// Fix round 1: the warnings about the vendor output the process gave and the host has not taken
/// yet, at most [`MAX_UNTAKEN_VENDOR_OUTPUT_WARNINGS`] (a process without a host, the Lab, keeps
/// the first ones and gives them nowhere).
static VENDOR_OUTPUT_WARNINGS: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());

#[cfg(windows)]
const MAX_UNTAKEN_VENDOR_OUTPUT_WARNINGS: usize = 64;

/// Fix round 1: keeps `warning` until the host takes it. Nothing fails for it.
#[cfg(windows)]
fn warn(warning: Outcome) {
    let mut untaken = VENDOR_OUTPUT_WARNINGS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if untaken.len() < MAX_UNTAKEN_VENDOR_OUTPUT_WARNINGS {
        untaken.push(warning);
    }
}

/// Fix round 1 (`contracts/nemu-owned-resource-close.md`, "Vendor output"): the warnings about
/// the vendor output given since the last call, in order: `vendor_output_cut_refused` (X1),
/// `vendor_library_changed` (X3), `vendor_output_sink_in_temp` (X4), `vendor_output_sink_moved`
/// (X5). The host takes them at its start and at each tick of its sweep and writes each as its
/// daemon lines and a Warning `runtime.failed` record.
pub fn take_vendor_output_warnings() -> Vec<Outcome> {
    std::mem::take(
        &mut *VENDOR_OUTPUT_WARNINGS
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    )
}

/// X5: the first close of the process that found the sink moved gives the warning
/// `vendor_output_sink_moved`; a later close finds the same state and gives none.
#[cfg(windows)]
fn warn_sink_moved() {
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !WARNED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        warn(Outcome::new(
            crate::codes::VendorOutputCode::VendorOutputSinkMoved,
        ));
    }
}

/// FW1: a vendor library, loaded once for its path in the process and never freed, so no worker's
/// close unloads it and a C runtime it carries keeps the handles it copied at its load.
pub(crate) struct VendorLibrary {
    path: PathBuf,
    library: libloading::Library,
    /// FW6: what its load did to the two Win32 standard slots.
    #[cfg(windows)]
    slots: load::SlotRecord,
    /// X3: the file at `path` as the load read it, and the last other state of it a take warned
    /// about.
    #[cfg(windows)]
    file: imp::LibraryFile,
    #[cfg(windows)]
    warned_file: Mutex<Option<imp::LibraryFile>>,
}

impl VendorLibrary {
    pub(crate) fn library(&self) -> &libloading::Library {
        &self.library
    }
}

/// FW1: every vendor library the process loaded, by path; each lives until the process ends. A
/// new path (the emulator was updated) loads its own.
static LIBRARIES: Mutex<Vec<&'static VendorLibrary>> = Mutex::new(Vec::new());

/// The library the process loaded for `path`, taken again: on Windows (X3) its file is checked
/// first.
fn loaded_library(path: &Path) -> Option<&'static VendorLibrary> {
    let library = LIBRARIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .copied()
        .find(|library| library.path == path)?;
    #[cfg(windows)]
    check_library_file(library);
    Some(library)
}

/// X3: the library stays loaded until the process ends, so an emulator updated in place keeps
/// using the copy loaded before. Each take compares the file at the library's path (its file
/// identity, length and last write time) with what the load read: another state is the warning
/// `vendor_library_changed`, once for each state; the take goes on with the loaded copy.
#[cfg(windows)]
fn check_library_file(library: &VendorLibrary) {
    let now = imp::LibraryFile::at(&library.path);
    if now == library.file {
        return;
    }
    let mut warned = library
        .warned_file
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if warned.as_ref() == Some(&now) {
        return;
    }
    *warned = Some(now);
    drop(warned);
    warn(Outcome::new(
        crate::codes::VendorOutputCode::VendorLibraryChanged,
    ));
}

/// FW1: keeps `library` until the process ends.
fn keep_library(library: VendorLibrary) -> &'static VendorLibrary {
    let library: &'static VendorLibrary = Box::leak(Box::new(library));
    LIBRARIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(library);
    library
}

fn load_refused(path: &Path, error: &libloading::Error) -> DeviceError {
    DeviceError::fatal(format!(
        "Nemu IPC unavailable: failed to load {}: {error}",
        path.display()
    ))
}

/// FW1, FW2: the vendor library at `path`: the one the process loaded for this path, else loaded
/// now (on Windows inside the gate, both standard slots holding the sink) and kept; with the text
/// its load wrote into the sink (none when it was loaded before). A wait at the gate past its
/// bound is `vendor_stdio_redirect_busy`; a library that does not load is `Nemu IPC unavailable:
/// failed to load …`.
pub(crate) fn vendor_library(
    path: &Path,
) -> DeviceResult<(&'static VendorLibrary, VendorCallText)> {
    if let Some(library) = loaded_library(path) {
        return Ok((library, VendorCallText::default()));
    }
    #[cfg(windows)]
    {
        imp::load_library(path)
    }
    #[cfg(not(windows))]
    {
        // SAFETY: the configured vendor library; loading it runs its initialization.
        let library = unsafe { libloading::Library::new(path) }
            .map_err(|error| load_refused(path, &error))?;
        Ok((
            keep_library(VendorLibrary {
                path: path.to_path_buf(),
                library,
            }),
            VendorCallText::default(),
        ))
    }
}

/// One Nemu worker's vendor calls (FW4) and, at its close, the check of FW6.
#[cfg(windows)]
pub(crate) struct VendorStdioSession {
    sink: &'static imp::VendorSink,
    library: Option<&'static VendorLibrary>,
    facts: crate::VendorStdioFacts,
    call: Option<VendorCall>,
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

/// A vendor call in progress: the gate it holds and the sink's length when it began.
#[cfg(windows)]
struct VendorCall {
    _gate: RedirectGateTicket,
    start: u64,
}

#[cfg(windows)]
impl VendorStdioSession {
    /// The session of the calls on one connection to `library` (`None`: a test's connection, no
    /// library loaded). It holds nothing between two calls.
    pub(crate) fn start(library: Option<&'static VendorLibrary>) -> DeviceResult<Self> {
        Ok(Self {
            sink: imp::process_sink()?,
            library,
            facts: crate::VendorStdioFacts::new(),
            call: None,
            close_result: None,
        })
    }

    fn open(&self) -> DeviceResult<()> {
        if self.close_result.is_some() {
            return Err(DeviceError::fatal("vendor stdio session is closed"));
        }
        Ok(())
    }

    /// Begins one vendor call: takes the process-wide gate, waiting at most 3 s, and notes where
    /// the sink ends. A call already begun begins nothing.
    pub(crate) fn resume(&mut self) -> DeviceResult<()> {
        self.resume_within(VENDOR_STDIO_GATE_WAIT)
    }

    /// Workflow #411 A36a: a wait at the gate longer than `bound` fails with
    /// `vendor_stdio_redirect_busy` and begins no call.
    fn resume_within(&mut self, bound: std::time::Duration) -> DeviceResult<()> {
        self.open()?;
        if self.call.is_some() {
            return Ok(());
        }
        let gate = stdio_gate().enter(bound)?;
        let start = self.sink.length()?;
        self.call = Some(VendorCall { _gate: gate, start });
        Ok(())
    }

    /// FW4: the text the call in progress wrote into the sink so far; none when no call is in
    /// progress.
    pub(crate) fn snapshot(&mut self) -> DeviceResult<VendorCallText> {
        self.open()?;
        match &self.call {
            Some(call) => self.sink.call_text(call.start),
            None => Ok(VendorCallText::default()),
        }
    }

    /// Ends the call in progress: the sink is cut back to empty past its bound (FW5), then the
    /// gate opens. X1: a cut that fails is not this call's failure; the call ends as it would
    /// without the cut, and the next call's end tries again. No call in progress: nothing.
    pub(crate) fn suspend(&mut self) -> DeviceResult<()> {
        self.open()?;
        let Some(call) = self.call.take() else {
            return Ok(());
        };
        self.sink.cut_back_past_bound();
        drop(call);
        Ok(())
    }

    /// FW7: ends a call in progress without reading it, so the gate opens; for a worker whose
    /// state is kept and never dropped.
    pub(crate) fn abandon_call(&mut self) {
        self.call.take();
    }

    /// The session's close, once (repeated closes answer the first's result): a call still in
    /// progress ends, so the gate opens, and the facts are what its library's load did to the
    /// slots, then the check of FW6: the handle that load put into the slots, as it is now,
    /// beside the load's record of it. X5: a check that found the sink moved is also the warning
    /// `vendor_output_sink_moved`; the close does not fail for it.
    pub(crate) fn finish(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        self.call.take();
        let mut facts = self.facts.clone();
        let mut loaded = None;
        if let Some(library) = self.library {
            for step in library.slots.steps() {
                facts.push(step.clone());
            }
            loaded = library.slots.sink();
        }
        if self.sink.check(loaded, &mut facts) {
            warn_sink_moved();
        }
        let result =
            Ok(DeviceResourceCloseOutcome::confirmed(1)
                .with_vendor_stdio(std::sync::Arc::new(facts)));
        self.close_result = Some(result.clone());
        result
    }

    #[cfg(test)]
    pub(crate) fn in_call(&self) -> bool {
        self.call.is_some()
    }
}

#[cfg(not(windows))]
pub(crate) struct VendorStdioSession {
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

#[cfg(not(windows))]
impl VendorStdioSession {
    pub(crate) fn start(_library: Option<&'static VendorLibrary>) -> DeviceResult<Self> {
        Ok(Self { close_result: None })
    }

    pub(crate) fn snapshot(&mut self) -> DeviceResult<VendorCallText> {
        Ok(VendorCallText::default())
    }

    pub(crate) fn suspend(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    pub(crate) fn resume(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    pub(crate) fn abandon_call(&mut self) {}

    pub(crate) fn finish(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        let result = Ok(DeviceResourceCloseOutcome::confirmed(0));
        self.close_result = Some(result.clone());
        result
    }
}

/// Workflow #411 A36a: how long a vendor library call or load waits at the process-wide gate
/// while another holds it. Longer than one vendor call holds it, shorter than the Nemu worker's
/// default request timeout (`DEFAULT_CAPTURE_TIMEOUT`, 5 s), so the waiting call answers
/// `vendor_stdio_redirect_busy` before its owner stops waiting for it.
#[cfg(windows)]
const VENDOR_STDIO_GATE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Workflow #411 A36a, FOREIGN-WRITE (FW4): at most one vendor library call, or one load, is in
/// progress in the process, across all threads and sessions. A caller waits for the holder to
/// leave, at most for its bound; a longer wait fails with `vendor_stdio_redirect_busy` and the
/// caller begins nothing.
#[cfg(windows)]
struct RedirectGate {
    state: std::sync::Mutex<RedirectGateState>,
    changed: std::sync::Condvar,
}

#[cfg(windows)]
struct RedirectGateState {
    held: bool,
    /// Callers waiting at the gate now.
    waiting: usize,
}

/// The gate held by one call or load; dropping it lets the next caller in. Nothing keeps it past
/// its holder: a call's ticket lives in its session's call in progress, a load's on its stack
/// (FW7).
#[cfg(windows)]
struct RedirectGateTicket(&'static RedirectGate);

#[cfg(windows)]
impl Drop for RedirectGateTicket {
    fn drop(&mut self) {
        let mut state = self.0.lock_state();
        state.held = false;
        drop(state);
        self.0.changed.notify_all();
    }
}

#[cfg(windows)]
impl RedirectGate {
    const fn new() -> Self {
        Self {
            state: std::sync::Mutex::new(RedirectGateState {
                held: false,
                waiting: 0,
            }),
            changed: std::sync::Condvar::new(),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RedirectGateState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn enter(&'static self, bound: std::time::Duration) -> DeviceResult<RedirectGateTicket> {
        let mut state = self.lock_state();
        state.waiting += 1;
        self.changed.notify_all();
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, bound, |state| state.held)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.waiting -= 1;
        if state.held {
            return Err(crate::DeviceError::transient(format!(
                "{}: another vendor library call or load held the process's vendor gate for more than {} ms ({} other callers waiting)",
                crate::codes::VendorStdioCode::VendorStdioRedirectBusy.as_str(),
                bound.as_millis(),
                state.waiting
            ))
            .with_wait_expired(crate::DeviceWaitExpired::VendorStdioGate));
        }
        state.held = true;
        Ok(RedirectGateTicket(self))
    }

    /// Waits at most `bound` until `count` callers wait at the gate.
    #[cfg(test)]
    fn wait_for_waiters(&self, count: usize, bound: std::time::Duration) -> bool {
        let state = self.lock_state();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, bound, |state| state.waiting < count)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.waiting >= count
    }
}

#[cfg(windows)]
fn stdio_gate() -> &'static RedirectGate {
    static GATE: RedirectGate = RedirectGate::new();
    &GATE
}

#[cfg(windows)]
mod imp {
    use super::{
        VENDOR_SINK_BOUND, VENDOR_STDIO_GATE_WAIT, VENDOR_STDIO_TEXT_LIMIT, VendorCallText,
        VendorLibrary, VendorOutputStart, VendorStdioCapture, call_window, keep_library, load,
        load_refused, loaded_library, native_facts, stdio_gate, warn,
    };
    use crate::codes::VendorOutputCode;
    use crate::{
        DeviceError, DeviceResult, StdioApi, StdioFact, StdioFileIdentity, StdioPhase,
        StdioReference, StdioReferenceFact, VendorStdioFacts,
    };
    use actingcommand_contract::outcome::Outcome;
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{FileExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock, PoisonError};
    use std::time::{Duration, Instant, SystemTime};

    pub(super) const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    pub(super) const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const O_NOINHERIT: i32 = 0x0080;
    const O_BINARY: i32 = 0x8000;
    /// A write through a handle with only this data right lands at the file's end, wherever
    /// the file was cut back to.
    const FILE_APPEND_DATA: u32 = 0x0004;
    const FILE_READ_ATTRIBUTES: u32 = 0x0080;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    /// X4: the right a handle opened to be deleted at its close needs, and that flag.
    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    /// Reading, writing and deleting shared (`FILE_SHARE_READ | FILE_SHARE_WRITE |
    /// FILE_SHARE_DELETE`).
    const SHARE_ALL: u32 = 0x0007;
    /// FW5: the sink's file in the daemon's state root.
    const SINK_FILE: &str = "vendor-output.log";
    /// X1: a refused cut back gives its warning at most this often; the refusals between two
    /// warnings are counted in the next.
    const CUT_REFUSAL_WARNING_EVERY: Duration = Duration::from_secs(10 * 60);
    /// X1, X6: what a cut back answers while another process maps the file
    /// (`ERROR_USER_MAPPED_FILE`), as a test's refused cut answers.
    #[cfg(test)]
    const ERROR_USER_MAPPED_FILE: i32 = 1224;

    #[cfg(test)]
    thread_local! {
        /// X1, X6: the next cut back this thread makes is refused, as while another process
        /// maps the file.
        pub(super) static REFUSE_NEXT_CUT: std::cell::Cell<bool> = const {
            std::cell::Cell::new(false)
        };
    }

    #[link(name = "ucrt")]
    unsafe extern "C" {
        fn _open_osfhandle(handle: isize, flags: i32) -> i32;
        fn _get_osfhandle(fd: i32) -> isize;
        fn _close(fd: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn GetFileType(handle: *mut c_void) -> u32;
        fn GetLastError() -> u32;
        fn SetLastError(code: u32);
        fn WriteFile(
            handle: *mut c_void,
            buffer: *const c_void,
            bytes_to_write: u32,
            bytes_written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }

    /// FW2: the vendor sink: one file, opened empty, and three handles to it that are never
    /// closed: the append-only one a library's load puts into both standard slots (owned by a CRT
    /// descriptor, not inheritable), one that only reads it, by offset (FW4), and one that cuts it
    /// back (FW5).
    pub(super) struct VendorSink {
        writer: i32,
        /// FW6: the writer's handle and file identity when the sink opened.
        opened: StdioReferenceFact,
        reader: File,
        cutter: File,
        /// X1: the cuts back that failed.
        refusals: Mutex<CutRefusals>,
    }

    /// X1: the cuts back that failed since the last warning, and when that warning was given.
    #[derive(Default)]
    struct CutRefusals {
        unwarned: u64,
        warned_at: Option<Instant>,
    }

    impl VendorSink {
        /// Opens the sink at `path`, emptied (`CREATE_ALWAYS`); X4: with `delete_on_close`, the
        /// file goes when the process's last handle to it closes, at the process's end.
        fn open(path: &Path, delete_on_close: bool) -> std::io::Result<Self> {
            use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
            use windows_sys::Win32::Storage::FileSystem::{
                CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            let wide = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let (delete, delete_flag) = if delete_on_close {
                (DELETE, FILE_FLAG_DELETE_ON_CLOSE)
            } else {
                (0, 0)
            };
            // Null security attributes: the handle is not inheritable. Reading, writing and
            // deleting stay shared, so the reader and the cutter can open the file too.
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE | delete,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    CREATE_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL | delete_flag,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(std::io::Error::last_os_error());
            }
            let writer = unsafe { _open_osfhandle(handle as isize, O_BINARY | O_NOINHERIT) };
            if writer < 0 {
                // No load has seen this handle yet, so it can still be closed.
                let closed = unsafe { CloseHandle(handle) };
                return Err(std::io::Error::other(if closed == 0 {
                    "the C runtime refused the vendor sink's handle, and closing it failed"
                } else {
                    "the C runtime refused the vendor sink's handle"
                }));
            }
            let opened = native_facts::owned_fd(writer, StdioReference::CaptureStdout);
            let others = OpenOptions::new()
                .read(true)
                .open(path)
                .and_then(|reader| {
                    // Reading too, so its file identity can be read (X7).
                    OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(path)
                        .map(|cutter| (reader, cutter))
                })
                .and_then(|(reader, cutter)| {
                    // X7: the reader and the cutter were opened by the path after the writer;
                    // either on another file is a sink that did not open.
                    if another_file(&opened.file_identity, reader.as_raw_handle())
                        || another_file(&opened.file_identity, cutter.as_raw_handle())
                    {
                        return Err(std::io::Error::other(
                            "the vendor sink's reading or cutting handle is another file",
                        ));
                    }
                    Ok((reader, cutter))
                });
            let (reader, cutter) = match others {
                Ok(others) => others,
                Err(error) => {
                    // No load has seen the writer yet, so it can still be closed.
                    if unsafe { _close(writer) } != 0 {
                        return Err(std::io::Error::other(format!(
                            "{error}; closing the vendor sink's write handle failed"
                        )));
                    }
                    return Err(error);
                }
            };
            Ok(Self {
                opened,
                writer,
                reader,
                cutter,
                refusals: Mutex::default(),
            })
        }

        pub(super) const fn writer(&self) -> i32 {
            self.writer
        }

        #[cfg(test)]
        pub(super) const fn opened(&self) -> &StdioReferenceFact {
            &self.opened
        }

        pub(super) fn length(&self) -> DeviceResult<u64> {
            self.reader
                .metadata()
                .map(|metadata| metadata.len())
                .map_err(|error| {
                    DeviceError::fatal(format!("failed to read the vendor sink's length: {error}"))
                })
        }

        /// FW4: what the sink grew by since it was `start` bytes long, at most its last
        /// `VENDOR_STDIO_TEXT_LIMIT` bytes, the bytes before them counted.
        pub(super) fn call_text(&self, start: u64) -> DeviceResult<VendorCallText> {
            let end = self.length()?;
            let (from, dropped) = call_window(start, end, VENDOR_STDIO_TEXT_LIMIT as u64);
            let bytes = self.read(from, end)?;
            Ok(VendorCallText {
                capture: VendorStdioCapture {
                    stdout: String::from_utf8_lossy(&bytes).into_owned(),
                    stderr: String::new(),
                },
                dropped,
            })
        }

        fn read(&self, from: u64, end: u64) -> DeviceResult<Vec<u8>> {
            let length = usize::try_from(end.saturating_sub(from)).map_err(|_| {
                DeviceError::fatal("the vendor sink's text exceeds the address space")
            })?;
            let mut bytes = vec![0; length];
            let mut filled = 0;
            while filled < length {
                let read = self
                    .reader
                    .seek_read(&mut bytes[filled..], from + filled as u64)
                    .map_err(|error| {
                        DeviceError::fatal(format!("failed to read the vendor sink: {error}"))
                    })?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            bytes.truncate(filled);
            Ok(bytes)
        }

        /// FW5: past its bound the sink is cut back to empty. Called inside the gate once a call
        /// or a load ended, so no vendor call is in progress; the append-only writer's next text
        /// lands at the new end. X1: the bound is soft. A cut that fails (its length unread, or
        /// the cut refused while another process maps the file or a scanner holds it) fails
        /// nothing and answers nothing: it is counted, given as the warning
        /// `vendor_output_cut_refused` at most once per [`CUT_REFUSAL_WARNING_EVERY`] with the
        /// refusals since the last, and the next end of a call or a load tries again.
        pub(super) fn cut_back_past_bound(&self) {
            let cut = self.reader.metadata().and_then(|metadata| {
                if metadata.len() <= VENDOR_SINK_BOUND {
                    Ok(())
                } else {
                    self.cut()
                }
            });
            if let Err(error) = cut {
                self.cut_refused(&error);
            }
        }

        /// FW5: cuts the file back to empty.
        fn cut(&self) -> std::io::Result<()> {
            #[cfg(test)]
            if REFUSE_NEXT_CUT.replace(false) {
                return Err(std::io::Error::from_raw_os_error(ERROR_USER_MAPPED_FILE));
            }
            self.cutter.set_len(0)
        }

        /// X1: one cut that failed with `error`.
        fn cut_refused(&self, error: &std::io::Error) {
            let mut refusals = self.refusals.lock().unwrap_or_else(PoisonError::into_inner);
            refusals.unwarned = refusals.unwarned.saturating_add(1);
            let now = Instant::now();
            if refusals
                .warned_at
                .is_some_and(|at| now.saturating_duration_since(at) < CUT_REFUSAL_WARNING_EVERY)
            {
                return;
            }
            let mut warning =
                Outcome::new(VendorOutputCode::VendorOutputCutRefused).count(refusals.unwarned);
            if let Some(code) = error.raw_os_error() {
                warning = warning.os_error(code);
            }
            refusals.unwarned = 0;
            refusals.warned_at = Some(now);
            drop(refusals);
            warn(warning);
        }

        /// FW6: the check at a session's close: the writer's handle as it is now (`after`: its
        /// handle, flags and file identity), beside the load's record of it (`related`; the
        /// sink's own at its open when the session loaded no library). A close step reading the
        /// sink's descriptor (`get_osfhandle` of `capture_stdout`). X5: whether the sink moved,
        /// read from the step as the record's reader reads it (`VendorStdioFacts::sink_moved` of
        /// the contract): the check failed, the handle no longer answers, or its number or file
        /// identity differs from the load's.
        pub(super) fn check(
            &self,
            loaded: Option<&StdioReferenceFact>,
            facts: &mut VendorStdioFacts,
        ) -> bool {
            let handle = unsafe { _get_osfhandle(self.writer) };
            let error = (handle == -1).then(native_facts::crt_error);
            let mut step = native_facts::step(
                StdioPhase::Close,
                StdioApi::GetOsfhandle,
                StdioReference::CaptureStdout,
                None,
                handle as i64,
                error.clone(),
            );
            let now = native_facts::owned_handle(
                self.writer,
                StdioReference::CaptureStdout,
                handle,
                error,
            );
            let loaded = loaded.unwrap_or(&self.opened);
            let moved = step.error.is_some()
                || !matches!(now.flags, StdioFact::Known(_))
                || now.handle != loaded.handle
                || now.file_identity != loaded.file_identity;
            step.after = Some(now);
            step.related = Some(loaded.clone());
            facts.push(step);
            moved
        }
    }

    /// X7: whether `handle` is another file than the sink's writer (`sink`, its file identity).
    /// Only two known identities that differ say so: a file system without file IDs tells
    /// nothing, and nothing is refused for it.
    fn another_file(sink: &StdioFact<StdioFileIdentity>, handle: *mut c_void) -> bool {
        match (sink, native_facts::file_identity(handle)) {
            (StdioFact::Known(sink), StdioFact::Known(other)) => *sink != other,
            _ => false,
        }
    }

    /// X3: the file at a vendor library's path, as a load or a later take reads it: its file
    /// identity, length and last write time (`None` when the system gives none), or the OS error
    /// of the read that failed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) enum LibraryFile {
        Read {
            identity: StdioFact<StdioFileIdentity>,
            length: u64,
            written: Option<SystemTime>,
        },
        Unreadable {
            os_error: Option<i32>,
        },
    }

    impl LibraryFile {
        /// The file at `path` now, opened only to read its attributes, every sharing allowed.
        pub(super) fn at(path: &Path) -> Self {
            let read = OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(SHARE_ALL)
                .open(path)
                .and_then(|file| file.metadata().map(|metadata| (file, metadata)));
            match read {
                Ok((file, metadata)) => Self::Read {
                    identity: native_facts::file_identity(file.as_raw_handle()),
                    length: metadata.len(),
                    written: metadata.modified().ok(),
                },
                Err(error) => Self::Unreadable {
                    os_error: error.raw_os_error(),
                },
            }
        }
    }

    /// FW2: the process's sink: the daemon's, opened by its start in the state root, or (a
    /// process other than the daemon, or a daemon whose own did not open) one opened in the
    /// system's temporary directory when it is first needed, deleted when the process ends (X4).
    /// Either is opened once: a sink that opened in neither place stays unavailable until the
    /// process restarts, and every library load fails meanwhile.
    static SINK: OnceLock<Result<VendorSink, String>> = OnceLock::new();

    pub(super) fn process_sink() -> DeviceResult<&'static VendorSink> {
        SINK.get_or_init(|| {
            let path = std::env::temp_dir().join(format!(
                "actingcommand-vendor-output-{}.log",
                std::process::id()
            ));
            VendorSink::open(&path, true).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|reason| DeviceError::fatal(format!("vendor output sink unavailable: {reason}")))
    }

    pub(super) fn open_daemon_sink(state_root: &Path) -> VendorOutputStart {
        let stdout = standard_handle_state(STD_OUTPUT_HANDLE);
        let stderr = standard_handle_state(STD_ERROR_HANDLE);
        let (sink, os_error) = match daemon_sink(&state_root.join(SINK_FILE)) {
            Ok(sink) => (
                SINK.set(Ok(sink))
                    .map_err(|_| "another vendor sink was open already".to_owned()),
                None,
            ),
            Err(error) => (Err(error.to_string()), error.raw_os_error()),
        };
        if sink.is_err() {
            // X4: the start's line says why; the warning says it in the daemon's log too.
            let mut warning = Outcome::new(VendorOutputCode::VendorOutputSinkInTemp);
            if let Some(code) = os_error {
                warning = warning.os_error(code);
            }
            warn(warning);
        }
        VendorOutputStart {
            stdout,
            stderr,
            sink,
        }
    }

    /// FW5: the daemon's sink at `path`, emptied (a file a run before left starts empty), kept on
    /// disk when the process ends.
    pub(super) fn daemon_sink(path: &Path) -> std::io::Result<VendorSink> {
        VendorSink::open(path, false)
    }

    /// FW6: one standard handle of the process, as the start's line names it.
    fn standard_handle_state(which: u32) -> &'static str {
        let handle = unsafe { GetStdHandle(which) };
        if handle.is_null() {
            return "absent";
        }
        if handle as isize == -1 {
            return "invalid";
        }
        unsafe { SetLastError(0) };
        match unsafe { GetFileType(handle) } {
            1 => "file",
            2 => "char",
            3 => "pipe",
            _ if unsafe { GetLastError() } != 0 => "invalid",
            _ => "unknown",
        }
    }

    /// FW1, FW2: loads the library at `path` inside the gate, both standard slots holding the
    /// sink, and keeps it, also when giving the slots back failed (that failure is the answer
    /// then); with the text its load wrote into the sink. X3: the file at `path` is read right
    /// after the load, what later takes compare with. X1: the cut back after the load fails no
    /// load.
    pub(super) fn load_library(
        path: &Path,
    ) -> DeviceResult<(&'static VendorLibrary, VendorCallText)> {
        let sink = process_sink()?;
        let _gate = stdio_gate().enter(VENDOR_STDIO_GATE_WAIT)?;
        if let Some(library) = loaded_library(path) {
            return Ok((library, VendorCallText::default()));
        }
        let start = sink.length()?;
        // SAFETY: the configured vendor library; loading it runs its initialization.
        let loaded =
            load::with_sink_in_slots(sink.writer(), || unsafe { libloading::Library::new(path) })?;
        let library = match (loaded.value, loaded.given_back) {
            (Ok(library), given_back) => {
                let library = keep_library(VendorLibrary {
                    path: path.to_path_buf(),
                    library,
                    slots: loaded.record,
                    file: LibraryFile::at(path),
                    warned_file: Mutex::new(None),
                });
                given_back?;
                library
            }
            (Err(error), Ok(())) => return Err(load_refused(path, &error)),
            (Err(error), Err(failure)) => {
                return Err(DeviceError::fatal(format!(
                    "{}; {}",
                    load_refused(path, &error).message(),
                    failure.message()
                )));
            }
        };
        let text = sink.call_text(start)?;
        sink.cut_back_past_bound();
        Ok((library, text))
    }

    /// `lab vendor-stdio-selftest`: see `vendor_stdio_session_diagnostic`.
    pub(super) fn selftest() -> DeviceResult<VendorStdioCapture> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path: PathBuf = std::env::temp_dir().join(format!(
            "actingcommand-vendor-stdio-selftest-{}-{}.log",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let sink = VendorSink::open(&path, false).map_err(|error| {
            DeviceError::fatal(format!(
                "failed to open the vendor stdio selftest's sink {}: {error}",
                path.display()
            ))
        })?;
        let captured = selftest_text(&sink);
        // The sink's reading handles close here; its write handle stays open (FW2).
        drop(sink);
        let removed = std::fs::remove_file(&path).map_err(|error| {
            DeviceError::fatal(format!(
                "failed to delete the vendor stdio selftest's sink {}: {error}",
                path.display()
            ))
        });
        match (captured, removed) {
            (Ok(text), Ok(())) => Ok(text.capture),
            (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
            (Err(error), Err(cleanup)) => Err(DeviceError::fatal(format!(
                "{}; {}",
                error.message(),
                cleanup.message()
            ))),
        }
    }

    /// The selftest's lines: written through the slots while they hold `sink`, inside the gate,
    /// then read back from it.
    fn selftest_text(sink: &VendorSink) -> DeviceResult<VendorCallText> {
        let written = {
            let _gate = stdio_gate().enter(VENDOR_STDIO_GATE_WAIT)?;
            load::with_sink_in_slots(sink.writer(), super::write_vendor_stdio_diagnostic_noise)?
        };
        written.value?;
        written.given_back?;
        sink.call_text(0)
    }

    fn write_handle(handle: *mut c_void, bytes: &[u8]) -> DeviceResult<()> {
        let mut written = 0u32;
        // SAFETY: bytes points to a valid immutable buffer for bytes.len(), and the stack-local
        // written pointer remains valid for the duration of WriteFile.
        let ok = unsafe {
            WriteFile(
                handle,
                bytes.as_ptr().cast::<c_void>(),
                bytes.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written as usize != bytes.len() {
            return Err(DeviceError::fatal("failed to write vendor stdio noise"));
        }
        Ok(())
    }

    pub(super) fn write_win32_handle(std_handle: u32, bytes: &[u8]) -> DeviceResult<()> {
        // SAFETY: std_handle is one of the Win32 standard handle constants supplied by this
        // module's callers; the returned handle is checked by the following write.
        write_handle(unsafe { GetStdHandle(std_handle) }, bytes)
    }

    /// The vendor library's own runtime, for the tests: writes `bytes` through the handle a load
    /// puts into the slots, the sink's writer.
    #[cfg(test)]
    pub(super) fn write_as_vendor(sink: &VendorSink, bytes: &[u8]) -> DeviceResult<()> {
        write_handle(unsafe { _get_osfhandle(sink.writer) } as *mut c_void, bytes)
    }

    /// The process's standard streams, for the tests: the two Win32 standard slots and the
    /// handles FD1 and FD2 own.
    #[cfg(test)]
    pub(super) fn standard_streams() -> [isize; 4] {
        unsafe {
            [
                GetStdHandle(STD_OUTPUT_HANDLE) as isize,
                GetStdHandle(STD_ERROR_HANDLE) as isize,
                _get_osfhandle(1),
                _get_osfhandle(2),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WD-MT (Workflow #421, INV-1119), FOREIGN-WRITE's shape: the vendor sink's write handle, the
    /// one a library's load puts into both standard slots, is not inheritable, so no child process
    /// started while the process runs keeps the sink open.
    #[cfg(windows)]
    #[test]
    fn wd_mt_the_vendor_sink_handle_is_not_inheritable() {
        let sink = imp::process_sink().expect("the process's vendor sink");
        assert!(
            matches!(sink.opened().flags, crate::StdioFact::Known(flags) if flags & 1 == 0),
            "{:?}",
            sink.opened().flags
        );
        assert!(
            matches!(sink.opened().file_identity, crate::StdioFact::Known(_)),
            "{:?}",
            sink.opened().file_identity
        );
    }

    /// `lab vendor-stdio-selftest`: the two lines written through the slots while they held the
    /// selftest's sink come back from it, both as `stdout`.
    #[cfg(windows)]
    #[test]
    fn the_selftest_reads_both_lines_back_from_its_own_sink() {
        let capture = vendor_stdio_session_diagnostic().expect("the selftest");
        assert!(
            capture.stdout.contains("nemu dll init stdout diagnostic\n"),
            "{capture:?}"
        );
        assert!(
            capture.stdout.contains("nemu dll init stderr diagnostic\n"),
            "{capture:?}"
        );
        assert!(capture.stderr.is_empty(), "{capture:?}");
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_capture_is_noop() {
        let mut session = VendorStdioSession::start(None).expect("start vendor stdio session");
        let text = session.snapshot().expect("capture vendor stdio");

        assert!(text.capture.is_empty());
        assert_eq!(text.dropped, 0);
    }
}
