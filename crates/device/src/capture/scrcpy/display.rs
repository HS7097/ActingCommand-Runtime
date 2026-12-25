// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6,
//! items 4 and 6, and of 12-25 on the S6 review; `contracts/live-view.md`, "The managed stream"):
//! the scrcpy stream opened for the live views alone. The start, the reader thread, the decoder,
//! the slot, the handle and the close of the socket and the server are [`ScrcpyBackend`]'s own;
//! what differs is what the server is asked ([`display_config`]):
//! - the caller's bit rate and frame rate;
//! - no control channel: a still screen needs no video reset, since a view shows its last picture;
//! - a file of its own on the device: the server deletes the file it was started from, so with one
//!   path for both, a stream opened here could delete the file a capture's open just pushed.
//!
//! **An open can be given up.** Each of its steps asks first whether it was, and an adb command or
//! a wait under way ends then; a capture's open waits as it always did.
//!
//! **The forward is known by its socket.** A stream's socket has a name no other stream has. Its
//! forward is looked up in adb's list by that name and removed at the port the list gives it, at
//! the first close as at every later one, and also when the command that asked for it failed or
//! did not say its port. It counts as gone once adb lists none. A device that went away takes its
//! forwards with it, and adb may have given the port to another stream's since: the port alone
//! never decides a removal.
//!
//! **What a close could not confirm** stays with the owner: a server process that was not seen to
//! end, and a forward not seen gone. [`DisplayStream::close`] tries both again. An adb command of
//! an open that did not end is counted once and can be tried no more.

use super::super::display_stream::{
    DisplayStream, DisplayStreamFault, DisplayStreamOpenFailure, DisplayStreamSettings,
    OpenedDisplayStream,
};
use super::*;

/// Where the server of a stream of the live views is pushed; never the capture's path.
const DISPLAY_REMOTE_PATH: &str = "/data/local/tmp/actingcommand-scrcpy-display.jar";

/// The configuration of a stream of the live views: `settings`, no control channel and its own
/// path, else as a capture's stream (not scaled, no device setting changed, the server's file
/// deleted by the server itself).
pub(super) fn display_config(settings: &DisplayStreamSettings) -> ScrcpyConfig {
    ScrcpyConfig {
        remote_path: DISPLAY_REMOTE_PATH.to_owned(),
        video_bit_rate: settings.video_bit_rate,
        max_fps: Some(settings.max_fps),
        control: false,
        ..ScrcpyConfig::default()
    }
}

/// Opens a stream of `target` for the live views, given up at once when `stopped` answers true. It
/// blocks as a capture's open does (each adb command within the configuration's bound, the
/// server's start and first frame within `ScrcpyConfig::start_timeout`), so it is called where no
/// request and no session waits for it.
pub fn open_scrcpy_display_stream(
    adb_config: AdbConfig,
    target: DeviceTarget,
    settings: &DisplayStreamSettings,
    stopped: &dyn Fn() -> bool,
) -> Result<OpenedDisplayStream, DisplayStreamOpenFailure> {
    let owner = ScrcpyDisplayStream::open(adb_config, target, display_config(settings), stopped)?;
    match owner.backend.live_stream() {
        Some(stream) => Ok(OpenedDisplayStream {
            stream,
            owner: Box::new(owner),
        }),
        // An open backend always hands its stream; one that does not is closed again.
        None => {
            let error = coded_error(
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorSeverity::Transient,
                "the open stream handed no handle",
            )
            .with_diagnostic(
                DeviceErrorCategory::Native,
                crate::codes::DeviceStage::CaptureScrcpyStreamState.location(),
            );
            Err(owner.refused(&error, stopped))
        }
    }
}

/// The steps of an open for the views before its forward: the device answers, its display's size
/// is read and the server is pushed. The display's natural size; an error names its step.
fn prepare(
    adb_config: &AdbConfig,
    target: &DeviceTarget,
    config: &ScrcpyConfig,
    stopped: &dyn Fn() -> bool,
) -> DeviceResult<(u32, u32)> {
    config.validate()?;
    let server = checked_server(EMBEDDED_SERVER)?;
    let adb = Adb::new(adb_config.clone());
    let serial = target.adb_arg();
    let within = |commands: u32| Instant::now() + adb_config.command_timeout * commands;
    // At most a state read, one connect and a second state read.
    adb.ensure_device_until(&serial, target.connect, within(3), stopped)
        .map_err(|error| {
            adb_step_failure(
                error,
                crate::codes::DeviceStage::AdbEnsureDeviceGetState.location(),
            )
        })?;
    let sizing = crate::codes::DeviceStage::CaptureScrcpyCrop.location();
    let natural = adb
        .run_unless(
            &["-s", serial.as_str(), "shell", "wm", "size"],
            within(1),
            stopped,
        )
        .and_then(|output| parse_wm_size(output.stdout.trim()))
        .map_err(|error| adb_step_failure(error, sizing))?;
    let crop = aligned_crop(natural.width, natural.height, config.size_alignment);
    if crop.is_some_and(|crop| crop.width == 0 || crop.height == 0) {
        return Err(start_failure(
            sizing,
            "the display is smaller than the size alignment",
        ));
    }
    push_server(server, &|local| {
        let remote = config.remote_path.as_str();
        adb.run_unless(
            &["-s", serial.as_str(), "push", local, remote],
            within(1),
            stopped,
        )
    })?;
    Ok((natural.width, natural.height))
}

/// An adb step of an open for the views failed before the server was pushed: the stream did not
/// start, at the step the error names itself, else at `step`; its resource summary is kept.
pub(super) fn adb_step_failure(error: DeviceError, step: Location) -> DeviceError {
    let step = error
        .diagnostic()
        .map_or(step, |diagnostic| diagnostic.stage());
    start_failure_from(error, step)
}

/// The failure of an open that met `error`, `left` what its close could not confirm. An error that
/// says a command of the open itself was not seen to end counts one resource when nothing else
/// does, though no owner can try that one again.
pub(super) fn open_failure(
    error: &DeviceError,
    left: Option<ScrcpyDisplayStream>,
) -> DisplayStreamOpenFailure {
    let not_ended = error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed);
    let remaining = left
        .as_ref()
        .map_or(0, |left| left.backend.unconfirmed())
        .max(u16::from(not_ended));
    DisplayStreamOpenFailure {
        fault: fault_of(error),
        remaining,
        left: left.map(|left| Box::new(left) as Box<dyn DisplayStream>),
    }
}

/// The code `error` carries and the step it names. One that carries none is an adb command's own:
/// the stream did not start.
pub(super) fn fault_of(error: &DeviceError) -> DisplayStreamFault {
    DisplayStreamFault {
        code: error
            .stream_capture_code()
            .unwrap_or(StreamCaptureCode::ScrcpyServerStartFailed),
        step: error.diagnostic().map(|diagnostic| diagnostic.stage()),
    }
}

/// The local ends of the forwards to `socket` in `list` (`adb forward --list`: a device, a local
/// and a remote end a line).
pub(super) fn forwards_to<'a>(list: &'a str, socket: &'a str) -> impl Iterator<Item = &'a str> {
    list.lines().filter_map(move |line| {
        let mut ends = line.split_whitespace().skip(1);
        let local = ends.next()?;
        (ends.next() == Some(socket)).then_some(local)
    })
}

/// Runs one adb command.
pub(super) type AdbRun<'a> = dyn FnMut(&[&str]) -> DeviceResult<CommandOutput> + 'a;

/// Whether no forward of the device `serial` to `socket` is left: adb lists none, or removes now
/// each it lists. A list that fails tells nothing.
pub(super) fn forwards_gone(serial: &str, socket: &str, run: &mut AdbRun<'_>) -> bool {
    let Ok(listed) = run(&["forward", "--list"]) else {
        return false;
    };
    let mut gone = true;
    for local in forwards_to(&listed.stdout, socket) {
        gone &= run(&["-s", serial, "forward", "--remove", local]).is_ok();
    }
    gone
}

impl ScrcpyBackend {
    /// The name of this stream's own socket on the device, as adb takes and lists it.
    fn socket_name(&self) -> String {
        format!("{SOCKET_NAME_PREFIX}{:08x}", self.scid)
    }

    /// How many resources of a stream of the views no close confirmed yet: a server process not
    /// seen to end, and a forward not seen gone. Read after a close.
    pub(super) fn unconfirmed(&self) -> u16 {
        u16::from(self.child.is_some()) + u16::from(self.views_forward)
    }

    /// Closes a stream of the views, or tries again what its earlier close could not confirm; how
    /// many of its resources are not confirmed closed. The forward's list and its removal take
    /// together no longer than one adb command may, and are left for later once `stopped` answers
    /// true.
    fn close_for_views(&mut self, stopped: &dyn Fn() -> bool) -> u16 {
        if self.close_result.is_none() {
            // Its own error names what failed; what is left of the stream is what counts here.
            let _ = self.close_once(DeviceCloseAuthority::LocalOnly);
        } else if let Some(child) = self.child.as_mut() {
            let ended = match stop_child(child, SERVER_STOP_TIMEOUT, "scrcpy") {
                Ok(_) => true,
                Err(error) => {
                    error.resource_quiescence() == Some(DeviceResourceQuiescence::Confirmed)
                }
            };
            if ended {
                self.child = None;
            }
        }
        if self.views_forward {
            let adb = Adb::new(self.adb_config.clone());
            let deadline = Instant::now() + self.adb_config.command_timeout;
            self.views_forward =
                !forwards_gone(&self.target.adb_arg(), &self.socket_name(), &mut |args| {
                    adb.run_unless(args, deadline, stopped)
                });
        }
        self.unconfirmed()
    }
}

/// The owner of a scrcpy stream opened for the live views.
pub(super) struct ScrcpyDisplayStream {
    pub(super) backend: ScrcpyBackend,
}

impl ScrcpyDisplayStream {
    /// The open for the views (the module's description); a failure hands back what its close
    /// could not confirm.
    fn open(
        adb_config: AdbConfig,
        target: DeviceTarget,
        config: ScrcpyConfig,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Self, DisplayStreamOpenFailure> {
        let natural = prepare(&adb_config, &target, &config, stopped)
            .map_err(|error| open_failure(&error, None))?;
        let crop = aligned_crop(natural.0, natural.1, config.size_alignment);
        let mut owner = Self {
            backend: ScrcpyBackend {
                adb_config,
                config,
                target,
                crop,
                scid: next_scid(),
                forward_port: None,
                // From the next command on adb may hold a forward to this stream's socket, whether
                // or not the command says so.
                views_forward: true,
                child: None,
                stream: None,
                control: None,
                live: None,
                close_result: None,
            },
        };
        match owner.forward_and_start(natural, stopped) {
            Ok(()) => Ok(owner),
            Err(error) => Err(owner.refused(&error, stopped)),
        }
    }

    /// Asks adb for the forward to this stream's socket and starts the server behind it.
    pub(super) fn forward_and_start(
        &mut self,
        natural: (u32, u32),
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        let backend = &mut self.backend;
        let adb = Adb::new(backend.adb_config.clone());
        let (serial, socket) = (backend.target.adb_arg(), backend.socket_name());
        let forwarded = adb
            .run_unless(
                &["-s", serial.as_str(), "forward", "tcp:0", socket.as_str()],
                Instant::now() + backend.adb_config.command_timeout,
                stopped,
            )
            .map_err(|error| {
                start_failure_from(
                    error,
                    crate::codes::DeviceStage::CaptureScrcpyForward.location(),
                )
            })?;
        let port = parse_forward_port(&forwarded.stdout)?;
        backend.start(&adb, port, natural, Some(stopped))
    }

    /// The failure of an open that met `error` once a forward was asked for: closed again, what
    /// the close could not confirm handed back.
    pub(super) fn refused(
        mut self,
        error: &DeviceError,
        stopped: &dyn Fn() -> bool,
    ) -> DisplayStreamOpenFailure {
        let left = self.backend.close_for_views(stopped) > 0;
        open_failure(error, left.then_some(self))
    }
}

impl DisplayStream for ScrcpyDisplayStream {
    fn fault(&mut self) -> Option<DisplayStreamFault> {
        let stream = self.backend.stream.as_ref()?;
        let failure = match stream.slot.ended() {
            Ok(Some(end)) => FreshWaitFailure::Ended(end),
            // A reader that is gone without having said so stopped reading (it panicked).
            Ok(None) if stream.reader.is_finished() => {
                FreshWaitFailure::Ended(StreamEnd::SocketClosed)
            }
            Ok(None) => return None,
            Err(poisoned) => poisoned,
        };
        Some(fault_of(&self.backend.fresh_failure(failure)))
    }

    fn close(&mut self) -> u16 {
        self.backend.close_for_views(&|| false)
    }
}

impl Drop for ScrcpyDisplayStream {
    /// An owner dropped without a close closes here, and what it cannot confirm is left: the
    /// backend's own drop panics on a first close that fails, which a stream of the views must not.
    fn drop(&mut self) {
        if self.backend.close_result.is_none() {
            let _ = self.backend.close_for_views(&|| false);
        }
    }
}
