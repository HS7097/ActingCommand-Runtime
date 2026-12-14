// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-2 (0.12.114; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): a decision to start an emulator reads where the emulator host program runs and is held
//! or refused only in a danger state. An automatic start is held while the emulators are split and
//! goes on by itself once they are not; a person's start or restart is refused, naming each side's
//! emulators; a service running twice counts only when a second read finds it again; a read that
//! cannot tell and a setting the host program does not meet hold and refuse nothing.
//!
//! Every host here has one instance, emulator-controlled from its start (`x_state`), the
//! configured start of its emulator, internet access, the Runtime's manual clock and a fake
//! provider that answers the scripted reads of where the host program runs. No commit seam: the
//! start gate of #503 MEM is not consulted. Every wait returns as soon as what it waits for is
//! reported or recorded; `GATE_WAIT` only bounds a broken run.

use super::gate_369_s6c::{GATE_WAIT, connectivity, control, send, stop};
use super::gate_511_hostdesk1::{bound, status_of};
use super::gate_idle1p::{emulator_starts, stops, x_state};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, EmulatorHostMismatch, EmulatorHostPlace, EmulatorHostPlacement,
    EmulatorHostSide, EmulatorHostTarget, EmulatorHostUnreadable, EmulatorInstanceAction,
    RuntimeChannel, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_host_metrics::NetworkConnectivity;
use actingcommand_runtime_config::emulator_host::{BACKGROUND_DESKTOP, NEXT_START};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const A: &str = "hostdesk.instance.a";
const DEFAULT: &str = "Default";
const BACKGROUND: &str = "background";
/// `emulator_host.duplicate_confirm_ms`'s default.
const CONFIRM_MS: u64 = 5_000;
/// How far the manual clock moves between a Start and the next Stop of one emulator, as a real
/// host's clock moves (a second `device.connected` at the same millisecond is not newer).
const LATER_MS: u64 = 1_000;
/// The codes a start decision tells a person by.
const PLACEMENT_CODES: [HostCode; 4] = [
    HostCode::EmulatorAutostartHostSplit,
    HostCode::EmulatorAutostartHostMisplaced,
    HostCode::EmulatorAutostartHostClear,
    HostCode::EmulatorHostUnreadable,
];

pub(super) fn side(desktop: &str, instance_indices: &[u16]) -> EmulatorHostSide {
    EmulatorHostSide {
        desktop: desktop.to_owned(),
        instance_indices: instance_indices.to_vec(),
        unnumbered: 0,
    }
}

pub(super) fn on(desktop: &str) -> EmulatorHostPlace {
    EmulatorHostPlace::OnDesktop {
        desktop: desktop.to_owned(),
    }
}

/// A read that found `host`, `emulators` and `service_duplicated`, the Runtime on `Default`.
pub(super) fn read(
    host: EmulatorHostPlace,
    emulators: Vec<EmulatorHostSide>,
    service_duplicated: bool,
) -> EmulatorHostPlacement {
    EmulatorHostPlacement {
        host,
        emulators,
        service_duplicated,
        runtime_desktop: Some(DEFAULT.to_owned()),
    }
}

/// The emulators split: instance 0 on `Default`, 1 and 3 on `background`, the host program there.
pub(super) fn split() -> EmulatorHostPlacement {
    read(
        on(BACKGROUND),
        vec![side(DEFAULT, &[0]), side(BACKGROUND, &[1, 3])],
        false,
    )
}

/// Every emulator beside the host program on `Default`: no danger.
pub(super) fn together() -> EmulatorHostPlacement {
    read(on(DEFAULT), vec![side(DEFAULT, &[0])], false)
}

/// A service running twice, every emulator beside the host program.
fn service_twice() -> EmulatorHostPlacement {
    read(on(DEFAULT), vec![side(DEFAULT, &[0])], true)
}

/// The script answering `reads` in order, the last one kept.
pub(super) fn script(reads: Vec<EmulatorHostPlacement>) -> FakeEmulatorHostScript {
    Arc::new(std::sync::Mutex::new(VecDeque::from(reads)))
}

/// `script` answers `reads` from now on.
pub(super) fn answer(script: &FakeEmulatorHostScript, reads: Vec<EmulatorHostPlacement>) {
    *script.lock().expect("the emulator host script") = VecDeque::from(reads);
}

/// A started host of the instance `A` (`instance`, `state`) that names `start_emulator`, on
/// `clock`, whose provider answers `script` and counts its reads in `reads`; `configure` adds to
/// the configuration.
pub(super) fn hostdesk_host(
    root: &TempDir,
    instance: InstanceId,
    state: &Arc<FakeState>,
    clock: &Arc<ManualRuntimeClock>,
    script: &FakeEmulatorHostScript,
    reads: &Arc<AtomicUsize>,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    let (connected, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    RuntimeHost::start(
        configure(
            config(root)
                .with_runtime_clock(clock.clone())
                .with_emulator_autostart(vec![A.to_owned()])
                .with_network_connectivity_for_test(connected),
        ),
        Arc::new(
            FakeProvider::from_entries(vec![(A.to_owned(), instance, Arc::clone(state))])
                .with_emulator_host_script(Arc::clone(script), Arc::clone(reads)),
        ),
    )
    .expect("runtime host")
}

/// One emulator control of `A` as `actingctl emulator <action>` sends it: its receipt and, when
/// it was refused, its failure outcome.
fn control_with_outcome(
    host: &RuntimeHost,
    action: EmulatorInstanceAction,
    connection: u64,
) -> (RuntimeReceipt, Option<Outcome>) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::ControlEmulatorInstance {
            instance_alias: A.to_owned(),
            action,
        },
    );
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("receipt");
    let outcome = host
        .failure_outcome_for_test(request.request_id())
        .expect("refusal outcomes");
    (receipt, outcome)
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

/// Whether the configured start of `A` was reported started.
fn started(lines: &[Outcome]) -> bool {
    lines.iter().any(|line| {
        line.is(HostCode::EmulatorAutostartStarted) && line.value("alias") == Some(&json!(A))
    })
}

/// The `runtime.failed` records of a start decision, in ledger order: the instance, the severity
/// and the outcome.
fn placement_records(host: &RuntimeHost) -> Vec<(Option<InstanceId>, EventSeverity, Outcome)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if PLACEMENT_CODES
                    .iter()
                    .any(|code| record.outcome().is(*code)) =>
            {
                Some((
                    event.links().instance_id().copied(),
                    event.severity(),
                    record.outcome().clone(),
                ))
            }
            _ => None,
        })
        .collect()
}

/// The `emulators` value of one emulator per entry of `entries`, `(desktop, instance number)`.
fn emulators(entries: &[(&str, u16)]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|(desktop, index)| json!({"desktop": desktop, "instance_index": index}))
            .collect(),
    )
}

/// The configuration actingd assembles over the defaults file for the instance `instance`, which
/// names `start_emulator`.
pub(super) fn manifest(instance: InstanceId) -> RuntimeConfigManifest {
    let id = match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    };
    let entry = json!({"instance_id": id, "stuck_recovery": false, "start_emulator": true});
    let file = json!({ "instances": [entry] });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[id], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// One `ConfigureSettings` of `key` to `value`, as `actingctl config set` sends it.
pub(super) fn configure(
    host: &RuntimeHost,
    key: &str,
    value: Value,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: key.to_owned(),
                value: Some(value),
            }],
            expected_version: None,
        },
        connection,
    )
}

// An automatic start held while the emulators are split, and let go by itself once they are not:
// the configured start's claim, with the start turn, reads the split and holds with one
// `emulator_autostart_host_split` (alias, each running emulator with its desktop and number, no
// service twice); it reads again only 5 s later on the Runtime clock and holds on, telling nothing
// more. Once the emulators are beside the host program it reads that, tells
// `emulator_autostart_host_clear` with the 5 s the hold lasted, and starts. Both lines are also
// `runtime.failed` records under the instance, a warning and an info.
#[test]
fn hostdesk2_an_automatic_start_is_held_while_the_emulators_are_split_and_goes_on_by_itself() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let script = script(vec![split()]);
    let reads = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &script, &reads, |config| config);
    stop(&host, A, 6_001);
    assert_eq!(reads.load(Ordering::Acquire), 0, "a stop reads nothing");

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    let lines = await_lines(&host, |lines| {
        count(lines, HostCode::EmulatorAutostartHostSplit) == 1
    });
    let held = lines
        .iter()
        .find(|line| line.is(HostCode::EmulatorAutostartHostSplit))
        .expect("the split line");
    assert_eq!(held.value("alias"), Some(&json!(A)));
    assert_eq!(
        held.value("emulators"),
        Some(&emulators(&[
            (DEFAULT, 0),
            (BACKGROUND, 1),
            (BACKGROUND, 3)
        ]))
    );
    assert_eq!(held.value("service_duplicated"), Some(&json!(false)));
    assert_eq!(emulator_starts(&a_state), 0);
    assert_eq!(
        reads.load(Ordering::Acquire),
        1,
        "one read until 5 s have passed"
    );

    answer(&script, vec![together()]);
    clock.advance(5_000);
    let lines = await_lines(&host, started);
    assert_eq!(count(&lines, HostCode::EmulatorAutostartHostSplit), 1);
    let clear = lines
        .iter()
        .find(|line| line.is(HostCode::EmulatorAutostartHostClear))
        .expect("the clear line");
    assert_eq!(clear.value("alias"), Some(&json!(A)));
    assert_eq!(clear.value("elapsed_ms"), Some(&json!(5_000)));
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(reads.load(Ordering::Acquire), 2);

    let records = placement_records(&host);
    let [
        (split_instance, split_severity, split_outcome),
        (clear_instance, clear_severity, clear_outcome),
    ] = &records[..]
    else {
        panic!("a split and a clear record: {records:?}");
    };
    assert!(split_outcome.is(HostCode::EmulatorAutostartHostSplit));
    assert_eq!(
        (*split_instance, *split_severity),
        (Some(a), EventSeverity::Warning)
    );
    assert!(clear_outcome.is(HostCode::EmulatorAutostartHostClear));
    assert_eq!(
        (*clear_instance, *clear_severity),
        (Some(a), EventSeverity::Info)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A person's start while the emulators are split is refused before anything is driven:
// `emulator_control_host_split`, naming every running emulator with its desktop and number. A
// restart while the one running emulator is on `background` and the host program on `Default`
// (a new emulator would land beside none of them) is refused `emulator_control_host_misplaced`,
// naming that emulator and the desktop it would land on, its Stop not driven either. The stop
// before them read nothing.
#[test]
fn hostdesk2_a_persons_start_in_a_danger_state_is_refused_naming_each_sides_emulators() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let script = script(vec![split()]);
    let reads = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &script, &reads, |config| config);
    stop(&host, A, 6_011);
    assert_eq!(reads.load(Ordering::Acquire), 0, "a stop reads nothing");
    let stops_before = stops(&a_state);

    let (receipt, outcome) = control_with_outcome(&host, EmulatorInstanceAction::Start, 6_012);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert!(
        outcome.is(HostCode::EmulatorControlHostSplit),
        "{outcome:?}"
    );
    assert_eq!(outcome.value("alias"), Some(&json!(A)));
    assert_eq!(
        outcome.value("emulators"),
        Some(&emulators(&[
            (DEFAULT, 0),
            (BACKGROUND, 1),
            (BACKGROUND, 3)
        ]))
    );
    assert_eq!(outcome.value("service_duplicated"), Some(&json!(false)));
    assert_eq!(emulator_starts(&a_state), 0);
    assert_eq!(reads.load(Ordering::Acquire), 1);

    answer(
        &script,
        vec![read(on(DEFAULT), vec![side(BACKGROUND, &[2])], false)],
    );
    let (receipt, outcome) = control_with_outcome(&host, EmulatorInstanceAction::Restart, 6_013);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert!(
        outcome.is(HostCode::EmulatorControlHostMisplaced),
        "{outcome:?}"
    );
    assert_eq!(outcome.value("alias"), Some(&json!(A)));
    assert_eq!(
        outcome.value("emulators"),
        Some(&emulators(&[(BACKGROUND, 2)]))
    );
    assert_eq!(outcome.value("landing_desktop"), Some(&json!(DEFAULT)));
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (stops_before, 0),
        "the restart drove nothing"
    );
    assert_eq!(reads.load(Ordering::Acquire), 2);
    assert!(
        placement_records(&host).is_empty(),
        "a refusal is its own record"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A service running twice with every emulator beside the host program counts only when a second
// read, `duplicate_confirm_ms` later on the Runtime clock, finds it again: a second read that
// finds the services once lets the person's start go on; one that finds them twice again refuses
// it `emulator_control_host_split` with `service_duplicated`.
#[test]
fn hostdesk2_a_service_running_twice_counts_only_when_a_second_read_finds_it_again() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let script = script(vec![service_twice(), together()]);
    let reads = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &script, &reads, |config| config);
    stop(&host, A, 6_021);

    let at = clock.monotonic_ms();
    let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 6_022);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    assert_eq!(reads.load(Ordering::Acquire), 2, "the second read decided");
    assert_eq!(
        clock.monotonic_ms(),
        at + CONFIRM_MS,
        "read again 5 s later"
    );
    assert_eq!(emulator_starts(&a_state), 1);
    clock.advance(LATER_MS);
    stop(&host, A, 6_023);

    answer(&script, vec![service_twice(), service_twice()]);
    let (receipt, outcome) = control_with_outcome(&host, EmulatorInstanceAction::Start, 6_024);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert!(
        outcome.is(HostCode::EmulatorControlHostSplit),
        "{outcome:?}"
    );
    assert_eq!(outcome.value("service_duplicated"), Some(&json!(true)));
    assert_eq!(
        outcome.value("emulators"),
        Some(&emulators(&[(DEFAULT, 0)]))
    );
    assert_eq!(reads.load(Ordering::Acquire), 4);
    assert_eq!(emulator_starts(&a_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A read that cannot tell holds and refuses nothing (a read that never comes good would otherwise
// start no emulator again): the host program runs without a window while an emulator is on
// `background`, where a new one would land cannot be told; a person's start goes on, and so does
// the automatic start after it. What the reads could not tell is told once, at its first read, a
// warning under the instance; the same cause again tells nothing.
#[test]
fn hostdesk2_a_read_that_cannot_tell_holds_and_refuses_nothing() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let unreadable = read(
        EmulatorHostPlace::Unreadable {
            cause: EmulatorHostUnreadable::HostWithoutWindow,
            desktop: None,
            os_error: None,
        },
        vec![side(BACKGROUND, &[1])],
        false,
    );
    let script = script(vec![unreadable]);
    let reads = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &script, &reads, |config| config);
    stop(&host, A, 6_031);

    let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 6_032);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    assert_eq!(emulator_starts(&a_state), 1);
    clock.advance(LATER_MS);
    stop(&host, A, 6_033);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    let lines = await_lines(&host, started);
    assert_eq!(count(&lines, HostCode::EmulatorAutostartHostSplit), 0);
    assert_eq!(count(&lines, HostCode::EmulatorAutostartHostMisplaced), 0);
    assert_eq!(emulator_starts(&a_state), 2);
    assert_eq!(reads.load(Ordering::Acquire), 2, "one read per decision");

    let records = placement_records(&host);
    let [(instance, severity, outcome)] = &records[..] else {
        panic!("one record of what the reads could not tell: {records:?}");
    };
    assert!(outcome.is(HostCode::EmulatorHostUnreadable), "{outcome:?}");
    assert_eq!((*instance, *severity), (Some(a), EventSeverity::Warning));
    assert_eq!(outcome.value("alias"), Some(&json!(A)));
    assert_eq!(
        outcome.value("placement_unreadable"),
        Some(&json!("host_without_window"))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A setting the host program does not meet holds and refuses nothing: `emulator_host.next_start`
// set to `background` by an instruction (the background desktop's name only by the file), the
// host program and its emulator on `Default`. The status shows the setting, the background
// desktop and `host_on_other_desktop`; a person's start goes on, and so does the automatic start
// after it, telling nothing.
#[test]
fn hostdesk2_a_setting_the_host_program_does_not_meet_holds_and_refuses_nothing() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let script = script(vec![together()]);
    let reads = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &script, &reads, |config| {
        config.with_config_manifest(manifest(a))
    });
    let set = configure(&host, NEXT_START, json!("background"), 6_041);
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    let refused = configure(&host, BACKGROUND_DESKTOP, json!("elsewhere"), 6_042);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(refused.outcome().code().as_str(), "config_key_not_settable");

    let mut lab = bound(&host, RuntimeChannel::Lab);
    let status = status_of(&mut lab, EventActor::Lab, EventSource::Lab);
    let shown = status
        .emulator_host()
        .expect("the lab answer carries emulator_host");
    assert_eq!(shown.placement, together());
    assert_eq!(shown.next_start, EmulatorHostTarget::Background);
    assert!(!shown.background_desktop.is_empty());
    assert_ne!(shown.background_desktop, DEFAULT);
    assert_eq!(
        shown.mismatch,
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );

    stop(&host, A, 6_043);
    let started_by_hand = control(&host, A, EmulatorInstanceAction::Start, 6_044);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    clock.advance(LATER_MS);
    stop(&host, A, 6_045);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    await_lines(&host, started);
    assert_eq!(emulator_starts(&a_state), 2);
    assert!(placement_records(&host).is_empty(), "nothing told");
    drop(lab);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
