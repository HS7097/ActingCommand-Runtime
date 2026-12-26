// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-5 (0.12.190; `contracts/emulator-control.md`, "Physical memory"): an automatic emulator
//! start the commit and the spacing let go on waits, with the start turn and its key in hand, while
//! the host's available physical memory is below `emulator_control.start_memory_reserve_bytes`, for
//! at most `emulator_control.start_memory_wait_ms` from when the memory first held it; then it goes
//! on all the same. Told once per short episode of the host, and once where the episode ends. A
//! person's control and the ladder's emulator-restart rung are never held for it, the rung not even
//! behind a start that waits for it.
//!
//! Every host here takes the seam of the physical memory (`with_physical_memory_for_test`: the value
//! a test sets, each read also sent to the test) beside #503 MEM's hosts and their commit seam
//! (`gate_503_mem`, `gate_503_mem3`; the commit always ample, the spacing 30 s), on the Runtime's
//! manual clock. When a start went on is read from the Runtime's own stamp of the latest Start. A
//! waiting claim's key lasts 120 s and is renewed at a tick with less than 30 s left; where a test
//! waits longer, two reads past 90 s say that a tick began there. Every wait returns as soon as what
//! it waits for is read, reported or recorded; `GATE_WAIT` only bounds a broken run. No clock is
//! read in this file.

use super::gate_369_s6c::{GATE_WAIT, control, instance_scope, pause, stop};
use super::gate_503_mem::{
    await_lines, await_started, count, manifest, mem_host, of_alias, scripted_commit, stamp,
    the_one,
};
use super::gate_503_mem3::{commit_at, drill, mem3_host, restarted};
use super::gate_idle1p::{emulator_starts, stops, x_state};
use super::instance_workers::wait_until;
use super::*;
use crate::codes::HostCode;
use crate::host::{PhysicalMemoryForTest, PhysicalMemoryReadForTest};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{EmulatorInstanceAction, RuntimePayload};
use actingcommand_host_metrics::{HostMetricsCode, PhysicalMemorySample};
use serde_json::{Value, json};

const A: &str = "mem5.instance.a";
const B: &str = "mem5.instance.b";
const C: &str = "mem5.instance.c";
const GIB: u64 = 1 << 30;
/// The scripted physical memory in total.
const TOTAL: u64 = 64 * GIB;
/// `emulator_control.start_memory_reserve_bytes`'s default.
const LINE: u64 = 10_737_418_240;
/// An available commit no gate here holds a start for.
const AMPLE: u64 = 32 * GIB;
/// The spacing the hosts of `gate_503_mem` and `gate_503_mem3` name.
const SPACING_MS: u64 = 30_000;
/// The longest wait the tests that wait it out name.
const WAIT_MS: u64 = 60_000;
/// How often a waiting claim reads the memory.
const READ_MS: u64 = 5_000;
/// How far the manual clock moves before a drill, as `gate_503_mem3` moves it.
const LATER_MS: u64 = 1_000;

/// The seam of the physical memory: every read answers `available` of `TOTAL`, or fails
/// (`performance_memory_status_failed`) while `failing`; each is also sent to `reads`.
struct Memory {
    available: Arc<AtomicU64>,
    failing: Arc<AtomicBool>,
    reads: mpsc::Receiver<PhysicalMemoryReadForTest>,
    seam: PhysicalMemoryForTest,
}

fn memory_at(bytes: u64) -> Memory {
    let available = Arc::new(AtomicU64::new(bytes));
    let failing = Arc::new(AtomicBool::new(false));
    let (sender, reads) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let (now, fails) = (Arc::clone(&available), Arc::clone(&failing));
    let seam: PhysicalMemoryForTest = Arc::new(move || -> PhysicalMemoryReadForTest {
        let read = if fails.load(Ordering::Acquire) {
            Err(HostMetricsCode::PerformanceMemoryStatusFailed.code())
        } else {
            Ok(PhysicalMemorySample {
                total_bytes: TOTAL,
                available_bytes: now.load(Ordering::Acquire),
            })
        };
        let _ = sender.lock().expect("memory reads").send(read);
        read
    });
    Memory {
        available,
        failing,
        reads,
        seam,
    }
}

/// The next read of the physical memory the gate took.
fn next_read(memory: &Memory) -> PhysicalMemoryReadForTest {
    memory
        .reads
        .recv_timeout(GATE_WAIT)
        .expect("a read of the physical memory")
}

/// The available physical memory of the next read, which must succeed.
fn next_available(memory: &Memory) -> u64 {
    next_read(memory).expect("a memory sample").available_bytes
}

/// The gate's three codes of the physical memory and the code of its failed read.
fn memory_codes() -> [Code; 4] {
    [
        HostCode::EmulatorAutostartMemoryShort.code(),
        HostCode::EmulatorAutostartMemoryReady.code(),
        HostCode::EmulatorAutostartMemoryWaitedOut.code(),
        HostMetricsCode::PerformanceMemoryStatusFailed.code(),
    ]
}

/// How many of `lines` the gate told of the physical memory.
fn told(lines: &[Outcome]) -> usize {
    lines
        .iter()
        .filter(|line| memory_codes().iter().any(|code| line.is(*code)))
        .count()
}

/// The `runtime.failed` records of the gate's codes of the physical memory, in ledger order: the
/// instance, the severity and the code.
fn records(host: &RuntimeHost) -> Vec<(Option<InstanceId>, EventSeverity, String)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if memory_codes().iter().any(|code| record.outcome().is(*code)) =>
            {
                Some((
                    event.links().instance_id().copied(),
                    event.severity(),
                    record.outcome().code().as_str().to_owned(),
                ))
            }
            _ => None,
        })
        .collect()
}

/// `line` names `alias`, the read `available` of `TOTAL` and the line it was judged against.
fn assert_read(line: &Outcome, alias: &str, available: u64) {
    for (key, expected) in [
        ("alias", json!(alias)),
        ("memory_available_bytes", json!(available)),
        ("memory_total_bytes", json!(TOTAL)),
        ("memory_reserve_bytes", json!(LINE)),
    ] {
        assert_eq!(line.value(key), Some(&expected), "{key}: {line:?}");
    }
}

/// The lines of `code` among `lines`, in order.
fn lines_of(lines: &[Outcome], code: HostCode) -> Vec<Outcome> {
    lines.iter().filter(|line| line.is(code)).cloned().collect()
}

/// A configuration naming no instance whose `emulator_control` section names `section` too.
fn section(section: Value) -> actingcommand_contract::RuntimeConfigManifest {
    manifest(&[], &json!({ "emulator_control": section }))
}

// The line, a byte below it and a byte above it. A's automatic start reads one byte less than
// 10 GiB available: it is held with the turn and its key, told once
// (`emulator_autostart_memory_short`: the read, the total, the line), and still held, told nothing
// more, at 5 s. At exactly 10 GiB, at 10 s, it goes on with one `emulator_autostart_memory_ready` of
// the 10 s the episode lasted. B, next in line, reads a byte more than the line and starts 30 s after
// A, the memory telling nothing. Both lines are also `runtime.failed` records under A, warning and
// info.
#[test]
fn mem5_1_a_byte_below_the_line_holds_the_start_told_once_and_at_the_line_it_goes_on() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(LINE - 1);
    let host = mem_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        |config| config.with_physical_memory_for_test(Arc::clone(&memory.seam)),
    );
    stop(&host, A, 9_001);
    stop(&host, B, 9_002);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_available(&memory), LINE - 1, "A's first read");
    let lines = await_lines(&host, |lines| told(lines) == 1);
    let short = the_one(&lines, HostCode::EmulatorAutostartMemoryShort);
    assert_read(&short, A, LINE - 1);
    assert_eq!(short.value("idle_action"), None);
    clock.advance(READ_MS);
    assert_eq!(next_available(&memory), LINE - 1, "A's read at 5 s");
    assert_eq!(emulator_starts(&a_state), 0, "A held");

    memory.available.store(LINE, Ordering::Release);
    clock.advance(READ_MS);
    assert_eq!(next_available(&memory), LINE, "A's read at 10 s");
    let lines = await_started(&host, A);
    assert_eq!(stamp(&host), Some(2 * READ_MS), "A's Start at 10 s");
    let ready = the_one(&lines, HostCode::EmulatorAutostartMemoryReady);
    assert_read(&ready, A, LINE);
    assert_eq!(ready.value("elapsed_ms"), Some(&json!(2 * READ_MS)));

    // B takes the turn at 10 s and waits out the spacing after A's Start.
    memory.available.store(LINE + 1, Ordering::Release);
    next_available(&memory);
    clock.advance(SPACING_MS);
    assert_eq!(next_available(&memory), LINE + 1, "B's read at 40 s");
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(2 * READ_MS + SPACING_MS));
    assert_eq!(told(&lines), 2, "one short and one ready, both A's");
    assert_eq!(
        records(&host),
        [
            (
                Some(a),
                EventSeverity::Warning,
                "emulator_autostart_memory_short".to_owned()
            ),
            (
                Some(a),
                EventSeverity::Info,
                "emulator_autostart_memory_ready".to_owned()
            ),
        ]
    );
    assert_eq!(
        (emulator_starts(&a_state), emulator_starts(&b_state)),
        (1, 1)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The wait has an end, each start's own. The memory stays at 8 GiB and the longest wait is 60 s. A
// is held at 59 999 ms and goes on at 60 000 ms all the same, told once as short and once as
// `emulator_autostart_memory_waited_out` (60 000 ms, the read, the line). B, next in line, waits out
// the 30 s spacing after A's Start, which is no wait for memory; held for memory from 90 s, its
// episode is told anew, and it goes on at 150 000 ms, held at 149 999 ms. Nothing is told ready.
#[test]
fn mem5_2_a_start_that_waited_its_longest_goes_on_all_the_same_and_says_so() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(8 * GIB);
    let host = mem_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        |config| {
            config
                .with_physical_memory_for_test(Arc::clone(&memory.seam))
                .with_config_manifest(section(json!({"start_memory_wait_ms": WAIT_MS})))
        },
    );
    stop(&host, A, 9_011);
    stop(&host, B, 9_012);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    next_available(&memory);
    for step in [25_000, 25_000, WAIT_MS - 1 - 50_000] {
        clock.advance(step);
        next_available(&memory);
    }
    assert_eq!(emulator_starts(&a_state), 0, "A held at 59 999 ms");
    clock.advance(1);
    let lines = await_started(&host, A);
    assert_eq!(stamp(&host), Some(WAIT_MS), "A's Start at 60 s");
    assert_eq!(told(&lines), 2, "one short and one waited out");
    assert_read(
        &the_one(&lines, HostCode::EmulatorAutostartMemoryShort),
        A,
        8 * GIB,
    );
    let waited = the_one(&lines, HostCode::EmulatorAutostartMemoryWaitedOut);
    assert_read(&waited, A, 8 * GIB);
    assert_eq!(waited.value("elapsed_ms"), Some(&json!(WAIT_MS)));

    // B reads at 60 s, held by the spacing, and is held for memory from 90 s.
    next_available(&memory);
    clock.advance(SPACING_MS);
    next_available(&memory);
    let lines = await_lines(&host, |lines| {
        count(lines, HostCode::EmulatorAutostartMemoryShort) == 2
    });
    let shorts = lines_of(&lines, HostCode::EmulatorAutostartMemoryShort);
    assert_read(&shorts[1], B, 8 * GIB);
    // At 100 s and 110 s, B's key renewed, then at 140 s and 149 999 ms.
    for step in [10_000, 10_000, 30_000, 9_999] {
        clock.advance(step);
        next_available(&memory);
    }
    assert_eq!(emulator_starts(&b_state), 0, "B held at 149 999 ms");
    clock.advance(1);
    let lines = await_started(&host, B);
    assert_eq!(
        stamp(&host),
        Some(WAIT_MS + SPACING_MS + WAIT_MS),
        "B's Start 60 s after the memory first held it"
    );
    let waited = lines_of(&lines, HostCode::EmulatorAutostartMemoryWaitedOut);
    assert_eq!(waited.len(), 2);
    assert_read(&waited[1], B, 8 * GIB);
    assert_eq!(waited[1].value("elapsed_ms"), Some(&json!(WAIT_MS)));
    assert_eq!(told(&lines), 4, "nothing ready, nothing told twice");
    let severities = records(&host)
        .into_iter()
        .map(|(instance, severity, _)| (instance, severity))
        .collect::<Vec<_>>();
    assert_eq!(
        severities,
        [
            (Some(a), EventSeverity::Warning),
            (Some(a), EventSeverity::Warning),
            (Some(b), EventSeverity::Warning),
            (Some(b), EventSeverity::Warning),
        ]
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The line 0 turns the check off: with 1 GiB of physical memory available an automatic start goes on
// at once, the memory not read and nothing told of it.
#[test]
fn mem5_3_the_line_0_never_holds_and_reads_no_physical_memory() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(GIB);
    let host = mem_host(
        &root,
        &[(A, a, &a_state)],
        &[A],
        &clock,
        &commit,
        |config| {
            config
                .with_physical_memory_for_test(Arc::clone(&memory.seam))
                .with_config_manifest(section(json!({"start_memory_reserve_bytes": 0})))
        },
    );
    stop(&host, A, 9_021);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    let lines = await_started(&host, A);
    assert_eq!(stamp(&host), Some(0));
    assert!(
        memory.reads.try_recv().is_err(),
        "the physical memory is not read"
    );
    assert_eq!(told(&lines), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A pause and a shutdown end the wait. A's instance pause ends A's waiting claim as held
// (`instance_paused`), starting nothing; B, next in line, takes the turn and waits in the same
// episode, with no second short line; the host's close (a drain) ends B's wait as interrupted,
// starting nothing.
#[test]
fn mem5_4_a_pause_and_a_shutdown_end_the_wait_for_physical_memory() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(8 * GIB);
    let host = mem_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        |config| config.with_physical_memory_for_test(Arc::clone(&memory.seam)),
    );
    stop(&host, A, 9_031);
    stop(&host, B, 9_032);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    next_available(&memory);
    await_lines(&host, |lines| told(lines) == 1);

    pause(&host, instance_scope(A), 9_033);
    await_lines(&host, |lines| {
        lines.iter().any(|line| {
            of_alias(line, HostCode::EmulatorAutostartSkipped, A)
                && line.value("skip_reason") == Some(&json!("instance_paused"))
        })
    });
    wait_until("A's key released", || {
        host.instance_claims_for_test(A)
            .expect("instance claims")
            .0
            .is_none()
    });

    next_available(&memory);
    clock.advance(READ_MS);
    next_available(&memory);
    let reports = host.emulator_autostart_reports();
    host.close().expect("close host");
    let lines = reports
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .any(|line| of_alias(line, HostCode::EmulatorAutostartInterrupted, B))
            },
            GATE_WAIT,
        )
        .expect("B's wait interrupted");
    assert_eq!(told(&lines), 1, "A's short line alone");
    let short = the_one(&lines, HostCode::EmulatorAutostartMemoryShort);
    assert_read(&short, A, 8 * GIB);
    assert_eq!(
        (emulator_starts(&a_state), emulator_starts(&b_state)),
        (0, 0)
    );
}

// A person's control is never held. While A's automatic start waits for physical memory, a person's
// stop and start of B are driven at once, and so is a person's start of A itself, to which A's claim
// yields as it yields today; of the memory A's short line alone is told.
#[test]
fn mem5_5_a_persons_start_is_never_held_for_physical_memory() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(8 * GIB);
    let host = mem_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A],
        &clock,
        &commit,
        |config| config.with_physical_memory_for_test(Arc::clone(&memory.seam)),
    );
    stop(&host, A, 9_041);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    next_available(&memory);
    await_lines(&host, |lines| told(lines) == 1);

    stop(&host, B, 9_042);
    let started = control(&host, B, EmulatorInstanceAction::Start, 9_043);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    assert_eq!((stops(&b_state), emulator_starts(&b_state)), (1, 1));

    clock.advance(READ_MS);
    next_available(&memory);
    assert_eq!(emulator_starts(&a_state), 0, "A still waits");
    let started = control(&host, A, EmulatorInstanceAction::Start, 9_044);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    let lines = await_lines(&host, |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartSuperseded, A))
    });
    assert_eq!(emulator_starts(&a_state), 1, "the person's Start of A");
    assert_eq!(stamp(&host), Some(READ_MS));
    assert_eq!(told(&lines), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The ladder's emulator-restart rung is held neither for physical memory nor behind a start that
// waits for it, whether it asks the gate before its Stop (B has no idle action, so no wake can bring
// it back) or after it (B's idle action stops its emulator). C's automatic start holds the turn and
// waits for memory at 8 GiB. B's drill: its rung reads no physical memory and stops and starts B's
// emulator at once. C still waits, now for the spacing after B's Start; the memory back at the line,
// it starts 30 s after B, its episode 30 s long.
#[test]
fn mem5_6_the_ladders_rung_goes_ahead_of_a_start_that_waits_for_physical_memory() {
    for (case, idle_action) in [
        ("asked before its Stop", None),
        ("asked after its Stop", Some("stop_emulator")),
    ] {
        let root = TempDir::new().expect("tempdir");
        let (b, c) = (instance_id(), instance_id());
        let (b_state, c_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(1_000_000, 0));
        let commit = commit_at(AMPLE);
        let memory = memory_at(8 * GIB);
        let host = mem3_host(
            &root,
            &clock,
            &commit,
            &[(B, b, &b_state, idle_action), (C, c, &c_state, None)],
            json!({}),
            |config| config.with_physical_memory_for_test(Arc::clone(&memory.seam)),
        );
        clock.advance(LATER_MS);
        stop(&host, C, 9_051);
        assert_eq!(
            host.enqueue_emulator_autostart().expect("enqueue"),
            1,
            "{case}"
        );
        next_available(&memory);
        await_lines(&host, |lines| {
            lines
                .iter()
                .any(|line| of_alias(line, HostCode::EmulatorAutostartMemoryShort, C))
        });

        let events = drill(&host, B, 9_052);
        assert!(restarted(&events), "{case}: B's rung went ahead of C");
        assert_eq!(
            (stops(&b_state), emulator_starts(&b_state)),
            (1, 1),
            "{case}: B's Stop and Start"
        );
        assert_eq!(stamp(&host), Some(LATER_MS), "{case}: B's Start");
        assert!(
            memory.reads.try_recv().is_err(),
            "{case}: the rung read no physical memory"
        );
        assert_eq!(emulator_starts(&c_state), 0, "{case}: C still waits");

        memory.available.store(LINE, Ordering::Release);
        clock.advance(SPACING_MS);
        let lines = await_started(&host, C);
        assert_eq!(
            stamp(&host),
            Some(LATER_MS + SPACING_MS),
            "{case}: C's Start 30 s after B's"
        );
        let ready = the_one(&lines, HostCode::EmulatorAutostartMemoryReady);
        assert_read(&ready, C, LINE);
        assert_eq!(
            ready.value("elapsed_ms"),
            Some(&json!(SPACING_MS)),
            "{case}"
        );
        assert_eq!(told(&lines), 2, "{case}: C's short and ready lines");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// A read of the physical memory that fails holds nothing: A starts at once and B at the end of the
// spacing. The failure is recorded with the read's own code, once for the streak, an error under A,
// whose claim read first.
#[test]
fn mem5_7_a_failing_read_of_the_physical_memory_holds_nothing_and_is_recorded_once() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), AMPLE);
    let memory = memory_at(GIB);
    memory.failing.store(true, Ordering::Release);
    let host = mem_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        |config| config.with_physical_memory_for_test(Arc::clone(&memory.seam)),
    );
    stop(&host, A, 9_061);
    stop(&host, B, 9_062);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert!(next_read(&memory).is_err(), "A's read fails");
    await_started(&host, A);
    assert_eq!(stamp(&host), Some(0));

    assert!(next_read(&memory).is_err(), "B's read fails");
    clock.advance(SPACING_MS);
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(SPACING_MS));
    assert_eq!(told(&lines), 1, "the failed read once, no short episode");
    assert_eq!(
        records(&host),
        [(
            Some(a),
            EventSeverity::Error,
            "performance_memory_status_failed".to_owned()
        )]
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
