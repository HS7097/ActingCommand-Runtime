// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (`contracts/emulator-control.md`, "A status that contradicts itself"): a launch that
// passes the vendor tool's own bound comes up all the same, but the tool keeps its launch time-out and
// denies from then on that Android started. Until 0.12.204 such an emulator got no work and no restart
// for as long as it ran. Now ADB at the reported port decides, and only once the emulator is known by
// its name to be the instance's.
//
// One instance that names `start_emulator`, bound by discovery to the scripted emulator and stopped when
// the host started, on a manual Runtime clock. What the vendor's tool answers is scripted, the reads for
// the name alone (`script_identity`) apart from the status reads (`script_read`); ADB answers unless
// `adb_probe_error` is set, and the ports it was asked at for such a status are kept
// (`reported_probes`). Every wait returns as soon as what it waits for is polled or reported;
// `GATE_WAIT` only bounds a broken run.

use super::emulator_controller::{
    EmulatorCall, FAKE_EMULATOR_NAME, FAKE_EMULATOR_PORT, FakeEmulatorController,
    SCRIPTED_FAILED_MS, ScriptedControl, TOOL_LAUNCH_TIMEOUT, denied_state, running_state,
    stopped_state,
};
use super::gate_369_s6c::{
    GATE_WAIT, START, autostart_host_with, connectivity, control, instance_status, send, stop,
};
use super::gate_emulator_name::touched;
use super::instance_workers::{all_events, phases};
use super::*;
use crate::InstanceState;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CommandPayload, EmulatorInstanceAction, EmulatorRunningState, EventAction,
    RuntimeLifecyclePhase, RuntimePayload, SchedulingResumeSelfCheck,
};
use actingcommand_device::codes::DeviceStage;
use actingcommand_host_metrics::NetworkConnectivity;
use serde_json::{Value, json};

const ALIAS: &str = "start_timeout.instance";
const PORT: u16 = FAKE_EMULATOR_PORT;
/// The default polling interval (`emulator_control.watch_interval_ms`).
const WATCH_INTERVAL_MS: u64 = 60_000;

struct Bench {
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
    _root: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self::with(|config| config)
    }

    fn with(configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig) -> Self {
        Self::provided(configure, |provider| provider)
    }

    /// An on-demand discovery lists the emulator under the instance's number with the name `name`, and
    /// the tool denies it although its start finished.
    fn listing(name: &str) -> Self {
        let listed = ProviderDiscoveredInstance {
            instance_index: FAKE_EMULATOR_INDEX,
            instance_name: name.to_owned(),
            adb_host: Some("127.0.0.1".to_owned()),
            adb_port: Some(PORT),
            running: false,
            denied_although_started: true,
            android_version: None,
        };
        Self::provided(
            |config| config,
            |provider| {
                provider.with_discovery(ProviderInstanceDiscovery {
                    provider_version: "fake.provider.1".to_owned(),
                    instances: vec![listed],
                })
            },
        )
    }

    fn provided(
        configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
        provided: impl FnOnce(FakeProvider) -> FakeProvider,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let state = Arc::new(FakeState {
            emulator: FakeEmulatorController::pending(),
            ..FakeState::default()
        });
        state.emulator_control.store(true, Ordering::Release);
        state.refuse_pending_opens.store(true, Ordering::Release);
        let instance = instance_id();
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
        let host = autostart_host_with(
            &root,
            &[(ALIAS, instance, &state)],
            read,
            |config| configure(config.with_runtime_clock(clock.clone())),
            provided,
        );
        Self {
            host,
            state,
            clock,
            instance,
            _root: root,
        }
    }

    /// ADB answers from now on, or does not.
    fn adb(&self, answers: bool) {
        *self.state.adb_probe_error.lock().expect("adb probe error") =
            (!answers).then(|| DeviceError::fatal("synthetic adb probe found no device"));
    }

    /// The next Start comes up after the tool gave its launch up.
    fn start_comes_up_late(&self) {
        self.state.emulator.script_control(
            START,
            ScriptedControl::RunningLate {
                adb_port: PORT,
                launch_err_code: TOOL_LAUNCH_TIMEOUT,
            },
        );
    }

    /// The next Start never came up in its wait; the read after it answers `after`.
    fn start_never_comes_up(&self, after: InstanceState) {
        self.state.emulator.script_control(
            START,
            ScriptedControl::Failed {
                stage: DeviceStage::MumuManagerLaunchError.location(),
                exit_code: Some(0),
                last_state: Some(InstanceState {
                    adb_port: None,
                    player_state: None,
                    ..denied_state(PORT)
                }),
                device_process_present: None,
            },
        );
        self.state.emulator.script_read(after);
    }

    fn start(&self, connection: u64) -> RuntimeReceipt {
        control(&self.host, ALIAS, START, connection)
    }

    /// The watch's poll of this number; the status reads it leads to answer `reads`, its own first.
    fn poll(&self, number: u64, reads: impl IntoIterator<Item = InstanceState>) {
        for read in reads {
            self.state.emulator.script_read(read);
        }
        self.clock.advance(WATCH_INTERVAL_MS);
        self.host
            .await_emulator_watch_polls_for_test(number, GATE_WAIT)
            .expect("the poll");
    }

    fn await_line(&self, code: HostCode) {
        self.host
            .emulator_autostart_reports()
            .await_lines_for_test(|lines| lines.iter().any(|line| line.is(code)), GATE_WAIT)
            .expect("the awaited report line");
    }

    fn self_check(&self, connection: u64) -> SchedulingResumeSelfCheck {
        let receipt = send(
            &self.host,
            RuntimeOperation::SelfCheckInstance {
                instance_alias: ALIAS.to_owned(),
                accept_name: None,
            },
            connection,
        );
        let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = receipt.result() else {
            panic!("a self-check result: {receipt:?}");
        };
        selfcheck.clone()
    }

    /// The commands the vendor's tool was sent.
    fn commands(&self) -> Vec<EmulatorInstanceAction> {
        self.state
            .emulator
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                EmulatorCall::Control(action) => Some(action),
                _ => None,
            })
            .collect()
    }

    /// The instance's `device_state_observed` records of `code`.
    fn observed(&self, code: HostCode) -> Vec<Outcome> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| event.links().instance_id() == Some(&self.instance))
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome } if outcome.is(code) => {
                    Some(outcome)
                }
                _ => None,
            })
            .collect()
    }

    /// What was told of a status that contradicts itself.
    fn told(&self) -> Vec<Value> {
        self.observed(HostCode::EmulatorStatusContradictory)
            .iter()
            .map(|outcome| Value::Object(outcome.values().clone()))
            .collect()
    }

    /// The outcomes of the instance's `runtime.failed` records of `code`.
    fn failed(&self, code: HostCode) -> Vec<Outcome> {
        all_events(&self.host)
            .iter()
            .filter(|event| event.links().instance_id() == Some(&self.instance))
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().is(code) =>
                {
                    Some(record.outcome().clone())
                }
                _ => None,
            })
            .collect()
    }

    /// The effect each `command.validated` of a start of the instance's emulator has.
    fn start_effects(&self) -> Vec<EffectDisposition> {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.links().instance_id() == Some(&self.instance)
                    && event.payload().action() == EventAction::EmulatorInstanceStart
            })
            .filter_map(|event| match event.payload() {
                EventPayload::Command(CommandPayload::Validated(done)) => {
                    Some(done.effect_disposition())
                }
                _ => None,
            })
            .collect()
    }

    /// Since `before`, what reached the emulator's endpoint is nothing: no ADB probe or connection, no
    /// backend opened, nothing pressed; and it is bound to no port.
    #[track_caller]
    fn assert_untouched(&self, before: [usize; 6]) {
        assert_eq!(touched(&self.state), before);
        assert!(self.state.emulator.reported_probes().is_empty());
        assert!(
            !self
                .state
                .emulator
                .calls()
                .iter()
                .any(|call| matches!(call, EmulatorCall::Rebind(Some(_)))),
            "no port was ever bound"
        );
        assert_eq!(self.state.emulator.bound_port(), None);
    }

    /// The emulator is on and the instance bound to its port, or off and pending.
    #[track_caller]
    fn assert_on(&self, on: bool) {
        let state = instance_status(&self.host, ALIAS).emulator_state();
        let expected = if on {
            matches!(state, EmulatorRunningState::On { .. })
        } else {
            matches!(state, EmulatorRunningState::Off { .. })
        };
        assert!(expected, "{state:?}");
        assert_eq!(self.state.emulator.bound_port(), on.then_some(PORT));
    }

    /// Whether the emulator is on is not known, and the instance is pending.
    #[track_caller]
    fn assert_unknown(&self) {
        assert_eq!(
            instance_status(&self.host, ALIAS).emulator_state(),
            EmulatorRunningState::Unknown
        );
        assert_eq!(self.state.emulator.bound_port(), None);
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

/// The one record of a status that contradicts itself, ADB answering (`running`) or not.
fn contradiction(running: bool) -> Value {
    json!({
        "alias": ALIAS,
        "launch_error_code": TOOL_LAUNCH_TIMEOUT,
        "adb_port": PORT,
        "running": running,
    })
}

// (1) A Start that came up after the tool gave its launch up, its answer naming the instance's own
// emulator, ends as any Start: bound, prepared, one launch and nothing else sent. What the tool goes on
// answering is read as on at every poll, ADB asked at the reported port, and told once; a Stop works and
// ends the stretch, so the next late Start is told again. Goes red when the emulator is taken as off,
// launched again, or told at every poll.
#[test]
fn emu_start_timeout_h1_a_start_that_came_up_late_is_used_as_any_other() {
    let bench = Bench::new();
    bench.start_comes_up_late();
    let receipt = bench.start(501);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(matches!(
        receipt.result(),
        Some(RuntimeResult::EmulatorInstanceControlled {
            running: true,
            adb_port: Some(PORT),
            ..
        })
    ));
    bench.assert_on(true);
    assert!(bench.state.capture_open_count.load(Ordering::Acquire) > 0);
    assert_eq!(bench.told(), [contradiction(true)]);

    bench.host.start_emulator_watch().expect("the watch starts");
    for number in 1..=2 {
        bench.poll(number, [denied_state(PORT)]);
        bench.assert_on(true);
    }
    assert_eq!(bench.state.emulator.reported_probes(), [PORT, PORT]);
    assert_eq!(bench.told().len(), 1, "told once");
    assert_eq!(bench.commands(), [START]);

    stop(&bench.host, ALIAS, 502);
    bench.assert_on(false);
    bench.start_comes_up_late();
    assert_eq!(bench.start(503).state(), RuntimeReceiptState::Completed);
    assert_eq!(bench.told(), [contradiction(true), contradiction(true)]);
    assert_eq!(
        bench.commands(),
        [START, EmulatorInstanceAction::Stop, START]
    );
    bench.close();
}

// (2) The tool says that the start of the instance's own emulator finished, but ADB never answers: the
// Start fails at the end of its ADB wait with the tool's code and the time it waited, one launch sent.
// Goes red when the tool's word alone makes the emulator usable, or when the failure hides what the tool
// said.
#[test]
fn emu_start_timeout_h2_a_late_start_whose_adb_stays_silent_fails_with_the_tools_code() {
    let bench = Bench::with(|config| config.with_adb_baseline_wait_for_test(Duration::ZERO));
    bench.adb(false);
    bench.start_comes_up_late();
    let receipt = bench.start(511);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let failed = bench.failed(HostCode::EmulatorControlAdbNotReady);
    let [failed] = failed.as_slice() else {
        panic!("one failure: {failed:?}");
    };
    assert_eq!(
        failed.value("launch_error_code"),
        Some(&json!(TOOL_LAUNCH_TIMEOUT))
    );
    assert!(failed.value("elapsed_ms").is_some(), "{failed:?}");
    assert!(bench.told().is_empty());
    assert_eq!(bench.commands(), [START]);
    bench.close();
}

// (3) A Start that never came up in its wait fails for the launch error, with the tool's code and the time
// it waited, one launch sent; the read after it applies what ADB says of the emulator then: silent, the
// instance stays pending, and answering, it is bound and on for the watch. Goes red when the code is left
// out, or when a late emulator is left unknown.
#[test]
fn emu_start_timeout_h3_a_start_that_never_came_up_fails_with_the_tools_code() {
    for answers in [false, true] {
        let bench = Bench::new();
        bench.adb(answers);
        bench.start_never_comes_up(denied_state(PORT));
        let receipt = bench.start(521);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        let failed = bench.failed(HostCode::EmulatorControlFailed);
        let [failed] = failed.as_slice() else {
            panic!("one failure: {failed:?}");
        };
        for (key, value) in [
            ("launch_error_code", json!(TOOL_LAUNCH_TIMEOUT)),
            ("elapsed_ms", json!(SCRIPTED_FAILED_MS)),
        ] {
            assert_eq!(failed.value(key), Some(&value), "{key}: {failed:?}");
        }
        assert_eq!(
            receipt.outcome().value("stage"),
            Some(&json!(DeviceStage::MumuManagerLaunchError.as_str()))
        );
        assert_eq!(bench.told(), [contradiction(answers)]);
        assert_eq!(bench.commands(), [START]);
        assert_eq!(
            bench.state.emulator.bound_port(),
            answers.then_some(PORT),
            "bound as ADB answered: {answers}"
        );
        bench.close();
    }
}

// (4) The standstill itself: the Runtime holds the instance pending while its emulator runs and the tool
// denies it. The next poll asks ADB, reads it on and recognizes it: bound, prepared, nothing sent to the
// tool, told once over the reads of the poll, the claim, the recognition and the next poll. Goes red when
// it stays off for as long as the tool's error stands.
#[test]
fn emu_start_timeout_h4_an_emulator_the_tool_denies_is_recognized_at_the_next_poll() {
    let bench = Bench::new();
    bench.assert_on(false);
    bench.host.start_emulator_watch().expect("the watch starts");
    bench.poll(1, std::iter::repeat_n(denied_state(PORT), 3));
    bench.await_line(HostCode::EmulatorAutostartRecognized);
    bench.assert_on(true);
    bench.poll(2, [denied_state(PORT)]);
    bench.assert_on(true);
    assert_eq!(bench.state.emulator.reported_probes(), [PORT; 4]);
    assert_eq!(bench.told(), [contradiction(true)]);
    assert!(bench.commands().is_empty());
    bench.close();
}

// (5) The tool's error stands and ADB is silent: the emulator is off as the tool says, nothing is bound,
// recognized, started or stopped, and it is told once over two polls, with why ADB did not answer. ADB
// answering at a later poll is told and the emulator recognized; an answer without the contradiction ends
// the stretch, and the next one is told anew. Goes red when the tool's finished start alone counts.
#[test]
fn emu_start_timeout_h5_an_emulator_whose_adb_is_silent_stays_off_until_it_answers() {
    let bench = Bench::new();
    bench.adb(false);
    bench.host.start_emulator_watch().expect("the watch starts");
    for number in 1..=2 {
        bench.poll(number, [denied_state(PORT)]);
        bench.assert_on(false);
    }
    assert_eq!(bench.state.emulator.reported_probes(), [PORT, PORT]);
    assert_eq!(bench.told(), [contradiction(false)]);
    assert!(
        !bench.observed(HostCode::EmulatorStatusContradictory)[0]
            .causes()
            .is_empty(),
        "ADB's failure is its cause"
    );
    assert!(bench.observed(HostCode::EmulatorAutostartQueued).is_empty());

    bench.adb(true);
    bench.poll(3, std::iter::repeat_n(denied_state(PORT), 3));
    bench.await_line(HostCode::EmulatorAutostartRecognized);
    bench.assert_on(true);
    assert_eq!(bench.told(), [contradiction(false), contradiction(true)]);

    bench.poll(4, [running_state(PORT)]);
    bench.poll(5, [denied_state(PORT)]);
    assert_eq!(bench.told().len(), 3, "a new stretch");
    assert!(bench.commands().is_empty());
    bench.close();
}

// (6) The name comes first. The same answer without a name, and of another emulator under the number, asks
// ADB nothing and binds nothing: the first says nothing, the second holds the instance. Goes red when a
// port of an emulator that is not known to be the instance's is asked, or its status taken for the
// instance's.
#[test]
fn emu_start_timeout_h6_adb_is_asked_only_for_the_instances_own_emulator() {
    let named = |name: Option<&str>| InstanceState {
        instance_name: name.map(str::to_owned),
        ..denied_state(PORT)
    };
    let bench = Bench::new();
    let probes = bench.state.adb_probe_count.load(Ordering::Acquire);
    bench.host.start_emulator_watch().expect("the watch starts");
    bench.poll(1, [named(None)]);
    bench.assert_on(false);
    bench.poll(2, [named(Some("stranger")), named(Some("stranger"))]);
    assert_eq!(bench.failed(HostCode::EmulatorNameMismatch).len(), 1);
    assert_eq!(bench.state.emulator.bound_port(), None);
    assert!(bench.state.emulator.reported_probes().is_empty());
    assert_eq!(
        bench.state.adb_probe_count.load(Ordering::Acquire),
        probes,
        "no ADB at all"
    );
    assert!(bench.told().is_empty());
    assert!(bench.commands().is_empty());
    bench.close();
}

// (7) Before a start: the read of its name, its own, says that it is up under the tool's old error. ADB
// answering, a person's start and the daemon start's own send no launch and bind and prepare it, and
// their `command.validated` says that nothing was performed; ADB silent, and an answer without a name,
// launch it once as before. Goes red when a running emulator is launched again, when a start trusts an
// answer not known to be its emulator's, or when the ledger shows a launch that was never sent.
#[test]
fn emu_start_timeout_h7_a_start_of_an_emulator_that_is_up_sends_no_launch() {
    let bench = Bench::new();
    bench.state.emulator.script_identity(denied_state(PORT));
    let receipt = bench.start(571);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(bench.commands().is_empty(), "a person's");
    assert_eq!(bench.start_effects(), [EffectDisposition::NotPerformed]);
    bench.assert_on(true);
    assert_eq!(bench.told(), [contradiction(true)]);
    bench.close();

    let bench = Bench::new();
    bench.state.emulator.script_identity(denied_state(PORT));
    assert_eq!(bench.host.enqueue_emulator_autostart().expect("enqueue"), 1);
    bench.await_line(HostCode::EmulatorAutostartStarted);
    assert!(bench.commands().is_empty(), "the daemon start's");
    assert_eq!(bench.start_effects(), [EffectDisposition::NotPerformed]);
    bench.assert_on(true);
    assert_eq!(bench.told(), [contradiction(true)]);
    bench.close();

    let bench = Bench::new();
    bench.adb(false);
    bench.state.emulator.script_identity(denied_state(PORT));
    bench.start_never_comes_up(stopped_state());
    assert_eq!(bench.start(572).state(), RuntimeReceiptState::Failed);
    assert_eq!(bench.commands(), [START], "ADB silent");
    assert_eq!(bench.told(), [contradiction(false)]);
    bench.close();

    let bench = Bench::new();
    bench.state.emulator.script_identity(InstanceState {
        instance_name: None,
        ..denied_state(PORT)
    });
    assert_eq!(bench.start(573).state(), RuntimeReceiptState::Completed);
    assert_eq!(bench.commands(), [START], "no name");
    assert_eq!(bench.start_effects(), [EffectDisposition::Performed]);
    assert!(bench.state.emulator.reported_probes().is_empty());
    assert!(bench.told().is_empty());
    bench.close();
}

// (8) A self-check of the pending instance: with ADB silent the device is not recognized, as before; once
// ADB answers, the check binds the emulator and passes, nothing started. Goes red when a person's
// self-check cannot bring such an instance back.
#[test]
fn emu_start_timeout_h8_a_self_check_recognizes_an_emulator_the_tool_denies() {
    let bench = Bench::new();
    bench.adb(false);
    bench.state.emulator.script_read(denied_state(PORT));
    let refused = bench.self_check(581);
    assert_eq!(
        refused.failure_code.as_deref(),
        Some(HostCode::EmulatorDeviceUnrecognized.as_str())
    );
    bench.assert_on(false);

    bench.adb(true);
    bench.state.emulator.script_read(denied_state(PORT));
    let passed = bench.self_check(582);
    assert!(
        passed.capture.ok && passed.touch.ok && passed.failure_code.is_none(),
        "{passed:?}"
    );
    bench.assert_on(true);
    assert_eq!(bench.told(), [contradiction(false), contradiction(true)]);
    assert!(bench.commands().is_empty());
    bench.close();
}

// (9) With a tool that does not contradict itself nothing is new: a start, two polls and a stop ask ADB
// for no reported port and record neither the new code nor the tool's error anywhere.
#[test]
fn emu_start_timeout_h9_nothing_is_new_while_the_tools_answers_agree() {
    let bench = Bench::new();
    assert_eq!(bench.start(591).state(), RuntimeReceiptState::Completed);
    bench.host.start_emulator_watch().expect("the watch starts");
    for number in 1..=2 {
        bench.poll(number, [running_state(PORT)]);
        bench.assert_on(true);
    }
    stop(&bench.host, ALIAS, 592);
    bench.assert_on(false);
    assert_eq!(
        bench.commands(),
        [START, EmulatorInstanceAction::Stop],
        "one of each"
    );
    assert!(bench.state.emulator.reported_probes().is_empty());
    let recorded = format!("{:?}", all_events(&bench.host));
    for new in [
        HostCode::EmulatorStatusContradictory.as_str(),
        "launch_error_code",
    ] {
        assert!(!recorded.contains(new), "{new} is recorded");
    }
    bench.close();
}

// (10) A Start that came up late whose answer names no emulator: it is refused after its one launch, ADB
// is asked nothing, no port is bound and nothing opens; the emulator is left running, and whether the
// instance's is on reads unknown. A poll whose answer names none either changes nothing; the next one
// that names it recognizes it. Goes red when a port is bound or asked before the name is known, when the
// emulator left running still reads off, or when it is lost for good.
#[test]
fn emu_start_timeout_h10_a_late_start_without_a_name_is_neither_bound_nor_asked() {
    let bench = Bench::new();
    let before = touched(&bench.state);
    bench.start_comes_up_late();
    bench.state.emulator.script_ready_unnamed();
    let receipt = bench.start(601);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.outcome().is(HostCode::EmulatorStateReadFailed),
        "{receipt:?}"
    );
    assert_eq!(bench.failed(HostCode::EmulatorStateReadFailed).len(), 1);
    bench.assert_untouched(before);
    bench.assert_unknown();
    assert!(bench.start_effects().is_empty());

    bench.host.start_emulator_watch().expect("the watch starts");
    bench.poll(
        1,
        [InstanceState {
            instance_name: None,
            ..denied_state(PORT)
        }],
    );
    assert_eq!(touched(&bench.state)[5], before[5], "no ADB at all");
    assert!(bench.state.emulator.reported_probes().is_empty());
    bench.assert_unknown();
    assert!(bench.told().is_empty());
    assert_eq!(
        bench.observed(HostCode::EmulatorStateReadFailed).len(),
        1,
        "one warning for the streak"
    );

    bench.poll(2, std::iter::repeat_n(denied_state(PORT), 3));
    bench.await_line(HostCode::EmulatorAutostartRecognized);
    bench.assert_on(true);
    assert_eq!(bench.told(), [contradiction(true)]);
    assert_eq!(bench.commands(), [START]);
    bench.close();
}

// (11) A Start that came up late under another emulator's name, which the read at once after it confirms
// (the instance is held) or answers without a name (this start alone is refused): either way ADB is asked
// nothing, no port is bound and nothing opens, the emulator there is not stopped, and whether the
// instance's own is on reads unknown. Goes red when a start of the instance reaches the emulator of
// another.
#[test]
fn emu_start_timeout_h11_a_late_start_of_another_emulator_is_neither_bound_nor_asked() {
    for (again, code, held) in [
        (Some("stranger"), HostCode::EmulatorControlUnavailable, 1),
        (None, HostCode::EmulatorStateReadFailed, 0),
    ] {
        let bench = Bench::new();
        let before = touched(&bench.state);
        bench.start_comes_up_late();
        bench.state.emulator.script_ready_name("stranger");
        bench.state.emulator.script_read(InstanceState {
            instance_name: again.map(str::to_owned),
            ..denied_state(PORT)
        });
        let receipt = bench.start(611);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        assert!(receipt.outcome().is(code), "{receipt:?}");
        assert_eq!(bench.failed(HostCode::EmulatorNameMismatch).len(), held);
        bench.assert_untouched(before);
        bench.assert_unknown();
        assert!(bench.told().is_empty());
        assert!(bench.start_effects().is_empty());
        assert_eq!(bench.commands(), [START]);
        bench.close();
    }
}

// (12) A person's discovery lists the emulator as the tool has it, denied. It asks ADB nothing and reads
// the instance as the status read before it did: on where ADB had answered, off where it had not, and off
// under another name whatever ADB had answered. Goes red when one discovery shows a working emulator as
// off until the next poll, or when it takes the tool's finished start or a number for enough.
#[test]
fn emu_start_timeout_h12_a_discovery_goes_by_adbs_last_answer() {
    for (name, answers, on) in [
        (FAKE_EMULATOR_NAME, true, true),
        (FAKE_EMULATOR_NAME, false, false),
        ("stranger", true, false),
    ] {
        let bench = Bench::listing(name);
        bench.adb(answers);
        bench.state.emulator.script_read(denied_state(PORT));
        let checked = bench.self_check(621);
        assert_eq!(checked.failure_code.is_none(), answers, "{checked:?}");
        bench.assert_on(answers);

        let receipt = send(&bench.host, RuntimeOperation::DiscoverInstances, 622);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        let state = instance_status(&bench.host, ALIAS).emulator_state();
        let expected = if on {
            matches!(state, EmulatorRunningState::On { .. })
        } else {
            matches!(state, EmulatorRunningState::Off { .. })
        };
        assert!(expected, "{name}, ADB answered {answers}: {state:?}");
        assert_eq!(
            bench.state.emulator.reported_probes(),
            [PORT],
            "the self-check's alone"
        );
        bench.close();
    }
}
