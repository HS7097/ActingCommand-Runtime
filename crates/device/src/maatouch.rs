// SPDX-License-Identifier: AGPL-3.0-only

use crate::adb::{Adb, AdbConfig, CommandOutput, stop_child};
use crate::input::{PreparedSegmentedSwipePlan, SegmentedSwipeEvent};
use crate::{
    DeviceCloseAuthority, DeviceError, DeviceErrorCategory, DeviceErrorSeverity,
    DeviceResourceCloseOutcome, DeviceResourceQuiescence, DeviceResult, InputBackend,
};
use actingcommand_contract::FencedWrite;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const TOUCH_ID: i32 = 0;
const DEFAULT_PRESSURE: i32 = 50;
const TAP_HOLD_MS: u64 = 80;
const SWIPE_FRAME_MS: u64 = 16;
const MAX_SWIPE_STEPS: u64 = 60;
const MAX_GESTURE_MS: u64 = 60_000;

#[derive(Debug, Clone)]
pub struct DeviceTarget {
    /// The adb serial, when the target is addressed by one instead of `HOST:PORT`. Workflow #398
    /// RD-1a: it shows only its label; [`DeviceTarget::adb_arg`] is its one way out.
    pub serial: Option<crate::DeviceSerial>,
    pub host: String,
    pub port: u16,
    pub connect: bool,
}

impl Default for DeviceTarget {
    fn default() -> Self {
        Self {
            serial: None,
            host: "127.0.0.1".to_string(),
            port: 16384,
            connect: true,
        }
    }
}

impl DeviceTarget {
    /// The adb `-s` argument: the serial, otherwise `HOST:PORT`. For the adb command line only
    /// (Workflow #398 RD-1a).
    pub fn adb_arg(&self) -> String {
        self.serial
            .as_ref()
            .map_or_else(|| self.endpoint(), |serial| serial.adb_arg().to_owned())
    }

    /// What people, logs and records see: the serial's label, otherwise `HOST:PORT`.
    pub fn label(&self) -> String {
        self.serial
            .as_ref()
            .map_or_else(|| self.endpoint(), |serial| serial.label().to_owned())
    }

    /// The configured serial's label; `None` when the target is addressed by `HOST:PORT`.
    pub fn configured_label(&self) -> Option<String> {
        self.serial.as_ref().map(|serial| serial.label().to_owned())
    }

    fn endpoint(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

impl std::fmt::Display for DeviceTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label())
    }
}

#[derive(Debug, Clone)]
pub struct MaaTouchConfig {
    pub local_path: PathBuf,
    pub remote_path: String,
    pub push: bool,
    pub handshake_timeout: Duration,
    pub shutdown_timeout: Duration,
    pub default_pressure: i32,
    pub tap_hold: Duration,
}

impl Default for MaaTouchConfig {
    fn default() -> Self {
        Self {
            local_path: default_maatouch_local_path(),
            remote_path: "/data/local/tmp/maatouch".to_string(),
            push: true,
            handshake_timeout: Duration::from_secs(8),
            shutdown_timeout: Duration::from_secs(1),
            default_pressure: DEFAULT_PRESSURE,
            tap_hold: Duration::from_millis(TAP_HOLD_MS),
        }
    }
}

fn default_maatouch_local_path() -> PathBuf {
    let Ok(exe) = std::env::current_exe() else {
        return PathBuf::from("external-tools")
            .join("maatouch")
            .join("maatouch");
    };
    let candidates = maatouch_path_candidates_from_exe(&exe);
    candidates
        .iter()
        .find(|path| path.is_file())
        .cloned()
        .or_else(|| likely_repo_maatouch_path_from_exe(&exe))
        .unwrap_or_else(|| {
            candidates.first().cloned().unwrap_or_else(|| {
                PathBuf::from("external-tools")
                    .join("maatouch")
                    .join("maatouch")
            })
        })
}

fn maatouch_path_candidates_from_exe(exe: &Path) -> Vec<PathBuf> {
    let Some(mut dir) = exe.parent() else {
        return vec![
            PathBuf::from("external-tools")
                .join("maatouch")
                .join("maatouch"),
        ];
    };

    let mut candidates = Vec::new();
    loop {
        candidates.push(dir.join("external-tools").join("maatouch").join("maatouch"));
        let Some(parent) = dir.parent() else {
            break;
        };
        dir = parent;
    }
    candidates
}

fn likely_repo_maatouch_path_from_exe(exe: &Path) -> Option<PathBuf> {
    let mut dir = exe.parent()?;
    loop {
        if dir.file_name().and_then(|name| name.to_str()) == Some("target") {
            return dir.parent().map(|repo| {
                repo.join("external-tools")
                    .join("maatouch")
                    .join("maatouch")
            });
        }
        dir = dir.parent()?;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchAction {
    pub x: i32,
    pub y: i32,
    pub pressure: i32,
}

impl TouchAction {
    pub fn new(x: i32, y: i32, pressure: i32) -> Self {
        Self { x, y, pressure }
    }
}

#[derive(Debug, Clone)]
pub struct TouchPlan {
    pub wake_first: Option<TouchAction>,
    pub tap: Option<TouchAction>,
    pub between_tap_delay: Duration,
    pub post_command_delay: Duration,
}

impl Default for TouchPlan {
    fn default() -> Self {
        Self {
            wake_first: None,
            tap: None,
            between_tap_delay: Duration::from_secs(1),
            post_command_delay: Duration::from_millis(250),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MaaTouchValidationConfig {
    pub adb: AdbConfig,
    pub target: DeviceTarget,
    pub maatouch: MaaTouchConfig,
    pub minitouch: crate::MinitouchConfig,
    pub capture_backend: crate::CaptureBackendChoice,
    pub touch_backend: crate::TouchBackendChoice,
    pub touch_plan: TouchPlan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeInfo {
    pub max_contacts: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_pressure: i32,
    pub pid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The target's label (`HOST:PORT`, or `handset:<alias>` for a serial), never the serial
    /// itself (Workflow #398 RD-1a).
    pub serial: String,
    pub state: String,
    pub screen_size: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaaTouchValidationResult {
    pub device: DeviceInfo,
    pub handshake: HandshakeInfo,
}

pub struct MaaTouchBackend {
    adb_config: AdbConfig,
    target: DeviceTarget,
    maatouch_config: MaaTouchConfig,
    serial: String,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    handshake_info: Option<HandshakeInfo>,
    input_parameters: Option<actingcommand_contract::BackendInputParameterCheck>,
    stderr_text: Arc<Mutex<String>>,
    stderr_thread: Option<JoinHandle<()>>,
    handshake_thread: Mutex<Option<JoinHandle<()>>>,
    closed: bool,
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

impl MaaTouchBackend {
    pub fn new(
        adb_config: AdbConfig,
        target: DeviceTarget,
        maatouch_config: MaaTouchConfig,
    ) -> Self {
        let serial = target.adb_arg();
        Self {
            adb_config,
            target,
            maatouch_config,
            serial,
            child: None,
            stdin: None,
            handshake_info: None,
            input_parameters: None,
            stderr_text: Arc::new(Mutex::new(String::new())),
            stderr_thread: None,
            handshake_thread: Mutex::new(None),
            closed: true,
            close_result: Some(Ok(DeviceResourceCloseOutcome::confirmed(0))),
        }
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub fn handshake_info(&self) -> Option<&HandshakeInfo> {
        self.handshake_info.as_ref()
    }

    pub(crate) fn input_parameters(
        &self,
    ) -> Option<&actingcommand_contract::BackendInputParameterCheck> {
        self.input_parameters.as_ref()
    }

    pub fn connect(&mut self) -> DeviceResult<DeviceInfo> {
        if self.child.is_some() || self.stdin.is_some() {
            return Err(DeviceError::fatal("MaaTouchBackend is already connected"));
        }

        self.input_parameters = None;
        let adb = Adb::new(self.adb_config.clone());
        let device = verify_device(
            &adb,
            &self.serial,
            &self.target.label(),
            self.target.connect,
        )
        .map_err(DeviceError::without_input_parameters)?;
        self.install(&adb)?;
        self.start()?;
        Ok(device)
    }

    pub fn install(&self, adb: &Adb) -> DeviceResult<()> {
        if self.maatouch_config.push {
            require_file(&self.maatouch_config.local_path)?;
            let local = self
                .maatouch_config
                .local_path
                .to_string_lossy()
                .to_string();
            adb.push(&self.serial, &local, &self.maatouch_config.remote_path)
                .map_err(|err| {
                    DeviceError::transient(format!("failed to push MaaTouch binary: {err}"))
                        .with_diagnostic(
                            DeviceErrorCategory::BackendLaunch,
                            crate::codes::DeviceStage::MaatouchInstallPush.location(),
                        )
                })?;
        }

        adb.chmod(&self.serial, &self.maatouch_config.remote_path, "755")
            .map_err(|err| {
                DeviceError::transient(format!("failed to chmod MaaTouch binary: {err}"))
                    .with_diagnostic(
                        DeviceErrorCategory::BackendLaunch,
                        crate::codes::DeviceStage::MaatouchInstallChmod.location(),
                    )
            })?;
        Ok(())
    }

    pub fn start(&mut self) -> DeviceResult<()> {
        if self.child.is_some() || self.stdin.is_some() {
            return Err(DeviceError::fatal("MaaTouch process is already started"));
        }

        self.input_parameters = None;
        let child = crate::adb::spawn_child(
            crate::adb::installation_adb_command(&self.adb_config.adb_path)?
                .args([
                    "-s",
                    &self.serial,
                    "shell",
                    &format!("CLASSPATH={}", self.maatouch_config.remote_path),
                    "app_process",
                    "/",
                    "com.shxyke.MaaTouch.App",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )
        .map_err(|err| {
            DeviceError::transient(format!("failed to start MaaTouch app_process: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::BackendLaunch,
                    crate::codes::DeviceStage::MaatouchProcessSpawn.location(),
                )
        })?;

        self.child = Some(child);
        self.closed = false;
        self.close_result = None;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let child = self.child.as_mut().expect("child acquisition recorded");
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| DeviceError::transient("failed to open maatouch stdout"))?;
            let stderr = child
                .stderr
                .take()
                .ok_or_else(|| DeviceError::transient("failed to open maatouch stderr"))?;
            self.stdin = Some(
                child
                    .stdin
                    .take()
                    .ok_or_else(|| DeviceError::transient("failed to open maatouch stdin"))?,
            );
            self.stderr_text = Arc::new(Mutex::new(String::new()));
            self.stderr_thread = Some(spawn_stderr_reader(stderr, Arc::clone(&self.stderr_text)));
            let handshake = self.receive_handshake(stdout)?;
            let mut checked = actingcommand_contract::BackendInputParameterCheck {
                status: actingcommand_contract::BackendObservationStatus::Failed,
                handshake: (handshake.max_pressure > 0).then_some(
                    actingcommand_contract::BackendHandshakeObservation {
                        max_contacts: handshake.max_contacts,
                        max_x: handshake.max_x,
                        max_y: handshake.max_y,
                        max_pressure: handshake.max_pressure,
                    },
                ),
                configured_pressure: Some(self.maatouch_config.default_pressure),
                ..Default::default()
            };
            validate_default_pressure(
                self.maatouch_config.default_pressure,
                handshake.max_pressure,
            )
            .map_err(|error| self.with_stderr(error.with_input_parameters(checked.clone())))?;

            checked.status = actingcommand_contract::BackendObservationStatus::Passed;
            self.input_parameters = Some(checked);

            self.handshake_info = Some(handshake);
            Ok(())
        }))
        .unwrap_or_else(|_| Err(DeviceError::fatal("maatouch acquisition panicked")));
        match result {
            Ok(()) => Ok(()),
            Err(primary) => {
                let primary = match &self.input_parameters {
                    Some(check) => primary.with_input_parameters(check.clone()),
                    None => primary,
                };
                match self.close_once(DeviceCloseAuthority::LocalOnly) {
                    Ok(_) => Err(primary),
                    Err(cleanup) => Err(primary.merge_resource_cleanup(cleanup)),
                }
            }
        }
    }
    pub fn read_handshake<R: Read + Send + 'static>(
        &self,
        stdout: R,
        _child: &mut Child,
    ) -> DeviceResult<HandshakeInfo> {
        self.receive_handshake(stdout)
    }

    fn receive_handshake<R: Read + Send + 'static>(
        &self,
        stdout: R,
    ) -> DeviceResult<HandshakeInfo> {
        let (tx, rx) = mpsc::channel();
        let mut owned = self
            .handshake_thread
            .lock()
            .map_err(|_| DeviceError::fatal("handshake reader ownership poisoned"))?;
        *owned = Some(
            thread::Builder::new()
                .spawn(move || {
                    let mut reader = BufReader::new(stdout);
                    let _ = tx.send(parse_handshake(&mut reader));
                })
                .map_err(|error| {
                    DeviceError::fatal(format!("failed to start handshake reader: {error}"))
                })?,
        );
        drop(owned);

        match rx.recv_timeout(self.maatouch_config.handshake_timeout) {
            Ok(result) => result.map_err(|err| self.with_stderr(err)),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(self.with_stderr(
                DeviceError::transient(format!(
                    "timed out after {:?} waiting for MaaTouch handshake",
                    self.maatouch_config.handshake_timeout
                ))
                .with_diagnostic(
                    DeviceErrorCategory::Handshake,
                    crate::codes::DeviceStage::MaatouchHandshakeTimeout.location(),
                ),
            )),
            Err(err) => Err(self.with_stderr(
                DeviceError::transient(format!("failed to receive MaaTouch handshake: {err}"))
                    .with_diagnostic(
                        DeviceErrorCategory::Response,
                        crate::codes::DeviceStage::MaatouchHandshakeChannelReceive.location(),
                    ),
            )),
        }
    }

    fn ensure_active(&mut self) -> DeviceResult<()> {
        if self.closed || self.child.is_none() || self.stdin.is_none() {
            return Err(
                DeviceError::fatal("MaaTouchBackend is not connected").with_diagnostic(
                    DeviceErrorCategory::ChildExit,
                    crate::codes::DeviceStage::MaatouchOperationInactive.location(),
                ),
            );
        }

        let child = self.child.as_mut().ok_or_else(|| {
            DeviceError::transient("MaaTouch child process is missing").with_diagnostic(
                DeviceErrorCategory::ChildExit,
                crate::codes::DeviceStage::MaatouchProcessMissing.location(),
            )
        })?;
        if let Some(status) = child.try_wait().map_err(|err| {
            DeviceError::transient(format!("failed to poll MaaTouch process status: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::ChildExit,
                    crate::codes::DeviceStage::MaatouchProcessPoll.location(),
                )
        })? {
            return Err(self.with_stderr(
                DeviceError::transient(format!(
                    "MaaTouch process exited unexpectedly with {status}"
                ))
                .with_diagnostic(
                    DeviceErrorCategory::ChildExit,
                    crate::codes::DeviceStage::MaatouchProcessExited.location(),
                ),
            ));
        }

        Ok(())
    }

    fn validate_input(&self, x: i32, y: i32, pressure: i32) -> DeviceResult<()> {
        let handshake = self
            .handshake_info
            .as_ref()
            .ok_or_else(|| DeviceError::fatal("MaaTouch handshake info is missing"))?;

        if x < 0 || y < 0 {
            return Err(DeviceError::fatal(format!(
                "MaaTouch coordinate must be non-negative: x={x}, y={y}"
            )));
        }
        if x > handshake.max_x {
            return Err(DeviceError::fatal(format!(
                "MaaTouch x coordinate {x} exceeds max_x {}",
                handshake.max_x
            )));
        }
        if y > handshake.max_y {
            return Err(DeviceError::fatal(format!(
                "MaaTouch y coordinate {y} exceeds max_y {}",
                handshake.max_y
            )));
        }
        if pressure <= 0 {
            return Err(DeviceError::fatal(format!(
                "MaaTouch pressure must be positive: {pressure}"
            )));
        }
        if pressure > handshake.max_pressure {
            return Err(DeviceError::fatal(format!(
                "MaaTouch pressure {pressure} exceeds max_pressure {}",
                handshake.max_pressure
            )));
        }
        Ok(())
    }

    fn write_and_flush(&mut self, commands: &str) -> DeviceResult<()> {
        self.ensure_active()?;
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            DeviceError::transient("MaaTouch stdin is missing").with_diagnostic(
                DeviceErrorCategory::ChildExit,
                crate::codes::DeviceStage::MaatouchStdinMissing.location(),
            )
        })?;
        stdin.write_all(commands.as_bytes()).map_err(|err| {
            DeviceError::transient(format!("failed to write MaaTouch command: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::CommandWrite,
                    crate::codes::DeviceStage::MaatouchStdinWrite.location(),
                )
        })?;
        stdin.flush().map_err(|err| {
            DeviceError::transient(format!("failed to flush MaaTouch command: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::CommandFlush,
                    crate::codes::DeviceStage::MaatouchStdinFlush.location(),
                )
        })?;
        Ok(())
    }

    fn with_stderr(&self, err: DeviceError) -> DeviceError {
        let stderr = self
            .stderr_text
            .lock()
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        if stderr.is_empty() {
            err
        } else {
            let message = format!("{}\nMaaTouch stderr:\n{stderr}", err.message());
            err.with_message(message)
        }
    }

    fn join_stderr_thread(&mut self, deadline: Instant) -> DeviceResult<()> {
        let handshake = self.handshake_thread.get_mut().map_err(|_| {
            DeviceError::fatal("handshake reader ownership poisoned")
                .with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1)
        })?;
        let mut failure: Option<DeviceError> = None;
        for (slot, stream) in [
            (&mut self.stderr_thread, "stderr"),
            (handshake, "handshake"),
        ] {
            let Some(handle) = slot.as_ref() else {
                continue;
            };
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            let error = if !handle.is_finished() {
                Some(
                    DeviceError::fatal(format!(
                        "maatouch {stream} reader remains open at shutdown deadline"
                    ))
                    .with_resource_close_cause(
                        crate::DeviceResourceKind::PipeReader,
                        crate::DeviceResourceClosePhase::WorkerJoin,
                        "maatouch",
                        None,
                        None,
                        DeviceResourceQuiescence::Unconfirmed,
                        1,
                    ),
                )
            } else {
                slot.take()
                    .expect("reader ownership checked")
                    .join()
                    .err()
                    .map(|_| {
                        DeviceError::fatal(format!(
                            "maatouch {stream} reader panicked during shutdown"
                        ))
                        .with_resource_close_cause(
                            crate::DeviceResourceKind::PipeReader,
                            crate::DeviceResourceClosePhase::WorkerJoin,
                            "maatouch",
                            None,
                            None,
                            DeviceResourceQuiescence::Confirmed,
                            1,
                        )
                    })
            };
            if let Some(error) = error {
                failure = Some(match failure {
                    Some(primary) => primary.merge_resource_cleanup(error),
                    None => error,
                });
            }
        }
        failure.map_or(Ok(()), Err)
    }
    fn shutdown(&mut self) -> [Option<DeviceError>; 2] {
        let mut errors = [None, None];
        let deadline = Instant::now() + self.maatouch_config.shutdown_timeout;
        self.stdin.take();

        if let Some(mut child) = self.child.take() {
            match stop_child(
                &mut child,
                self.maatouch_config.shutdown_timeout,
                "maatouch",
            ) {
                Ok(_) => {}
                Err(error) => {
                    if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                        self.child = Some(child);
                    }
                    errors[0] = Some(error);
                }
            }
        }

        if let Err(err) = self.join_stderr_thread(deadline) {
            errors[1] = Some(err);
        }

        self.closed = true;
        errors
    }
}

impl InputBackend for MaaTouchBackend {
    fn tap(&mut self, witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.long_tap(
            witness,
            x,
            y,
            self.maatouch_config.tap_hold.as_millis() as u64,
        )
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        let duration_ms = bounded_gesture_duration_ms(duration_ms);
        let pressure = self.maatouch_config.default_pressure;
        self.validate_input(x, y, pressure)?;
        self.write_and_flush(&format!("d {TOUCH_ID} {x} {y} {pressure}\nc\n"))?;
        thread::sleep(Duration::from_millis(duration_ms));
        self.write_and_flush(&format!("u {TOUCH_ID}\nc\n"))?;
        Ok(())
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        let duration_ms = bounded_gesture_duration_ms(duration_ms);
        let pressure = self.maatouch_config.default_pressure;
        self.validate_input(x1, y1, pressure)?;
        self.validate_input(x2, y2, pressure)?;
        self.write_and_flush(&format!("d {TOUCH_ID} {x1} {y1} {pressure}\nc\n"))?;

        let points = swipe_points(x1, y1, x2, y2, duration_ms);
        let delay = swipe_step_delay(duration_ms, points.len());
        for (x, y) in points {
            self.write_and_flush(&format!("m {TOUCH_ID} {x} {y} {pressure}\nc\n"))?;
            if !delay.is_zero() {
                thread::sleep(delay);
            }
        }

        self.write_and_flush(&format!(
            "m {TOUCH_ID} {x2} {y2} {pressure}\nc\nu {TOUCH_ID}\nc\n"
        ))?;
        Ok(())
    }

    fn supports_segmented_swipe(&self) -> bool {
        true
    }

    fn segmented_swipe_prepared(
        &mut self,
        _witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
    ) -> DeviceResult<()> {
        let pressure = self.maatouch_config.default_pressure;
        for event in plan.events() {
            match event {
                SegmentedSwipeEvent::Down((x, y))
                | SegmentedSwipeEvent::Move { point: (x, y), .. } => {
                    self.validate_input(*x, *y, pressure)?;
                }
                SegmentedSwipeEvent::Hold(_) | SegmentedSwipeEvent::Up => {}
            }
        }
        for event in plan.events() {
            match event {
                SegmentedSwipeEvent::Down((x, y)) => {
                    self.write_and_flush(&format!("d {TOUCH_ID} {x} {y} {pressure}\nc\n"))?;
                }
                SegmentedSwipeEvent::Move {
                    point: (x, y),
                    delay_before_ms,
                } => {
                    thread::sleep(Duration::from_millis(*delay_before_ms));
                    self.write_and_flush(&format!("m {TOUCH_ID} {x} {y} {pressure}\nc\n"))?;
                }
                SegmentedSwipeEvent::Hold(duration_ms) => {
                    thread::sleep(Duration::from_millis(*duration_ms));
                }
                SegmentedSwipeEvent::Up => {
                    self.write_and_flush(&format!("u {TOUCH_ID}\nc\n"))?;
                }
            }
        }
        Ok(())
    }

    fn key(&mut self, _witness: &FencedWrite, key: &str) -> DeviceResult<()> {
        let lines = maatouch_key_lines(key)?;
        self.write_and_flush(&lines)
    }

    fn text(&mut self, _witness: &FencedWrite, text: &str) -> DeviceResult<()> {
        let text = validate_maatouch_line_token("text", text)?;
        self.write_and_flush(&format!("t {text}\nc\n"))
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        self.write_and_flush("r\nc\n")
    }

    fn close_once(
        &mut self,
        authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        if self.closed {
            return Ok(DeviceResourceCloseOutcome::confirmed(0));
        }

        let reset = match authority.resource_close_witness() {
            Some(witness) => self.reset(witness).err(),
            None => Some(
                DeviceError::fatal("MaaTouch device reset requires current lease admission")
                    .with_resource_close_cause(
                        crate::DeviceResourceKind::InputBackend,
                        crate::DeviceResourceClosePhase::Close,
                        "maatouch",
                        None,
                        None,
                        DeviceResourceQuiescence::Unconfirmed,
                        1,
                    ),
            ),
        };
        let [child_stop, stderr_join] = self.shutdown();

        let stderr = self
            .stderr_text
            .lock()
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        let unexpected_stderr = (!stderr.is_empty() && stderr != "Killed")
            .then(|| DeviceError::fatal(format!("MaaTouch stderr:\n{stderr}")));

        self.closed = true;
        let result = DeviceError::aggregate_close(
            "maatouch",
            [reset, child_stop, stderr_join, unexpected_stderr],
        )
        .map(|()| DeviceResourceCloseOutcome::confirmed(3));
        self.close_result = Some(result.clone());
        result
    }
}

impl Drop for MaaTouchBackend {
    fn drop(&mut self) {
        let first_close = self.close_result.is_none();
        let result = self.close_once(DeviceCloseAuthority::LocalOnly);
        if let Err(error) = result {
            if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                if let Some(child) = self.child.take() {
                    std::mem::forget(child);
                }
                if let Some(reader) = self.stderr_thread.take() {
                    std::mem::forget(reader);
                }
                let slot = self
                    .handshake_thread
                    .get_mut()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(reader) = slot.take() {
                    std::mem::forget(reader);
                }
            }
            if first_close && !thread::panicking() {
                panic!("{error}");
            }
        }
    }
}
/// Smoke-test helper for CLI probes; production callers should use `MaaTouchBackend` directly.
/// Its touch plan writes to the device, so it takes the step witness like every write.
pub fn validate_maatouch(
    witness: &FencedWrite,
    config: &MaaTouchValidationConfig,
) -> DeviceResult<MaaTouchValidationResult> {
    let mut backend = MaaTouchBackend::new(
        config.adb.clone(),
        config.target.clone(),
        config.maatouch.clone(),
    );
    let device = backend.connect()?;
    let handshake = backend
        .handshake_info()
        .cloned()
        .ok_or_else(|| DeviceError::fatal("MaaTouch handshake was not recorded after connect"))?;

    let operation_result = run_touch_plan(witness, &mut backend, &config.touch_plan);
    let close_result = backend.close();
    combine_operation_and_close(operation_result, close_result)?;

    Ok(MaaTouchValidationResult { device, handshake })
}

fn validate_default_pressure(default_pressure: i32, max_pressure: i32) -> DeviceResult<()> {
    if default_pressure <= 0 || default_pressure > max_pressure {
        return Err(DeviceError::fatal(format!(
            "MaaTouch default pressure {default_pressure} is outside device pressure range 1..={max_pressure}; adjust MaaTouchConfig.default_pressure"
        ))
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::MaatouchHandshakePressureValidate.location(),
        ));
    }
    Ok(())
}

fn run_touch_plan(
    witness: &FencedWrite,
    backend: &mut MaaTouchBackend,
    touch_plan: &TouchPlan,
) -> DeviceResult<()> {
    backend.reset(witness)?;
    if let Some(wake) = touch_plan.wake_first {
        backend.long_tap(
            witness,
            wake.x,
            wake.y,
            backend.maatouch_config.tap_hold.as_millis() as u64,
        )?;
        thread::sleep(touch_plan.between_tap_delay);
    }
    if let Some(tap) = touch_plan.tap {
        backend.long_tap(
            witness,
            tap.x,
            tap.y,
            backend.maatouch_config.tap_hold.as_millis() as u64,
        )?;
    }
    if !touch_plan.post_command_delay.is_zero() {
        thread::sleep(touch_plan.post_command_delay);
    }
    Ok(())
}

pub fn combine_operation_and_close(
    operation_result: DeviceResult<()>,
    close_result: DeviceResult<()>,
) -> DeviceResult<()> {
    match (operation_result, close_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(operation), Ok(())) => Err(operation),
        (Ok(()), Err(close)) => Err(close),
        (Err(operation), Err(close)) => {
            let message =
                format!("{operation}; additionally failed to close input backend: {close}");
            Err(operation
                .with_severity_and_message(DeviceErrorSeverity::Fatal, message)
                .merge_resource_cleanup(close))
        }
    }
}

fn require_file(path: &PathBuf) -> DeviceResult<()> {
    let meta = fs::metadata(path).map_err(|err| {
        DeviceError::fatal(format!(
            "required MaaTouch file is unavailable at {}: {err}",
            path.display()
        ))
        .with_diagnostic(
            DeviceErrorCategory::BackendLaunch,
            crate::codes::DeviceStage::MaatouchInstallLocalFileMetadata.location(),
        )
    })?;
    if meta.is_dir() {
        return Err(DeviceError::fatal(format!(
            "required MaaTouch path is a directory: {}",
            path.display()
        ))
        .with_diagnostic(
            DeviceErrorCategory::BackendLaunch,
            crate::codes::DeviceStage::MaatouchInstallLocalFileValidate.location(),
        ));
    }
    Ok(())
}

/// `serial` is the adb argument; `label` is what the error text and `DeviceInfo` show
/// (Workflow #398 RD-1a).
fn verify_device(
    adb: &Adb,
    serial: &str,
    label: &str,
    connect_allowed: bool,
) -> DeviceResult<DeviceInfo> {
    let state = adb.ensure_device(serial, connect_allowed).map_err(|err| {
        if err.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
            return err;
        }
        unavailable_device_error(label, &err, adb.run(&["devices", "-l"]))
    })?;
    if state != "device" {
        return Err(DeviceError::transient(format!(
            "target device {label} is not in device state: {state:?}"
        )));
    }

    let screen_size = adb.screen_size(serial).map_err(|err| {
        DeviceError::transient(format!("failed to query target device screen size: {err}"))
    })?;
    Ok(DeviceInfo {
        serial: label.to_owned(),
        state,
        screen_size,
    })
}

/// The error of a target adb does not answer for, with how many devices `adb devices -l`
/// listed in each state. Workflow #398 RD-1a (L3): never the listing itself, which names every
/// device the shared adb server sees, other instances' devices included.
pub(crate) fn unavailable_device_error(
    label: &str,
    err: &DeviceError,
    listing: DeviceResult<CommandOutput>,
) -> DeviceError {
    let devices = listing
        .map(|out| device_listing_summary(&out.stdout))
        .unwrap_or_else(|list_err| format!("adb devices -l also failed: {list_err}"));
    DeviceError::transient(format!(
        "target device {label} is not available: {err}\nadb devices -l: {devices}"
    ))
}

/// `listed=<n> states=[<state>=<count> ...]` for an `adb devices -l` listing: the header and the
/// server's `*` notices are not devices; the state is the word after the serial.
fn device_listing_summary(listing: &str) -> String {
    let mut states = std::collections::BTreeMap::<&str, usize>::new();
    for line in listing.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        if let Some(state) = line.split_whitespace().nth(1) {
            *states.entry(state).or_default() += 1;
        }
    }
    let listed = states.values().sum::<usize>();
    let states = states
        .iter()
        .map(|(state, count)| format!("{state}={count}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("listed={listed} states=[{states}]")
}

fn spawn_stderr_reader(
    stderr: impl Read + Send + 'static,
    target: Arc<Mutex<String>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut text = String::new();
        if let Err(err) = reader.read_to_string(&mut text) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("MaaTouch stderr reader error: {err}"));
        }
        if let Ok(mut target) = target.lock() {
            *target = text;
        }
    })
}

fn parse_handshake<R: Read>(reader: &mut BufReader<R>) -> DeviceResult<HandshakeInfo> {
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|err| {
            DeviceError::transient(format!("failed to read MaaTouch handshake: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::Response,
                    crate::codes::DeviceStage::MaatouchHandshakeVersionRead.location(),
                )
        })?;
        if read == 0 {
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "Aborted" {
            return Err(
                DeviceError::transient("MaaTouch reported Aborted during startup").with_diagnostic(
                    DeviceErrorCategory::Handshake,
                    crate::codes::DeviceStage::MaatouchHandshakeAborted.location(),
                ),
            );
        }
        if let Some(rest) = line.strip_prefix("^ ") {
            return parse_version_and_pid(rest, reader);
        }
    }
    Err(
        DeviceError::transient("MaaTouch stdout ended before handshake was received")
            .with_diagnostic(
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::MaatouchHandshakeStdoutEof.location(),
            ),
    )
}

fn parse_version_and_pid<R: Read>(
    version: &str,
    reader: &mut BufReader<R>,
) -> DeviceResult<HandshakeInfo> {
    let values = version
        .split_whitespace()
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| {
            DeviceError::transient(format!("invalid MaaTouch version value: {err}"))
                .with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    crate::codes::DeviceStage::MaatouchHandshakeVersionParse.location(),
                )
                .input_parameter_failure()
        })?;
    if values.len() != 4 {
        return Err(
            DeviceError::transient(format!("invalid MaaTouch version line: ^ {version}"))
                .with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    crate::codes::DeviceStage::MaatouchHandshakeVersionShape.location(),
                )
                .input_parameter_failure(),
        );
    }

    if values[..3].iter().any(|value| *value <= 0) {
        return Err(DeviceError::transient(format!(
            "MaaTouch handshake contacts/x/y must be positive, got {}/{}/{}",
            values[0], values[1], values[2]
        ))
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::MaatouchHandshakeVersionValueValidate.location(),
        )
        .input_parameter_failure());
    }

    let mut pid_line = String::new();
    reader.read_line(&mut pid_line).map_err(|err| {
        DeviceError::transient(format!(
            "failed to read MaaTouch pid line after version: {err}"
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MaatouchHandshakePidRead.location(),
        )
    })?;
    let pid_line = pid_line.trim();
    let pid = pid_line
        .strip_prefix("$ ")
        .ok_or_else(|| {
            DeviceError::transient(format!("unexpected MaaTouch pid line: {pid_line:?}"))
                .with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    crate::codes::DeviceStage::MaatouchHandshakePidParse.location(),
                )
        })?
        .trim()
        .to_string();

    Ok(HandshakeInfo {
        max_contacts: values[0],
        max_x: values[1],
        max_y: values[2],
        max_pressure: values[3],
        pid,
    })
}

fn swipe_points(x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u64) -> Vec<(i32, i32)> {
    let steps = (duration_ms / SWIPE_FRAME_MS).clamp(1, MAX_SWIPE_STEPS);
    (1..steps)
        .map(|step| {
            let ratio = step as f64 / steps as f64;
            let x = x1 as f64 + (x2 - x1) as f64 * ratio;
            let y = y1 as f64 + (y2 - y1) as f64 * ratio;
            (x.round() as i32, y.round() as i32)
        })
        .collect()
}

fn swipe_step_delay(duration_ms: u64, point_count: usize) -> Duration {
    if point_count == 0 || duration_ms == 0 {
        return Duration::ZERO;
    }
    Duration::from_millis((duration_ms / (point_count as u64 + 1)).max(1))
}

fn bounded_gesture_duration_ms(duration_ms: u64) -> u64 {
    duration_ms.min(MAX_GESTURE_MS)
}

fn validate_maatouch_line_token<'a>(name: &str, value: &'a str) -> DeviceResult<&'a str> {
    if value.is_empty() {
        return Err(DeviceError::fatal(format!(
            "MaaTouch {name} must not be empty"
        )));
    }
    if value.contains('\n') || value.contains('\r') {
        return Err(DeviceError::fatal(format!(
            "MaaTouch {name} must not contain newlines"
        )));
    }
    Ok(value)
}

/// The lines MaaTouch's `key` writes for the key `key`, carried as it is given: the key pressed
/// and released at once (`k <key> o`), then the commit (`c`). Workflow #463, the key train's
/// second round: its own function, so that a test reads the line a key step's back key becomes.
fn maatouch_key_lines(key: &str) -> DeviceResult<String> {
    let key = validate_maatouch_line_token("key", key)?;
    Ok(format!("k {key} o\nc\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // Workflow #463, the key train's second round (register §1.447, "Train, round 2"): the back
    // key of a package's key step reaches MaaTouch as `k 4 o`. The kernel spells the key from the
    // device layer's one answer, the number `DeviceKey::android_code`, in decimal digits
    // (`StepKey::input_key`); MaaTouch's line carries those digits as it is given them.
    #[test]
    fn train_key_round2_maatouch_writes_the_back_key_of_a_key_step_as_k_4_o() {
        let spelled = crate::DeviceKey::Back.android_code().to_string();
        assert_eq!(spelled, "4");
        assert_eq!(
            maatouch_key_lines(&spelled).expect("the back key's line"),
            "k 4 o\nc\n"
        );
    }

    // Defect regressions D01/D07: PR298 review 5120590779, Workflow #257 C1B9 v16.
    #[test]
    fn c1b9_d01_local_only_close() {
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
        let close_witness = std::sync::Arc::new(actingcommand_contract::issue_fenced_write(
            actingcommand_contract::LeaseToken::new(
                *issuer.mint_owner_epoch().expect("epoch").transport(),
                *issuer.mint_lease_id().expect("lease").transport(),
                *issuer.mint_instance_id().expect("instance").transport(),
                *issuer.mint_holder_id().expect("holder").transport(),
                100,
            )
            .expect("test close token"),
            1,
            std::num::NonZeroU64::new(1).expect("step"),
            actingcommand_contract::FencedWritePurpose::ResourceClose,
        ));
        let mut backend = MaaTouchBackend::new(
            AdbConfig::default(),
            DeviceTarget::default(),
            MaaTouchConfig::default(),
        );
        backend.closed = false;
        backend.close_result = None;
        let first = backend
            .close_once(DeviceCloseAuthority::LocalOnly)
            .expect_err("no reset admission");
        assert_eq!(
            first.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed)
        );
        assert!(
            first.close_causes()[0]
                .detail
                .contains("requires current lease admission")
        );
        let repeated = backend
            .close_once(DeviceCloseAuthority::FencedDeviceWrite(
                std::sync::Arc::clone(&close_witness),
            ))
            .expect_err("terminal close cannot be retried with another authority");
        assert_eq!(first, repeated);
    }

    #[test]
    fn c1b9_d07_reader_deadline() {
        let mut backend = MaaTouchBackend::new(
            AdbConfig::default(),
            DeviceTarget::default(),
            MaaTouchConfig::default(),
        );
        let (release, wait) = mpsc::channel();
        backend.stderr_thread = Some(thread::spawn(move || {
            wait.recv().expect("release reader");
        }));
        let error = backend
            .join_stderr_thread(Instant::now())
            .expect_err("unfinished reader");
        assert_eq!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed)
        );
        assert!(backend.stderr_thread.is_some());
        release.send(()).expect("release");
        backend
            .stderr_thread
            .take()
            .expect("retained handle")
            .join()
            .expect("reader exited");
    }

    // Defect regression D13: PR298 review 5120590779, Workflow #257 C1B9 v16.
    #[test]
    fn c1b9_d13_nested_close_causes() {
        use crate::{DeviceResourceClosePhase, DeviceResourceKind};
        let child = DeviceError::fatal("kill failed but exit subsequently confirmed")
            .with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Kill,
                "maatouch",
                None,
                None,
                DeviceResourceQuiescence::Confirmed,
                1,
            );
        let error = DeviceError::aggregate_close(
            "maatouch",
            [
                None,
                Some(child.clone()),
                None,
                Some(DeviceError::fatal("unexpected stderr after close")),
            ],
        )
        .expect_err("confirmed errors stay errors");
        assert_eq!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Confirmed)
        );
        assert_eq!(error.resource_close_causes(), child.resource_close_causes());
        assert_eq!(error.close_causes().len(), 2);
    }

    #[test]
    fn device_close_failures_preserve_phase_causes() {
        use crate::{DeviceClosePhase, DeviceErrorSeverity};
        for backend in ["maatouch", "minitouch"] {
            let messages = [
                "reset native cause",
                "child stop cause",
                "reader join cause",
                "stderr cause",
            ];
            let phases = [
                Some(DeviceError::transient(messages[0])),
                Some(DeviceError::fatal(messages[1])),
                Some(DeviceError::fatal(messages[2])),
                Some(DeviceError::fatal(messages[3])),
            ];
            let expected = phases
                .iter()
                .flatten()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            let error = DeviceError::aggregate_close(backend, phases).expect_err("failed close");
            assert_eq!(error.message(), expected);
            assert_eq!(error.severity(), DeviceErrorSeverity::Fatal);
            assert_eq!(error.close_causes().len(), 4);
            assert_eq!(
                error
                    .close_causes()
                    .iter()
                    .map(|cause| cause.phase)
                    .collect::<Vec<_>>(),
                [
                    DeviceClosePhase::Reset,
                    DeviceClosePhase::ChildStop,
                    DeviceClosePhase::StderrReaderJoin,
                    DeviceClosePhase::UnexpectedStderr
                ]
            );
            assert_eq!(
                error.close_causes()[0].severity,
                DeviceErrorSeverity::Transient
            );
            for (cause, message) in error.close_causes().iter().zip(messages) {
                assert_eq!(cause.backend, backend);
                assert_eq!(cause.detail, message);
                assert!(!cause.detail_truncated);
            }
            DeviceError::aggregate_close(backend, [None, None, None, None])
                .expect("successful close");
            let long = DeviceError::aggregate_close(
                backend,
                [None, None, None, Some(DeviceError::fatal("界".repeat(400)))],
            )
            .expect_err("long stderr");
            assert_eq!(long.close_causes().len(), 1);
            assert_eq!(long.close_causes()[0].detail.len(), 1023);
            assert!(long.close_causes()[0].detail_truncated);
        }
    }

    #[test]
    fn target_defaults_to_host_port_serial() {
        let target = DeviceTarget::default();
        assert_eq!(target.adb_arg(), "127.0.0.1:16384");
    }

    #[test]
    fn maatouch_path_candidates_include_repo_external_tool_path() {
        let exe = PathBuf::from("repo")
            .join("target")
            .join("debug")
            .join("actingcommand-actingd");
        let candidates = maatouch_path_candidates_from_exe(&exe);

        assert!(candidates.iter().any(|path| {
            path == &PathBuf::from("repo")
                .join("external-tools")
                .join("maatouch")
                .join("maatouch")
        }));
    }

    #[test]
    fn maatouch_default_path_prefers_repo_external_tool_path_under_target() {
        let exe = PathBuf::from("repo")
            .join("target")
            .join("debug")
            .join("actingcommand-actingd");

        assert_eq!(
            likely_repo_maatouch_path_from_exe(&exe),
            Some(
                PathBuf::from("repo")
                    .join("external-tools")
                    .join("maatouch")
                    .join("maatouch")
            )
        );
    }

    #[test]
    fn parses_maatouch_handshake() {
        let input = Cursor::new("^ 10 1280 720 255\n$ 12345\n");
        let mut reader = BufReader::new(input);
        let info = parse_handshake(&mut reader).expect("handshake");
        assert_eq!(info.max_contacts, 10);
        assert_eq!(info.max_x, 1280);
        assert_eq!(info.max_y, 720);
        assert_eq!(info.max_pressure, 255);
        assert_eq!(info.pid, "12345");
    }

    #[test]
    fn swipe_points_include_intermediate_points_only() {
        let points = swipe_points(0, 0, 100, 0, 64);
        assert_eq!(points, vec![(25, 0), (50, 0), (75, 0)]);
    }

    #[test]
    fn gesture_duration_is_capped() {
        assert_eq!(
            bounded_gesture_duration_ms(MAX_GESTURE_MS + 1),
            MAX_GESTURE_MS
        );
        assert_eq!(bounded_gesture_duration_ms(123), 123);
    }

    #[test]
    fn validate_input_accepts_legal_values() {
        let backend = backend_with_handshake();
        backend.validate_input(1280, 720, 255).expect("valid input");
    }

    #[test]
    fn validate_input_rejects_missing_handshake() {
        let backend = MaaTouchBackend::new(
            AdbConfig::default(),
            DeviceTarget::default(),
            MaaTouchConfig::default(),
        );
        assert_fatal(backend.validate_input(100, 100, 50));
    }

    #[test]
    fn validate_input_rejects_negative_coordinate() {
        let backend = backend_with_handshake();
        assert_fatal(backend.validate_input(-1, 100, 50));
    }

    #[test]
    fn validate_input_rejects_x_over_max() {
        let backend = backend_with_handshake();
        assert_fatal(backend.validate_input(1281, 100, 50));
    }

    #[test]
    fn validate_input_rejects_y_over_max() {
        let backend = backend_with_handshake();
        assert_fatal(backend.validate_input(100, 721, 50));
    }

    #[test]
    fn validate_input_rejects_non_positive_pressure() {
        let backend = backend_with_handshake();
        assert_fatal(backend.validate_input(100, 100, 0));
    }

    #[test]
    fn validate_input_rejects_pressure_over_max() {
        let backend = backend_with_handshake();
        assert_fatal(backend.validate_input(100, 100, 256));
    }

    #[test]
    fn validate_default_pressure_rejects_device_range_mismatch() {
        assert_fatal(validate_default_pressure(50, 49));
    }

    #[test]
    fn validation_uses_backend_style_close_error_combination() {
        // Workflow #284 B14: the shared close presenter also serves Runtime proxies.
        let recovery = crate::AdbTargetRecovery {
            endpoint: crate::AdbRecoveryText::new("127.0.0.1:5555"),
            initial_error: crate::AdbRecoveryText::new("error: device offline"),
            path: crate::AdbRecoveryPath::TargetDisconnectConnect,
            budget_ms: 12_000,
            steps: vec![crate::AdbRecoveryStep {
                phase: crate::AdbRecoveryPhase::Verify,
                attempt: 2,
                elapsed_ms: 10_309,
                command: None,
                error: Some(crate::AdbRecoveryText::new("error: device offline")),
            }],
            final_state: crate::AdbTransportState::Offline,
            recovered: false,
            dropped_count: 0,
        };
        let operation = DeviceError::fatal("operation failed")
            .with_diagnostic(
                DeviceErrorCategory::Native,
                crate::codes::DeviceStage::AdbEnsureDeviceGetState.location(),
            )
            .with_diagnostic_context(
                "adb_shell_input",
                crate::codes::DeviceLocation::EnsureDevice,
                crate::DeviceErrorSensitivity::Secret,
            )
            .with_adb_recovery(recovery.clone());
        let close = DeviceError::fatal("close failed").with_resource_close_cause(
            crate::DeviceResourceKind::InputBackend,
            crate::DeviceResourceClosePhase::Close,
            "runtime_proxy",
            None,
            None,
            crate::DeviceResourceQuiescence::Unconfirmed,
            1,
        );
        let err = combine_operation_and_close(Err(operation.clone()), Err(close.clone()))
            .expect_err("combined error");
        assert!(err.message().contains("operation failed"));
        assert!(err.message().contains("close failed"));
        assert!(err.message().contains("failed to close input backend"));
        assert!(!err.message().contains("MaaTouch"));
        assert_eq!(err.severity(), crate::DeviceErrorSeverity::Fatal);
        assert_eq!(err.diagnostic(), operation.diagnostic());
        assert_eq!(err.diagnostic_context(), operation.diagnostic_context());
        assert_eq!(err.adb_recovery(), Some(&recovery));
        assert_eq!(err.resource_close_causes(), close.resource_close_causes());
        assert_eq!(err.resource_quiescence(), close.resource_quiescence());
        assert_eq!(
            combine_operation_and_close(Err(operation.clone()), Ok(())),
            Err(operation)
        );
        assert_eq!(
            combine_operation_and_close(Ok(()), Err(close.clone())),
            Err(close)
        );
        assert!(combine_operation_and_close(Ok(()), Ok(())).is_ok());
    }

    fn backend_with_handshake() -> MaaTouchBackend {
        let mut backend = MaaTouchBackend::new(
            AdbConfig::default(),
            DeviceTarget::default(),
            MaaTouchConfig::default(),
        );
        backend.handshake_info = Some(HandshakeInfo {
            max_contacts: 10,
            max_x: 1280,
            max_y: 720,
            max_pressure: 255,
            pid: "12345".to_string(),
        });
        backend
    }

    fn assert_fatal(result: DeviceResult<()>) {
        let err = result.expect_err("expected fatal device error");
        assert_eq!(err.severity(), crate::DeviceErrorSeverity::Fatal);
    }
}
