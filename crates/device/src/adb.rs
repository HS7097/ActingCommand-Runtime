// SPDX-License-Identifier: AGPL-3.0-only

#[cfg(test)]
use crate::mumu::mumu_adb_candidates;
use crate::mumu::{
    MumuInstallSource, MumuInstallation, resolve_mumu_adb, resolve_mumu_installation,
};
use crate::{
    DeviceError, DeviceErrorCategory, DeviceErrorDiagnosticMessage, DeviceResourceCloseOutcome,
    DeviceResourceClosePhase, DeviceResourceKind, DeviceResourceQuiescence, DeviceResult,
};
use actingcommand_contract::{
    ApplicationLifecycleAction, CaptureWmSizeKind, DisplayFocusView, FencedWrite,
    MAX_FOREGROUND_VIEW_DISPLAYS, WindowFocusKind, foreground_view_name,
};
use std::ffi::OsString;
use std::io::{self, Read};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
pub(crate) mod recovery;
pub use recovery::{
    AdbCommandEvidence, AdbRecoveryPath, AdbRecoveryPhase, AdbRecoveryStep, AdbRecoveryText,
    AdbTargetRecovery, AdbTransportState, MAX_ADB_RECOVERY_STEPS, MAX_ADB_RECOVERY_TEXT_BYTES,
};

pub const ACTINGCOMMAND_ADB_PATH_ENV: &str = "ACTINGCOMMAND_ADB_PATH";
pub const ACTINGCOMMAND_NEMU_FOLDER_ENV: &str = "ACTINGCOMMAND_NEMU_FOLDER";
pub const ACTINGCOMMAND_NEMU_IPC_DLL_ENV: &str = "ACTINGCOMMAND_NEMU_IPC_DLL";
pub const ACTINGCOMMAND_DROIDCAST_RAW_APK_ENV: &str = "ACTINGCOMMAND_DROIDCAST_RAW_APK";
pub const ACTINGCOMMAND_MINITOUCH_PATH_ENV: &str = "ACTINGCOMMAND_MINITOUCH_PATH";
pub const ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC_ENV: &str =
    "ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC";

/// The `ACTINGCOMMAND_*` environment fallbacks as values the caller injects (Workflow #318
/// cfg3). This crate never reads these variables itself: every former read point takes
/// the matching field, and `Default` (every field `None`) is "no fallback". The caller
/// decides whether the environment is consulted at all: ActingLab passes its process's to
/// [`resolve_adb_path`]; `actingd` consults none (Workflow #513, `actingd-config` revision 74).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvOverrides {
    /// `ACTINGCOMMAND_ADB_PATH`: preferred over a configured ADB in [`resolve_adb_path`].
    pub adb_path: Option<PathBuf>,
    /// `ACTINGCOMMAND_NEMU_FOLDER`: the MuMu root for ADB and `MuMuManager` resolution and
    /// the Nemu IPC capture fallback.
    pub nemu_folder: Option<PathBuf>,
    /// `ACTINGCOMMAND_NEMU_IPC_DLL`: the Nemu IPC capture DLL fallback.
    pub nemu_ipc_dll: Option<PathBuf>,
    /// `ACTINGCOMMAND_DROIDCAST_RAW_APK`: the DroidCast_raw APK fallback.
    pub droidcast_apk: Option<PathBuf>,
    /// `ACTINGCOMMAND_MINITOUCH_PATH`: replaces the bundled minitouch path.
    pub minitouch_path: Option<PathBuf>,
    /// `ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC`, verbatim: consumed by the PPOCR
    /// provider, which validates it.
    pub ppocr_node_placement_diagnostic: Option<OsString>,
}

impl EnvOverrides {
    /// Every variable an [`EnvOverrides`] field carries, in field order.
    pub const VARIABLES: [&'static str; 6] = [
        ACTINGCOMMAND_ADB_PATH_ENV,
        ACTINGCOMMAND_NEMU_FOLDER_ENV,
        ACTINGCOMMAND_NEMU_IPC_DLL_ENV,
        ACTINGCOMMAND_DROIDCAST_RAW_APK_ENV,
        ACTINGCOMMAND_MINITOUCH_PATH_ENV,
        ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC_ENV,
    ];

    /// Fills every field from `lookup` (for example `std::env::var_os`), exactly as the
    /// former read points did: a set variable, even an empty one, is `Some`.
    pub fn from_lookup(mut lookup: impl FnMut(&str) -> Option<OsString>) -> Self {
        Self {
            adb_path: lookup(ACTINGCOMMAND_ADB_PATH_ENV).map(PathBuf::from),
            nemu_folder: lookup(ACTINGCOMMAND_NEMU_FOLDER_ENV).map(PathBuf::from),
            nemu_ipc_dll: lookup(ACTINGCOMMAND_NEMU_IPC_DLL_ENV).map(PathBuf::from),
            droidcast_apk: lookup(ACTINGCOMMAND_DROIDCAST_RAW_APK_ENV).map(PathBuf::from),
            minitouch_path: lookup(ACTINGCOMMAND_MINITOUCH_PATH_ENV).map(PathBuf::from),
            ppocr_node_placement_diagnostic: lookup(
                ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC_ENV,
            ),
        }
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_MUMU_DISCOVERY_ERROR: std::cell::RefCell<Option<DeviceError>> = const {
        std::cell::RefCell::new(None)
    };
}

#[derive(Debug, Clone)]
pub struct AdbConfig {
    pub adb_path: String,
    pub command_timeout: Duration,
}

impl Default for AdbConfig {
    fn default() -> Self {
        Self {
            // Discovery is fallible and must be requested through `resolve`.
            adb_path: String::new(),
            command_timeout: Duration::from_secs(12),
        }
    }
}

impl AdbConfig {
    pub fn resolve(
        configured: Option<&str>,
        env: &EnvOverrides,
    ) -> DeviceResult<(Self, ResolvedAdbPath)> {
        let resolved = resolve_adb_path(configured, env)?;
        let config = Self {
            adb_path: resolved.path.clone(),
            ..Self::default()
        };
        Ok((config, resolved))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAdbPath {
    pub path: String,
    pub source: AdbPathSource,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdbPathSource {
    Environment,
    MumuFolderEnvironment,
    MumuRunningProcess,
    MumuRegistryUninstall,
    MumuVendorEnumeration,
    UserConfig,
    PathBaseline,
}

impl AdbPathSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "env:ACTINGCOMMAND_ADB_PATH",
            Self::MumuFolderEnvironment => "env:ACTINGCOMMAND_NEMU_FOLDER",
            Self::MumuRunningProcess => "mumu_running_process",
            Self::MumuRegistryUninstall => "mumu_registry_uninstall",
            Self::MumuVendorEnumeration => "mumu_vendor_enumeration",
            Self::UserConfig => "user_config",
            Self::PathBaseline => "path_adb_baseline",
        }
    }
}

/// Resolves the ADB executable: the injected `env.adb_path`, the configured path, the
/// injected `env.nemu_folder` MuMu root, then MuMu discovery with the `PATH` baseline.
pub fn resolve_adb_path(
    configured: Option<&str>,
    env: &EnvOverrides,
) -> DeviceResult<ResolvedAdbPath> {
    if let Some(path) = env.adb_path.clone() {
        return resolved_existing_adb(path, AdbPathSource::Environment);
    }
    if let Some(path) = configured.filter(|value| !value.trim().is_empty()) {
        return resolved_existing_adb(PathBuf::from(path), AdbPathSource::UserConfig);
    }
    let explicit_root = env.nemu_folder.clone();
    if explicit_root.is_some() {
        let installation = resolve_mumu_installation_for_adb(explicit_root)?;
        return resolve_adb_path_after_discovery(installation, None);
    }

    let path_candidate = path_adb_candidate();
    match resolve_mumu_installation_for_adb(None) {
        Ok(installation) => resolve_adb_path_after_discovery(installation, path_candidate),
        Err(discovery_error) => {
            let Some(path) = path_candidate else {
                return Err(discovery_error);
            };
            let mut resolved = resolved_existing_adb(path, AdbPathSource::PathBaseline)?;
            resolved.warning = Some(format!(
                "WARNING: context=automatic_mumu_discovery original_error={discovery_error} fallback=path_adb_baseline fallback_attempts=1 affected_module=actingcommand_device::adb user_impact=MuMu-specific ADB discovery is unavailable; continuing with PATH adb {}",
                resolved.path
            ));
            Ok(resolved)
        }
    }
}

fn resolve_mumu_installation_for_adb(
    explicit_root: Option<PathBuf>,
) -> DeviceResult<Option<MumuInstallation>> {
    #[cfg(test)]
    if explicit_root.is_none()
        && let Some(error) = TEST_MUMU_DISCOVERY_ERROR.with(|slot| slot.borrow().clone())
    {
        return Err(error);
    }
    resolve_mumu_installation(explicit_root)
}

fn resolve_adb_path_after_discovery(
    installation: Option<MumuInstallation>,
    path_candidate: Option<PathBuf>,
) -> DeviceResult<ResolvedAdbPath> {
    if let Some(installation) = installation {
        let source = match installation.source {
            MumuInstallSource::ExplicitFolder => AdbPathSource::MumuFolderEnvironment,
            MumuInstallSource::ConfiguredBackendPath => AdbPathSource::UserConfig,
            MumuInstallSource::RunningProcess => AdbPathSource::MumuRunningProcess,
            MumuInstallSource::RegistryUninstall => AdbPathSource::MumuRegistryUninstall,
            MumuInstallSource::VendorEnumeration => AdbPathSource::MumuVendorEnumeration,
        };
        return resolved_existing_adb(resolve_mumu_adb(&installation)?, source);
    }
    if let Some(path) = path_candidate {
        let mut resolved = resolved_existing_adb(path, AdbPathSource::PathBaseline)?;
        resolved.warning = Some(
            "WARNING: using PATH adb as a non-MuMu baseline channel because MuMu-specific ADB discovery and user configuration did not resolve an adb path"
                .to_string(),
        );
        return Ok(resolved);
    }
    Err(DeviceError::fatal(
        "ADB path is not configured. Set ACTINGCOMMAND_ADB_PATH, set ACTINGCOMMAND_NEMU_FOLDER to a MuMu folder, install MuMu at a known path, configure actinglab adb_path, or install adb on PATH for the non-MuMu baseline channel.",
    ))
}

fn resolved_existing_adb(path: PathBuf, source: AdbPathSource) -> DeviceResult<ResolvedAdbPath> {
    if !path.is_file() {
        return Err(DeviceError::fatal(format!(
            "resolved ADB path from {} does not exist or is not a file: {}",
            source.as_str(),
            path.display()
        )));
    }
    Ok(ResolvedAdbPath {
        path: path.to_string_lossy().to_string(),
        source,
        warning: None,
    })
}

fn path_adb_candidate() -> Option<PathBuf> {
    let names = if cfg!(windows) {
        &["adb.exe"][..]
    } else {
        &["adb"][..]
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .filter(|dir| !dir.as_os_str().is_empty() && dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub stdout_lossy_decode: bool,
    pub stderr_lossy_decode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub stderr_lossy_decode: bool,
}

#[derive(Debug, Clone)]
pub struct Adb {
    config: AdbConfig,
}

impl Adb {
    pub fn new(config: AdbConfig) -> Self {
        Self { config }
    }

    pub fn connect(&self, serial: &str) -> DeviceResult<CommandOutput> {
        self.run(&["connect", serial])
    }

    pub fn get_state(&self, serial: &str) -> DeviceResult<String> {
        let output = self.run(&["-s", serial, "get-state"])?;
        Ok(output.stdout.trim().to_string())
    }

    pub fn ensure_device(&self, serial: &str, connect_allowed: bool) -> DeviceResult<String> {
        device_state_sequence(
            serial,
            connect_allowed,
            &answered_device,
            &|| true,
            &mut |_, args| self.run(args),
        )
        .into_ensured(serial)
    }

    /// One baseline probe; every command shares the caller's deadline and stop condition.
    pub fn ensure_device_until(
        &self,
        serial: &str,
        connect_allowed: bool,
        deadline: Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<String> {
        let run = |args: &[&str]| {
            if stopped() || Instant::now() >= deadline {
                return Err(DeviceError::fatal(
                    "ADB baseline stopped or deadline expired before command",
                ));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let result = run_text_command_until(
                &self.config.adb_path,
                args,
                self.config.command_timeout.min(remaining),
                None,
                Some((deadline, stopped)),
            );
            if stopped() || Instant::now() >= deadline {
                return Err(match result {
                    Err(error) => error,
                    Ok(output) => DeviceError::fatal(format!(
                        "ADB baseline stopped or deadline expired after command; command={args:?}; output={output:?}"
                    )),
                });
            }
            result
        };
        let sequence = device_state_sequence(
            serial,
            connect_allowed,
            &answered_device,
            &|| !stopped() && Instant::now() < deadline,
            &mut |_, args| run(args),
        );
        until_verdict(serial, sequence)
    }

    pub fn screen_size(&self, serial: &str) -> DeviceResult<String> {
        let output = self.run(&["-s", serial, "shell", "wm", "size"])?;
        Ok(output.stdout.trim().to_string())
    }

    /// Read-only (Workflow #406 T3): the device's Android SDK level as `getprop` prints it.
    pub fn sdk_level(&self, serial: &str) -> DeviceResult<String> {
        let output = self.run(&["-s", serial, "shell", "getprop", "ro.build.version.sdk"])?;
        Ok(output.stdout.trim().to_string())
    }

    /// Workflow #406 T3 (plan Q18): one `adb shell` invocation that runs `script`, the
    /// `input motionevent` commands and `sleep` waits of one segmented plan.
    pub fn shell_input_motionevents(
        &self,
        witness: &FencedWrite,
        serial: &str,
        script: &str,
    ) -> DeviceResult<CommandOutput> {
        self.run_write(witness, &["-s", serial, "shell", script])
    }

    pub fn shell_input_tap(
        &self,
        witness: &FencedWrite,
        serial: &str,
        x: i32,
        y: i32,
    ) -> DeviceResult<CommandOutput> {
        let x = x.to_string();
        let y = y.to_string();
        self.run_write(witness, &["-s", serial, "shell", "input", "tap", &x, &y])
    }

    /// Workflow #463 KB-1: one key event (`key`, Android's name of it) through the same
    /// `adb shell input` path a tap takes.
    pub fn shell_input_keyevent(
        &self,
        witness: &FencedWrite,
        serial: &str,
        key: &str,
    ) -> DeviceResult<CommandOutput> {
        self.run_write(witness, &input_args(serial, None, "keyevent", key))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn shell_input_swipe(
        &self,
        witness: &FencedWrite,
        serial: &str,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<CommandOutput> {
        let x1 = x1.to_string();
        let y1 = y1.to_string();
        let x2 = x2.to_string();
        let y2 = y2.to_string();
        let duration_ms = duration_ms.to_string();
        self.run_write(
            witness,
            &[
                "-s",
                serial,
                "shell",
                "input",
                "swipe",
                &x1,
                &y1,
                &x2,
                &y2,
                &duration_ms,
            ],
        )
    }

    pub fn force_stop(
        &self,
        witness: &FencedWrite,
        serial: &str,
        package: &str,
    ) -> DeviceResult<CommandOutput> {
        self.run_write(witness, &force_stop_args(serial, package))
    }

    pub fn launch_package(
        &self,
        witness: &FencedWrite,
        serial: &str,
        package: &str,
    ) -> DeviceResult<CommandOutput> {
        self.run_write(witness, &monkey_launch_args(serial, package))
    }

    /// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
    /// handset"): `action` on `package`, the instance's application, on the device `serial`. An
    /// emulator's (`handset` `None`) takes the commands it always took, byte for byte
    /// ([`Self::force_stop`], [`Self::launch_package`]); an Android handset's runs under the
    /// Android user of its `handset` application (`am force-stop --user`, then the launcher
    /// activity resolved for that user, else the configured one, started with `am start --user`).
    /// A restart is the stop, a pause of half a second, then the launch, as before.
    pub fn control_application(
        &self,
        witness: &FencedWrite,
        serial: &str,
        package: &str,
        handset: Option<&HandsetApplication>,
        action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        control_application_with(
            serial,
            package,
            handset,
            action,
            &mut |wait| thread::sleep(wait),
            &mut |call, args| match call {
                AdbCall::Read => self.run(args),
                AdbCall::Write => self.run_write(witness, args),
            },
        )
    }

    /// Read-only: the package name of the activity Android reports as resumed, with the Android
    /// user it runs under (`dumpsys activity activities`, filtered on the device to the marker
    /// lines, `topResumedActivity` first, then `mResumedActivity` / `ResumedActivity`).
    /// `Ok(None)` means the command ran but no resumed activity was reported (for example
    /// mid-transition); an error is an ADB failure, never a parse outcome.
    ///
    /// Workflow #191 E1: the transport is re-checked (get-state, one `adb connect` when
    /// `connect_allowed`, get-state) only when the query itself fails, and the query runs
    /// once more only when that connect brought adbd back to `device`. Every outcome is the
    /// one the former `ensure_device`-then-query order gave.
    pub fn foreground_package(
        &self,
        serial: &str,
        connect_allowed: bool,
    ) -> DeviceResult<Option<ForegroundActivity>> {
        foreground_with_recheck(
            serial,
            connect_allowed,
            FOREGROUND_QUERY_NAME,
            &mut || self.query_foreground_package(serial),
            &mut |_, args| self.run(args),
        )
    }

    fn query_foreground_package(&self, serial: &str) -> DeviceResult<Option<ForegroundActivity>> {
        let output = self.run(&["-s", serial, "shell", FOREGROUND_QUERY])?;
        foreground_query_result(&output)
    }

    /// Workflow #515 FOCUS-READ (`contracts/application-lifecycle.md`, "The foreground gate"):
    /// read-only, the window that holds the focus of each display whose block names one
    /// (`dumpsys window displays`, filtered on the device to the block headers, the focus lines
    /// and dumpsys' own status, as [`Self::foreground_package`] filters its query;
    /// [`parse_window_focus`]): [`window_focus_with`] on this adb. An error is an ADB failure, an
    /// answer the parser does not know or one that names no display's focus, never an empty read.
    /// The transport is re-checked as for the foreground query: only when the query itself fails,
    /// one `adb connect` only when `connect_allowed`.
    pub fn window_focus(
        &self,
        serial: &str,
        connect_allowed: bool,
    ) -> DeviceResult<Vec<DisplayFocusView>> {
        window_focus_with(serial, connect_allowed, &mut |args| self.run(args))
    }

    pub fn screencap(&self, serial: &str, timeout: Duration) -> DeviceResult<BinaryOutput> {
        run_binary_with_timeout(
            &self.config.adb_path,
            &["-s", serial, "exec-out", "screencap", "-p"],
            timeout,
        )
    }

    pub fn forward(&self, serial: &str, local: &str, remote: &str) -> DeviceResult<CommandOutput> {
        self.run(&["-s", serial, "forward", local, remote])
    }

    pub fn shell_spawn(&self, serial: &str, args: &[&str]) -> DeviceResult<Child> {
        validate_adb_path(&self.config.adb_path)?;
        spawn_child(
            installation_adb_command(&self.config.adb_path)?
                .args(["-s", serial, "shell"])
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .map_err(|err| {
            DeviceError::fatal(format!(
                "failed to spawn adb shell {}: {err}",
                args.join(" ")
            ))
        })
    }

    pub fn push(&self, serial: &str, local: &str, remote: &str) -> DeviceResult<CommandOutput> {
        self.run(&["-s", serial, "push", local, remote])
    }

    pub fn chmod(&self, serial: &str, remote: &str, mode: &str) -> DeviceResult<CommandOutput> {
        self.run(&["-s", serial, "shell", "chmod", mode, remote])
    }

    /// Read-only commands, plus the connection-time commands of backend opening
    /// (`connect`, `push`, `chmod`, `forward`), which stay under the open-phase authority.
    /// A command with a device effect (input, application lifecycle) goes through
    /// `run_write`.
    pub fn run(&self, args: &[&str]) -> DeviceResult<CommandOutput> {
        run_text_with_timeout(&self.config.adb_path, args, self.config.command_timeout)
    }

    /// The console's live view, S6: [`Self::run`] that is refused before it starts, and whose
    /// child is stopped while it runs, once `stopped` answers true or `deadline` passes (the
    /// boundary [`Self::ensure_device_until`] runs its commands in).
    pub(crate) fn run_unless(
        &self,
        args: &[&str],
        deadline: Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<CommandOutput> {
        run_text_command_until(
            &self.config.adb_path,
            args,
            self.config.command_timeout,
            None,
            Some((deadline, stopped)),
        )
    }

    /// A device-effect command, admitted by the scheduler-issued step witness. The
    /// witness is the type-level proof that a step was begun; the scheduler validates it.
    pub fn run_write(&self, _witness: &FencedWrite, args: &[&str]) -> DeviceResult<CommandOutput> {
        run_text_with_timeout(&self.config.adb_path, args, self.config.command_timeout)
    }

    pub(crate) fn run_until(
        &self,
        args: &[&str],
        deadline: Instant,
    ) -> DeviceResult<CommandOutput> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| {
                DeviceError::fatal("capture geometry deadline expired before adb command")
            })?;
        let mut config = self.config.clone();
        config.command_timeout = config.command_timeout.min(remaining);
        // The existing command owner still performs its original bounded cleanup.
        let output = Self::new(config).run(args)?;
        if Instant::now() >= deadline {
            return Err(DeviceError::fatal(
                "capture geometry deadline expired during adb command",
            ));
        }
        Ok(output)
    }
}

/// The arguments of one key event or one text through `adb shell input`, the same for every backend
/// that sends one so: `word` is `keyevent` or (since 0.12.190) `text`, `argument` the key by
/// Android's name or code of it, or the text in the form the device's shell and `input text` read
/// it. With `display` the command names the display it goes to (`input -d`); without one Android
/// sends it to the display that holds the focus.
pub(crate) fn input_args<'a>(
    serial: &'a str,
    display: Option<&'a str>,
    word: &'a str,
    argument: &'a str,
) -> Vec<&'a str> {
    let mut args = vec!["-s", serial, "shell", "input"];
    if let Some(display) = display {
        args.extend(["-d", display]);
    }
    args.extend([word, argument]);
    args
}

/// One reading of `adb shell wm size` (Workflow #355 D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WmSize {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) kind: CaptureWmSizeKind,
}

/// The one `adb shell wm size` parser, shared by the DroidCast start, the capture geometry read
/// and the touch bounds (Workflow #355 D5).
///
/// `wm size` prints `Physical size: WxH` and, while a size override is set, a second line
/// `Override size: WxH`. Which of the two sizes screencap, DroidCast and `input` each follow under
/// an override has not been verified on a device, so when both lines are present and the sizes
/// differ this fails loud with `wm_size_override_unsupported` instead of picking one: capture and
/// touch refuse such a display. Physical alone reads as Physical; equal Physical and Override sizes
/// and a lone Override line read as Override; one line without a label (or with another label)
/// reads as Unlabelled. Any other shape, and a malformed or zero dimension, fails loud and names
/// the full output.
pub(crate) fn parse_wm_size(output: &str) -> DeviceResult<WmSize> {
    let mut physical = None;
    let mut override_size = None;
    let mut unlabelled = Vec::new();
    for line in output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let (label, value) = line
            .split_once(':')
            .map_or(("", line), |(label, value)| (label.trim(), value));
        let size = parse_wm_dimensions(value, output)?;
        let slot = match label {
            "Physical size" => &mut physical,
            "Override size" => &mut override_size,
            _ => {
                unlabelled.push(size);
                continue;
            }
        };
        if slot.replace(size).is_some() {
            return Err(DeviceError::fatal(format!(
                "adb wm size output repeats the line '{label}': {output}"
            )));
        }
    }
    let (width, height, kind) = match (physical, override_size, unlabelled.as_slice()) {
        (None, None, [(width, height)]) => (*width, *height, CaptureWmSizeKind::Unlabelled),
        (Some((width, height)), None, []) => (width, height, CaptureWmSizeKind::Physical),
        (None, Some((width, height)), []) => (width, height, CaptureWmSizeKind::Override),
        (Some(physical), Some(overridden), []) if physical == overridden => {
            (overridden.0, overridden.1, CaptureWmSizeKind::Override)
        }
        (Some((physical_width, physical_height)), Some((override_width, override_height)), []) => {
            return Err(DeviceError::fatal(format!(
                "wm_size_override_unsupported: adb wm size reports Physical {physical_width}x{physical_height} and Override {override_width}x{override_height}; capture and touch refuse a display whose size is overridden: {output}"
            )));
        }
        _ => {
            return Err(DeviceError::fatal(format!(
                "failed to parse adb wm size output: {output}"
            )));
        }
    };
    Ok(WmSize {
        width,
        height,
        kind,
    })
}

fn parse_wm_dimensions(value: &str, output: &str) -> DeviceResult<(u32, u32)> {
    let (width, height) = value.trim().split_once('x').ok_or_else(|| {
        DeviceError::fatal(format!("failed to parse adb wm size dimensions: {output}"))
    })?;
    let width = width.trim().parse::<u32>().map_err(|err| {
        DeviceError::fatal(format!(
            "invalid adb wm width '{width}' in adb wm size output: {err}"
        ))
    })?;
    let height = height.trim().parse::<u32>().map_err(|err| {
        DeviceError::fatal(format!(
            "invalid adb wm height '{height}' in adb wm size output: {err}"
        ))
    })?;
    if width == 0 || height == 0 {
        return Err(DeviceError::fatal(format!(
            "adb wm size returned zero dimension: {width}x{height}"
        )));
    }
    Ok((width, height))
}

/// Workflow #515 T3: an Android user id, as `am`, `cmd package` and the activity records name it
/// (`0` the phone's owner; a clone or a work profile has its own, for example `999`).
pub type AndroidUserId = u32;

/// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
/// handset"): which installation of an instance's package on an Android handset the instance is:
/// the Android user it is installed for (the entry's `android_user_id`, `0` when it names none)
/// and the launcher activity the entry names (`launch_component`, `<package>/<activity>`), else
/// none, and the phone resolves it at each launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandsetApplication {
    pub user: AndroidUserId,
    pub launch_component: Option<String>,
}

/// Workflow #515 T3: the activity Android reports as resumed: its package and the Android user it
/// runs under (the `u<user>` of its activity record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundActivity {
    pub user: AndroidUserId,
    pub package: String,
}

/// Workflow #515 T3: the launcher intent's action and category, the ones the launcher and `monkey
/// -c android.intent.category.LAUNCHER` send.
const LAUNCHER_ACTION: &str = "android.intent.action.MAIN";
const LAUNCHER_CATEGORY: &str = "android.intent.category.LAUNCHER";
/// Workflow #515 T3: the launcher intent's flags, `FLAG_ACTIVITY_NEW_TASK` (`0x10000000`) and
/// `FLAG_ACTIVITY_RESET_TASK_IF_NEEDED` (`0x00200000`), the ones the launcher and `monkey` add: an
/// application that already runs is brought to the front with its task, not started again.
const LAUNCHER_FLAGS: &str = "0x10200000";
/// Workflow #515 T3: the line start by which `am start` reports a failure on its output, whatever
/// its exit status (a task brought to the front is a `Warning:` line, a success).
const AM_START_ERROR: &str = "Error:";

/// Workflow #515 T3: one adb command of an Android handset's application commands, read-only or a
/// device write; the device layer's own seam, through which a test answers every command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdbCall {
    Read,
    Write,
}

/// Workflow #515 T3: the pause between a restart's stop and its launch, as the provider paused
/// before this slice.
const RESTART_PAUSE: Duration = Duration::from_millis(500);

/// An emulator's stop: `adb -s <serial> shell am force-stop <package>`.
fn force_stop_args<'a>(serial: &'a str, package: &'a str) -> [&'a str; 6] {
    ["-s", serial, "shell", "am", "force-stop", package]
}

/// An emulator's launch: `adb -s <serial> shell monkey -p <package> -c LAUNCHER 1`.
fn monkey_launch_args<'a>(serial: &'a str, package: &'a str) -> [&'a str; 9] {
    [
        "-s",
        serial,
        "shell",
        "monkey",
        "-p",
        package,
        "-c",
        LAUNCHER_CATEGORY,
        "1",
    ]
}

/// Workflow #515 T3: an Android handset's stop, `adb -s <serial> shell am force-stop --user
/// <user> <package>`: the package under that Android user only (without `--user` Android stops it
/// under every user).
fn force_stop_for_user_args<'a>(serial: &'a str, package: &'a str, user: &'a str) -> [&'a str; 8] {
    [
        "-s",
        serial,
        "shell",
        "am",
        "force-stop",
        "--user",
        user,
        package,
    ]
}

/// Workflow #515 T3: [`Adb::control_application`] with every adb command through `run` and the
/// restart's pause through `pause`. `handset` `None` is an emulator: its stop and its launch are
/// the commands of before; `Some` an Android handset, whose stop names its user and whose launch
/// is [`launch_for_user_with`]. A restart is the stop, [`RESTART_PAUSE`], then the launch; a failed
/// stop ends it.
pub(crate) fn control_application_with(
    serial: &str,
    package: &str,
    handset: Option<&HandsetApplication>,
    action: ApplicationLifecycleAction,
    pause: &mut dyn FnMut(Duration),
    run: &mut dyn FnMut(AdbCall, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<()> {
    match action {
        ApplicationLifecycleAction::Launch => launch_application(serial, package, handset, run),
        ApplicationLifecycleAction::Stop => stop_application(serial, package, handset, run),
        ApplicationLifecycleAction::Restart => {
            stop_application(serial, package, handset, run)?;
            pause(RESTART_PAUSE);
            launch_application(serial, package, handset, run)
        }
    }
}

/// The stop of [`control_application_with`].
fn stop_application(
    serial: &str,
    package: &str,
    handset: Option<&HandsetApplication>,
    run: &mut dyn FnMut(AdbCall, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<()> {
    let stopped = match handset {
        None => run(AdbCall::Write, &force_stop_args(serial, package)),
        Some(application) => {
            let user = application.user.to_string();
            run(
                AdbCall::Write,
                &force_stop_for_user_args(serial, package, &user),
            )
        }
    };
    stopped.map(drop)
}

/// The launch of [`control_application_with`].
fn launch_application(
    serial: &str,
    package: &str,
    handset: Option<&HandsetApplication>,
    run: &mut dyn FnMut(AdbCall, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<()> {
    let launched = match handset {
        None => run(AdbCall::Write, &monkey_launch_args(serial, package)),
        Some(application) => launch_for_user_with(serial, package, application, run),
    };
    launched.map(drop)
}

/// Workflow #515 T3: whether `component` is a launch component of `package`:
/// `<package>/<activity>`, the package `package` and the activity a class name (`.Short` or a full
/// name), every character a letter, a digit, `.` or `_`. Nothing else reaches the device's
/// shell, which takes the command as one line; a `$` there would expand as a shell variable, so a
/// nested class name (`Outer$Inner`) is not one.
pub fn launch_component_of(component: &str, package: &str) -> bool {
    let Some((owner, activity)) = component.split_once('/') else {
        return false;
    };
    let class_name = |text: &str| {
        !text.is_empty()
            && text.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '_')
            })
    };
    owner == package && class_name(owner) && class_name(activity) && activity != "."
}

/// Workflow #515 T3: the launch of `package` under `application`'s Android user, every adb command
/// through `run`. The launcher activity is `application`'s `launch_component` as it is, else the
/// last line `cmd package resolve-activity --brief --user <user> -a MAIN -c LAUNCHER <package>`
/// answers (read-only), which must be a launch component of `package` ([`launch_component_of`]);
/// an answer that is none (`No activity found`: the package is not installed for that user or has
/// no launcher activity, or a chooser between several) fails, at stage
/// `adb_launch_activity_resolve`, and nothing is started. Then one write, `am start --user <user>
/// -a MAIN -c LAUNCHER -f 0x10200000 -n <component>`; an `Error:` line on its output fails at
/// stage `adb_launch_activity_start` whatever its exit status. A command adb itself fails is that
/// failure. Each command has the adb's own timeout, and a failure keeps the answer bounded
/// ([`AdbRecoveryText`]).
pub(crate) fn launch_for_user_with(
    serial: &str,
    package: &str,
    application: &HandsetApplication,
    run: &mut dyn FnMut(AdbCall, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<CommandOutput> {
    let user = application.user.to_string();
    let component = match &application.launch_component {
        Some(component) => component.clone(),
        None => {
            let output = run(
                AdbCall::Read,
                &[
                    "-s",
                    serial,
                    "shell",
                    "cmd",
                    "package",
                    "resolve-activity",
                    "--brief",
                    "--user",
                    user.as_str(),
                    "-a",
                    LAUNCHER_ACTION,
                    "-c",
                    LAUNCHER_CATEGORY,
                    package,
                ],
            )?;
            resolved_launch_component(&output, package).ok_or_else(|| {
                DeviceError::fatal(format!(
                    "launcher activity not resolved: package {package} under Android user {user} has no launcher activity the device resolves; stdout: {}; stderr: {}",
                    bounded_text(&output.stdout),
                    bounded_text(&output.stderr)
                ))
                .with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    crate::codes::DeviceStage::AdbLaunchActivityResolve.location(),
                )
            })?
        }
    };
    let output = run(
        AdbCall::Write,
        &[
            "-s",
            serial,
            "shell",
            "am",
            "start",
            "--user",
            user.as_str(),
            "-a",
            LAUNCHER_ACTION,
            "-c",
            LAUNCHER_CATEGORY,
            "-f",
            LAUNCHER_FLAGS,
            "-n",
            component.as_str(),
        ],
    )?;
    let reported_error = [&output.stdout, &output.stderr].into_iter().any(|text| {
        text.lines()
            .any(|line| line.trim_start().starts_with(AM_START_ERROR))
    });
    if reported_error {
        return Err(DeviceError::fatal(format!(
            "am start reported an error: component {component} under Android user {user}; stdout: {}; stderr: {}",
            bounded_text(&output.stdout),
            bounded_text(&output.stderr)
        ))
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::AdbLaunchActivityStart.location(),
        ));
    }
    Ok(output)
}

/// Workflow #515 T3: `resolve-activity --brief` prints its match line and then
/// `<package>/<activity>`; the last non-empty line, when it is a launch component of `package`.
fn resolved_launch_component(output: &CommandOutput, package: &str) -> Option<String> {
    let component = output
        .stdout
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())?;
    launch_component_of(component, package).then(|| component.to_owned())
}

/// A device answer kept in a failure's text: bounded, a bound serial only as its label token.
fn bounded_text(text: &str) -> String {
    let text = AdbRecoveryText::new(text);
    format!("{:?} (truncated={})", text.text, text.truncated)
}

/// Pure parse of `dumpsys activity activities`: the package of the first
/// `ActivityRecord{<hash> u<user> <package>/<activity> ...}` behind a resumed-activity
/// marker, `topResumedActivity=` taking precedence over `mResumedActivity:` /
/// `ResumedActivity:`. `None` when no marker carries a record.
pub fn parse_foreground_package(dumpsys: &str) -> Option<String> {
    parse_foreground_activity(dumpsys).map(|activity| activity.package)
}

/// Workflow #515 T3: [`parse_foreground_package`] with the Android user of the record (its
/// `u<user>`), which tells a clone of the same package under another user apart.
pub fn parse_foreground_activity(dumpsys: &str) -> Option<ForegroundActivity> {
    const MARKERS: [&str; 3] = [
        "topResumedActivity=",
        "mResumedActivity:",
        "ResumedActivity:",
    ];
    MARKERS.iter().find_map(|marker| {
        dumpsys.lines().find_map(|line| {
            line.find(marker)
                .and_then(|index| activity_record(&line[index + marker.len()..]))
        })
    })
}

fn activity_record(record: &str) -> Option<ForegroundActivity> {
    let body = record
        .find('{')
        .map_or(record, |index| &record[index + 1..]);
    let body = body.split('}').next()?;
    let mut tokens = body.split_whitespace();
    while let Some(token) = tokens.next() {
        let is_user = token.len() > 1
            && token.starts_with('u')
            && token[1..].bytes().all(|byte| byte.is_ascii_digit());
        if !is_user {
            continue;
        }
        let user = token[1..].parse::<AndroidUserId>().ok()?;
        let package = tokens.next()?.split('/').next()?;
        if package.is_empty()
            || package
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            return None;
        }
        return Some(ForegroundActivity {
            user,
            package: package.to_owned(),
        });
    }
    None
}

/// Workflow #191 E1: every line the parser can read (all three markers) plus dumpsys' own
/// exit status, so "no marker" stays `Ok(None)` and a failed dumpsys stays an error.
pub(crate) const FOREGROUND_QUERY: &str = "{ dumpsys activity activities; echo ac_dumpsys_rc=$?; } | grep -e topResumedActivity= -e ResumedActivity: -e ac_dumpsys_rc=";
pub(crate) const FOREGROUND_STATUS: &str = "ac_dumpsys_rc=";

/// The filtered query's verdict: the text before the last status marker is parsed, a
/// missing or non-integer status and a non-zero dumpsys status are errors.
fn foreground_query_result(output: &CommandOutput) -> DeviceResult<Option<ForegroundActivity>> {
    let bounded = |text: &str| {
        let text = AdbRecoveryText::new(text);
        format!("{:?} (truncated={})", text.text, text.truncated)
    };
    let Some((body, status)) = output.stdout.trim_end().rsplit_once(FOREGROUND_STATUS) else {
        return Err(DeviceError::fatal(format!(
            "adb foreground query returned no dumpsys status; stdout: {}; stderr: {}",
            bounded(&output.stdout),
            bounded(&output.stderr)
        )));
    };
    match status.parse::<i32>() {
        Ok(0) => Ok(parse_foreground_activity(body)),
        Ok(code) => Err(DeviceError::fatal(format!(
            "dumpsys activity activities exited with status {code}; stderr: {}",
            bounded(&output.stderr)
        ))),
        Err(error) => Err(DeviceError::fatal(format!(
            "adb foreground query returned a non-integer dumpsys status ({error}); stdout: {}; stderr: {}",
            bounded(&output.stdout),
            bounded(&output.stderr)
        ))),
    }
}

/// Workflow #515 FOCUS-READ: every line [`parse_window_focus`] reads (a display block's header and
/// a focus) plus dumpsys' own exit status, filtered on the device as [`FOREGROUND_QUERY`] is. Fix
/// round 1: of the lines naming a display only the block headers pass.
pub(crate) const FOCUS_QUERY: &str = "{ dumpsys window displays; echo ac_dumpsys_rc=$?; } | grep -e 'Display: mDisplayId=' -e mCurrentFocus= -e ac_dumpsys_rc=";
/// Workflow #515 FOCUS-READ fix round 1: how a display block's header begins once the leading
/// blanks are passed over; no other line opens a block, whatever display it names.
const DISPLAY_HEADER: &str = "Display: mDisplayId=";
/// Workflow #515 FOCUS-READ: the marker of a display's focus.
const FOCUS_MARKER: &str = "mCurrentFocus=";
/// Workflow #515 NAMED-TAP: Android's default display (`Display.DEFAULT_DISPLAY`), the one a
/// handset's own screen is and the one its InputBridge module streams (`DISPLAY_ZERO_READY`). A
/// platform constant, not a setting.
pub const ANDROID_DEFAULT_DISPLAY: u32 = 0;
/// Workflow #515 FOCUS-READ: how a window record opens, and the focus of a display that has none.
const WINDOW_RECORD: &str = "Window{";
const NO_FOCUS: &str = "null";
/// Workflow #515 FOCUS-READ fix round 1: how a query names itself when the transport re-check
/// after its failure fails too ([`foreground_with_recheck`]); the foreground query's words are
/// those of before, byte for byte.
const FOREGROUND_QUERY_NAME: &str = "foreground query";
const FOCUS_QUERY_NAME: &str = "window focus query";

/// Workflow #515 FOCUS-READ fix round 1: [`Adb::window_focus`] with every adb command through
/// `run`: the filtered query `-s <serial> shell` [`FOCUS_QUERY`], and only when it fails the
/// transport re-check of the foreground query ([`foreground_with_recheck`]: get-state, one
/// connect only when `connect_allowed`, get-state, then the query once more).
pub(crate) fn window_focus_with(
    serial: &str,
    connect_allowed: bool,
    run: &mut dyn FnMut(&[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<Vec<DisplayFocusView>> {
    // The query and the re-check take turns on the one adb, never at once.
    let run = std::cell::RefCell::new(run);
    foreground_with_recheck(
        serial,
        connect_allowed,
        FOCUS_QUERY_NAME,
        &mut || {
            let output = (run.borrow_mut())(&["-s", serial, "shell", FOCUS_QUERY])?;
            window_focus_query_result(&output)
        },
        &mut |_, args| (run.borrow_mut())(args),
    )
}

/// Workflow #515 FOCUS-READ: the filtered focus query's verdict, as the foreground query's
/// ([`foreground_query_result`]): the text before the last status marker is parsed; a missing or
/// non-integer status, a non-zero dumpsys status and an answer the parser does not know or that
/// names no display's focus are errors.
pub(crate) fn window_focus_query_result(
    output: &CommandOutput,
) -> DeviceResult<Vec<DisplayFocusView>> {
    let Some((body, status)) = output.stdout.trim_end().rsplit_once(FOREGROUND_STATUS) else {
        return Err(DeviceError::fatal(format!(
            "adb window focus query returned no dumpsys status; stdout: {}; stderr: {}",
            bounded_text(&output.stdout),
            bounded_text(&output.stderr)
        )));
    };
    match status.parse::<i32>() {
        Ok(0) => parse_window_focus(body),
        Ok(code) => Err(DeviceError::fatal(format!(
            "dumpsys window displays exited with status {code}; stderr: {}",
            bounded_text(&output.stderr)
        ))),
        Err(error) => Err(DeviceError::fatal(format!(
            "adb window focus query returned a non-integer dumpsys status ({error}); stdout: {}; stderr: {}",
            bounded_text(&output.stdout),
            bounded_text(&output.stderr)
        ))),
    }
}

/// Workflow #515 FOCUS-READ (`contracts/application-lifecycle.md`, "The foreground gate"): pure
/// parse of `dumpsys window displays`, filtered to its block headers and focus lines: one display
/// per block, in the order the device reports them, with the focus its block names. The Runtime
/// picks no display here.
///
/// - A block header, a line that begins (its leading blanks passed over) with
///   `Display: mDisplayId=<n>`, opens the block of display `n`; a header of the display the open
///   block already has stays in that block. A display named again after another is not reported
///   twice. Fix round 1: no other line opens a block, whatever display it names.
/// - A block's first `mCurrentFocus=` line is its focus; later ones are passed over. A focus line
///   before any header belongs to no display and is passed over; a block without a focus line is
///   not reported, so only displays whose focus was read are named.
/// - `mCurrentFocus=null` is no focus. `mCurrentFocus=Window{<hash> u<user> <title>}` is an
///   application's window when the title's first word holds a `/` (`<package>/<activity>`: the
///   package is the text before the first `/`, so `android/<activity>`, an activity of the
///   system's own package, is the application `android`), and otherwise a system window, whose
///   word is the title as written (`NotificationShade`, `PopupWindow:<hash>`, `android`); the
///   user is the record's `u<user>`. A word after the component, such as `EXITING`, is not part
///   of the package.
/// - Anything else is an answer the parser does not know (`Err`, the reason in its text): a header
///   without a number, a focus record of another shape, a package or a word longer than the
///   answer's bound or with a control character, more displays than
///   [`MAX_FOREGROUND_VIEW_DISPLAYS`]. Fix round 1: so is an answer that names no display's focus
///   (no focus line in any block, or no block at all), never read as no display.
pub fn parse_window_focus(dumpsys: &str) -> DeviceResult<Vec<DisplayFocusView>> {
    let mut displays: Vec<DisplayFocusView> = Vec::new();
    // The open block: its display and whether its focus was read already.
    let mut block: Option<(u32, bool)> = None;
    for line in dumpsys.lines() {
        if let Some(rest) = line.trim_start().strip_prefix(DISPLAY_HEADER) {
            let digits = rest
                .find(|character: char| !character.is_ascii_digit())
                .map_or(rest, |end| &rest[..end]);
            let display_id = digits
                .parse::<u32>()
                .map_err(|_| unknown_focus_shape("a block header names no display number"))?;
            if block.is_none_or(|(open, _)| open != display_id) {
                let read = displays
                    .iter()
                    .any(|display| display.display_id == display_id);
                block = Some((display_id, read));
            }
            continue;
        }
        let Some(index) = line.find(FOCUS_MARKER) else {
            continue;
        };
        let Some((display_id, read)) = block.as_mut() else {
            continue;
        };
        if *read {
            continue;
        }
        if displays.len() >= MAX_FOREGROUND_VIEW_DISPLAYS {
            return Err(unknown_focus_shape(&format!(
                "more than {MAX_FOREGROUND_VIEW_DISPLAYS} displays name their focus"
            )));
        }
        displays.push(display_focus(
            *display_id,
            &line[index + FOCUS_MARKER.len()..],
        )?);
        *read = true;
    }
    if displays.is_empty() {
        return Err(unknown_focus_shape("no display named its focus"));
    }
    Ok(displays)
}

/// Workflow #515 FOCUS-READ fix round 1: the error of a `dumpsys window displays` answer the parser
/// does not know, `what` saying how, a fatal device error as every other verdict of the focus
/// query is ([`window_focus_query_result`]).
fn unknown_focus_shape(what: &str) -> DeviceError {
    DeviceError::fatal(format!(
        "dumpsys window displays answered a shape the parser does not know: {what}"
    ))
}

/// Workflow #515 FOCUS-READ: the focus `record` (the text after `mCurrentFocus=`) of the display
/// `display_id` ([`parse_window_focus`]).
fn display_focus(display_id: u32, record: &str) -> DeviceResult<DisplayFocusView> {
    let record = record.trim();
    if record == NO_FOCUS {
        return Ok(DisplayFocusView {
            display_id,
            focus: WindowFocusKind::NoFocus,
            package: None,
            window: None,
            user: None,
        });
    }
    let unknown = || {
        unknown_focus_shape(&format!(
            "the focus of display {display_id} is no window record and not null"
        ))
    };
    let body = record.strip_prefix(WINDOW_RECORD).ok_or_else(unknown)?;
    let body = &body[..body.find('}').ok_or_else(unknown)?];
    let mut words = body.split_whitespace();
    words.next().ok_or_else(unknown)?;
    let user = words
        .next()
        .and_then(|word| word.strip_prefix('u'))
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|digits| digits.parse::<AndroidUserId>().ok())
        .ok_or_else(unknown)?;
    let title = words.collect::<Vec<_>>();
    let first = title.first().ok_or_else(unknown)?;
    let (focus, package, window) = match first.split_once('/') {
        Some((package, _)) => (WindowFocusKind::Application, Some(package.to_owned()), None),
        None => (WindowFocusKind::SystemWindow, None, Some(title.join(" "))),
    };
    if !package
        .as_deref()
        .or(window.as_deref())
        .is_some_and(foreground_view_name)
    {
        return Err(unknown_focus_shape(&format!(
            "the focus of display {display_id} names an empty or overlong package or word"
        )));
    }
    Ok(DisplayFocusView {
        display_id,
        focus,
        package,
        window,
        user: Some(user),
    })
}

/// Workflow #191 E1: the foreground query first; only a failed query re-checks the
/// transport, and only a connect that brought adbd back to `device` repeats the query.
/// Workflow #515 FOCUS-READ: the window focus query takes the same way, its answer its own; fix
/// round 1: a failed re-check names the query that failed first, `query_name`.
fn foreground_with_recheck<T>(
    serial: &str,
    connect_allowed: bool,
    query_name: &str,
    query: &mut dyn FnMut() -> DeviceResult<T>,
    run: &mut dyn FnMut(DeviceStateStep, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceResult<T> {
    let query_error = match query() {
        Err(error)
            if error.resource_quiescence() != Some(DeviceResourceQuiescence::Unconfirmed) =>
        {
            error
        }
        answered => return answered, // Ok, or Unconfirmed as is
    };
    let sequence = device_state_sequence(serial, connect_allowed, &answered_device, &|| true, run);
    if answered_device(&sequence.first) {
        // adbd answers: the query itself failed (formerly get-state ok, dumpsys failed).
        return Err(query_error);
    }
    sequence.into_ensured(serial).map_err(|error| {
        let severity = error.severity();
        let message = format!(
            "{}; {query_name} failed first: {query_error}",
            error.message()
        );
        error.with_severity_and_message(severity, message)
    })?;
    // One connect brought adbd back to `device`: the former order queried right here.
    query()
}

/// Workflow #191 E3: the one get-state → connect → get-state transport check behind
/// `ensure_device`, `ensure_device_until`, `foreground_package` and the fenced input
/// recovery. A step whose child or pipe cleanup is unconfirmed ends the sequence.
#[derive(Clone, Copy)]
enum DeviceStateStep {
    InitialState,
    Connect,
    ConnectedState,
}

struct DeviceStateSequence {
    first: DeviceResult<CommandOutput>,
    connect: Option<DeviceResult<CommandOutput>>,
    second: Option<DeviceResult<CommandOutput>>,
}

/// Runs get-state; stops when `answered`, unconfirmed, connect is not allowed or
/// `proceed` is false. Otherwise runs connect; stops when it is unconfirmed or `proceed`
/// is false. Otherwise runs get-state again.
fn device_state_sequence(
    serial: &str,
    connect_allowed: bool,
    answered: &dyn Fn(&DeviceResult<CommandOutput>) -> bool,
    proceed: &dyn Fn() -> bool,
    run: &mut dyn FnMut(DeviceStateStep, &[&str]) -> DeviceResult<CommandOutput>,
) -> DeviceStateSequence {
    let get_state = ["-s", serial, "get-state"];
    let mut sequence = DeviceStateSequence {
        first: run(DeviceStateStep::InitialState, &get_state),
        connect: None,
        second: None,
    };
    let first = &sequence.first;
    if answered(first) || unconfirmed(first).is_some() || !connect_allowed || !proceed() {
        return sequence;
    }
    let connect = sequence
        .connect
        .insert(run(DeviceStateStep::Connect, &["connect", serial]));
    if unconfirmed(connect).is_some() || !proceed() {
        return sequence;
    }
    sequence.second = Some(run(DeviceStateStep::ConnectedState, &get_state));
    sequence
}

impl DeviceStateSequence {
    /// The `ensure_device` verdict: a first `device` answer, else the first unconfirmed
    /// step as is, else the second answer, else `device_state_error`.
    fn into_ensured(self, serial: &str) -> DeviceResult<String> {
        if answered_device(&self.first) {
            return trimmed_state(&self.first);
        }
        let steps = [
            Some(&self.first),
            self.connect.as_ref(),
            self.second.as_ref(),
        ];
        if let Some(error) = steps.into_iter().flatten().find_map(unconfirmed) {
            return Err(error.clone());
        }
        let last = self.second.as_ref().unwrap_or(&self.first);
        if answered_device(last) {
            return trimmed_state(last);
        }
        let connect = self.connect.map(|result| result.map(|_| ()));
        Err(device_state_error(serial, trimmed_state(last), connect))
    }
}

/// The `ensure_device_until` verdict, shaped as before Workflow #191 E3: a failed second
/// get-state keeps its own error object under the baseline detail.
fn until_verdict(serial: &str, sequence: DeviceStateSequence) -> DeviceResult<String> {
    let first = trimmed_state(&sequence.first);
    if first.as_ref().is_ok_and(|state| state == "device") {
        return first;
    }
    let steps = [Some(&sequence.first), sequence.connect.as_ref()];
    if let Some(error) = steps.into_iter().flatten().find_map(unconfirmed) {
        return Err(error.clone());
    }
    let connected = sequence.connect.map(|result| result.map(|_| ()));
    let Some(second) = sequence.second else {
        return Err(device_state_error(serial, first, connected));
    };
    match (trimmed_state(&second), connected) {
        (Ok(state), _) if state == "device" => Ok(state),
        (Err(error), Some(connected)) => {
            let detail = format!(
                "ADB baseline initial_state={first:?}; connect={connected:?}; final_error={error}"
            );
            let severity = error.severity();
            Err(error.with_severity_and_message(severity, detail))
        }
        (state, connected) => Err(device_state_error(serial, state, connected)),
    }
}

fn answered_device(result: &DeviceResult<CommandOutput>) -> bool {
    result
        .as_ref()
        .is_ok_and(|output| output.stdout.trim() == "device")
}

fn unconfirmed(result: &DeviceResult<CommandOutput>) -> Option<&DeviceError> {
    result
        .as_ref()
        .err()
        .filter(|error| error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed))
}

fn trimmed_state(result: &DeviceResult<CommandOutput>) -> DeviceResult<String> {
    result
        .as_ref()
        .map(|output| output.stdout.trim().to_owned())
        .map_err(DeviceError::clone)
}

fn device_state_error(
    serial: &str,
    state: DeviceResult<String>,
    connect_result: Option<DeviceResult<()>>,
) -> DeviceError {
    let state_was_checked = state.is_ok();
    let diagnostic_message = match &connect_result {
        Some(Ok(())) => DeviceErrorDiagnosticMessage::AdbDeviceStateAfterConnectAttempt,
        Some(Err(_)) => DeviceErrorDiagnosticMessage::AdbDeviceStateConnectFailed,
        None => DeviceErrorDiagnosticMessage::AdbDeviceStateConnectDisabled,
    };
    let state_text = match state {
        Ok(state) => format!("state={state:?}"),
        Err(err) => format!("get-state failed: {err}"),
    };
    let connect_attempt_text = match connect_result {
        Some(Ok(())) => "; one adb connect was attempted".to_string(),
        Some(Err(err)) => format!("; one adb connect failed: {err}"),
        None => String::new(),
    };
    let error = DeviceError::fatal(format!(
        "target device {serial} is not available in device state ({state_text}{connect_attempt_text})"
    ))
        .with_diagnostic(DeviceErrorCategory::Native, crate::codes::DeviceStage::AdbEnsureDeviceGetState.location())
        .with_diagnostic_message(diagnostic_message);
    if state_was_checked {
        error.input_parameter_failure()
    } else {
        error
    }
}

pub(crate) struct RawCommandOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// Diagnostic identity and spawn profile of a command-line program run through
/// `run_raw_with_timeout`. Labels are `'static` because resource close causes retain them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandProgram {
    pub(crate) name: &'static str,
    pub(crate) stdout_reader: &'static str,
    pub(crate) stderr_reader: &'static str,
    /// Additional Windows creation flags; device commands always start without a console window.
    pub(crate) windows_creation_flags: u32,
    /// Diagnostic stage attached to the bound-expiry error so a caller can tell an expired
    /// bound from a spawn or poll failure; `None` leaves that error untyped (the `adb` default).
    pub(crate) timeout_stage: Option<actingcommand_contract::outcome::Location>,
    /// Workflow #503 NOISE-B: the child's standard input is the null device, as
    /// `Command::output` gives it (the process listing, which waited through `output` before);
    /// `false` leaves it inherited (the `adb` default).
    pub(crate) null_stdin: bool,
}

pub(crate) const ADB_PROGRAM: CommandProgram = CommandProgram {
    name: "adb",
    stdout_reader: "adb_stdout",
    stderr_reader: "adb_stderr",
    windows_creation_flags: 0,
    timeout_stage: None,
    null_stdin: false,
};

pub fn run_text_with_timeout(
    adb_path: &str,
    args: &[&str],
    timeout: Duration,
) -> DeviceResult<CommandOutput> {
    run_text_command(adb_path, args, timeout, None)
}

/// Runs `program`, another one than adb (the emulator's manager), as an adb command is run and with
/// its errors, in `directory`. Its environment is this process's own, as it is.
pub(crate) fn run_text_in_directory_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
    directory: &std::path::Path,
) -> DeviceResult<CommandOutput> {
    run_text_command(program, args, timeout, Some(directory))
}

fn run_text_command(
    adb_path: &str,
    args: &[&str],
    timeout: Duration,
    directory: Option<&std::path::Path>,
) -> DeviceResult<CommandOutput> {
    run_text_command_until(adb_path, args, timeout, directory, None)
}

fn run_text_command_until(
    adb_path: &str,
    args: &[&str],
    timeout: Duration,
    directory: Option<&std::path::Path>,
    boundary: Option<(Instant, &dyn Fn() -> bool)>,
) -> DeviceResult<CommandOutput> {
    validate_adb_path(adb_path)?;
    let output = run_raw_with_boundary(ADB_PROGRAM, adb_path, args, timeout, directory, boundary)?;
    let stdout = decode_adb_text(output.stdout, "stdout", args);
    let stderr = decode_adb_text(output.stderr, "stderr", args);
    if output.status.success() {
        return Ok(CommandOutput {
            stdout: stdout.text,
            stderr: stderr.text,
            stdout_lossy_decode: stdout.lossy,
            stderr_lossy_decode: stderr.lossy,
        });
    }
    let evidence = recovery::command_evidence(
        &CommandOutput {
            stdout: stdout.text.clone(),
            stderr: stderr.text.clone(),
            stdout_lossy_decode: stdout.lossy,
            stderr_lossy_decode: stderr.lossy,
        },
        false,
        output.status.code(),
    );
    Err(DeviceError::fatal(format!(
        "adb {} failed with {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        args.join(" "),
        output.status,
        stdout = stdout.diagnostic_text(),
        stderr = stderr.diagnostic_text()
    ))
    .with_adb_command(evidence))
}

pub fn run_binary_with_timeout(
    adb_path: &str,
    args: &[&str],
    timeout: Duration,
) -> DeviceResult<BinaryOutput> {
    validate_adb_path(adb_path)?;
    let output = run_raw_with_timeout(ADB_PROGRAM, adb_path, args, timeout)?;
    let stderr = decode_adb_text(output.stderr, "stderr", args);
    if output.status.success() {
        return Ok(BinaryOutput {
            stdout: output.stdout,
            stderr: stderr.text,
            stderr_lossy_decode: stderr.lossy,
        });
    }
    Err(DeviceError::fatal(format!(
        "adb {} failed with {}\nstdout bytes: {}\nstderr:\n{stderr}",
        args.join(" "),
        output.status,
        output.stdout.len(),
        stderr = stderr.diagnostic_text()
    )))
}

fn validate_adb_path(adb_path: &str) -> DeviceResult<()> {
    if adb_path.trim().is_empty() {
        return Err(DeviceError::fatal(
            "ADB path is unresolved. Set ACTINGCOMMAND_ADB_PATH or ACTINGCOMMAND_NEMU_FOLDER, configure actinglab adb_path, or install adb on an absolute PATH entry for the non-MuMu baseline channel.",
        ));
    }
    Ok(())
}

pub(crate) fn run_raw_with_timeout(
    program: CommandProgram,
    program_path: &str,
    args: &[&str],
    timeout: Duration,
) -> DeviceResult<RawCommandOutput> {
    run_raw_with_timeout_in_directory(program, program_path, args, timeout, None)
}

fn run_raw_with_timeout_in_directory(
    program: CommandProgram,
    program_path: &str,
    args: &[&str],
    timeout: Duration,
    directory: Option<&std::path::Path>,
) -> DeviceResult<RawCommandOutput> {
    run_raw_with_boundary(program, program_path, args, timeout, directory, None)
}

/// Starts a non-interactive device helper with no program-specific creation flags.
pub(crate) fn spawn_child(command: &mut Command) -> std::io::Result<Child> {
    spawn_child_with_flags(command, 0)
}

/// Workflow #501 S4 fix round 1: starts `command` under this process's start lock
/// (`actingcommand_contract::process_start`), held for the start alone, so that the child never
/// inherits a pipe end the process-tree runner makes inheritable for its own program's start.
fn spawn_child_with_flags(command: &mut Command, _windows_flags: u32) -> std::io::Result<Child> {
    // Redirected pipes alone do not prevent a console window when the Runtime has no console.
    // CommandExt::creation_flags replaces the flags, so combine them once at the shared start.
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW | _windows_flags);
    let _start = actingcommand_contract::process_start::process_start_lock();
    command.spawn()
}

/// The start of the adb at `program_path` every adb child of this crate is made by. Since 0.12.195
/// its environment is
/// `actingcommand_contract::adb_child::adb_command`'s: the adb server's port and adb's switch that
/// keeps a server from ending on another client's request, and none of adb's other variables this
/// process inherited. Since 0.12.200 a process that runs from an A/B installation starts none
/// ([`refuse_ab_process`]).
pub(crate) fn installation_adb_command(program_path: &str) -> DeviceResult<Command> {
    refuse_ab_process()?;
    Ok(actingcommand_contract::adb_child::adb_command(
        program_path,
        crate::adb_server::adb_server_port(),
    ))
}

/// Refuses a process that runs from an A/B installation, before it starts an adb or a program run as
/// adb is.
fn refuse_ab_process() -> DeviceResult<()> {
    actingcommand_contract::refuse_ab_process()
        .map_err(|error| DeviceError::fatal(format!("{} before adb spawn", error.code())))
}

fn run_raw_with_boundary(
    program: CommandProgram,
    program_path: &str,
    args: &[&str],
    timeout: Duration,
    directory: Option<&std::path::Path>,
    boundary: Option<(Instant, &dyn Fn() -> bool)>,
) -> DeviceResult<RawCommandOutput> {
    let name = program.name;
    let expired =
        || boundary.is_some_and(|(deadline, stopped)| stopped() || Instant::now() >= deadline);
    if expired() {
        return Err(DeviceError::fatal(format!(
            "{name} command stopped or deadline expired before spawn"
        )));
    }
    // Since 0.12.195: a program given a folder of its own (`run_text_in_directory_with_timeout`) runs
    // as adb does and is none, so it is given nothing of adb's.
    let mut command = match (name == ADB_PROGRAM.name, directory) {
        (true, None) => installation_adb_command(program_path)?,
        (true, Some(_)) => {
            refuse_ab_process()?;
            Command::new(program_path)
        }
        (false, _) => Command::new(program_path),
    };
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if program.null_stdin {
        command.stdin(Stdio::null());
    }
    let mut child =
        spawn_child_with_flags(&mut command, program.windows_creation_flags).map_err(|err| {
            DeviceError::fatal(format!("failed to spawn {name} {}: {err}", args.join(" ")))
        })?;

    let acquired_count = 1 + u16::from(child.stdout.is_some()) + u16::from(child.stderr.is_some());
    let mut stdout_thread = None;
    let mut stderr_thread = None;
    let execution = (|| {
        let stdout = child.stdout.take().ok_or_else(|| {
            DeviceError::fatal(format!("failed to open {name} {} stdout", args.join(" ")))
        })?;
        stdout_thread = Some(spawn_pipe_reader(stdout, name)?);
        let stderr = child.stderr.take().ok_or_else(|| {
            DeviceError::fatal(format!("failed to open {name} {} stderr", args.join(" ")))
        })?;
        stderr_thread = Some(spawn_pipe_reader(stderr, name)?);
        let started = Instant::now();
        loop {
            if expired() {
                return Err(DeviceError::fatal(format!(
                    "{name} {} stopped or deadline expired while waiting",
                    args.join(" ")
                )));
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    if expired() {
                        return Err(DeviceError::fatal(format!(
                            "{name} {} completed after stop or deadline; status={status}",
                            args.join(" ")
                        )));
                    }
                    return Ok(status);
                }
                Ok(None) => {}
                Err(error) => {
                    return Err(DeviceError::fatal(format!(
                        "failed to poll {name} {} process: {error}",
                        args.join(" ")
                    )));
                }
            }
            if started.elapsed() >= timeout {
                let expired = DeviceError::fatal(format!(
                    "{name} {} timed out after {timeout:?}",
                    args.join(" ")
                ))
                .with_wait_expired(crate::DeviceWaitExpired::Command);
                return Err(match program.timeout_stage {
                    Some(stage) => {
                        expired.with_diagnostic(DeviceErrorCategory::BackendLaunch, stage)
                    }
                    None => expired,
                });
            }
            let mut wait = timeout.saturating_sub(started.elapsed());
            if let Some((deadline, _)) = boundary {
                // stopped() has no wake-up of its own: keep the 25 ms check period.
                wait = wait
                    .min(COMMAND_POLL_INTERVAL)
                    .min(deadline.saturating_duration_since(Instant::now()));
            }
            wait_for_child_exit(&child, wait).map_err(|error| {
                DeviceError::fatal(format!(
                    "failed to wait for {name} {} process: {error}",
                    args.join(" ")
                ))
            })?;
        }
    })();
    let (status, mut failure) = match execution {
        Ok(status) => (Some(status), None),
        Err(error) => (None, Some(error)),
    };
    let mut child_confirmed = status.is_some();
    if !child_confirmed {
        match stop_child(&mut child, Duration::from_millis(500), name) {
            Ok(_) => child_confirmed = true,
            Err(error) => {
                child_confirmed =
                    error.resource_quiescence() == Some(DeviceResourceQuiescence::Confirmed);
                failure = Some(
                    failure
                        .take()
                        .expect("command failure")
                        .merge_resource_cleanup(error),
                );
            }
        }
    }
    // The readers end once the child's pipes close, which its exit or the stop above brings.
    // Their wait starts here, after the stop: a stop that used its whole wait would otherwise
    // leave them none, and readers of a child already gone would be reported as still reading.
    let close_deadline = Instant::now() + Duration::from_millis(500);
    let stdout = join_pipe_reader(&mut stdout_thread, "stdout", close_deadline, program);
    let stderr = join_pipe_reader(&mut stderr_thread, "stderr", close_deadline, program);
    let readers_confirmed = stdout_thread.is_none() && stderr_thread.is_none();
    let mut output = [None, None];
    for (index, result) in [stdout, stderr].into_iter().enumerate() {
        match result {
            Ok(bytes) => output[index] = Some(bytes),
            Err(error) => {
                failure = Some(match failure.take() {
                    Some(primary) => primary.merge_resource_cleanup(error),
                    None => error,
                })
            }
        }
    }
    if !child_confirmed {
        std::mem::forget(child);
    }
    if let Some(reader) = stdout_thread {
        std::mem::forget(reader);
    }
    if let Some(reader) = stderr_thread {
        std::mem::forget(reader);
    }
    if let Some(error) = failure {
        return Err(error.with_resource_summary(
            if child_confirmed && readers_confirmed {
                DeviceResourceQuiescence::Confirmed
            } else {
                DeviceResourceQuiescence::Unconfirmed
            },
            acquired_count,
        ));
    }
    Ok(RawCommandOutput {
        status: status.expect("successful command status"),
        stdout: output[0].take().expect("successful stdout reader"),
        stderr: output[1].take().expect("successful stderr reader"),
    })
}

const COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Workflow #191 E2: blocks until the child exits or `wait` elapses; the caller's loop
/// re-reads the exit through `try_wait`. Workflow #479 F-3a: `acib`'s runner waits the same way.
#[cfg(windows)]
pub(crate) fn wait_for_child_exit(child: &Child, wait: Duration) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    // Round up so a sub-millisecond remainder waits instead of spinning; never INFINITE.
    let millis = u32::try_from(wait.as_nanos().div_ceil(1_000_000))
        .map_or(u32::MAX - 1, |millis| millis.min(u32::MAX - 1));
    // SAFETY: `child` owns the process handle for the whole call; waiting neither closes
    // nor transfers it.
    match unsafe { WaitForSingleObject(child.as_raw_handle(), millis) } {
        WAIT_OBJECT_0 | WAIT_TIMEOUT => Ok(()),
        other => Err(io::Error::other(format!(
            "WaitForSingleObject returned {other:#x}: {}",
            io::Error::last_os_error()
        ))),
    }
}

#[cfg(not(windows))]
pub(crate) fn wait_for_child_exit(_child: &Child, wait: Duration) -> io::Result<()> {
    // Non-Windows keeps the 25 ms polling.
    thread::sleep(wait.min(COMMAND_POLL_INTERVAL));
    Ok(())
}

/// Since 0.12.205: the CPU time, kernel and user, `child` used, for a child that ended: the host's
/// own sampling is too rare to see one that lives less than it. The system counts in its clock's
/// ticks (some 16 ms), so one short child's is rough and can be 0; over many it adds up. `None`
/// when the system does not say.
#[cfg(windows)]
pub(crate) fn child_cpu_time(child: &Child) -> Option<Duration> {
    use std::os::windows::io::AsRawHandle;
    process_cpu_time(child.as_raw_handle())
}

#[cfg(not(windows))]
pub(crate) fn child_cpu_time(_child: &Child) -> Option<Duration> {
    None
}

/// The CPU time, kernel and user, of the process `handle` (a live handle with at least limited
/// query access); `None` when it cannot be read.
#[cfg(windows)]
pub(crate) fn process_cpu_time(handle: windows_sys::Win32::Foundation::HANDLE) -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let none = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (none, none, none, none);
    // SAFETY: a live handle, and four writable FILETIMEs.
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let units =
        |time: FILETIME| u64::from(time.dwLowDateTime) | (u64::from(time.dwHighDateTime) << 32);
    // In units of 100 ns.
    units(kernel)
        .checked_add(units(user))?
        .checked_mul(100)
        .map(Duration::from_nanos)
}

/// Workflow #191 E2: a pipe reader thread and its completion signal, so the owner wakes
/// on completion instead of polling `is_finished`.
struct PipeReader {
    handle: JoinHandle<io::Result<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

/// Sends the completion signal when the reader thread ends, also while a panic unwinds.
/// The receiver is dropped only after the owner's join (the signal was sent before) or
/// never (it is leaked with a forgotten reader), so the send cannot fail: this is the one
/// ignored result of the executor and it hides no state.
struct ReaderDone(mpsc::Sender<()>);

impl Drop for ReaderDone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn spawn_pipe_reader(
    reader: impl Read + Send + 'static,
    name: &'static str,
) -> DeviceResult<PipeReader> {
    let (sender, done) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            // Declared first, dropped last: the pipe handle is closed before the signal.
            let _done = ReaderDone(sender);
            let mut reader = reader;
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            Ok(bytes)
        })
        .map(|handle| PipeReader { handle, done })
        .map_err(|error| DeviceError::fatal(format!("failed to start {name} pipe reader: {error}")))
}

fn join_pipe_reader(
    reader: &mut Option<PipeReader>,
    stream_name: &'static str,
    deadline: Instant,
    program: CommandProgram,
) -> DeviceResult<Vec<u8>> {
    let Some(pipe) = reader.as_ref() else {
        return Ok(Vec::new());
    };
    // The signal is sent just before the thread finishes, so the received signal, not
    // `is_finished`, is what proves the reader closed its pipe.
    let open = !pipe.handle.is_finished()
        && matches!(
            pipe.done
                .recv_timeout(deadline.saturating_duration_since(Instant::now())),
            Err(RecvTimeoutError::Timeout)
        );
    let name = program.name;
    let backend = if stream_name == "stdout" {
        program.stdout_reader
    } else {
        program.stderr_reader
    };
    if open {
        return Err(DeviceError::fatal(format!(
            "{name} {stream_name} reader remains open at close deadline"
        ))
        .with_resource_close_cause(
            DeviceResourceKind::PipeReader,
            DeviceResourceClosePhase::WorkerJoin,
            backend,
            None,
            None,
            DeviceResourceQuiescence::Unconfirmed,
            1,
        ));
    }
    reader
        .take()
        .expect("acquired reader")
        .handle
        .join()
        .map_err(|_| DeviceError::fatal(format!("{name} {stream_name} reader thread panicked")))
        .and_then(|result| {
            result.map_err(|error| {
                DeviceError::fatal(format!("failed to read {name} {stream_name}: {error}"))
            })
        })
        .map_err(|error| {
            error.with_resource_close_cause(
                DeviceResourceKind::PipeReader,
                DeviceResourceClosePhase::WorkerJoin,
                backend,
                None,
                None,
                DeviceResourceQuiescence::Confirmed,
                1,
            )
        })
}

pub(crate) struct DecodedAdbText {
    pub(crate) text: String,
    pub(crate) lossy: bool,
    stream_name: &'static str,
    command: String,
}

impl DecodedAdbText {
    pub(crate) fn diagnostic_text(&self) -> String {
        if self.lossy {
            format!(
                "[lossy_decode=true stream={} command={}] {}",
                self.stream_name, self.command, self.text
            )
        } else {
            self.text.clone()
        }
    }
}

pub(crate) fn decode_adb_text(
    bytes: Vec<u8>,
    stream_name: &'static str,
    args: &[&str],
) -> DecodedAdbText {
    match String::from_utf8(bytes) {
        Ok(text) => DecodedAdbText {
            text,
            lossy: false,
            stream_name,
            command: args.join(" "),
        },
        Err(err) => {
            let text = String::from_utf8_lossy(err.as_bytes()).to_string();
            DecodedAdbText {
                text,
                lossy: true,
                stream_name,
                command: args.join(" "),
            }
        }
    }
}

pub fn stop_child(
    child: &mut Child,
    timeout: Duration,
    backend: &'static str,
) -> DeviceResult<DeviceResourceCloseOutcome> {
    let mut errors = Vec::new();
    match child.try_wait() {
        Ok(Some(_)) => return Ok(DeviceResourceCloseOutcome::confirmed(1)),
        Ok(None) => {}
        Err(error) => errors.push(child_close_error(
            backend,
            DeviceResourceClosePhase::InitialPoll,
            error,
            DeviceResourceQuiescence::Unconfirmed,
        )),
    }
    if let Err(error) = child.kill() {
        errors.push(child_close_error(
            backend,
            DeviceResourceClosePhase::Kill,
            error,
            DeviceResourceQuiescence::Unconfirmed,
        ));
    }
    let started = Instant::now();
    while started.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(_)) if errors.is_empty() => {
                return Ok(DeviceResourceCloseOutcome::confirmed(1));
            }
            Ok(Some(_)) => {
                return Err(aggregate_child_close_errors(
                    errors,
                    DeviceResourceQuiescence::Confirmed,
                ));
            }
            Ok(None) => {}
            Err(error) => {
                let observation = child_close_error(
                    backend,
                    DeviceResourceClosePhase::ExitPoll,
                    error,
                    DeviceResourceQuiescence::Unconfirmed,
                );
                if let Some(current) = errors.iter_mut().find(|error| {
                    error
                        .resource_close_causes()
                        .first()
                        .is_some_and(|cause| cause.phase() == DeviceResourceClosePhase::ExitPoll)
                }) {
                    if let Err(capacity) = current.fold_resource_observation(observation) {
                        errors.push(capacity);
                        return Err(aggregate_child_close_errors(
                            errors,
                            DeviceResourceQuiescence::Unconfirmed,
                        ));
                    }
                } else {
                    errors.push(observation);
                }
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
    // The wait is over by a clock this thread may have slept past (a poll's sleep on a loaded
    // host runs long): the child is asked once more, so one that exited meanwhile is not
    // reported as still running, its close unconfirmed.
    if let Ok(Some(_)) = child.try_wait() {
        return if errors.is_empty() {
            Ok(DeviceResourceCloseOutcome::confirmed(1))
        } else {
            Err(aggregate_child_close_errors(
                errors,
                DeviceResourceQuiescence::Confirmed,
            ))
        };
    }
    errors.push(
        DeviceError::fatal(format!("{backend} child did not exit within {timeout:?}"))
            .with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Deadline,
                backend,
                None,
                None,
                DeviceResourceQuiescence::Unconfirmed,
                1,
            ),
    );
    Err(aggregate_child_close_errors(
        errors,
        DeviceResourceQuiescence::Unconfirmed,
    ))
}

fn child_close_error(
    backend: &'static str,
    phase: DeviceResourceClosePhase,
    error: std::io::Error,
    quiescence: DeviceResourceQuiescence,
) -> DeviceError {
    DeviceError::fatal(format!("{backend} child close {phase:?} failed: {error}"))
        .with_resource_close_cause(
            DeviceResourceKind::ExternalChild,
            phase,
            backend,
            None,
            None,
            quiescence,
            1,
        )
}

fn aggregate_child_close_errors(
    mut errors: Vec<DeviceError>,
    quiescence: DeviceResourceQuiescence,
) -> DeviceError {
    let primary = errors.remove(0);
    errors
        .into_iter()
        .fold(primary, |primary, cleanup| {
            primary.merge_resource_cleanup(cleanup.with_resource_quiescence(quiescence, 1))
        })
        .with_resource_summary(quiescence, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ENV_LOCK;
    use std::fs;
    use std::path::Path;

    // Workflow #501 S4 fix round 1 (the review's fifth finding): the command executor every adb
    // command and the vendor's command line go through starts its child under the process's one
    // start lock: while another thread holds the lock, no start of it runs; once the lock is let
    // go, it does. The program named is a path in the system's temporary folder where nothing is,
    // so the start fails and nothing runs.
    #[test]
    fn s4_fix1_the_executor_starts_its_child_under_the_start_lock() {
        const NEUTRAL: CommandProgram = CommandProgram {
            name: "neutral",
            stdout_reader: "neutral_stdout",
            stderr_reader: "neutral_stderr",
            windows_creation_flags: 0,
            timeout_stage: None,
            null_stdin: true,
        };
        let absent = std::env::temp_dir()
            .join("actingcommand-s4-start-lock")
            .join("absent-program.exe")
            .to_string_lossy()
            .into_owned();
        let held = actingcommand_contract::process_start::process_start_lock();
        let (done, finished) = std::sync::mpsc::channel();
        let starter = std::thread::spawn(move || {
            let started = run_raw_with_timeout(NEUTRAL, &absent, &[], Duration::from_secs(5));
            done.send(started.is_err())
                .expect("the test waits for the start");
        });
        // Whatever the other thread has done so far, its start has not run.
        assert!(
            finished.try_recv().is_err(),
            "a start while the lock is held"
        );
        drop(held);
        assert!(
            finished
                .recv()
                .expect("the start runs once the lock is free"),
            "nothing is there to start"
        );
        starter.join().expect("the starting thread ends");
    }

    // Since 0.12.195: the emulator's manager is run as an adb command is and is given nothing of
    // adb's; the same program run as adb is given its switch. The program is the system's command
    // interpreter, which prints a variable it does not have by its name.
    #[cfg(windows)]
    #[test]
    fn a_program_that_is_no_adb_is_given_nothing_of_adbs() {
        let program = PathBuf::from(std::env::var_os("SystemRoot").expect("the system's folder"))
            .join("System32")
            .join("cmd.exe")
            .to_string_lossy()
            .into_owned();
        let print = ["/d", "/c", "echo [%ADB_REJECT_KILL_SERVER%]"];
        let bound = Duration::from_secs(30);
        let manager =
            run_text_in_directory_with_timeout(&program, &print, bound, &std::env::temp_dir())
                .expect("the program ends");
        assert_eq!(manager.stdout.trim(), "[%ADB_REJECT_KILL_SERVER%]");
        let adb = run_text_with_timeout(&program, &print, bound).expect("the program ends");
        assert_eq!(adb.stdout.trim(), "[1]");
    }

    // Defect regression D14: PR298 review 5120590779, Workflow #257 C1B9 v16.
    #[test]
    fn c1b9_d14_child_occurrence_folding() {
        let mut first = child_close_error(
            "adb",
            DeviceResourceClosePhase::ExitPoll,
            io::Error::other("first"),
            DeviceResourceQuiescence::Unconfirmed,
        );
        for detail in ["middle", "last"] {
            first
                .fold_resource_observation(child_close_error(
                    "adb",
                    DeviceResourceClosePhase::ExitPoll,
                    io::Error::other(detail),
                    DeviceResourceQuiescence::Unconfirmed,
                ))
                .expect("bounded observation");
        }
        let merged = first.clone().merge_resource_cleanup(first);
        assert_eq!(merged.resource_close_causes().len(), 1);
        let cause = &merged.resource_close_causes()[0];
        assert!(cause.detail().ends_with("first"));
        assert!(cause.last_detail().expect("last detail").ends_with("last"));
        assert_eq!(cause.observation_count(), 3);
        assert_eq!(cause.dropped_count(), 1);
    }

    #[test]
    fn mumu_adb_candidates_prefer_nx_main_before_device_shells() {
        let folder = PathBuf::from(r"D:\BST\MuMuPlayer");
        let candidates = mumu_adb_candidates(&folder).expect("MuMu ADB candidates");

        assert_eq!(
            candidates.first().unwrap(),
            &folder.join("nx_main").join("adb.exe")
        );
    }

    #[test]
    fn empty_adb_config_does_not_fall_back_to_path_adb() {
        let config = AdbConfig {
            adb_path: String::new(),
            command_timeout: Duration::from_millis(1),
        };
        let adb = Adb::new(config);
        let err = adb.run(&["version"]).expect_err("empty adb must fail");

        assert!(err.to_string().contains("non-MuMu baseline channel"));
    }

    #[test]
    fn default_adb_config_is_inert_until_fallible_resolution() {
        let config = AdbConfig::default();

        assert!(config.adb_path.is_empty());
        assert_eq!(config.command_timeout, Duration::from_secs(12));
    }

    #[test]
    fn device_state_error_carries_bounded_native_stage() {
        let error = device_state_error(
            "private-device",
            Err(DeviceError::fatal("raw device state failure")),
            Some(Err(DeviceError::fatal("raw connect failure"))),
        );

        let debug = format!("{error:?}");
        assert_eq!(
            debug,
            format!(
                "DeviceError {{ severity: Fatal, message: {:?}, diagnostic: Some(DeviceErrorDiagnostic {{ category: Native, stage: adb_ensure_device_get_state }}), context: None }}",
                error.message()
            )
        );
        assert!(!debug.contains("diagnostic_message"));
        assert!(!debug.contains("AdbDeviceStateConnectFailed"));
        assert!(error.message().contains("private-device"));
        assert!(error.message().contains("raw device state failure"));
        assert!(error.message().contains("raw connect failure"));
        let diagnostic_message = error
            .diagnostic_message()
            .expect("bounded diagnostic message");
        assert_eq!(
            diagnostic_message,
            "adb device state and one connect attempt failed"
        );
        assert!(diagnostic_message.len() <= 1_024);
        assert!(!diagnostic_message.contains("private-device"));
        assert!(!diagnostic_message.contains("raw device state failure"));
        assert!(!diagnostic_message.contains("raw connect failure"));
        let diagnostic = error.diagnostic().expect("device state diagnostic");
        assert_eq!(diagnostic.category(), DeviceErrorCategory::Native);
        assert_eq!(diagnostic.stage().as_str(), "adb_ensure_device_get_state");

        // Workflow #284 ADB-TARGET-RECOVERY-v1, B13 preserved native first red.
        // Reuse the owner's command seam; no external process or device is used.
        for mode in 0..12 {
            let serial = "127.0.0.1:5555";
            let mut calls = Vec::new();
            let mut states = 0;
            let mut connects = 0;
            let result =
                recovery::ensure_input_device_with_commands(
                    serial,
                    Duration::from_secs(12),
                    |args, remaining| {
                        assert!(remaining > Duration::ZERO && remaining <= Duration::from_secs(12));
                        calls.push(
                            args.iter()
                                .map(|value| (*value).to_owned())
                                .collect::<Vec<_>>(),
                        );
                        let output = |stdout: &str, stderr: &str| CommandOutput {
                            stdout: stdout.to_owned(),
                            stderr: stderr.to_owned(),
                            stdout_lossy_decode: false,
                            stderr_lossy_decode: false,
                        };
                        if args == ["connect", serial] {
                            connects += 1;
                            if (mode == 8 && connects == 2) || mode == 9 {
                                return Err(DeviceError::fatal("preserved connect failure"));
                            }
                            return Ok(output("already connected to configured endpoint", ""));
                        }
                        if args == ["disconnect", serial] {
                            if mode == 7 {
                                return Err(DeviceError::fatal("preserved disconnect failure"));
                            }
                            return Ok(output("disconnected configured endpoint", ""));
                        }
                        assert_eq!(args, ["-s", serial, "get-state"]);
                        states += 1;
                        if mode == 0
                            || (mode == 1 && states == 2)
                            || (mode == 2 && states == 3)
                            || (mode == 3 && states == 4)
                            || (mode == 10 && states == 3)
                        {
                            return Ok(output("device\r\n", ""));
                        }
                        if mode == 6 || (mode == 10 && states == 1) {
                            return Err(DeviceError::fatal("unknown command failure"));
                        }
                        let stderr = if mode == 5 || (mode == 11 && states == 1) {
                            "error: device unauthorized.\nSee device authorization"
                        } else {
                            "error: device offline\r\n"
                        };
                        let response = output("", stderr);
                        Err(DeviceError::fatal(stderr).with_adb_command(
                            recovery::command_evidence(&response, false, Some(1)),
                        ))
                    },
                );
            let disconnects = calls
                .iter()
                .filter(|args| args.first().is_some_and(|arg| arg == "disconnect"))
                .count();
            assert_eq!(disconnects, usize::from(matches!(mode, 2..=4 | 7 | 8 | 10)));
            assert!(calls.len() <= MAX_ADB_RECOVERY_STEPS);
            assert_eq!(result.is_ok(), mode <= 3 || mode == 10);
            if mode == 0 {
                assert_eq!(calls.len(), 1);
                assert!(result.unwrap().recovery.is_none());
                continue;
            }
            let report = match result {
                Ok(ready) => {
                    assert_eq!(ready.state, "device");
                    ready
                        .recovery
                        .expect("successful recovery must carry a warning")
                }
                Err(error) => {
                    assert!(error.message().contains(if mode == 5 {
                        "unauthorized"
                    } else if mode == 6 {
                        "unknown command failure"
                    } else {
                        "offline"
                    }));
                    error
                        .adb_recovery()
                        .expect("failed recovery context")
                        .clone()
                }
            };
            assert_eq!(report.endpoint.text, serial);
            assert_eq!(report.steps.len(), calls.len());
            assert_eq!(report.recovered, mode <= 3 || mode == 10);
            assert!(!report.initial_error.text.is_empty());
            assert_eq!(report.dropped_count, 0);
            if mode != 9 {
                assert!(
                    report.steps[1]
                        .command
                        .as_ref()
                        .unwrap()
                        .stdout
                        .text
                        .contains("already connected")
                );
            }
            if mode == 4 {
                assert_eq!(report.final_state, AdbTransportState::Offline);
                assert_eq!(states, 4);
            }
            if mode == 7 || mode == 8 {
                assert_eq!(states, 2);
            }
        }
        for serial in [
            "emulator-5554",
            "usb-device",
            "",
            ":5555",
            "host:0",
            "-host:5555",
            "host:+5555",
            "host:65536",
        ] {
            assert!(!recovery::is_tcp_endpoint(serial));
        }
        assert!(recovery::is_tcp_endpoint("127.0.0.1:5555"));
        assert!(recovery::is_tcp_endpoint("[::1]:5555"));
        let inert = Adb::new(AdbConfig::default());
        for (serial, connect) in [("127.0.0.1:5555", false), ("usb-device", true)] {
            let error = inert
                .ensure_input_device(serial, connect)
                .err()
                .expect("inert config");
            assert!(
                error.adb_recovery().is_none(),
                "generic connect does not enable target recovery"
            );
        }
        let expired = recovery::ensure_input_device_with_commands(
            "127.0.0.1:5555",
            Duration::ZERO,
            |_, _| panic!("expired deadline cannot execute a command"),
        );
        assert!(expired.is_err());
    }

    #[test]
    fn adb_text_decode_is_lossy_with_diagnostic_flag() {
        let decoded = decode_adb_text(vec![b'o', b'k', 0xff], "stdout", &["shell", "echo"]);

        assert!(decoded.lossy);
        assert!(decoded.text.contains("ok"));
        assert!(decoded.diagnostic_text().contains("lossy_decode=true"));
    }

    #[test]
    fn adb_path_source_labels_are_stable() {
        assert_eq!(
            AdbPathSource::Environment.as_str(),
            "env:ACTINGCOMMAND_ADB_PATH"
        );
        assert_eq!(
            AdbPathSource::MumuFolderEnvironment.as_str(),
            "env:ACTINGCOMMAND_NEMU_FOLDER"
        );
        assert_eq!(
            AdbPathSource::MumuRunningProcess.as_str(),
            "mumu_running_process"
        );
        assert_eq!(
            AdbPathSource::MumuRegistryUninstall.as_str(),
            "mumu_registry_uninstall"
        );
        assert_eq!(
            AdbPathSource::MumuVendorEnumeration.as_str(),
            "mumu_vendor_enumeration"
        );
        assert_eq!(AdbPathSource::UserConfig.as_str(), "user_config");
        assert_eq!(AdbPathSource::PathBaseline.as_str(), "path_adb_baseline");
    }

    #[test]
    fn join_pipe_reader_returns_fatal_error_when_reader_panics() {
        let (sender, done) = mpsc::channel();
        let handle = thread::spawn(|| -> io::Result<Vec<u8>> {
            let _done = ReaderDone(sender);
            panic!("injected reader panic");
        });

        // The deadline only bounds the wait: the receive returns as soon as the panicking
        // reader drops its signal, so a loaded runner's slow unwind cannot read as an open pipe.
        let err = join_pipe_reader(
            &mut Some(PipeReader { handle, done }),
            "stdout",
            Instant::now() + Duration::from_secs(30),
            ADB_PROGRAM,
        )
        .expect_err("reader panic must be fatal");

        assert_eq!(err.severity(), crate::DeviceErrorSeverity::Fatal);
        assert!(err.message().contains("stdout reader thread panicked"));
    }

    #[test]
    fn resolved_mumu_adb_preserves_discovery_source() {
        let temp = std::env::temp_dir().join(format!(
            "actingcommand-mumu-adb-source-{}",
            std::process::id()
        ));
        let adb = temp.join("nx_main/adb.exe");
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(adb.parent().expect("ADB parent")).expect("ADB parent");
        fs::write(&adb, b"fixture").expect("ADB fixture");
        let installation = MumuInstallation {
            root: temp.clone(),
            source: MumuInstallSource::RunningProcess,
        };

        let resolved =
            resolve_adb_path_after_discovery(Some(installation), None).expect("resolved MuMu ADB");

        assert_eq!(resolved.source, AdbPathSource::MumuRunningProcess);
        assert_eq!(
            Path::new(&resolved.path),
            fs::canonicalize(&adb).expect("canonical ADB")
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn resolve_adb_path_uses_path_baseline_with_warning_when_mumu_and_config_are_absent() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = std::env::temp_dir().join(format!(
            "actingcommand-path-adb-test-{}",
            std::process::id()
        ));
        fs::create_dir_all(&temp).unwrap();
        let adb_name = if cfg!(windows) { "adb.exe" } else { "adb" };
        let adb = temp.join(adb_name);
        fs::write(&adb, b"test adb").unwrap();
        // Workflow #318 cfg3: the ADB / MuMu folder fallbacks are injected values now, so
        // only the discovery sources (`PATH`, `ProgramFiles*`) are staged in the environment.
        let original_path = std::env::var_os("PATH");
        let original_program_files = std::env::var_os("ProgramFiles");
        let original_program_files_x86 = std::env::var_os("ProgramFiles(x86)");
        let program_files = temp.join("program-files");
        let program_files_x86 = temp.join("program-files-x86");
        fs::create_dir_all(&program_files).unwrap();
        fs::create_dir_all(&program_files_x86).unwrap();
        let outcome = std::panic::catch_unwind(|| {
            unsafe {
                std::env::set_var("PATH", &temp);
                std::env::set_var("ProgramFiles", &program_files);
                std::env::set_var("ProgramFiles(x86)", &program_files_x86);
            }

            resolve_adb_path_after_discovery(None, path_adb_candidate()).expect("PATH adb baseline")
        });

        unsafe {
            match original_path {
                Some(value) => std::env::set_var("PATH", value),
                None => std::env::remove_var("PATH"),
            }
            match original_program_files {
                Some(value) => std::env::set_var("ProgramFiles", value),
                None => std::env::remove_var("ProgramFiles"),
            }
            match original_program_files_x86 {
                Some(value) => std::env::set_var("ProgramFiles(x86)", value),
                None => std::env::remove_var("ProgramFiles(x86)"),
            }
        }
        let _ = fs::remove_file(&adb);
        let _ = fs::remove_dir(&temp);
        let resolved = outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));

        assert_eq!(resolved.source, AdbPathSource::PathBaseline);
        assert_eq!(Path::new(&resolved.path), adb.as_path());
        assert!(
            resolved
                .warning
                .as_deref()
                .is_some_and(|warning| warning.contains("non-MuMu baseline"))
        );
    }

    #[test]
    fn public_adb_resolution_bounds_optional_discovery_fallback() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = std::env::temp_dir().join(format!(
            "actingcommand-public-adb-fallback-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).expect("temporary PATH directory");
        let adb = temp.join(if cfg!(windows) { "adb.exe" } else { "adb" });
        fs::write(&adb, b"test adb").expect("PATH adb fixture");
        let missing_mumu = temp.join("missing-mumu-root");
        let original_path = std::env::var_os("PATH");
        let outcome = std::panic::catch_unwind(|| {
            let discovery_error = DeviceError::fatal(
                "failed to enumerate Windows processes: injected process discovery failure",
            );
            // Workflow #318 cfg3: no fallback is injected; `PATH` stays an environment source.
            let no_overrides = EnvOverrides::default();
            unsafe {
                std::env::set_var("PATH", &temp);
            }
            TEST_MUMU_DISCOVERY_ERROR.with(|slot| {
                *slot.borrow_mut() = Some(discovery_error.clone());
            });
            let fallback =
                resolve_adb_path(None, &no_overrides).expect("PATH fallback through public entry");

            unsafe {
                std::env::set_var("PATH", "");
            }
            let no_path_error =
                resolve_adb_path(None, &no_overrides).expect_err("missing PATH must stay fatal");

            unsafe {
                std::env::set_var("PATH", &temp);
            }
            let injected_root = EnvOverrides {
                nemu_folder: Some(missing_mumu.clone()),
                ..EnvOverrides::default()
            };
            let explicit_error = resolve_adb_path(None, &injected_root)
                .expect_err("explicit MuMu root must be strict");
            (fallback, no_path_error, explicit_error, discovery_error)
        });

        TEST_MUMU_DISCOVERY_ERROR.with(|slot| {
            *slot.borrow_mut() = None;
        });
        unsafe {
            match original_path {
                Some(value) => std::env::set_var("PATH", value),
                None => std::env::remove_var("PATH"),
            }
        }
        let _ = fs::remove_dir_all(&temp);
        let (fallback, no_path_error, explicit_error, discovery_error) =
            outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));

        assert_eq!(fallback.source, AdbPathSource::PathBaseline);
        assert_eq!(Path::new(&fallback.path), adb.as_path());
        let warning = fallback.warning.expect("degraded-state warning");
        assert!(warning.contains("context=automatic_mumu_discovery"));
        assert!(warning.contains(&format!("original_error={discovery_error}")));
        assert!(warning.contains("fallback=path_adb_baseline"));
        assert!(warning.contains("fallback_attempts=1"));
        assert_eq!(no_path_error, discovery_error);
        assert!(explicit_error.message().contains("source=explicit_folder"));
        assert!(
            explicit_error
                .message()
                .contains(&missing_mumu.display().to_string())
        );
    }

    #[test]
    fn path_adb_candidate_ignores_empty_relative_and_windows_extensionless_entries() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = std::env::temp_dir().join(format!(
            "actingcommand-path-hygiene-test-{}",
            std::process::id()
        ));
        fs::create_dir_all(&temp).unwrap();
        let adb = temp.join("adb");
        fs::write(&adb, b"test adb").unwrap();
        let original_path = std::env::var_os("PATH");
        let path = std::env::join_paths([PathBuf::new(), temp.clone(), PathBuf::from("relative")])
            .expect("test PATH should join");
        let outcome = std::panic::catch_unwind(|| {
            unsafe {
                std::env::set_var("PATH", path);
            }

            path_adb_candidate()
        });

        unsafe {
            match original_path {
                Some(value) => std::env::set_var("PATH", value),
                None => std::env::remove_var("PATH"),
            }
        }
        let _ = fs::remove_file(&adb);
        let _ = fs::remove_dir(&temp);
        let candidate = outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));

        if cfg!(windows) {
            assert!(candidate.is_none());
        } else {
            assert_eq!(candidate.as_deref(), Some(adb.as_path()));
        }
    }
}
