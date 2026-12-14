// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #411 A36a (0.12.9) and FOREIGN-WRITE (the coordinator's ruling of 2026-12-13): the
//! standard streams around the vendor capture library.
//!
//! - FOREIGN-WRITE T1 runs a vendor library's load in the order the native load runs it
//!   (`redirect_order::LOAD_SLOTS`, `load.rs`) in an in-memory process: its OS handle table, its
//!   CRT descriptors FD1 and FD2, its two Win32 standard-handle slots, and the library's own C
//!   runtime, which copies both slots when the library loads and writes every line through those
//!   copies from then on. Sessions open and close files and make vendor calls; at the end another
//!   file takes every number that was closed, and the library writes again.
//! - A36a T2 and T3 drive the real process-wide gate (Windows): one vendor call at a time, and a
//!   wait past its bound begins no call.

use super::redirect_order::{LOAD_SLOTS, StdStream};
#[cfg(windows)]
use super::{VENDOR_STDIO_GATE_WAIT, VendorStdioSession, stdio_gate};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::Duration;

/// A file object of the in-memory process.
type FileObject = &'static str;

const ORIGINAL_STDOUT: FileObject = "original stdout";
const ORIGINAL_STDERR: FileObject = "original stderr";
const VENDOR_SINK: FileObject = "the vendor sink";
const CAPTURE_FILE: FileObject = "a session's capture file";
const SESSION_FILE: FileObject = "a file the process opens and closes during a session";
const OTHER_FILE: FileObject = "another file of the process";

/// How many sessions open and close in one run, and how many vendor calls each makes.
const SESSIONS: usize = 4;
const CALLS: usize = 3;

/// An in-memory process. FD1 and FD2 own the handles its Win32 slots hold at start, as the CRT
/// sets them up; a handle number, once closed, is free for any file the process opens later.
struct FakeProcess {
    next_handle: isize,
    /// Open OS handles and the file object each refers to.
    handles: BTreeMap<isize, FileObject>,
    /// CRT descriptors and the OS handle each owns.
    descriptors: BTreeMap<i32, isize>,
    /// The Win32 STD_OUTPUT_HANDLE and STD_ERROR_HANDLE slots.
    slots: [isize; 2],
    /// The handles the vendor library's own C runtime copied from the two slots when the library
    /// loaded (`DLL_PROCESS_ATTACH`); it writes every line through them.
    library_runtime: Option<[isize; 2]>,
    /// Every handle number closed so far.
    closed: Vec<isize>,
    /// Lines each file object received.
    received: BTreeMap<FileObject, usize>,
    /// Lines the library wrote, and lines another thread wrote through the slots.
    library_lines: usize,
    log_lines: usize,
}

impl FakeProcess {
    /// `shared`: the launcher passed one handle for both streams.
    fn start(shared: bool) -> Self {
        let mut process = Self {
            next_handle: 0x100,
            handles: BTreeMap::new(),
            descriptors: BTreeMap::new(),
            slots: [0, 0],
            library_runtime: None,
            closed: Vec::new(),
            received: BTreeMap::new(),
            library_lines: 0,
            log_lines: 0,
        };
        let stdout = process.open(ORIGINAL_STDOUT);
        let stderr = if shared {
            stdout
        } else {
            process.open(ORIGINAL_STDERR)
        };
        process.descriptors.insert(StdStream::Stdout.fd(), stdout);
        process.descriptors.insert(StdStream::Stderr.fd(), stderr);
        process.slots = [stdout, stderr];
        process
    }

    fn open(&mut self, object: FileObject) -> isize {
        let handle = self.next_handle;
        self.next_handle += 4;
        self.handles.insert(handle, object);
        handle
    }

    fn close(&mut self, handle: isize) {
        assert!(
            self.handles.remove(&handle).is_some(),
            "handle {handle:#x} was already closed"
        );
        self.closed.push(handle);
    }

    /// `GetStdHandle`
    fn slot(&self, stream: StdStream) -> isize {
        self.slots[stream.index()]
    }

    /// `SetStdHandle`
    fn set_slot(&mut self, stream: StdStream, handle: isize) {
        self.slots[stream.index()] = handle;
    }

    /// The library loads: its C runtime copies both slots. It loads once in the process (FW1).
    fn load_library(&mut self) {
        assert!(
            self.library_runtime.is_none(),
            "the library loads once in the process"
        );
        self.library_runtime = Some(self.slots);
    }

    /// One vendor call's output: the library writes a line through each handle its runtime
    /// copied. A closed number writes nowhere; a number another file took writes into that file.
    fn library_writes(&mut self) {
        let copied = self.library_runtime.expect("the library is loaded");
        for handle in copied {
            self.library_lines += 1;
            if let Some(&object) = self.handles.get(&handle) {
                *self.received.entry(object).or_default() += 1;
            }
        }
    }

    /// Another thread writes one log line through each Win32 slot (Rust's own stdout and stderr
    /// read the slot at every write).
    fn log_from_another_thread(&mut self) {
        for handle in self.slots {
            self.log_lines += 1;
            if let Some(&object) = self.handles.get(&handle) {
                *self.received.entry(object).or_default() += 1;
            }
        }
    }

    /// Another file of the process takes every number that was closed and is free now; how many.
    fn reuse_closed_numbers(&mut self) -> usize {
        let mut taken = 0;
        for number in self.closed.clone() {
            if let Entry::Vacant(free) = self.handles.entry(number) {
                free.insert(OTHER_FILE);
                taken += 1;
            }
        }
        taken
    }

    fn lines(&self, object: FileObject) -> usize {
        self.received.get(object).copied().unwrap_or_default()
    }

    fn slot_object(&self, stream: StdStream) -> Option<FileObject> {
        self.handles.get(&self.slot(stream)).copied()
    }

    fn descriptor_object(&self, stream: StdStream) -> Option<FileObject> {
        self.descriptors
            .get(&stream.fd())
            .and_then(|handle| self.handles.get(handle))
            .copied()
    }

    /// A load as `load::with_sink_in_slots` runs it: both slots read, both pointed at `target`,
    /// the library loaded, each slot given back its value, each time in `LOAD_SLOTS` order. The
    /// library writes its first line while it loads.
    fn load_with_slots_at(&mut self, target: isize) {
        let mut saved = [0; 2];
        for stream in LOAD_SLOTS {
            saved[stream.index()] = self.slot(stream);
        }
        for stream in LOAD_SLOTS {
            self.set_slot(stream, target);
        }
        self.load_library();
        self.library_writes();
        for stream in LOAD_SLOTS {
            self.set_slot(stream, saved[stream.index()]);
        }
    }
}

/// FOREIGN-WRITE's order: the daemon's start opens the vendor sink, which nothing closes (FW2); the
/// library loads once, both slots holding the sink, and stays loaded (FW1); the sessions' calls
/// change no standard stream (FW3), while the process opens and closes its own files.
fn run_with_the_sink(shared: bool) -> FakeProcess {
    let mut process = FakeProcess::start(shared);
    let sink = process.open(VENDOR_SINK);
    process.log_from_another_thread();
    process.load_with_slots_at(sink);
    process.log_from_another_thread();
    for _ in 0..SESSIONS {
        let file = process.open(SESSION_FILE);
        for _ in 0..CALLS {
            process.library_writes();
            process.log_from_another_thread();
        }
        process.close(file);
        process.library_writes();
        process.log_from_another_thread();
    }
    assert!(
        process.reuse_closed_numbers() > 0,
        "the run closed numbers another file could take"
    );
    for _ in 0..CALLS {
        process.library_writes();
        process.log_from_another_thread();
    }
    process
}

/// The order before FOREIGN-WRITE, as far as T1 needs it: the library loaded inside the first
/// session's redirect, both slots holding that session's capture file, and that session's close
/// closed the capture file while other workers kept the library loaded.
fn run_inside_a_session(shared: bool) -> FakeProcess {
    let mut process = FakeProcess::start(shared);
    let capture = process.open(CAPTURE_FILE);
    process.load_with_slots_at(capture);
    process.close(capture);
    for _ in 1..SESSIONS {
        let file = process.open(SESSION_FILE);
        process.library_writes();
        process.close(file);
    }
    assert!(
        process.reuse_closed_numbers() > 0,
        "the run closed numbers another file could take"
    );
    for _ in 0..CALLS {
        process.library_writes();
    }
    process
}

/// FOREIGN-WRITE T1, the gate of the slice. After the load, many vendor calls and several sessions
/// opening and closing, and another file taking every number the run closed, the other file has
/// received none of the library's lines and the sink every one of them; another thread's log
/// lines reached the original standard streams, and the slots and FD1 and FD2 hold them at the
/// end. With one handle per stream and with one handle shared by both.
///
/// Red before FOREIGN-WRITE, by the same model (the control below): the library loaded inside the
/// first session's redirect, so its runtime copied that session's capture handle; the session's
/// close closed the number while the library stayed loaded for the other workers, another file
/// took it, and the library's lines went into that file, so `OTHER_FILE` received lines.
#[test]
fn foreign_write_t1_a_library_loaded_with_the_sink_never_writes_a_file_that_took_a_closed_number() {
    for shared in [false, true] {
        let case = format!("one handle for both streams: {shared}");
        let process = run_with_the_sink(shared);
        let sink = process
            .handles
            .iter()
            .find(|(_, object)| **object == VENDOR_SINK)
            .map(|(handle, _)| *handle)
            .expect("the sink stays open");
        assert_eq!(
            process.library_runtime,
            Some([sink, sink]),
            "{case}: the library's runtime copied the sink into both of its streams"
        );
        assert_eq!(
            process.lines(OTHER_FILE),
            0,
            "{case}: a line of the library reached the file that took a closed number"
        );
        assert_eq!(
            process.lines(VENDOR_SINK),
            process.library_lines,
            "{case}: every line of the library reaches the sink, and nothing else does"
        );
        let originals = process.lines(ORIGINAL_STDOUT) + process.lines(ORIGINAL_STDERR);
        assert_eq!(
            originals, process.log_lines,
            "{case}: another thread's log lines reach the original standard streams"
        );
        let stderr_object = if shared {
            ORIGINAL_STDOUT
        } else {
            ORIGINAL_STDERR
        };
        assert_eq!(
            [
                process.slot_object(StdStream::Stdout),
                process.slot_object(StdStream::Stderr),
            ],
            [Some(ORIGINAL_STDOUT), Some(stderr_object)],
            "{case}: the Win32 standard slots at the end"
        );
        assert_eq!(
            [
                process.descriptor_object(StdStream::Stdout),
                process.descriptor_object(StdStream::Stderr),
            ],
            [Some(ORIGINAL_STDOUT), Some(stderr_object)],
            "{case}: FD1 and FD2 at the end"
        );

        let before = run_inside_a_session(shared);
        assert!(
            before.lines(OTHER_FILE) > 0,
            "{case}: the control: the order before FOREIGN-WRITE delivers the library's lines to \
             the file that took the closed capture number, so T1's assertion is red for it"
        );
    }
}

/// How long the test waits for a caller to arrive at the gate or to come back from it. Each wait
/// ends as soon as its condition holds; `GATE_WAIT` only bounds a broken run.
#[cfg(windows)]
const GATE_WAIT: Duration = Duration::from_secs(10);

/// T3's bound.
#[cfg(windows)]
const SHORT_BOUND: Duration = Duration::from_millis(25);

/// A36a T2, FOREIGN-WRITE's shape: two vendor calls never overlap. (a) A session holds the
/// process-wide gate from a call's begin (`resume`) to its end (`suspend`), so another caller
/// cannot enter meanwhile, and holds nothing between two calls or once closed. (b) While another
/// caller holds the gate, a second session's call waits at it and begins only after the first
/// left.
#[cfg(windows)]
#[test]
fn a36a_t2_two_vendor_calls_are_strictly_serialized_by_the_process_wide_gate() {
    let mut session = VendorStdioSession::start(None).expect("first caller's session");
    session.resume().expect("first caller's call begins");
    assert!(session.in_call(), "a begun call holds no gate");
    let (refused_tx, refused_rx) = mpsc::channel();
    let other = thread::spawn(move || {
        let _ = refused_tx.send(stdio_gate().enter(SHORT_BOUND).map(drop).is_err());
    });
    assert!(
        refused_rx
            .recv_timeout(GATE_WAIT)
            .expect("the other caller comes back from the gate"),
        "another caller entered the gate during a call"
    );
    other.join().expect("other caller");
    session.suspend().expect("first caller's call ends");
    assert!(!session.in_call(), "an ended call still holds the gate");
    session.resume().expect("first caller's next call");
    session.finish().expect("first caller's close");
    assert!(!session.in_call(), "a closed session still holds the gate");

    let first = stdio_gate()
        .enter(VENDOR_STDIO_GATE_WAIT)
        .expect("the first caller enters the gate");
    let (began_tx, began_rx) = mpsc::channel();
    let second = thread::spawn(move || {
        let mut session = VendorStdioSession::start(None).expect("second caller's session");
        let began = session.resume();
        let in_call = session.in_call();
        let _ = began_tx.send(());
        began.expect("second caller's call after the first left");
        session.finish().expect("second caller's close");
        in_call
    });
    assert!(
        stdio_gate().wait_for_waiters(1, GATE_WAIT),
        "the second caller never waited at the gate"
    );
    assert!(
        began_rx.try_recv().is_err(),
        "the second caller began while the first held the gate"
    );
    drop(first);
    began_rx
        .recv_timeout(GATE_WAIT)
        .expect("the second caller begins once the first left");
    assert!(
        second.join().expect("second caller"),
        "the second caller's call does not hold the gate"
    );
}

/// A36a T3, FOREIGN-WRITE's shape: a call waiting past its bound fails with the registered code
/// and begins nothing.
#[cfg(windows)]
#[test]
fn a36a_t3_a_call_waiting_past_its_bound_fails_with_the_registered_code_and_begins_nothing() {
    let busy = crate::codes::VendorStdioCode::VendorStdioRedirectBusy.as_str();
    let mut session = VendorStdioSession::start(None).expect("a session between calls");
    let holder = stdio_gate()
        .enter(VENDOR_STDIO_GATE_WAIT)
        .expect("another caller holds the gate");
    let refused = session.resume_within(SHORT_BOUND);
    drop(holder);
    let error = refused.expect_err("a call past its bound fails instead of beginning");
    assert!(error.message().starts_with(busy), "{error:?}");
    assert!(!session.in_call(), "a call past its bound began");
    session.finish().expect("close the session");
}
