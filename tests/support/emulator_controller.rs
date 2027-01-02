// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #381 B (test plan HOST-I1, EXEC-I2): the scripted emulator controller behind the
//! fake providers of execution-kernel, runtime-host and actingctl's gate binary, one script
//! format for all three. Each action takes its scripted results in order; an action with no
//! result left ends as a confirmed Stop (no device process left) or a Start running on
//! `FAKE_EMULATOR_PORT`. A state read takes its scripted states in order and fails when none is
//! left. Every call is logged and, while a test listens, sent to it, so a test waits for a call
//! instead of for time.

use actingcommand_contract::EmulatorInstanceAction;
use actingcommand_contract::outcome::Location;
use actingcommand_device::{
    DeviceError, DeviceErrorCategory, DeviceProcessPresence, DeviceResult, EmulatorControlFailure,
    EmulatorControlOutcome, EmulatorControlResult, InstanceState,
};
use std::collections::VecDeque;
use std::sync::{Mutex, mpsc};

/// The port a fresh controller is bound to and an unscripted Start reports.
pub const FAKE_EMULATOR_PORT: u16 = 16384;
/// The scripted provider time of a confirmed action and of a failed one.
pub const SCRIPTED_CONFIRMED_MS: u64 = 1_000;
pub const SCRIPTED_FAILED_MS: u64 = 2_000;

/// One call the controller saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulatorCall {
    Control(EmulatorInstanceAction),
    ReadState,
    Rebind(Option<u16>),
    Discover,
    ObserveForeground,
}

/// One scripted result of a control action.
#[derive(Debug, Clone)]
pub enum ScriptedControl {
    /// A confirmed Stop with its process check.
    Stopped {
        device_process_present: DeviceProcessPresence,
    },
    /// A confirmed Start, running on `adb_port` (`None`: running without a reported port).
    Running { adb_port: Option<u16> },
    /// Since 0.12.205: a Start that came up on `adb_port` after the vendor's tool had given its launch
    /// up with `launch_err_code`, which the tool still carries. Its answer names the emulator a
    /// discovery binds the instance to (`placed`) unless the test scripted another name for it
    /// (`script_ready_name`) or none (`script_ready_unnamed`).
    RunningLate { adb_port: u16, launch_err_code: i64 },
    /// A failure at the device stage `stage`, with the vendor exit code (`None`: the vendor
    /// command did not run), the last observation and a Stop's process check.
    Failed {
        stage: Location,
        exit_code: Option<i32>,
        last_state: Option<InstanceState>,
        device_process_present: Option<DeviceProcessPresence>,
    },
}

/// Since 0.12.200: what a read of the name under the instance's number answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptedName {
    /// The emulator there has this name.
    Named(&'static str),
    /// The answer names no emulator.
    Unnamed,
    /// The vendor's tool does not answer.
    Silent,
}

struct Script {
    /// The number and the name of the emulator a discovery binds the instance to.
    placed: (u16, &'static str),
    /// The name reads' answers in order, and the one of every read after them; without one a read
    /// answers `placed`'s name.
    names: VecDeque<ScriptedName>,
    name: Option<ScriptedName>,
    name_reads: usize,
    /// Since 0.12.205: whole answers of the next reads made for the name, before `names`.
    identities: VecDeque<InstanceState>,
    /// Since 0.12.205: the ports ADB was asked at for a status that contradicts itself.
    reported_probes: Vec<u16>,
    /// What the next successful Start's answer names, when the test scripted it.
    ready_name: Option<ScriptedName>,
    stop: VecDeque<ScriptedControl>,
    start: VecDeque<ScriptedControl>,
    restart: VecDeque<ScriptedControl>,
    reads: VecDeque<InstanceState>,
    calls: Vec<EmulatorCall>,
    bound_port: Option<u16>,
    listener: Option<mpsc::Sender<EmulatorCall>>,
}

pub struct FakeEmulatorController {
    script: Mutex<Script>,
}

impl Default for FakeEmulatorController {
    fn default() -> Self {
        Self::bound(FAKE_EMULATOR_PORT)
    }
}

/// Since 0.12.200: the name of the emulator behind a scripted read, the one the fakes' discovery
/// binding names.
pub const FAKE_EMULATOR_NAME: &str = "fixture";

/// A stopped instance as `info` reports it: no process, no Android, no port.
pub fn stopped_state() -> InstanceState {
    InstanceState {
        process_started: false,
        android_started: false,
        adb_port: None,
        player_state: None,
        launch_err_code: 0,
        launch_err_msg: String::new(),
        instance_name: Some(FAKE_EMULATOR_NAME.to_owned()),
    }
}

/// A running instance as `info` reports it, on `adb_port`.
pub fn running_state(adb_port: u16) -> InstanceState {
    InstanceState {
        process_started: true,
        android_started: true,
        adb_port: Some(adb_port),
        player_state: None,
        launch_err_code: 0,
        launch_err_msg: String::new(),
        instance_name: Some(FAKE_EMULATOR_NAME.to_owned()),
    }
}

/// Since 0.12.205: the code the vendor's tool notes when a launch passes its own bound, and keeps.
pub const TOOL_LAUNCH_TIMEOUT: i64 = -30105;

/// Since 0.12.205: an instance that came up after the tool had given its launch up, as `info` reports it
/// until it is next shut down: up on `adb_port` by the tool's own state, its Android denied.
pub fn denied_state(adb_port: u16) -> InstanceState {
    InstanceState {
        android_started: false,
        player_state: Some("start_finished".to_owned()),
        launch_err_code: TOOL_LAUNCH_TIMEOUT,
        launch_err_msg: "scripted launch time-out".to_owned(),
        ..running_state(adb_port)
    }
}

/// The device stage's error category, as the device crate types it (typed stages, never
/// spellings).
fn stage_category(stage: Location) -> DeviceErrorCategory {
    use actingcommand_device::codes::DeviceStage;
    let any = |stages: &[DeviceStage]| stages.iter().any(|known| known.location() == stage);
    if any(&[
        DeviceStage::MumuManagerControlExit,
        DeviceStage::MumuManagerExit,
    ]) {
        DeviceErrorCategory::ChildExit
    } else if any(&[
        DeviceStage::MumuManagerRun,
        DeviceStage::MumuManagerTimeout,
        DeviceStage::MumuManagerPath,
    ]) {
        DeviceErrorCategory::BackendLaunch
    } else {
        DeviceErrorCategory::Response
    }
}

impl FakeEmulatorController {
    /// A controller whose instance is bound to `adb_port`.
    pub fn bound(adb_port: u16) -> Self {
        Self::with_binding(Some(adb_port))
    }

    /// A controller whose instance is pending (stopped).
    pub fn pending() -> Self {
        Self::with_binding(None)
    }

    fn with_binding(bound_port: Option<u16>) -> Self {
        Self {
            script: Mutex::new(Script {
                placed: (0, FAKE_EMULATOR_NAME),
                names: VecDeque::new(),
                name: None,
                name_reads: 0,
                identities: VecDeque::new(),
                reported_probes: Vec::new(),
                ready_name: None,
                stop: VecDeque::new(),
                start: VecDeque::new(),
                restart: VecDeque::new(),
                reads: VecDeque::new(),
                calls: Vec::new(),
                bound_port,
                listener: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().expect("emulator controller script")
    }

    /// Appends one result to `action`'s script.
    pub fn script_control(&self, action: EmulatorInstanceAction, result: ScriptedControl) {
        let mut script = self.lock();
        match action {
            EmulatorInstanceAction::Stop => script.stop.push_back(result),
            EmulatorInstanceAction::Start => script.start.push_back(result),
            EmulatorInstanceAction::Restart => script.restart.push_back(result),
        }
    }

    /// Appends one state to the reads' script.
    pub fn script_read(&self, state: InstanceState) {
        self.lock().reads.push_back(state);
    }

    /// Since 0.12.200: a discovery from now on binds the instance to the emulator `number`, named
    /// `name`.
    pub fn place(&self, number: u16, name: &'static str) {
        self.lock().placed = (number, name);
    }

    /// Since 0.12.200: the number and the name of the emulator a discovery binds the instance to.
    pub fn placed(&self) -> (u16, &'static str) {
        self.lock().placed
    }

    /// Since 0.12.200: appends one answer to the name reads' script. A name read is no `ReadState`: it
    /// takes no scripted state and is not logged as one.
    pub fn script_name(&self, name: ScriptedName) {
        self.lock().names.push_back(name);
    }

    /// Since 0.12.200: every name read after the scripted ones answers `name`.
    pub fn answer_names(&self, name: ScriptedName) {
        self.lock().name = Some(name);
    }

    /// Since 0.12.200: the name reads made so far.
    pub fn name_reads(&self) -> usize {
        self.lock().name_reads
    }

    /// The name the next successful Start reports at readiness, independently of the
    /// pre-command and confirmation reads.
    pub fn script_ready_name(&self, name: &'static str) {
        self.lock().ready_name = Some(ScriptedName::Named(name));
    }

    /// Since 0.12.205: the next successful Start's answer names no emulator at readiness.
    pub fn script_ready_unnamed(&self) {
        self.lock().ready_name = Some(ScriptedName::Unnamed);
    }

    /// The name a successful Start reports at readiness: the scripted one, taken once, or
    /// `otherwise`.
    fn ready_name(&self, otherwise: Option<&'static str>) -> Option<String> {
        let name = match self.lock().ready_name.take() {
            Some(ScriptedName::Named(name)) => Some(name),
            Some(ScriptedName::Unnamed | ScriptedName::Silent) => None,
            None => otherwise,
        };
        name.map(str::to_owned)
    }

    /// Since 0.12.205: the next read made for the name answers this whole state.
    pub fn script_identity(&self, state: InstanceState) {
        self.lock().identities.push_back(state);
    }

    /// Since 0.12.205: one read made for the name under the instance's number, whole: a scripted
    /// answer (`script_identity`), or a stopped emulator of the name [`Self::read_name`] gives.
    pub fn read_identity(&self) -> DeviceResult<InstanceState> {
        let scripted = self.lock().identities.pop_front();
        if let Some(state) = scripted {
            self.lock().name_reads += 1;
            return Ok(state);
        }
        self.read_name().map(|instance_name| InstanceState {
            instance_name,
            ..stopped_state()
        })
    }

    /// Since 0.12.205: ADB was asked at `adb_port` for a status that contradicts itself.
    pub fn note_reported_probe(&self, adb_port: u16) {
        self.lock().reported_probes.push(adb_port);
    }

    pub fn reported_probes(&self) -> Vec<u16> {
        self.lock().reported_probes.clone()
    }

    /// Since 0.12.200: one read of the name under the instance's number.
    pub fn read_name(&self) -> DeviceResult<Option<String>> {
        let mut script = self.lock();
        script.name_reads += 1;
        let answer = script
            .names
            .pop_front()
            .or_else(|| script.name.clone())
            .unwrap_or(ScriptedName::Named(script.placed.1));
        match answer {
            ScriptedName::Named(name) => Ok(Some(name.to_owned())),
            ScriptedName::Unnamed => Ok(None),
            ScriptedName::Silent => Err(DeviceError::fatal(
                "scripted emulator name read: no answer",
            )
            .with_diagnostic(
                DeviceErrorCategory::BackendLaunch,
                actingcommand_device::codes::DeviceStage::MumuManagerTimeout.location(),
            )),
        }
    }

    /// Every later call is also sent to the returned receiver.
    pub fn listen(&self) -> mpsc::Receiver<EmulatorCall> {
        let (sender, receiver) = mpsc::channel();
        self.lock().listener = Some(sender);
        receiver
    }

    pub fn calls(&self) -> Vec<EmulatorCall> {
        self.lock().calls.clone()
    }

    /// The port the instance is bound to; `None` while it is pending.
    pub fn bound_port(&self) -> Option<u16> {
        self.lock().bound_port
    }

    /// Logs a call that has no scripted result.
    pub fn note(&self, call: EmulatorCall) {
        let mut script = self.lock();
        script.calls.push(call);
        let gone = script
            .listener
            .as_ref()
            .is_some_and(|listener| listener.send(call).is_err());
        if gone {
            script.listener = None;
        }
    }

    pub fn control(
        &self,
        instance_index: u16,
        action: EmulatorInstanceAction,
    ) -> EmulatorControlResult<EmulatorControlOutcome> {
        self.note(EmulatorCall::Control(action));
        let scripted = {
            let mut script = self.lock();
            match action {
                EmulatorInstanceAction::Stop => script.stop.pop_front(),
                EmulatorInstanceAction::Start => script.start.pop_front(),
                EmulatorInstanceAction::Restart => script.restart.pop_front(),
            }
        };
        let result = scripted.unwrap_or(match action {
            EmulatorInstanceAction::Stop => ScriptedControl::Stopped {
                device_process_present: DeviceProcessPresence::Absent,
            },
            EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => {
                ScriptedControl::Running {
                    adb_port: Some(FAKE_EMULATOR_PORT),
                }
            }
        });
        match result {
            ScriptedControl::Stopped {
                device_process_present,
            } => Ok(EmulatorControlOutcome {
                exit_code: Some(0),
                output_summary: "scripted emulator control".to_owned(),
                instance_index,
                process_started: false,
                running: false,
                adb_port: None,
                launch_err_code: 0,
                player_state: None,
                elapsed_ms: SCRIPTED_CONFIRMED_MS,
                device_process_present: Some(device_process_present),
                instance_name: None,
            }),
            ScriptedControl::Running { adb_port } => Ok(EmulatorControlOutcome {
                exit_code: Some(0),
                output_summary: "scripted emulator control".to_owned(),
                instance_index,
                process_started: true,
                running: true,
                adb_port,
                launch_err_code: 0,
                player_state: None,
                elapsed_ms: SCRIPTED_CONFIRMED_MS,
                device_process_present: None,
                instance_name: self.ready_name(None),
            }),
            ScriptedControl::RunningLate {
                adb_port,
                launch_err_code,
            } => Ok(EmulatorControlOutcome {
                exit_code: Some(0),
                output_summary: "scripted emulator control".to_owned(),
                instance_index,
                process_started: true,
                running: true,
                adb_port: Some(adb_port),
                launch_err_code,
                player_state: Some("start_finished".to_owned()),
                elapsed_ms: SCRIPTED_CONFIRMED_MS,
                device_process_present: None,
                instance_name: self.ready_name(Some(self.placed().1)),
            }),
            ScriptedControl::Failed {
                stage,
                exit_code,
                last_state,
                device_process_present,
            } => Err(Box::new(EmulatorControlFailure {
                error: DeviceError::fatal("scripted emulator control failure")
                    .with_diagnostic(stage_category(stage), stage),
                exit_code,
                output_summary: "scripted vendor output".to_owned(),
                last_state,
                elapsed_ms: SCRIPTED_FAILED_MS,
                device_process_present,
            })),
        }
    }

    pub fn read_state(&self) -> DeviceResult<InstanceState> {
        self.note(EmulatorCall::ReadState);
        self.lock().reads.pop_front().ok_or_else(|| {
            DeviceError::fatal("scripted emulator state read: no answer").with_diagnostic(
                DeviceErrorCategory::BackendLaunch,
                actingcommand_device::codes::DeviceStage::MumuManagerTimeout.location(),
            )
        })
    }

    pub fn rebind(&self, adb_port: Option<u16>) {
        self.note(EmulatorCall::Rebind(adb_port));
        self.lock().bound_port = adb_port;
    }
}
