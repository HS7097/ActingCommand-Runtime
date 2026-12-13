// SPDX-License-Identifier: AGPL-3.0-only

//! FOREIGN-WRITE (the coordinator's ruling of 2026-12-13), tests T2 to T4.
//!
//! - T2 (Windows): a library of the system, standing for the vendor's, loads through
//!   `vendor_library` with both standard slots holding the process's real vendor sink; the handle
//!   the load put into the slots is still the sink's file after several sessions opened and
//!   closed, and the two slots and FD1 and FD2 are the same handles before and after the load and
//!   before, during and after every call.
//! - T3: each of two sessions (two instances' workers) calling in turn gets the text its own call
//!   wrote into the sink and nothing else; a call that wrote nothing gets nothing; a call that
//!   wrote more than the bound keeps its last bytes and counts the rest (Windows, the real sink;
//!   the window's arithmetic on every system).
//! - T4 (Windows): a sink past its bound is cut back to empty when a call ends, never while one
//!   is in progress, and the next call's text arrives whole.
//! - Fix round 1, X6 (Windows): a load that fails and a load that panics give both standard
//!   slots their values back; a sink opened over a file a run before left starts empty; a call
//!   whose end's cut back is refused (X1) ends well with its text, the refusal is a warning, and
//!   the next call's end cuts the sink back.
//!
//! The tests write into the sink as the vendor library's runtime does: through the handle a load
//! puts into the slots. Other tests of the process share the sink and the gate; every exact
//! assertion reads only what a call of its own wrote while it held the gate. Nothing sleeps or
//! reads a clock.

#[cfg(windows)]
use super::{
    VENDOR_SINK_BOUND, VendorCallText, VendorStdioCapture, VendorStdioSession, imp, load,
    stdio_gate, take_vendor_output_warnings, vendor_library,
};
use super::{VENDOR_STDIO_TEXT_LIMIT, call_window};
#[cfg(windows)]
use crate::codes::VendorOutputCode;
#[cfg(windows)]
use crate::{StdioApi, StdioFact, StdioPhase};
#[cfg(windows)]
use std::time::Duration;

/// How long a test waits at the gate for the other tests of the process to leave it. The wait ends
/// as soon as the gate is free; `GATE_WAIT` only bounds a broken run.
#[cfg(windows)]
const GATE_WAIT: Duration = Duration::from_secs(10);

/// T2's library: a library of the system that no other test loads by this name, so T2's own
/// `vendor_library` runs the load.
#[cfg(windows)]
const T2_LIBRARY: &str = "version.dll";

/// X6's library that is not there: its load fails.
#[cfg(windows)]
const MISSING_LIBRARY: &str = "actingcommand-no-such-vendor-library.dll";

/// The process's standard streams, read while no load can point the slots elsewhere.
#[cfg(windows)]
fn standard_streams() -> [isize; 4] {
    let _gate = stdio_gate().enter(GATE_WAIT).expect("the gate is free");
    imp::standard_streams()
}

/// One vendor call of `session` during which the library writes `bytes`.
#[cfg(windows)]
fn call(session: &mut VendorStdioSession, bytes: &[u8]) -> VendorCallText {
    session.resume().expect("the call begins");
    if !bytes.is_empty() {
        let sink = imp::process_sink().expect("the process's vendor sink");
        imp::write_as_vendor(sink, bytes).expect("the library writes");
    }
    let text = session.snapshot().expect("the call's text");
    session.suspend().expect("the call ends");
    text
}

#[cfg(windows)]
fn written(text: &str) -> VendorCallText {
    VendorCallText {
        capture: VendorStdioCapture {
            stdout: text.to_owned(),
            stderr: String::new(),
        },
        dropped: 0,
    }
}

/// T2.
#[cfg(windows)]
#[test]
fn foreign_write_t2_the_handle_a_load_put_in_the_slots_stays_the_sink_and_the_streams_never_move() {
    let before = standard_streams();
    let (library, _) = vendor_library(std::path::Path::new(T2_LIBRARY)).expect("the library loads");
    assert_eq!(
        standard_streams(),
        before,
        "the slots, FD1 and FD2 after the load"
    );
    let sink = imp::process_sink().expect("the process's vendor sink");
    let opened = sink.opened();
    assert!(
        matches!(opened.file_identity, StdioFact::Known(_)),
        "{opened:?}"
    );
    let pointed = library
        .slots
        .steps()
        .iter()
        .filter(|step| step.phase == StdioPhase::Install && step.api == StdioApi::SetStdHandle)
        .collect::<Vec<_>>();
    assert_eq!(pointed.len(), 2, "the load pointed both slots");
    for step in pointed {
        assert_ne!(step.returned, 0, "{step:?}");
        let slot = step.after.as_ref().expect("the slot after it was pointed");
        assert_eq!(
            slot.handle, opened.handle,
            "the slot held the sink's handle"
        );
        assert_eq!(
            slot.file_identity, opened.file_identity,
            "the slot held the sink's file"
        );
    }
    let loaded = library.slots.sink().expect("the load's record of the sink");
    assert_eq!(loaded.handle, opened.handle);
    assert_eq!(loaded.file_identity, opened.file_identity);

    for round in 0..3 {
        let mut session =
            VendorStdioSession::start(Some(library)).expect("a session on the library");
        session.resume().expect("a call begins");
        // The call holds the gate, so no load runs meanwhile.
        assert_eq!(
            imp::standard_streams(),
            before,
            "round {round}: during a call"
        );
        session.snapshot().expect("the call's text");
        session.suspend().expect("the call ends");
        assert_eq!(standard_streams(), before, "round {round}: after a call");
        let closed = session.finish().expect("the session closes");
        let [observation] = closed.vendor_stdio() else {
            panic!("round {round}: one observation per close");
        };
        let facts = &observation.facts;
        assert_eq!(
            facts.steps.len(),
            library.slots.steps().len() + 1,
            "round {round}: the load's steps and the close's check"
        );
        let check = facts
            .steps
            .iter()
            .find(|step| step.phase == StdioPhase::Close && step.api == StdioApi::GetOsfhandle)
            .expect("the close's check");
        assert!(check.error.is_none(), "round {round}: {check:?}");
        let now = check.after.as_ref().expect("the handle now");
        assert_eq!(
            check.related.as_ref(),
            Some(loaded),
            "round {round}: the load's record"
        );
        assert_eq!(now.handle, loaded.handle, "round {round}: the same handle");
        assert!(
            matches!(now.flags, StdioFact::Known(_)),
            "round {round}: the handle is open: {now:?}"
        );
        assert_eq!(
            now.file_identity, loaded.file_identity,
            "round {round}: the load's handle is still the sink's file"
        );
    }
}

/// T3, on the real sink.
#[cfg(windows)]
#[test]
fn foreign_write_t3_each_instances_call_gets_its_own_text_and_the_excess_is_dropped_and_counted() {
    let mut first = VendorStdioSession::start(None).expect("the first instance's session");
    let mut second = VendorStdioSession::start(None).expect("the second instance's session");
    for round in 0..3 {
        let one = format!("first instance, call {round}\n");
        let two = format!("second instance, call {round}\n");
        assert_eq!(call(&mut first, one.as_bytes()), written(&one));
        assert_eq!(call(&mut second, two.as_bytes()), written(&two));
    }
    assert_eq!(
        call(&mut first, b""),
        VendorCallText::default(),
        "a call that wrote nothing gets nothing"
    );
    let excess = 100;
    let mut long = vec![b'x'; excess];
    long.extend(std::iter::repeat_n(b'y', VENDOR_STDIO_TEXT_LIMIT));
    let text = call(&mut second, &long);
    assert_eq!(text.dropped, excess as u64, "the bytes before the bound");
    assert_eq!(
        text.capture.stdout,
        "y".repeat(VENDOR_STDIO_TEXT_LIMIT),
        "the call's last bytes"
    );
    assert!(text.capture.stderr.is_empty());
    let after = "first instance, after the long call\n";
    assert_eq!(call(&mut first, after.as_bytes()), written(after));
    first.finish().expect("the first session closes");
    second.finish().expect("the second session closes");
}

/// T3, the window's arithmetic: what a call wrote is read from where the sink ended at its begin,
/// at most its last `limit` bytes, the bytes before them counted.
#[test]
fn foreign_write_t3_a_calls_window_keeps_its_last_bytes_and_counts_the_rest() {
    let limit = VENDOR_STDIO_TEXT_LIMIT as u64;
    assert_eq!(call_window(10, 10, limit), (10, 0), "nothing written");
    assert_eq!(call_window(10, 60, limit), (10, 0), "within the bound");
    assert_eq!(
        call_window(10, 10 + limit + 7, limit),
        (17, 7),
        "past the bound"
    );
    assert_eq!(
        call_window(500, 30, limit),
        (0, 0),
        "a sink cut back meanwhile"
    );
}

/// T4.
#[cfg(windows)]
#[test]
fn foreign_write_t4_a_sink_past_its_bound_is_cut_back_after_a_call_and_the_next_text_arrives_whole()
{
    let sink = imp::process_sink().expect("the process's vendor sink");
    let mut session = VendorStdioSession::start(None).expect("a session");
    session.resume().expect("the call begins");
    let past = vec![b'z'; VENDOR_SINK_BOUND as usize + 1];
    imp::write_as_vendor(sink, &past).expect("the library writes past the bound");
    assert!(
        sink.length().expect("the sink's length") > VENDOR_SINK_BOUND,
        "nothing is cut while the call is in progress"
    );
    let text = session.snapshot().expect("the call's text");
    assert_eq!(
        text.dropped,
        (past.len() - VENDOR_STDIO_TEXT_LIMIT) as u64,
        "the call keeps its last bytes"
    );
    assert_eq!(text.capture.stdout.len(), VENDOR_STDIO_TEXT_LIMIT);
    assert!(
        sink.length().expect("the sink's length") > VENDOR_SINK_BOUND,
        "reading the call's text cuts nothing"
    );
    session.suspend().expect("the call ends, the sink cut back");

    session.resume().expect("the next call begins");
    let next = "the next call, after the cut\n";
    imp::write_as_vendor(sink, next.as_bytes()).expect("the library writes");
    // The cut came before the gate opened: what other tests' calls wrote since is far below the
    // bound, and the next call's text is exactly its own.
    assert!(
        sink.length().expect("the sink's length") < VENDOR_SINK_BOUND,
        "the sink was cut back when the call past the bound ended"
    );
    assert_eq!(session.snapshot().expect("its text"), written(next));
    session.suspend().expect("the next call ends");
    session.finish().expect("the session closes");
}

/// X6's panicking load: a library's load that panics while the slots hold the sink.
#[cfg(windows)]
fn panicking_load() -> u8 {
    panic!("a vendor library's load panics")
}

/// X6 (fix round 1): a library that does not load, and a load that panics, give both standard
/// slots their values back: the slots, FD1 and FD2 are the same before and after each, and the
/// failed library is not kept.
#[cfg(windows)]
#[test]
fn foreign_write_x6_a_failed_or_panicking_load_gives_both_slots_their_values_back() {
    let before = standard_streams();
    let missing = std::path::Path::new(MISSING_LIBRARY);
    let refused = vendor_library(missing)
        .map(drop)
        .expect_err("a library that is not there does not load");
    assert!(refused.message().contains("failed to load"), "{refused:?}");
    assert_eq!(
        standard_streams(),
        before,
        "the slots, FD1 and FD2 after a failed load"
    );
    assert!(
        super::loaded_library(missing).is_none(),
        "a library that did not load is not kept"
    );

    let writer = imp::process_sink()
        .expect("the process's vendor sink")
        .writer();
    let (panicked, after) = {
        // A load runs inside the gate (`load::with_sink_in_slots`).
        let _gate = stdio_gate().enter(GATE_WAIT).expect("the gate is free");
        let caught =
            std::panic::catch_unwind(move || load::with_sink_in_slots(writer, panicking_load));
        (caught.is_err(), imp::standard_streams())
    };
    assert!(panicked, "the load panicked");
    assert_eq!(
        after, before,
        "the slots, FD1 and FD2 after a panicking load"
    );
}

/// X6 (fix round 1): the daemon's sink opened over a file a run before left (`daemon_sink`, as
/// the start opens `vendor-output.log` in the state root) starts empty: the file and the sink
/// are empty, and the first text written into it is all it holds.
#[cfg(windows)]
#[test]
fn foreign_write_x6_a_sink_opened_over_a_file_a_run_before_left_starts_empty() {
    let path = std::env::temp_dir().join(format!(
        "actingcommand-vendor-output-x6-{}.log",
        std::process::id()
    ));
    std::fs::write(&path, b"what a run before wrote\n").expect("the file a run before left");
    let sink = imp::daemon_sink(&path).expect("the sink opens over the file");
    assert_eq!(sink.length().expect("the sink's length"), 0, "the sink");
    assert_eq!(
        std::fs::metadata(&path).expect("the file").len(),
        0,
        "the file on disk"
    );
    let first = "the first line of this run\n";
    imp::write_as_vendor(&sink, first.as_bytes()).expect("the library writes");
    assert_eq!(sink.call_text(0).expect("the sink's text"), written(first));
    // The sink's reading handles close here; its write handle stays open (FW2).
    drop(sink);
    std::fs::remove_file(path).expect("the test's file is removed");
}

/// X1, X6 (fix round 1): a call that wrote past the bound and whose end's cut back is refused, as
/// while another process maps the file, gets its text and ends well; the refusal is the warning
/// `vendor_output_cut_refused`; the next call's text arrives whole, and its end cuts the sink back
/// (read inside the call after it, as T4 reads it).
#[cfg(windows)]
#[test]
fn foreign_write_x1_a_refused_cut_fails_no_call_and_the_next_call_cuts_again() {
    let sink = imp::process_sink().expect("the process's vendor sink");
    let mut session = VendorStdioSession::start(None).expect("a session");
    session.resume().expect("the call begins");
    let past = vec![b'r'; VENDOR_SINK_BOUND as usize + 1];
    imp::write_as_vendor(sink, &past).expect("the library writes past the bound");
    let text = session.snapshot().expect("the call's text");
    assert_eq!(text.capture.stdout, "r".repeat(VENDOR_STDIO_TEXT_LIMIT));
    imp::REFUSE_NEXT_CUT.set(true);
    session
        .suspend()
        .expect("the call ends although its cut back was refused");
    assert!(
        !imp::REFUSE_NEXT_CUT.get(),
        "the call's end tried to cut the sink back"
    );
    assert!(
        take_vendor_output_warnings()
            .iter()
            .any(|warning| warning.is(VendorOutputCode::VendorOutputCutRefused)),
        "the refused cut is a warning"
    );

    session.resume().expect("the next call begins");
    let next = "the next call, after the refused cut\n";
    imp::write_as_vendor(sink, next.as_bytes()).expect("the library writes");
    assert_eq!(session.snapshot().expect("its text"), written(next));
    session.suspend().expect("the next call ends");

    session.resume().expect("the call after it begins");
    assert!(
        sink.length().expect("the sink's length") < VENDOR_SINK_BOUND,
        "the next call's end cut the sink back"
    );
    session.suspend().expect("the call after it ends");
    session.finish().expect("the session closes");
}
