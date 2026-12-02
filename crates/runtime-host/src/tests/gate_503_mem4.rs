// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-4 (0.12.120; `contracts/emulator-control.md`, "Commit headroom and spacing";
//! `contracts/runtime-config.md`, "The `emulator_control` section"): the start gate keeps room for
//! the emulators that started a short while ago and have not taken all their commit yet. The
//! reserve an automatic start and the ladder's emulator-restart rung require is
//! `emulator_control.start_commit_reserve_bytes` plus `emulator_control.start_ramp_reserve_bytes`
//! for each emulator of another instance than the asker's whose Start of any kind returned within
//! `emulator_control.start_ramp_ms` and that no Stop of any kind has returned stopped since (the
//! coordinator's rulings of 12-02: a failed Stop leaves it counted; the asker's own is never
//! counted, its emulator does not run). Held so, the gate's records keep the reserve
//! alone in `commit_reserve_bytes` and carry the share in `commit_ramp_reserve_bytes` and the
//! emulators counted in `commit_ramp_count`; so does the ready line of the start that passes. With
//! either key 0 the gate and its records are what they were.
//!
//! Every host here takes #503 MEM's commit seam (`with_commit_sample_for_test`: scripted reads in
//! order, then a value the test sets, each read also sent to the test), the Runtime's manual
//! clock, internet access, the scripted emulators of `gate_idle1p` (emulator-controlled from their
//! start), the emulator watch off and `start_spacing_ms` 0, so that only the headroom holds a
//! start; the share's keys are the defaults file's (300 s, 6 GiB) unless a test names them. Every
//! wait returns as soon as what it waits for is read, reported or recorded; `GATE_WAIT` only
//! bounds a broken run. No clock is read in this file.

use super::emulator_controller::{
    FAKE_EMULATOR_PORT, ScriptedControl, running_state, stopped_state,
};
use super::gate_369_s6c::{GATE_WAIT, connectivity, control, send, stop};
use super::gate_idle1p::{emulator_starts, stops, x_state};
use super::*;
use crate::codes::HostCode;
use crate::host::{CommitReadForTest, CommitSampleForTest};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, EmulatorInstanceAction, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_device::DeviceProcessPresence;
use actingcommand_device::codes::DeviceStage;
use actingcommand_host_metrics::{CommitSample, NetworkConnectivity};
use actingcommand_runtime_config::emulator_control::START_RAMP_RESERVE_BYTES;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const A: &str = "mem4.instance.a";
const B: &str = "mem4.instance.b";
const C: &str = "mem4.instance.c";
const GIB: u64 = 1 << 30;
/// The scripted commit limit.
const LIMIT: u64 = 100 * GIB;
/// `emulator_control.start_commit_reserve_bytes`'s default: 16 GiB.
const RESERVE: u64 = 17_179_869_184;
/// `emulator_control.start_ramp_reserve_bytes`'s default: 6 GiB.
const SHARE: u64 = 6_442_450_944;
/// How often the gate reads the commit while it holds a claim (#503 MEM).
const READ_MS: u64 = 5_000;
/// The gate's three codes (#503 MEM).
const GATE_CODES: [HostCode; 3] = [
    HostCode::EmulatorAutostartCommitShort,
    HostCode::EmulatorAutostartCommitReady,
    HostCode::EmulatorAutostartCommitUnknown,
];

/// The commit seam: the reads of a script in order, then `fallback`'s value, of `LIMIT`; each read
/// is also sent to `reads`.
struct ScriptedCommit {
    fallback: Arc<AtomicU64>,
    reads: mpsc::Receiver<CommitReadForTest>,
    seam: CommitSampleForTest,
}

fn scripted_commit(script: Vec<u64>, fallback: u64) -> ScriptedCommit {
    let script = std::sync::Mutex::new(VecDeque::from(script));
    let fallback = Arc::new(AtomicU64::new(fallback));
    let (sender, reads) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let then = Arc::clone(&fallback);
    let seam: CommitSampleForTest = Arc::new(move || -> CommitReadForTest {
        let bytes = script
            .lock()
            .expect("commit script")
            .pop_front()
            .unwrap_or_else(|| then.load(Ordering::Acquire));
        let read: CommitReadForTest = Ok(CommitSample {
            limit_bytes: LIMIT,
            available_bytes: bytes,
        });
        let _ = sender.lock().expect("commit reads").send(read);
        read
    });
    ScriptedCommit {
        fallback,
        reads,
        seam,
    }
}

/// The available commit of the next read the gate took.
fn next_read(commit: &ScriptedCommit) -> u64 {
    commit
        .reads
        .recv_timeout(GATE_WAIT)
        .expect("a commit read")
        .expect("a commit sample")
        .available_bytes
}

/// The configuration actingd assembles over the defaults file from an `emulator_control` section
/// of `section`, naming no instance: the watch off and, unless `section` names it, the spacing 0.
fn manifest(section: Value) -> RuntimeConfigManifest {
    let mut emulator_control = section;
    emulator_control["watch_enabled"] = json!(false);
    if emulator_control.get("start_spacing_ms").is_none() {
        emulator_control["start_spacing_ms"] = json!(0);
    }
    let file = json!({ "emulator_control": emulator_control });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A started host of `instances` on `clock`, with the commit seam of `commit`, internet access and
/// `section` in the `emulator_control` section (`manifest`); the instances `starting` name
/// `start_emulator`, in this order.
fn mem4_host(
    root: &TempDir,
    instances: &[(&str, InstanceId, &Arc<FakeState>)],
    starting: &[&str],
    clock: &Arc<ManualRuntimeClock>,
    commit: &ScriptedCommit,
    section: Value,
) -> RuntimeHost {
    let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let entries = instances
        .iter()
        .map(|(alias, instance, state)| ((*alias).to_owned(), *instance, Arc::clone(state)))
        .collect::<Vec<_>>();
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_emulator_autostart(starting.iter().map(|alias| (*alias).to_owned()).collect())
            .with_network_connectivity_for_test(read)
            .with_commit_sample_for_test(Arc::clone(&commit.seam))
            .with_config_manifest(manifest(section)),
        Arc::new(FakeProvider::from_entries(entries)),
    )
    .expect("runtime host")
}

/// One `ConfigureSettings` of `key` to `value`, as `actingctl config set` sends it; completed.
fn configure_key(host: &RuntimeHost, key: &str, value: Value, connection: u64) {
    let receipt = send(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: key.to_owned(),
                value: Some(value),
            }],
            expected_version: None,
        },
        connection,
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// The report lines once `done` holds for them (none is taken).
fn await_lines(host: &RuntimeHost, done: impl Fn(&[Outcome]) -> bool) -> Vec<Outcome> {
    host.emulator_autostart_reports()
        .await_lines_for_test(done, GATE_WAIT)
        .expect("the awaited report lines")
}

fn count(lines: &[Outcome], code: HostCode) -> usize {
    lines.iter().filter(|line| line.is(code)).count()
}

/// The report lines once the automatic start of `alias` was reported started.
fn await_started(host: &RuntimeHost, alias: &str) -> Vec<Outcome> {
    await_lines(host, |lines| {
        lines.iter().any(|line| {
            line.is(HostCode::EmulatorAutostartStarted)
                && line.value("alias") == Some(&json!(alias))
        })
    })
}

/// The report lines once `code` was reported once.
fn await_one(host: &RuntimeHost, code: HostCode) -> Vec<Outcome> {
    await_lines(host, |lines| count(lines, code) == 1)
}

/// The one line of `code` among `lines`.
fn the_one(lines: &[Outcome], code: HostCode) -> Outcome {
    let found = lines
        .iter()
        .filter(|line| line.is(code))
        .cloned()
        .collect::<Vec<_>>();
    let [one] = &found[..] else {
        panic!("one {}: {lines:?}", code.as_str());
    };
    one.clone()
}

/// When the latest emulator Start returned, as the spacing reads it.
fn stamp(host: &RuntimeHost) -> Option<u64> {
    host.emulator_start_returned_for_test()
        .expect("the start gate's memory")
}

/// `outcome` names the reserve alone and the share of `counted` emulators just started; with
/// `counted` 0, no share at all.
fn assert_share(outcome: &Outcome, counted: u64) {
    assert_eq!(
        outcome.value("commit_reserve_bytes"),
        Some(&json!(RESERVE)),
        "{outcome:?}"
    );
    if counted == 0 {
        assert_eq!(
            outcome.value("commit_ramp_reserve_bytes"),
            None,
            "{outcome:?}"
        );
        assert_eq!(outcome.value("commit_ramp_count"), None, "{outcome:?}");
    } else {
        assert_eq!(
            outcome.value("commit_ramp_reserve_bytes"),
            Some(&json!(SHARE * counted)),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.value("commit_ramp_count"),
            Some(&json!(counted)),
            "{outcome:?}"
        );
    }
}

/// One `runtime.failed` record of the gate.
struct GateRecord {
    instance: Option<InstanceId>,
    severity: EventSeverity,
    outcome: Outcome,
}

/// The gate's `runtime.failed` records, in ledger order.
fn gate_records(host: &RuntimeHost) -> Vec<GateRecord> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if GATE_CODES.iter().any(|code| record.outcome().is(*code)) =>
            {
                Some(GateRecord {
                    instance: event.links().instance_id().copied(),
                    severity: event.severity(),
                    outcome: record.outcome().clone(),
                })
            }
            _ => None,
        })
        .collect()
}

// One emulator just started. A starts on ample commit at 0. B, next in line, reads 20 GiB, above
// the 16 GiB reserve and below the reserve and A's 6 GiB share: it holds the turn, with one
// emulator_autostart_commit_short naming the reserve alone, the share and one emulator counted. At
// 5 s it reads a byte less than the reserve and the share and still waits; at 10 s it reads them
// exactly and starts, with emulator_autostart_commit_ready naming them too. Both lines are
// runtime.failed records under B.
#[test]
fn mem4_1_an_emulator_just_started_holds_the_next_start_until_the_reserve_and_its_share() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(
        vec![32 * GIB, 20 * GIB, RESERVE + SHARE - 1],
        RESERVE + SHARE,
    );
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_101);
    stop(&host, B, 8_102);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_read(&commit), 32 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(stamp(&host), Some(0), "A's Start returned at 0");

    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    let short = the_one(&lines, HostCode::EmulatorAutostartCommitShort);
    assert_eq!(short.value("alias"), Some(&json!(B)));
    assert_eq!(
        short.value("commit_available_bytes"),
        Some(&json!(20 * GIB))
    );
    assert_eq!(short.value("commit_limit_bytes"), Some(&json!(LIMIT)));
    assert_share(&short, 1);
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), RESERVE + SHARE - 1, "B's read at 5 s");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), RESERVE + SHARE, "B's read at 10 s");
    let lines = await_started(&host, B);
    assert_eq!(
        stamp(&host),
        Some(2 * READ_MS),
        "B's Start at 10 s, not at 0 or 5 s"
    );
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(B)));
    assert_eq!(ready.value("elapsed_ms"), Some(&json!(2 * READ_MS)));
    assert_eq!(
        ready.value("commit_available_bytes"),
        Some(&json!(RESERVE + SHARE))
    );
    assert_share(&ready, 1);
    assert_eq!(count(&lines, HostCode::EmulatorAutostartCommitShort), 1);
    assert_eq!(
        (emulator_starts(&a_state), emulator_starts(&b_state)),
        (1, 1)
    );

    let records = gate_records(&host);
    let [short_record, ready_record] = &records[..] else {
        panic!("a short and a ready record: {}", records.len());
    };
    assert!(
        short_record
            .outcome
            .is(HostCode::EmulatorAutostartCommitShort)
    );
    assert_eq!(
        (short_record.instance, short_record.severity),
        (Some(b), EventSeverity::Warning)
    );
    assert_share(&short_record.outcome, 1);
    assert!(
        ready_record
            .outcome
            .is(HostCode::EmulatorAutostartCommitReady)
    );
    assert_eq!(
        (ready_record.instance, ready_record.severity),
        (Some(b), EventSeverity::Info)
    );
    assert_share(&ready_record.outcome, 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Past the window only the reserve counts. With `start_ramp_ms` 60 s, A starts at 0 and B reads
// 20 GiB, above the reserve and below the reserve and A's share: held at 59 999 ms, B goes on at
// 60 s exactly, on the read it has, and its ready line names the reserve alone.
#[test]
fn mem4_2_past_the_window_only_the_reserve_counts() {
    const WINDOW_MS: u64 = 60_000;
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(vec![32 * GIB], 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        json!({"start_ramp_ms": WINDOW_MS}),
    );
    stop(&host, A, 8_201);
    stop(&host, B, 8_202);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_read(&commit), 32 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    assert_share(&the_one(&lines, HostCode::EmulatorAutostartCommitShort), 1);
    clock.advance(25_000);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 25 s");
    clock.advance(25_000);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 50 s");
    clock.advance(WINDOW_MS - 50_000 - 1);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 59 999 ms");
    clock.advance(1);
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(WINDOW_MS), "B's Start at 60 s exactly");
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("elapsed_ms"), Some(&json!(WINDOW_MS)));
    assert_eq!(
        ready.value("commit_available_bytes"),
        Some(&json!(20 * GIB))
    );
    assert_share(&ready, 0);
    assert_eq!(emulator_starts(&b_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Two emulators just started count two shares. A and B start on ample commit at 0; C reads a byte
// less than the reserve and two shares and waits, its short line naming 12 GiB and two emulators;
// at 5 s it reads them exactly and starts, its ready line naming them too.
#[test]
fn mem4_3_two_emulators_just_started_count_two_shares() {
    let root = TempDir::new().expect("tempdir");
    let (a, b, c) = (instance_id(), instance_id(), instance_id());
    let (a_state, b_state, c_state) = (x_state(), x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(
        vec![40 * GIB, 40 * GIB, RESERVE + 2 * SHARE - 1],
        RESERVE + 2 * SHARE,
    );
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state), (C, c, &c_state)],
        &[A, B, C],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_301);
    stop(&host, B, 8_302);
    stop(&host, C, 8_303);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 3);
    assert_eq!(next_read(&commit), 40 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(next_read(&commit), 40 * GIB, "B's read");
    await_started(&host, B);
    assert_eq!(
        next_read(&commit),
        RESERVE + 2 * SHARE - 1,
        "C's first read"
    );
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    let short = the_one(&lines, HostCode::EmulatorAutostartCommitShort);
    assert_eq!(short.value("alias"), Some(&json!(C)));
    assert_share(&short, 2);
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), RESERVE + 2 * SHARE, "C's read at 5 s");
    let lines = await_started(&host, C);
    assert_eq!(stamp(&host), Some(READ_MS), "C's Start at 5 s");
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(C)));
    assert_share(&ready, 2);
    assert_eq!(
        (
            emulator_starts(&a_state),
            emulator_starts(&b_state),
            emulator_starts(&c_state)
        ),
        (1, 1, 1)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// An emulator stopped since its start counts no more. A starts at 0; B reads 20 GiB, above the
// reserve and below the reserve and A's share, and waits (its read at 10 s says it still waited at
// 5 s). A person stops A at 10 s: once that Stop has returned A stopped, B goes on on the read it
// has, its ready line naming the reserve alone.
#[test]
fn mem4_4_an_emulator_stopped_since_its_start_counts_no_more() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(vec![32 * GIB], 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_401);
    stop(&host, B, 8_402);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_read(&commit), 32 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    assert_share(&the_one(&lines, HostCode::EmulatorAutostartCommitShort), 1);
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 5 s");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 10 s");
    assert_eq!(emulator_starts(&b_state), 0);

    stop(&host, A, 8_403);
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(2 * READ_MS), "B's Start after A's Stop");
    assert_eq!(
        stops(&a_state),
        2,
        "A's Stop before the enqueue and the person's"
    );
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(B)));
    assert_eq!(
        ready.value("commit_available_bytes"),
        Some(&json!(20 * GIB))
    );
    assert_share(&ready, 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A person's start counts for the automatic start after it, and is itself never held. With the
// commit at 10 GiB, below the reserve, a person starts A: it is driven at once and reads nothing.
// B's automatic start then reads 20 GiB, above the reserve and below the reserve and A's share,
// and waits with A counted; at the reserve and the share it starts.
#[test]
fn mem4_5_a_persons_start_counts_for_the_automatic_start_after_it_and_is_never_held() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), 10 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[B],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_501);
    stop(&host, B, 8_502);

    let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 8_503);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    assert_eq!(emulator_starts(&a_state), 1, "the person's Start of A");
    assert!(
        commit.reads.try_recv().is_err(),
        "the person's start reads nothing"
    );
    assert_eq!(stamp(&host), Some(0));

    commit.fallback.store(20 * GIB, Ordering::Release);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    let short = the_one(&lines, HostCode::EmulatorAutostartCommitShort);
    assert_eq!(short.value("alias"), Some(&json!(B)));
    assert_share(&short, 1);
    commit.fallback.store(RESERVE + SHARE, Ordering::Release);
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), RESERVE + SHARE, "B's read at 5 s");
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(READ_MS), "B's Start at 5 s");
    assert_share(&the_one(&lines, HostCode::EmulatorAutostartCommitReady), 1);
    assert_eq!(emulator_starts(&b_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The ladder's emulator-restart rung asks the same gate (`rung_start_held_for_test`, the rung's own
// ask). A person starts A; B's rung, reading 20 GiB, above the reserve and below the reserve and
// A's share, is held with recovery_emulator_start_commit_short naming the read, the reserve alone,
// the share and one emulator counted, and the episode's short line under B names them too. At the
// reserve and the share the rung's ask passes, and the ready line under B names the share.
#[test]
fn mem4_6_the_ladders_rung_asks_for_the_same_share() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(Vec::new(), 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_601);
    let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 8_602);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );

    let held = host
        .rung_start_held_for_test(B)
        .expect("the rung's ask")
        .expect("the rung held below the reserve and A's share");
    assert_eq!(next_read(&commit), 20 * GIB, "the rung's read");
    assert!(
        held.is(HostCode::RecoveryEmulatorStartCommitShort),
        "{held:?}"
    );
    assert_eq!(held.value("commit_available_bytes"), Some(&json!(20 * GIB)));
    assert_eq!(held.value("commit_limit_bytes"), Some(&json!(LIMIT)));
    assert_share(&held, 1);
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    let short = the_one(&lines, HostCode::EmulatorAutostartCommitShort);
    assert_eq!(short.value("alias"), Some(&json!(B)));
    assert_share(&short, 1);

    commit.fallback.store(RESERVE + SHARE, Ordering::Release);
    assert!(
        host.rung_start_held_for_test(B)
            .expect("the rung's ask")
            .is_none(),
        "the rung passes at the reserve and the share"
    );
    assert_eq!(
        next_read(&commit),
        RESERVE + SHARE,
        "the rung's second read"
    );
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitReady);
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(B)));
    assert_share(&ready, 1);
    assert_eq!(
        (stops(&b_state), emulator_starts(&b_state)),
        (0, 0),
        "the asks drive nothing"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Either key 0 leaves the gate as it was. A person starts A at 0. A's rung, reading 10 GiB, below
// the reserve, is held with recovery_emulator_start_commit_short and opens the episode with
// emulator_autostart_commit_short under A; at 5 s B's automatic start reads 20 GiB, above the
// reserve though below the reserve and A's share, and goes on at once, ending the episode with
// emulator_autostart_commit_ready. The three carry exactly the members they carried before this
// slice.
#[test]
fn mem4_7_either_key_0_leaves_the_gate_and_its_records_as_they_were() {
    for (what, section) in [
        ("the window 0", json!({"start_ramp_ms": 0})),
        ("the share 0", json!({"start_ramp_reserve_bytes": 0})),
    ] {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let commit = scripted_commit(vec![10 * GIB], 20 * GIB);
        let host = mem4_host(
            &root,
            &[(A, a, &a_state), (B, b, &b_state)],
            &[B],
            &clock,
            &commit,
            section,
        );
        stop(&host, A, 8_701);
        stop(&host, B, 8_702);
        let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 8_703);
        assert_eq!(
            started_by_hand.state(),
            RuntimeReceiptState::Completed,
            "{what}: {started_by_hand:?}"
        );

        let held = host
            .rung_start_held_for_test(A)
            .expect("the rung's ask")
            .expect("the rung held below the reserve");
        assert_eq!(next_read(&commit), 10 * GIB, "{what}: the rung's read");
        assert!(
            held.is(HostCode::RecoveryEmulatorStartCommitShort),
            "{what}: {held:?}"
        );
        assert_eq!(
            Value::Object(held.values().clone()),
            json!({
                "commit_available_bytes": 10 * GIB,
                "commit_limit_bytes": LIMIT,
                "commit_reserve_bytes": RESERVE
            }),
            "{what}"
        );
        let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
        let short = the_one(&lines, HostCode::EmulatorAutostartCommitShort);
        assert_eq!(
            Value::Object(short.values().clone()),
            json!({
                "alias": A,
                "commit_available_bytes": 10 * GIB,
                "commit_limit_bytes": LIMIT,
                "commit_reserve_bytes": RESERVE
            }),
            "{what}"
        );

        clock.advance(READ_MS);
        assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
        assert_eq!(next_read(&commit), 20 * GIB, "{what}: B's read at 5 s");
        let lines = await_started(&host, B);
        assert_eq!(stamp(&host), Some(READ_MS), "{what}: B's Start at 5 s");
        let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
        assert_eq!(
            Value::Object(ready.values().clone()),
            json!({
                "alias": B,
                "elapsed_ms": READ_MS,
                "commit_available_bytes": 20 * GIB,
                "commit_limit_bytes": LIMIT,
                "commit_reserve_bytes": RESERVE
            }),
            "{what}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// The share's keys are read at every tick of the waiting claim: B, held by A's share at 20 GiB,
// goes on at its next tick once an instruction, as `actingctl config set` sends it, sets
// `start_ramp_reserve_bytes` to 0, its ready line naming the reserve alone.
#[test]
fn mem4_8_an_instruction_sets_the_share_at_the_next_tick() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(vec![32 * GIB], 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_801);
    stop(&host, B, 8_802);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_read(&commit), 32 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 5 s");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 10 s");
    assert_eq!(emulator_starts(&b_state), 0);

    configure_key(&host, START_RAMP_RESERVE_BYTES, json!(0), 8_803);
    let lines = await_started(&host, B);
    assert_eq!(stamp(&host), Some(2 * READ_MS), "B's Start at 10 s");
    assert_share(&the_one(&lines, HostCode::EmulatorAutostartCommitShort), 1);
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(
        ready.value("commit_available_bytes"),
        Some(&json!(20 * GIB))
    );
    assert_share(&ready, 0);
    assert_eq!(emulator_starts(&a_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The next Stop of `state`'s emulator fails: the vendor's command line exits 1 (its process check
/// unknown), and the one status read after it finds the emulator stopped or, `stopped` false,
/// running on its port.
fn fail_next_stop(state: &FakeState, stopped: bool) {
    state.emulator.script_control(
        EmulatorInstanceAction::Stop,
        ScriptedControl::Failed {
            stage: DeviceStage::MumuManagerControlExit.location(),
            exit_code: Some(1),
            last_state: None,
            device_process_present: Some(DeviceProcessPresence::Unknown),
        },
    );
    state.emulator.script_read(if stopped {
        stopped_state()
    } else {
        running_state(FAKE_EMULATOR_PORT)
    });
}

/// How many times the automatic start of `alias` was reported started among `lines`.
fn started_count(lines: &[Outcome], alias: &str) -> usize {
    lines
        .iter()
        .filter(|line| {
            line.is(HostCode::EmulatorAutostartStarted)
                && line.value("alias") == Some(&json!(alias))
        })
        .count()
}

// A failed Stop leaves its emulator counted to the window's end (the coordinator's ruling of
// 12-02). A starts at 0; B reads 20 GiB, above the reserve and below the reserve and A's share, and
// waits. A person's Stop of A at 5 s fails (the vendor's command line exits 1, the status read
// after it finds A running): B still waits at 10 s, as its read at 15 s says. A's next Stop, at
// 15 s, returns A stopped, and B goes on on the read it has, its ready line naming the reserve
// alone.
#[test]
fn mem4_9_a_failed_stop_leaves_its_emulator_counted() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(vec![32 * GIB], 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A, B],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 8_901);
    stop(&host, B, 8_902);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    assert_eq!(next_read(&commit), 32 * GIB, "A's read");
    await_started(&host, A);
    assert_eq!(next_read(&commit), 20 * GIB, "B's first read");
    let lines = await_one(&host, HostCode::EmulatorAutostartCommitShort);
    assert_share(&the_one(&lines, HostCode::EmulatorAutostartCommitShort), 1);
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 5 s");

    fail_next_stop(&a_state, false);
    let failed = control(&host, A, EmulatorInstanceAction::Stop, 8_903);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 10 s");
    clock.advance(READ_MS);
    assert_eq!(next_read(&commit), 20 * GIB, "B's read at 15 s");
    assert_eq!(emulator_starts(&b_state), 0, "held after the failed Stop");

    stop(&host, A, 8_904);
    let lines = await_started(&host, B);
    assert_eq!(
        stamp(&host),
        Some(3 * READ_MS),
        "B's Start after A's Stop returned it stopped"
    );
    assert_eq!(
        stops(&a_state),
        3,
        "A's Stop before the enqueue, the failed one and the last"
    );
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(B)));
    assert_share(&ready, 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The asker's own Start is never counted (the coordinator's ruling of 12-02): it asks because its
// emulator does not run now. A starts at 0, the one emulator in the window. A person's Stop of A
// at 1 s fails, though the status read after it finds A stopped: A stays counted for others, so
// B's rung, reading 20 GiB, above the reserve and below the reserve and A's share, is held with one
// emulator counted. A's automatic start again at 2 s, its own Start the only one in the window,
// reads the same 20 GiB and goes on at its first read on the reserve alone, its ready line naming
// no share.
#[test]
fn mem4_10_the_askers_own_start_within_the_window_is_not_counted() {
    const LATER_MS: u64 = 1_000;
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let commit = scripted_commit(vec![32 * GIB], 20 * GIB);
    let host = mem4_host(
        &root,
        &[(A, a, &a_state), (B, b, &b_state)],
        &[A],
        &clock,
        &commit,
        json!({}),
    );
    stop(&host, A, 9_001);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    assert_eq!(next_read(&commit), 32 * GIB, "A's first read");
    await_started(&host, A);
    assert_eq!(stamp(&host), Some(0), "A's first Start at 0");

    clock.advance(LATER_MS);
    fail_next_stop(&a_state, true);
    let failed = control(&host, A, EmulatorInstanceAction::Stop, 9_002);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    let held = host
        .rung_start_held_for_test(B)
        .expect("the rung's ask")
        .expect("B's rung held by A's share");
    assert_eq!(next_read(&commit), 20 * GIB, "B's rung's read");
    assert!(
        held.is(HostCode::RecoveryEmulatorStartCommitShort),
        "{held:?}"
    );
    assert_share(&held, 1);

    clock.advance(LATER_MS);
    assert_eq!(
        host.enqueue_emulator_autostart().expect("enqueue"),
        1,
        "A's endpoint pending again"
    );
    assert_eq!(next_read(&commit), 20 * GIB, "A's read at 2 s");
    let lines = await_lines(&host, |lines| started_count(lines, A) == 2);
    assert_eq!(
        stamp(&host),
        Some(2 * LATER_MS),
        "A's second Start at 2 s, at its first read"
    );
    let ready = the_one(&lines, HostCode::EmulatorAutostartCommitReady);
    assert_eq!(ready.value("alias"), Some(&json!(A)));
    assert_eq!(
        ready.value("commit_available_bytes"),
        Some(&json!(20 * GIB))
    );
    assert_share(&ready, 0);
    assert_eq!(
        (emulator_starts(&a_state), emulator_starts(&b_state)),
        (2, 0)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
