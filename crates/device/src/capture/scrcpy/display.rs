// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6,
//! items 4 and 6; `contracts/live-view.md`, "The managed stream"): the scrcpy stream opened for the
//! live views alone. The push, the forward, the start, the reader thread, the decoder, the slot,
//! the handle and the close are [`ScrcpyBackend`]'s own; what differs is what the server is asked
//! ([`display_config`]):
//! - the caller's bit rate and frame rate;
//! - no control channel: a still screen needs no video reset, since a view shows its last picture;
//! - a file of its own on the device: the server deletes the file it was started from, so with one
//!   path for both, a stream opened here could delete the file a capture's open just pushed.
//!
//! **What a close could not confirm** stays with the backend: a server process that was not seen
//! to end, and a forward adb did not remove. [`ScrcpyBackend::retry_unconfirmed`] tries both
//! again. A forward counts as removed once adb no longer lists it for this stream's own socket: a
//! device that went away takes its forwards with it, and adb may have given the port to another
//! device's since, so the port alone never decides a removal.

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

/// Opens a stream of `target` for the live views, given up at its next step once `stopped` answers
/// true. It blocks as a capture's open does (each adb command within the configuration's bound,
/// the server's start and first frame within `ScrcpyConfig::start_timeout`), so it is called where
/// no request and no session waits for it.
pub fn open_scrcpy_display_stream(
    adb_config: AdbConfig,
    target: DeviceTarget,
    settings: &DisplayStreamSettings,
    stopped: &dyn Fn() -> bool,
) -> Result<OpenedDisplayStream, DisplayStreamOpenFailure> {
    let refused =
        match ScrcpyBackend::open_unless(adb_config, target, display_config(settings), stopped) {
            Ok(backend) => {
                let mut owner = ScrcpyDisplayStream { backend };
                match owner.backend.live_stream() {
                    Some(stream) => {
                        return Ok(OpenedDisplayStream {
                            stream,
                            owner: Box::new(owner),
                        });
                    }
                    // An open backend always hands its stream; one that does not is closed again.
                    None => {
                        let remaining = owner.close();
                        return Err(DisplayStreamOpenFailure {
                            fault: DisplayStreamFault {
                                code: StreamCaptureCode::ScrcpyStreamEnded,
                                step: Some(
                                    crate::codes::DeviceStage::CaptureScrcpyStreamState.location(),
                                ),
                            },
                            remaining,
                            left: (remaining > 0)
                                .then(|| Box::new(owner) as Box<dyn DisplayStream>),
                        });
                    }
                }
            }
            Err(refused) => *refused,
        };
    let left = refused
        .left
        .map(|backend| ScrcpyDisplayStream { backend: *backend });
    Err(DisplayStreamOpenFailure {
        fault: fault_of(&refused.error),
        remaining: left.as_ref().map_or(0, |left| left.backend.unconfirmed()),
        left: left.map(|left| Box::new(left) as Box<dyn DisplayStream>),
    })
}

/// The code `error` starts with, as the stream's own errors carry theirs, and the step it names. An
/// error with none came from an adb step before the server was pushed: the stream did not start.
pub(super) fn fault_of(error: &DeviceError) -> DisplayStreamFault {
    let code = [
        StreamCaptureCode::ScrcpyServerDigestMismatch,
        StreamCaptureCode::ScrcpyVideoSizeMismatch,
        StreamCaptureCode::ScrcpyStreamEnded,
    ]
    .into_iter()
    .find(|code| error.message().starts_with(code.as_str()))
    .unwrap_or(StreamCaptureCode::ScrcpyServerStartFailed);
    DisplayStreamFault {
        code,
        step: error.diagnostic().map(|diagnostic| diagnostic.stage()),
    }
}

/// Whether `list` (`adb forward --list`: a device, a local and a remote end a line) holds the
/// forward of `local` to `remote`.
pub(super) fn forward_listed(list: &str, local: &str, remote: &str) -> bool {
    list.lines().any(|line| {
        let mut ends = line.split_whitespace().skip(1);
        ends.next() == Some(local) && ends.next() == Some(remote)
    })
}

impl ScrcpyBackend {
    /// How many resources a close could not confirm: a server process not seen to end, and a
    /// forward not removed. Read after a close.
    pub(super) fn unconfirmed(&self) -> u16 {
        u16::from(self.child.is_some()) + u16::from(self.forward_left.is_some())
    }

    /// Tries once more what the close could not confirm (the module's description).
    pub(super) fn retry_unconfirmed(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let gone = match stop_child(child, SERVER_STOP_TIMEOUT, "scrcpy") {
                Ok(_) => true,
                Err(error) => {
                    error.resource_quiescence() == Some(DeviceResourceQuiescence::Confirmed)
                }
            };
            if gone {
                self.child = None;
            }
        }
        if let Some(port) = self.forward_left
            && self.forward_gone(port)
        {
            self.forward_left = None;
        }
    }

    /// Whether the forward of `port` to this stream's own socket is gone: adb lists none, or
    /// removes it now.
    fn forward_gone(&self, port: u16) -> bool {
        let adb = Adb::new(self.adb_config.clone());
        let local = format!("tcp:{port}");
        let remote = format!("{SOCKET_NAME_PREFIX}{:08x}", self.scid);
        let Ok(listed) = adb.run(&["forward", "--list"]) else {
            return false;
        };
        if !forward_listed(&listed.stdout, &local, &remote) {
            return true;
        }
        let serial = self.target.adb_arg();
        adb.run(&["-s", serial.as_str(), "forward", "--remove", local.as_str()])
            .is_ok()
    }
}

/// The owner of a scrcpy stream opened for the live views.
pub(super) struct ScrcpyDisplayStream {
    pub(super) backend: ScrcpyBackend,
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
        // The close's own error names what failed; what is left of the stream is what counts here,
        // and whatever is left is tried again at once, then before the next open.
        let closed = self.backend.close_once(DeviceCloseAuthority::LocalOnly);
        if closed.is_err() && self.backend.unconfirmed() > 0 {
            self.backend.retry_unconfirmed();
        }
        self.backend.unconfirmed()
    }
}

impl Drop for ScrcpyDisplayStream {
    /// An owner dropped without a close closes here, and what it cannot confirm is left: the
    /// backend's own drop panics on a first close that fails, which a stream of the views must not.
    fn drop(&mut self) {
        let _ = self.backend.close_once(DeviceCloseAuthority::LocalOnly);
    }
}
