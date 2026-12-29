// SPDX-License-Identifier: AGPL-3.0-only

//! #503 EMU-UNSTOP (0.12.128; `contracts/emulator-control.md`, "Restart"; the owner on 2026-12-03:
//! a hung emulator may be recovered by the Runtime itself). On 12-01 a restart's Stop exited 0,
//! the emulator stayed, and every restart failed `emulator_restart_previous_instance_running`
//! until a person ended the instance's emulator process; the Runtime's next restart then came up.
//! Required state: a restart whose old emulator still runs at
//! `emulator_control.restart_exit_wait_ms` ends the instance's one own emulator process, reads the
//! status again for at most the same bound and launches only once it reads stopped; nothing else
//! is ever ended, and with `emulator_control.end_unstoppable_instance` false the restart is as
//! before. Every Stop first reads the instance's own processes and says what it found.
//!
//! The process table is the fake provider's (`FakeInstanceProcesses`), behind the device crate's
//! own MuMu read and end; its processes have the shapes the coordinator's read of the production
//! host's process list found on 2026-12-03: the emulator process under the installation root's
//! `nx_device\<version>\shell`, a child of the host program, its command line the unquoted program
//! (one doubled separator in it) and `--vm MuMuPlayer-<version>-<index>`, or, as the process a
//! person ended on 12-01, the bare program and `-v <index>`; the virtual machine in the vendor's
//! hypervisor directory, a child of the hypervisor service, `--comment
//! MuMuPlayer-<version>-<index> --startvm <id> --vrde config`; the host program, its helper and
//! the hypervisor service beside them. The vendor's commands are the scripted controller's; the
//! restart's waits run on a test clock that a wait moves forward, so nothing waits for time. An
//! end that ended the process stops the scripted emulator unless the table says otherwise.
//!
//! - 1: still running at the bound, the instance's emulator process is ended, the status reads
//!   stopped and the restart launches; the virtual machine, the host program, its helper, the
//!   service and another instance's processes stay; the Stop's read, the end and the receipt say
//!   so;
//! - 2: no process of the table is the instance's own (another installation's, one created after
//!   the Stop, another instance's): the restart fails as before, `not_found`, nothing ended;
//! - 3: instances 8 and 80 side by side, `-v` shape: only 8's own process is ended;
//! - 5: the switch false: nothing read, recorded or ended, the restart's calls and its failure's
//!   values those of a restart without a process table;
//! - 6: ended, the status still reads running: the restart fails `still_running` and launches
//!   nothing;
//! - 7: the `--vm` shape, its program read from the unquoted command line: instance 0's own is
//!   ended, not 10's in either shape;
//! - 8: a single Stop reads the processes, records the read and ends nothing, also when its wait
//!   expires.

use super::emulator_controller::{
    EmulatorCall, FAKE_EMULATOR_PORT, ScriptedControl, running_state,
};
use super::instance_workers::all_events;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{EmulatorInstanceAction, RuntimeConfigManifest, RuntimePayload};
use actingcommand_device::DeviceProcessPresence;
use actingcommand_device::codes::DeviceStage;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const ALIAS: &str = "emu_unstop.instance";
const STOP: EmulatorInstanceAction = EmulatorInstanceAction::Stop;
const START: EmulatorInstanceAction = EmulatorInstanceAction::Start;
const RESTART: EmulatorInstanceAction = EmulatorInstanceAction::Restart;
/// The configured `restart_exit_wait_ms` of these hosts, not the default 60 000.
const BOUND_MS: u64 = 5_000;
/// The installation's root and its vendor command line, which the instance's binding names.
pub(super) const ROOT: &str = r"C:\vendor\emulator";
const MANAGER: &str = r"C:\vendor\emulator\nx_main\MuMuManager.exe";
/// Another installation of the vendor beside it.
const OTHER_ROOT: &str = r"C:\vendor\emulator-two";
/// The vendor's hypervisor directory, not under the root.
const HYPERVISOR: &str = r"C:\vendor\hypervisor";
/// A creation time before every Stop of these hosts (1970-01-01, in 100 ns since 1601), and one
/// a day after it, after every Stop (the test clock starts at 1 s and moves seconds).
pub(super) const CREATED_BEFORE: u64 = 116_444_736_000_000_000;
const CREATED_AFTER: u64 = CREATED_BEFORE + 864_000_000_000;
/// The host program, its helper and the hypervisor service.
const HOST_PROGRAM: u32 = 4_000;
const HELPER: u32 = 4_010;
const HYPERVISOR_SERVICE: u32 = 4_300;

/// A Runtime clock for the restart's waits: every reading moves it 1 ms on (so records keep
/// strictly increasing times) and every wait moves it on by the wait, returning at once.
struct WaitClock {
    unix_ms: AtomicU64,
    monotonic_ms: AtomicU64,
}

impl RuntimeClock for WaitClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        Ok(RuntimeClockSample {
            unix_ms: self.unix_ms.fetch_add(1, Ordering::SeqCst) + 1,
            monotonic_ms: self.monotonic_ms.fetch_add(1, Ordering::SeqCst) + 1,
        })
    }

    fn pause(&self, duration: Duration) {
        let duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.unix_ms.fetch_add(duration_ms, Ordering::SeqCst);
        self.monotonic_ms.fetch_add(duration_ms, Ordering::SeqCst);
    }
}

// ---- The process table.

fn process(
    process_id: u32,
    parent_process_id: u32,
    image_name: &'static str,
    image_path: Option<String>,
    command_line: &str,
    created: u64,
) -> FakeProcess {
    FakeProcess {
        process_id,
        parent_process_id,
        image_name,
        image_path,
        command_line: Some(command_line.to_owned()),
        created: Some(created),
    }
}

/// The emulator process's program under `root`.
fn device_program(root: &str, version: &str) -> String {
    format!(r"{root}\nx_device\{version}\shell\MuMuNxDevice.exe")
}

/// An emulator process of `root` in the `--vm` shape for `index`: its command line the unquoted
/// program with one doubled separator; its image path readable when `image_readable`, else the
/// command line's program is the one the read goes by.
pub(super) fn vm_shaped_device(
    process_id: u32,
    root: &str,
    index: u16,
    created: u64,
    image_readable: bool,
) -> FakeProcess {
    let command_line =
        format!(r"{root}\nx_device\12.0\shell\\MuMuNxDevice.exe --vm MuMuPlayer-12.0-{index}");
    process(
        process_id,
        HOST_PROGRAM,
        "MuMuNxDevice.exe",
        image_readable.then(|| device_program(root, "12.0")),
        &command_line,
        created,
    )
}

/// An emulator process of the root in the shape of the one a person ended on 12-01: the bare
/// program and `-v <index>`, its image path readable.
fn v_shaped_device(process_id: u32, index: u16) -> FakeProcess {
    process(
        process_id,
        HOST_PROGRAM,
        "MuMuNxDevice.exe",
        Some(device_program(ROOT, "15.0")),
        &format!("MuMuNxDevice.exe -v {index}"),
        CREATED_BEFORE,
    )
}

/// The virtual machine of `index`, in the vendor's hypervisor directory.
pub(super) fn virtual_machine(process_id: u32, version: &str, index: u16) -> FakeProcess {
    let program = format!(r"{HYPERVISOR}\MuMuVMMHeadless.exe");
    process(
        process_id,
        HYPERVISOR_SERVICE,
        "MuMuVMMHeadless.exe",
        Some(program.clone()),
        &format!(
            "\"{program}\" --comment MuMuPlayer-{version}-{index} --startvm \
             00000000-0000-0000-0000-00000000000{} --vrde config",
            index % 10
        ),
        CREATED_BEFORE,
    )
}

/// The host program, its helper and the hypervisor service: no instance's.
fn shared_processes() -> Vec<FakeProcess> {
    vec![
        process(
            HOST_PROGRAM,
            1,
            "MuMuNxMain.exe",
            Some(format!(r"{ROOT}\nx_main\MuMuNxMain.exe")),
            &format!(r#""{ROOT}\nx_main\MuMuNxMain.exe""#),
            CREATED_BEFORE,
        ),
        process(
            HELPER,
            HOST_PROGRAM,
            "MuMuNxService.exe",
            Some(format!(r"{ROOT}\nx_main\MuMuNxService.exe")),
            &format!(r#""{ROOT}\nx_main\MuMuNxService.exe""#),
            CREATED_BEFORE,
        ),
        process(
            HYPERVISOR_SERVICE,
            1,
            "MuMuVMMSVC.exe",
            Some(format!(r"{HYPERVISOR}\MuMuVMMSVC.exe")),
            &format!(r"{HYPERVISOR}\MuMuVMMSVC.exe -Embedding"),
            CREATED_BEFORE,
        ),
    ]
}

/// The table of the instance `instance_index`: the shared processes and `own`.
pub(super) fn table(
    instance_index: u16,
    own: Vec<FakeProcess>,
    end_stops_emulator: bool,
) -> Arc<FakeInstanceProcesses> {
    let mut processes = shared_processes();
    processes.extend(own);
    Arc::new(FakeInstanceProcesses {
        manager: PathBuf::from(MANAGER),
        instance_index,
        processes: std::sync::Mutex::new(processes),
        ended: std::sync::Mutex::new(Vec::new()),
        reads: AtomicUsize::new(0),
        end_stops_emulator,
    })
}

/// Instance 0's table of test 1: its emulator process (4100) and virtual machine (4200), and
/// instance 10's (4110, 4210).
pub(super) fn instance_zero(end_stops_emulator: bool) -> Arc<FakeInstanceProcesses> {
    table(
        0,
        vec![
            vm_shaped_device(4_100, ROOT, 0, CREATED_BEFORE, true),
            virtual_machine(4_200, "12.0", 0),
            vm_shaped_device(4_110, ROOT, 10, CREATED_BEFORE, true),
            virtual_machine(4_210, "12.0", 10),
        ],
        end_stops_emulator,
    )
}

// ---- The host.

/// A configuration whose `emulator_control` section is the defaults file's with `BOUND_MS` and
/// the members `section` names, as actingd assembles it.
fn manifest(section: Value) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut section = section;
    section["restart_exit_wait_ms"] = json!(BOUND_MS);
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "emulator_control": section }),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A started host whose one physical instance is discovery-bound to the scripted emulator,
/// running on its default port, on the wait clock, its configuration `section`, its process table
/// `processes` (none: the provider has no processes to read).
fn emulator_host(
    root: &TempDir,
    section: Value,
    processes: Option<Arc<FakeInstanceProcesses>>,
) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    *state
        .instance_processes
        .lock()
        .expect("the process table slot") = processes;
    // The restart's preparation after its Start passes, so no ladder follows it.
    state.observed_open.store(true, Ordering::Release);
    let instance = instance_id();
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(WaitClock {
                unix_ms: AtomicU64::new(1_000),
                monotonic_ms: AtomicU64::new(0),
            }))
            .with_config_manifest(manifest(section)),
        Arc::new(FakeProvider::one(ALIAS, instance, Arc::clone(&state))),
    )
    .expect("runtime host");
    bind_fake_emulator(&host, ALIAS, instance, &state);
    (host, state)
}

/// The Stop's readiness wait expired while the old emulator still ran, and the bounded read after
/// it reads it running; no other read is scripted, so every later read fails (no observation)
/// until an end stops the emulator.
pub(super) fn stop_wait_expired(state: &FakeState) {
    state.emulator.script_control(
        STOP,
        ScriptedControl::Failed {
            stage: DeviceStage::MumuManagerWaitTimeout.location(),
            exit_code: Some(0),
            last_state: Some(running_state(FAKE_EMULATOR_PORT)),
            device_process_present: Some(DeviceProcessPresence::Present),
        },
    );
    state
        .emulator
        .script_read(running_state(FAKE_EMULATOR_PORT));
}

/// the Lab's `emu <action>` of the instance; its receipt.
fn control(host: &RuntimeHost, action: EmulatorInstanceAction, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    host.process_request_for_test(
        &runtime_request(
            &ids,
            RuntimeOperation::ControlEmulatorInstance {
                instance_alias: ALIAS.to_owned(),
                action,
            },
        ),
        ConnectionId::new(connection).expect("connection"),
    )
    .expect("receipt")
}

/// The `runtime.failed` records of `code`: their severity and outcome, in ledger order.
pub(super) fn records(host: &RuntimeHost, code: HostCode) -> Vec<(EventSeverity, Outcome)> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) if record.outcome().is(code) => {
                Some((event.severity(), record.outcome().clone()))
            }
            _ => None,
        })
        .collect()
}

/// The one `runtime.failed` record of `code`.
pub(super) fn one_record(host: &RuntimeHost, code: HostCode) -> (EventSeverity, Outcome) {
    let found = records(host, code);
    let [record] = &found[..] else {
        panic!("one {} record: {found:?}", code.as_str());
    };
    record.clone()
}

fn value(outcome: &Outcome, key: &str) -> Option<Value> {
    outcome.value(key).cloned()
}

/// Whether the emulator was launched after the call `mark`.
fn launches(state: &FakeState, mark: usize) -> usize {
    state.emulator.calls()[mark..]
        .iter()
        .filter(|call| **call == EmulatorCall::Control(START))
        .count()
}

/// Asserts the receipt failed `emulator_restart_previous_instance_running` and returns its
/// outcome.
fn previous_instance_running(receipt: &RuntimeReceipt) -> Outcome {
    let code = HostCode::EmulatorRestartPreviousInstanceRunning;
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(receipt.outcome().is(code), "{receipt:?}");
    receipt.outcome().clone()
}

// 1: the restart's Stop exits and its wait expires while the old emulator runs on; at the bound
// the instance's own emulator process (4100) is ended, the status reads stopped and the restart
// launches. Its virtual machine, the host program, its helper, the hypervisor service and
// instance 10's processes stay. The Stop read the processes first (one of its own, a virtual
// machine naming it), the end is a warning naming the alias, one process and its id, both also
// daemon lines, and the receipt says the Stop ended one process before its Start.
#[test]
fn emu_unstop_1_an_unstoppable_emulator_is_ended_read_stopped_and_started_again() {
    // The process still matches the original inventory, but before the forced end its
    // number belongs to another instance. The table and launch must both be untouched.
    {
        use super::emulator_controller::{FAKE_EMULATOR_NAME, ScriptedName};
        let root = TempDir::new().expect("tempdir");
        let processes = instance_zero(true);
        let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
        stop_wait_expired(&state);
        state
            .emulator
            .script_name(ScriptedName::Named(FAKE_EMULATOR_NAME));
        state
            .emulator
            .answer_names(ScriptedName::Named("neutral-other"));
        let mark = state.emulator.calls().len();
        let receipt = control(&host, RESTART, 9_100);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        assert!(receipt.outcome().is(HostCode::EmulatorControlUnavailable));
        assert_eq!(launches(&state, mark), 0);
        assert!(processes.ended().is_empty());
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
    let root = TempDir::new().expect("tempdir");
    let processes = instance_zero(true);
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);
    let mark = state.emulator.calls().len();

    let receipt = control(&host, RESTART, 9_101);

    assert_eq!(processes.ended(), vec![4_100], "only its own process");
    assert_eq!(
        processes.left(),
        vec![
            HOST_PROGRAM,
            HELPER,
            HYPERVISOR_SERVICE,
            4_200,
            4_110,
            4_210
        ],
        "the host program, its helper, the service, its virtual machine and another instance's \
         processes stay"
    );
    assert_eq!(launches(&state, mark), 1, "the restart launched");
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let outcome = receipt.outcome();
    assert!(
        outcome.is(HostCode::EmulatorRestartStopFailed),
        "the Stop was not confirmed by the vendor (D2): {receipt:?}"
    );
    assert_eq!(value(outcome, "ended_process_count"), Some(json!(1)));
    assert_eq!(value(outcome, "start_dispatched"), Some(json!(true)));

    let (severity, read) = one_record(&host, HostCode::EmulatorInstanceProcessesRead);
    assert_eq!(severity, EventSeverity::Info);
    assert_eq!(value(&read, "alias"), Some(json!(ALIAS)));
    assert_eq!(value(&read, "count"), Some(json!(1)));
    assert_eq!(value(&read, "virtual_machine_found"), Some(json!(true)));
    assert_eq!(value(&read, "instance_process_problem"), None);
    let (severity, ended) = one_record(&host, HostCode::EmulatorInstanceProcessEnded);
    assert_eq!(severity, EventSeverity::Warning);
    assert_eq!(value(&ended, "alias"), Some(json!(ALIAS)));
    assert_eq!(value(&ended, "count"), Some(json!(1)));
    assert_eq!(value(&ended, "pid"), Some(json!(4_100)));
    let lines = host
        .emulator_autostart_reports()
        .take()
        .expect("the daemon lines");
    for code in [
        HostCode::EmulatorInstanceProcessesRead,
        HostCode::EmulatorInstanceProcessEnded,
    ] {
        assert_eq!(
            lines.iter().filter(|line| line.is(code)).count(),
            1,
            "{}: {lines:?}",
            code.as_str()
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 2: instance 0's table holds no process of its own: an emulator process of 0 under another
// installation's root, one under its root created after the Stop was sent, instance 10's, and
// 0's virtual machine. The restart fails as before, saying `not_found`, ends nothing and
// launches nothing.
#[test]
fn emu_unstop_2_no_own_process_fails_as_before_and_ends_nothing() {
    let root = TempDir::new().expect("tempdir");
    let processes = table(
        0,
        vec![
            vm_shaped_device(5_100, OTHER_ROOT, 0, CREATED_BEFORE, true),
            vm_shaped_device(5_101, ROOT, 0, CREATED_AFTER, true),
            vm_shaped_device(5_110, ROOT, 10, CREATED_BEFORE, true),
            virtual_machine(5_200, "12.0", 0),
        ],
        true,
    );
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);
    let mark = state.emulator.calls().len();

    let failure = previous_instance_running(&control(&host, RESTART, 9_201));

    assert_eq!(
        value(&failure, "instance_process_problem"),
        Some(json!("not_found"))
    );
    assert_eq!(value(&failure, "ended_process_count"), None);
    assert_eq!(value(&failure, "process_started"), Some(json!(true)));
    assert!(processes.ended().is_empty(), "nothing is ended");
    assert_eq!(launches(&state, mark), 0, "nothing is launched");
    assert!(records(&host, HostCode::EmulatorInstanceProcessEnded).is_empty());
    let (_, read) = one_record(&host, HostCode::EmulatorInstanceProcessesRead);
    assert_eq!(
        value(&read, "count"),
        Some(json!(1)),
        "before the Stop the later process's creation is no condition"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 3: instances 8 and 80 side by side, their emulator processes in the shape of 12-01 (the bare
// program and `-v`), their virtual machines naming them: only 8's own process is ended, and the
// restart launches.
#[test]
fn emu_unstop_3_of_instances_8_and_80_only_8s_own_process_is_ended() {
    let root = TempDir::new().expect("tempdir");
    let processes = table(
        8,
        vec![
            v_shaped_device(5_108, 8),
            virtual_machine(5_208, "15.0", 8),
            v_shaped_device(5_180, 80),
            virtual_machine(5_280, "15.0", 80),
        ],
        true,
    );
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);
    let mark = state.emulator.calls().len();

    let receipt = control(&host, RESTART, 9_301);

    assert_eq!(processes.ended(), vec![5_108], "only 8's own process");
    assert_eq!(launches(&state, mark), 1, "the restart launched");
    assert_eq!(
        value(receipt.outcome(), "ended_process_count"),
        Some(json!(1)),
        "{receipt:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 5: with `end_unstoppable_instance` false the restart is the one without a process table:
// nothing is read, recorded or ended, the emulator sees the same controls and bindings, the
// restart waits one bound, and the failure carries the same values and none of the new ones.
#[test]
fn emu_unstop_5_the_switch_off_leaves_the_restart_as_before() {
    let run = |processes: Option<Arc<FakeInstanceProcesses>>| {
        let root = TempDir::new().expect("tempdir");
        let (host, state) =
            emulator_host(&root, json!({"end_unstoppable_instance": false}), processes);
        stop_wait_expired(&state);
        let mark = state.emulator.calls().len();
        let failure = previous_instance_running(&control(&host, RESTART, 9_501));
        // The status reads follow the test clock, which background readings of it also move.
        let calls = state.emulator.calls()[mark..]
            .iter()
            .filter(|call| **call != EmulatorCall::ReadState)
            .copied()
            .collect::<Vec<_>>();
        assert!(records(&host, HostCode::EmulatorInstanceProcessesRead).is_empty());
        assert!(records(&host, HostCode::EmulatorInstanceProcessEnded).is_empty());
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
        (failure, calls)
    };
    let processes = instance_zero(true);
    let (with_table, with_calls) = run(Some(Arc::clone(&processes)));
    let (without_table, without_calls) = run(None);

    assert_eq!(processes.reads.load(Ordering::Acquire), 0, "nothing read");
    assert!(processes.ended().is_empty(), "nothing ended");
    assert_eq!(with_calls, without_calls);
    assert!(
        !with_calls.contains(&EmulatorCall::Control(START)),
        "nothing launched"
    );
    for failure in [&with_table, &without_table] {
        let waited = value(failure, "elapsed_ms")
            .and_then(|waited| waited.as_u64())
            .expect("the time waited");
        assert!(
            (BOUND_MS..2 * BOUND_MS).contains(&waited),
            "one wait: {waited} ms"
        );
    }
    for key in [
        "timeout_ms",
        "config_key",
        "process_started",
        "android_started",
        "adb_port_present",
        "instance_process_problem",
        "ended_process_count",
        "os_error",
    ] {
        assert_eq!(value(&with_table, key), value(&without_table, key), "{key}");
    }
    assert_eq!(value(&with_table, "instance_process_problem"), None);
    assert_eq!(value(&with_table, "ended_process_count"), None);
}

// 6: the end ended the instance's emulator process, and the status still reads it running (its
// virtual machine holds it): at the second bound the restart fails `still_running`, says it ended
// one process, waited both bounds, and launches nothing.
#[test]
fn emu_unstop_6_an_ended_process_whose_emulator_still_runs_fails_without_a_launch() {
    let root = TempDir::new().expect("tempdir");
    let processes = instance_zero(false);
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);
    let mark = state.emulator.calls().len();

    let failure = previous_instance_running(&control(&host, RESTART, 9_601));

    assert_eq!(processes.ended(), vec![4_100]);
    assert_eq!(launches(&state, mark), 0, "nothing is launched");
    assert_eq!(
        value(&failure, "instance_process_problem"),
        Some(json!("still_running"))
    );
    assert_eq!(value(&failure, "ended_process_count"), Some(json!(1)));
    assert_eq!(value(&failure, "timeout_ms"), Some(json!(BOUND_MS)));
    let waited = value(&failure, "elapsed_ms")
        .and_then(|waited| waited.as_u64())
        .expect("the time waited");
    assert!(
        (2 * BOUND_MS..60_000).contains(&waited),
        "both waits: {waited} ms"
    );
    let (severity, _) = one_record(&host, HostCode::EmulatorInstanceProcessEnded);
    assert_eq!(severity, EventSeverity::Warning);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 7: instance 0's emulator process in the `--vm` shape whose image path cannot be read: the read
// goes by the program of its unquoted command line (one doubled separator in it). Instance 10's
// processes in both shapes are not 0's: only 0's own is ended.
#[test]
fn emu_unstop_7_the_vm_shape_names_0_and_not_10_by_its_command_line() {
    let root = TempDir::new().expect("tempdir");
    let mut ten_v_shaped = v_shaped_device(6_120, 10);
    ten_v_shaped.image_path = None;
    ten_v_shaped.command_line = Some(format!(
        r"{root_path}\nx_device\12.0\shell\MuMuNxDevice.exe -v 10",
        root_path = ROOT
    ));
    let processes = table(
        0,
        vec![
            vm_shaped_device(6_100, ROOT, 0, CREATED_BEFORE, false),
            vm_shaped_device(6_110, ROOT, 10, CREATED_BEFORE, false),
            ten_v_shaped,
            virtual_machine(6_200, "12.0", 0),
        ],
        true,
    );
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);
    let mark = state.emulator.calls().len();

    let receipt = control(&host, RESTART, 9_701);
    assert_eq!(
        value(receipt.outcome(), "ended_process_count"),
        Some(json!(1)),
        "{receipt:?}"
    );

    assert_eq!(processes.ended(), vec![6_100], "only 0's own process");
    assert_eq!(launches(&state, mark), 1, "the restart launched");
    let (_, read) = one_record(&host, HostCode::EmulatorInstanceProcessesRead);
    assert_eq!(value(&read, "count"), Some(json!(1)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 8: a single Stop reads the instance's processes first and records what it found, one of its
// own and its virtual machine, also when its wait expires while the emulator runs on; a single
// Stop ends nothing.
#[test]
fn emu_unstop_8_a_single_stop_reads_the_processes_and_ends_nothing() {
    let root = TempDir::new().expect("tempdir");
    let processes = instance_zero(true);
    let (host, state) = emulator_host(&root, json!({}), Some(Arc::clone(&processes)));
    stop_wait_expired(&state);

    let receipt = control(&host, STOP, 9_801);

    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.outcome().is(HostCode::EmulatorControlWaitTimeout),
        "{receipt:?}"
    );
    assert_eq!(value(receipt.outcome(), "ended_process_count"), None);
    assert_eq!(processes.reads.load(Ordering::Acquire), 1, "one read");
    assert!(processes.ended().is_empty(), "nothing is ended");
    let (severity, read) = one_record(&host, HostCode::EmulatorInstanceProcessesRead);
    assert_eq!(severity, EventSeverity::Info);
    assert_eq!(value(&read, "count"), Some(json!(1)));
    assert_eq!(value(&read, "virtual_machine_found"), Some(json!(true)));
    assert!(records(&host, HostCode::EmulatorInstanceProcessEnded).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
