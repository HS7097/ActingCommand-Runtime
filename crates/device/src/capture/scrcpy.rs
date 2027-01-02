// SPDX-License-Identifier: AGPL-3.0-only

//! #402 RD-3: the scrcpy continuous-stream capture backend for Android devices (model #398 R1 §5).
//!
//! The scrcpy server is a pinned official release. The Windows exact-SHA build fetches it, checks
//! its size and SHA-256, and `build.rs` embeds it in the executable; the backend checks the
//! embedded bytes against the pin again before every push. The server encodes the device
//! screen as H.264 and sends it over an adb-forwarded socket. A reader thread decodes every
//! packet (OpenH264, built from source) and keeps only the latest picture with its sequence,
//! device presentation time and arrival time. A capture returns that picture, or waits for a
//! newer one when the caller names a floor (RD-3i, [`CaptureFloor`]). Touch stays on the
//! instance's own input backend.
//!
//! The server runs with every option that would change a device setting or the power state
//! turned off and with the audio channel off ([`server_arguments`]); it deletes the file pushed
//! to the device itself (`cleanup=true`). The video is never downsampled: a display whose sides
//! are not multiples of the size alignment is cropped to a centred aligned region, the server
//! refuses to retry at a smaller size, and a stream of any other size is refused
//! (`scrcpy_video_size_mismatch`). The geometry records the crop.
//!
//! Workflow #402 SCRCPY-STILL: the server sends a frame only when the screen changes. A capture
//! with a floor that sees no frame meeting it within [`RESET_QUIET_WAIT`] asks the server for a
//! new capture session over the control channel, whose only message is that reset
//! ([`control`]), and waits for a frame that meets the floor within the rest of its wait. The
//! frames of the new session pass the same checks as any other.
//!
//! The console's live view, slice S3 (since 0.12.182; the coordinator's rulings of 12-20 on S3):
//! the backend hands a read-only handle of its stream's slot ([`CaptureBackend::live_stream`],
//! [`SlotLiveSource`]), the same one for as long as the stream lives. Every close of the backend,
//! and so its drop, ends the slot first, so the handle answers that the stream ended from then on
//! and a reader waiting on it is woken (item 2).
//!
//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6 and
//! of 12-25 on the S6 review): [`display`] opens the same stream for the live views alone, with its
//! own bit rate and frame rate, no control channel and a file of its own on the device; that open
//! can be given up, and its forward is removed by its socket's name. A capture's is as before.

use super::{
    CaptureBackend, CaptureBackendName, CaptureExtent, CaptureFloor, CaptureFrameTransform,
    CaptureGeometryObservation, CaptureGeometryUnknownReason, CaptureRotation,
    CaptureRotationObservation, Frame, FrameStreamStamp, LiveStream, LiveStreamArrival,
    LiveStreamEnded, LiveStreamGeometry, LiveStreamIntake, LiveStreamPicture, LiveStreamSource,
    LiveStreamWait, MAX_LIVE_STREAM_LAG_WINDOW, PixelFormat, read_adb_capture_geometry,
    require_geometry_open, verify_adb_device,
};
use crate::adb::{Adb, AdbConfig, CommandOutput, parse_wm_size, stop_child};
use crate::{
    DeviceCloseAuthority, DeviceError, DeviceErrorCategory, DeviceErrorSeverity,
    DeviceResourceCloseOutcome, DeviceResourceQuiescence, DeviceResult, DeviceTarget,
    StreamCaptureCode,
};
use actingcommand_contract::CaptureFrameCrop;
use actingcommand_contract::outcome::Location;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fmt::Display;
use std::fs;
use std::io::{ErrorKind, Read};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

mod control;
// The console's live view, S6: a stream opened for the live views alone.
mod display;
#[cfg(test)]
mod gate_live_view_s6;
// The console's live view, S3: the stream's handle read with no device.
#[cfg(test)]
mod gate_live_view_s3;
// A press on a window's video: how late each picture of the stream came.
#[cfg(test)]
mod gate_live_press_lag;
mod h264;
#[cfg(test)]
mod tests;

use control::{ResetOnlyControl, ResetVideo, drain_device_messages};
pub use display::open_scrcpy_display_stream;

/// The pinned scrcpy server version (`build.rs`, from the pin in
/// `scripts/windows-tools/windows-tool-sources.v1.json`). The server refuses a client of any
/// other version.
pub const SCRCPY_SERVER_VERSION: &str = env!("ACTINGCOMMAND_SCRCPY_SERVER_VERSION");
/// The pinned scrcpy server SHA-256, lowercase hex.
pub const SCRCPY_SERVER_SHA256: &str = env!("ACTINGCOMMAND_SCRCPY_SERVER_SHA256");
/// The server `build.rs` embedded after checking it against the pin; empty when the build named
/// none (CI test jobs and local development builds).
static EMBEDDED_SERVER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/scrcpy-server.bin"));

const SERVER_CLASS: &str = "com.genymobile.scrcpy.Server";
const SOCKET_NAME_PREFIX: &str = "localabstract:scrcpy_";
const H264_CODEC_ID: u32 = 0x6832_3634;
const DEVICE_NAME_FIELD_BYTES: usize = 64;
const PACKET_HEADER_BYTES: usize = 12;
const MAX_PACKET_BYTES: u32 = 32 * 1024 * 1024;
const SESSION_PACKET_FLAG: u64 = 1 << 63;
const CONFIG_PACKET_FLAG: u64 = 1 << 62;
const PTS_MASK: u64 = (1 << 61) - 1;
const CONNECT_RETRY_DELAY: Duration = Duration::from_millis(100);
const SERVER_STOP_TIMEOUT: Duration = Duration::from_millis(500);
/// The console's live view, S6: how long an open for the views waits for a connection or for the
/// first frame without asking whether it was given up. An implementation detail: the wait itself
/// is `ScrcpyConfig::start_timeout`.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(250);
/// The console's live view, S6: how often an open for the views looks whether its socket has a
/// byte to read.
const READABLE_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The console's live view, S6: what answers whether an open for the views was given up; none for
/// a capture's open, which waits as it did before.
type StopCheck<'a> = Option<&'a dyn Fn() -> bool>;

/// Workflow #402 SCRCPY-STILL: how long a capture with a floor waits for a frame that meets it
/// before it asks the server for a new capture session. A screen that changes sends its frames
/// within a frame interval and the transport's latency, and the server's encoder repeats the
/// last frame once 100 ms after the last change (`REPEAT_FRAME_DELAY_US` of the pinned
/// server's `SurfaceEncoder`); 200 ms holds both, so only a still screen reaches it.
pub(crate) const RESET_QUIET_WAIT: Duration = Duration::from_millis(200);

/// Workflow #402 SCRCPY-STILL: the least time between two resets of one stream. Each reset
/// rebuilds the server's capture surface and encoder and sends a key frame, so captures that
/// follow each other on a still screen get about one new frame a second, not an encoder restart
/// at every capture.
pub(crate) const RESET_MIN_INTERVAL: Duration = Duration::from_secs(1);

/// How long one of the stretches is whose fastest picture a stream keeps for the lag of its pictures
/// ([`LiveStreamSource::arrival`]), so that an hour of them is a few hundred entries and not one a
/// picture. An implementation detail: a reader's window reaches back at most this much further.
const LAG_STRETCH: Duration = Duration::from_secs(10);

static SCID_COUNTER: AtomicU32 = AtomicU32::new(0);
static LOCAL_COPY_COUNTER: AtomicU32 = AtomicU32::new(0);

/// The scrcpy stream's parameters. The defaults are starting values for the R1 real-device
/// check; the actingd configuration section that sets them follows the D1b mechanism.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrcpyConfig {
    /// Where the server is pushed; it must stay under `/data/local/tmp/`.
    pub remote_path: String,
    pub video_bit_rate: u32,
    /// The console's live view, S6: the most frames a second the server encodes; `None` sends no
    /// such option, and the server encodes every change of the screen.
    pub max_fps: Option<u32>,
    /// Whether the control channel is opened, for the video reset alone (Workflow #402
    /// SCRCPY-STILL). The console's live view, S6: a stream of the live views opens none.
    pub control: bool,
    /// The size alignment the video keeps: 1, 2, 4, 8 or 16. A display whose sides are not
    /// multiples of it is cropped to a centred aligned region, never scaled.
    pub size_alignment: u32,
    /// Bound for connecting to the started server and receiving its first frame.
    pub start_timeout: Duration,
    /// How long a capture with a floor waits for a frame that meets it before
    /// `capture_frame_stale`, all in all: the wait before a reset and the one after it
    /// (Workflow #402 SCRCPY-STILL) are both within it.
    pub fresh_wait: Duration,
    /// The latency allowance subtracted from a frame's estimated encode time before it is
    /// compared with a floor: the conservative side of the estimated clock offset.
    pub fresh_margin: Duration,
    /// The window of arrivals the device-to-host clock offset is estimated from.
    pub offset_window: Duration,
}

impl Default for ScrcpyConfig {
    fn default() -> Self {
        Self {
            remote_path: "/data/local/tmp/actingcommand-scrcpy-server.jar".to_owned(),
            video_bit_rate: 8_000_000,
            max_fps: None,
            control: true,
            size_alignment: 8,
            start_timeout: Duration::from_secs(10),
            fresh_wait: Duration::from_secs(2),
            fresh_margin: Duration::from_millis(30),
            offset_window: Duration::from_secs(10),
        }
    }
}

impl ScrcpyConfig {
    fn validate(&self) -> DeviceResult<()> {
        let valid = matches!(self.size_alignment, 1 | 2 | 4 | 8 | 16)
            && self.video_bit_rate > 0
            && i32::try_from(self.video_bit_rate).is_ok()
            && self.max_fps != Some(0)
            && self.remote_path.starts_with("/data/local/tmp/")
            && !self.remote_path.chars().any(char::is_whitespace)
            && !self.start_timeout.is_zero()
            && !self.fresh_wait.is_zero()
            && !self.offset_window.is_zero();
        if valid {
            Ok(())
        } else {
            Err(start_failure(
                crate::codes::DeviceStage::CaptureScrcpyConfig.location(),
                "the scrcpy configuration is invalid",
            ))
        }
    }
}

/// The region of the display, in its natural orientation, that the server encodes (`crop=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScrcpyCrop {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// #398 R1 §5.3: the centred region of a `width`×`height` natural display whose sides are
/// multiples of `alignment`, or `None` when the display already is one (no crop).
pub(crate) fn aligned_crop(width: u32, height: u32, alignment: u32) -> Option<ScrcpyCrop> {
    let aligned_width = width / alignment * alignment;
    let aligned_height = height / alignment * alignment;
    if aligned_width == width && aligned_height == height {
        return None;
    }
    Some(ScrcpyCrop {
        x: (width - aligned_width) / 2,
        y: (height - aligned_height) / 2,
        width: aligned_width,
        height: aligned_height,
    })
}

/// #398 R1 §5.3: what a delivered frame of size `video` is, relative to the logical display the
/// geometry read observed: the display itself, the crop the server encodes (in the display's
/// current orientation; scrcpy applies a natural-orientation crop transposed when the display is
/// rotated by a quarter turn), or unknown (`None`) when the stream matches neither. An unknown
/// relation leaves the host's frame-and-display comparison to judge the frame.
pub(crate) fn stream_frame_transform(
    natural_crop: Option<ScrcpyCrop>,
    video: (u32, u32),
    display: CaptureExtent,
    rotation: CaptureRotationObservation,
) -> Option<CaptureFrameTransform> {
    let Some(crop) = natural_crop else {
        return (video == (display.width(), display.height()))
            .then_some(CaptureFrameTransform::Identity);
    };
    let CaptureRotationObservation::Observed { rotation, .. } = rotation else {
        return None;
    };
    let region = match rotation {
        CaptureRotation::R90 | CaptureRotation::R270 => CaptureFrameCrop {
            x: crop.y,
            y: crop.x,
            width: crop.height,
            height: crop.width,
        },
        CaptureRotation::R0 | CaptureRotation::R180 => CaptureFrameCrop {
            x: crop.x,
            y: crop.y,
            width: crop.width,
            height: crop.height,
        },
    };
    (video == (region.width, region.height)).then_some(CaptureFrameTransform::Crop(region))
}

/// The console's live view, S3 (the coordinator's rulings of 12-20 on S3, item 10): what a stream
/// picture of size `video` is of the display, from what the backend's open read alone (the
/// display's natural size and the crop the server encodes, `natural_crop`) and never from the
/// device: the display or the crop upright, or both turned a quarter (scrcpy applies the crop
/// transposed then, as [`stream_frame_transform`] reads it). `None` when the size is neither, or
/// is both and the two place the picture apart (a square crop off the diagonal).
pub(crate) fn stream_geometry(
    natural: (u32, u32),
    natural_crop: Option<ScrcpyCrop>,
    video: (u32, u32),
) -> Option<LiveStreamGeometry> {
    let placed = |turned: bool| {
        let display = if turned {
            (natural.1, natural.0)
        } else {
            natural
        };
        let (size, transform) = match natural_crop {
            None => (display, CaptureFrameTransform::Identity),
            Some(crop) => {
                let region = if turned {
                    CaptureFrameCrop {
                        x: crop.y,
                        y: crop.x,
                        width: crop.height,
                        height: crop.width,
                    }
                } else {
                    CaptureFrameCrop {
                        x: crop.x,
                        y: crop.y,
                        width: crop.width,
                        height: crop.height,
                    }
                };
                (
                    (region.width, region.height),
                    CaptureFrameTransform::Crop(region),
                )
            }
        };
        if size != video {
            return None;
        }
        CaptureExtent::new(display.0, display.1).map(|logical_display| LiveStreamGeometry {
            logical_display,
            transform,
        })
    };
    match (placed(false), placed(true)) {
        (Some(upright), Some(turned)) => (upright == turned).then_some(upright),
        (Some(one), None) | (None, Some(one)) => Some(one),
        (None, None) => None,
    }
}

/// #402 RD-3 / #398 R1 §5.5: the server's command line after `adb shell`. Video only, H.264
/// only, no audio; no option that changes a device setting or the power state; no size limit, a
/// fixed alignment and no retry at a smaller size, so the video is never downsampled.
///
/// Workflow #402 SCRCPY-STILL: the control channel is open (`control=true`) for the video reset
/// alone ([`control`]); touch stays on the instance's input backend. `cleanup=true` makes the
/// server delete the file pushed to the device as soon as it starts. Its clean-up restores only
/// what the server changed itself (`show_touches`, `stay_awake`, `screen_off_timeout`, a display's
/// IME policy, the display's power after a power message), and every one of those stays off.
///
/// The console's live view, S6: a configuration without the control channel sends
/// `control=false`, and one with a frame rate ends with `max_fps=`; the default configuration's
/// arguments are as before.
pub(crate) fn server_arguments(
    config: &ScrcpyConfig,
    scid: u32,
    crop: Option<ScrcpyCrop>,
) -> Vec<String> {
    let mut arguments = vec![
        format!("CLASSPATH={}", config.remote_path),
        "app_process".to_owned(),
        "/".to_owned(),
        SERVER_CLASS.to_owned(),
        SCRCPY_SERVER_VERSION.to_owned(),
        format!("scid={scid:08x}"),
        "log_level=warn".to_owned(),
        "video=true".to_owned(),
        "audio=false".to_owned(),
        format!("control={}", config.control),
        "tunnel_forward=true".to_owned(),
        "video_codec=h264".to_owned(),
        format!("video_bit_rate={}", config.video_bit_rate),
        "max_size=0".to_owned(),
        format!("min_size_alignment={}", config.size_alignment),
        "downsize_on_error=false".to_owned(),
        "power_on=false".to_owned(),
        "show_touches=false".to_owned(),
        "stay_awake=false".to_owned(),
        "power_off_on_close=false".to_owned(),
        "keep_active=false".to_owned(),
        "clipboard_autosync=false".to_owned(),
        "cleanup=true".to_owned(),
        "send_device_meta=true".to_owned(),
        "send_frame_meta=true".to_owned(),
        "send_dummy_byte=true".to_owned(),
        "send_stream_meta=true".to_owned(),
    ];
    if let Some(crop) = crop {
        arguments.push(format!(
            "crop={}:{}:{}:{}",
            crop.width, crop.height, crop.x, crop.y
        ));
    }
    if let Some(max_fps) = config.max_fps {
        arguments.push(format!("max_fps={max_fps}"));
    }
    arguments
}

/// Why a stream stopped delivering. Every end is `scrcpy_stream_ended` except the size refusal,
/// `scrcpy_video_size_mismatch`.
///
/// Both are transient device errors (coordinator rulings 10-13 09:0x and 09:2x, the
/// instance-level rule of board #403: every scrcpy code is instance-level): only that
/// instance's run fails and the ladder handles it; the host never treats them as fatal for the
/// Runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamEnd {
    SocketClosed,
    ProtocolInvalid,
    DecoderUnavailable,
    DecodeFailed,
    VideoSizeMismatch,
    /// Workflow #402 SCRCPY-STILL: the control socket refused the video reset. The server ends
    /// when its control channel ends, so the stream ends with it.
    ControlClosed,
}

impl StreamEnd {
    fn error(self, server_exited: bool) -> DeviceError {
        let (code, category, step, detail) = match self {
            Self::SocketClosed if server_exited => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::ChildExit,
                crate::codes::DeviceStage::CaptureScrcpyStreamServerExited.location(),
                "the scrcpy server exited",
            ),
            Self::SocketClosed => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::CaptureScrcpyStreamSocketClosed.location(),
                "the scrcpy video socket closed",
            ),
            Self::ProtocolInvalid => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::Protocol,
                crate::codes::DeviceStage::CaptureScrcpyStreamProtocol.location(),
                "the scrcpy video stream is malformed",
            ),
            Self::DecoderUnavailable => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::Native,
                crate::codes::DeviceStage::CaptureScrcpyStreamDecoderOpen.location(),
                "the H.264 decoder could not be created",
            ),
            Self::DecodeFailed => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::Native,
                crate::codes::DeviceStage::CaptureScrcpyStreamDecode.location(),
                "the H.264 stream could not be decoded",
            ),
            Self::VideoSizeMismatch => (
                StreamCaptureCode::ScrcpyVideoSizeMismatch,
                DeviceErrorCategory::Protocol,
                crate::codes::DeviceStage::CaptureScrcpyStreamVideoSize.location(),
                "the stream's video size is not the unscaled size requested",
            ),
            Self::ControlClosed => (
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::CaptureScrcpySocket.location(),
                "the scrcpy control socket refused the video reset",
            ),
        };
        coded_error(code, DeviceErrorSeverity::Transient, detail).with_diagnostic(category, step)
    }
}

/// Why a capture got no frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FreshWaitFailure {
    Ended(StreamEnd),
    Stale { latest_sequence: Option<u64> },
    Poisoned,
}

/// One decoded picture, kept as the decoder produced it and converted to RGB only when a
/// capture takes it.
pub(crate) struct StreamPicture {
    width: u32,
    height: u32,
    pixels: PicturePixels,
}

enum PicturePixels {
    /// RGB8, top row first: a picture of a source that decodes nothing of its own (a live
    /// stream's fake, [`LiveStreamPicture::from_rgb8`], and the tests' decoders).
    Rgb8(Vec<u8>),
    Yuv420(h264::Yuv420Picture),
}

impl StreamPicture {
    pub(crate) fn rgb8(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: PicturePixels::Rgb8(pixels),
        }
    }

    fn yuv420(picture: h264::Yuv420Picture) -> Self {
        Self {
            width: picture.width(),
            height: picture.height(),
            pixels: PicturePixels::Yuv420(picture),
        }
    }

    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn to_rgb8(&self) -> Vec<u8> {
        match &self.pixels {
            PicturePixels::Rgb8(pixels) => pixels.clone(),
            PicturePixels::Yuv420(picture) => picture.to_rgb8(),
        }
    }

    /// The console's live view, S3 (the coordinator's rulings of 12-20 on S3, item 9): the picture
    /// as a `width` × `height` RGBA8 picture in `out` ([`sample_rgba8`]), each pixel as
    /// [`Self::to_rgb8`] gives it, made opaque, with no whole RGB picture made first. `false` when
    /// a size or `out` does not fit, or the picture's own pixels do not fit its size.
    pub(crate) fn write_rgba8(&self, width: u32, height: u32, out: &mut [u8]) -> bool {
        match &self.pixels {
            PicturePixels::Rgb8(pixels) => {
                let row_bytes = self.width as usize * 3;
                if row_bytes.checked_mul(self.height as usize) != Some(pixels.len()) {
                    return false;
                }
                sample_rgba8(
                    self.width,
                    self.height,
                    width,
                    height,
                    out,
                    |column, row| {
                        let at = row * row_bytes + column * 3;
                        [pixels[at], pixels[at + 1], pixels[at + 2]]
                    },
                )
            }
            PicturePixels::Yuv420(picture) => picture.write_rgba8(width, height, out),
        }
    }
}

/// The console's live view, S3 (the coordinator's rulings of 12-20 on S3, item 9): writes a
/// `width` × `height` RGBA8 picture into `out`, top row first, every pixel opaque and taken from a
/// `source_width` × `source_height` picture as `pixel(column, row)` gives it, at source column
/// `column × source_width / width` and source row `row × source_height / height`, rounded down.
/// That is the live view hub's resampling rule (nearest neighbour), so a picture that reaches a
/// view through the stream and the same one through the frame tap come out the same. The source
/// column steps along each row with no division per pixel. `false`, `out` untouched, when a size
/// is 0 or `out` is not `width` × `height` × 4 bytes.
pub(crate) fn sample_rgba8(
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
    out: &mut [u8],
    mut pixel: impl FnMut(usize, usize) -> [u8; 3],
) -> bool {
    let (source_width, source_height) = (source_width as usize, source_height as usize);
    let (width, height) = (width as usize, height as usize);
    if source_width == 0 || source_height == 0 || width == 0 || height == 0 {
        return false;
    }
    if width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        != Some(out.len())
    {
        return false;
    }
    for (row, line) in out.chunks_exact_mut(width * 4).enumerate() {
        let source_row = row * source_height / height;
        // `source_column` is `column × source_width / width` and `remainder` what that division
        // leaves, kept exact as the column moves on by one.
        let (mut source_column, mut remainder) = (0_usize, 0_usize);
        for target in line.as_chunks_mut::<4>().0 {
            let [red, green, blue] = pixel(source_column, source_row);
            *target = [red, green, blue, u8::MAX];
            remainder += source_width;
            while remainder >= width {
                remainder -= width;
                source_column += 1;
            }
        }
    }
    true
}

/// Decodes the stream's packets (Annex B). A config packet, or a packet that completes no
/// picture, returns `None`.
pub(crate) trait StreamDecoder {
    fn decode(&mut self, packet: &[u8]) -> Result<Option<StreamPicture>, StreamEnd>;
}

/// The latest frame of a stream with its stamp.
#[derive(Clone)]
pub(crate) struct SlotFrame {
    picture: Arc<StreamPicture>,
    stamp: FrameStreamStamp,
}

impl std::fmt::Debug for SlotFrame {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SlotFrame")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

impl SlotFrame {
    #[cfg(test)]
    pub(crate) fn stamp(&self) -> FrameStreamStamp {
        self.stamp
    }

    fn into_frame(self) -> DeviceResult<Frame> {
        let (width, height) = self.picture.dimensions();
        let mut frame = Frame::from_pixels(
            width,
            height,
            self.picture.to_rgb8(),
            PixelFormat::Rgb8,
            CaptureBackendName::Scrcpy,
        )?;
        let age = Instant::now().saturating_duration_since(self.stamp.received_at);
        if let Some(captured_at) = SystemTime::now().checked_sub(age) {
            frame.captured_at = captured_at;
        }
        frame.stream = Some(self.stamp);
        Ok(frame)
    }
}

/// What the reader thread shares with captures: the latest frame, the arrivals the clock
/// offset is estimated from, the current video size, how many capture sessions the stream
/// started and whether the stream ended.
///
/// Workflow #402 SCRCPY-STILL: a new session (after a reset or a rotation) keeps the sequence
/// counting and keeps the offset window. The server sends the encoder's presentation times as
/// they are, on the device's clock, with no origin of their own per session; and the estimate
/// takes the smallest arrival-minus-presentation difference, so a sample of an earlier session
/// can only move a frame's estimated encode time earlier (the stricter side), never later.
pub(crate) struct SlotState {
    epoch: Instant,
    offset_window: Duration,
    latest: Option<SlotFrame>,
    next_sequence: u64,
    /// The arrival and the arrival-minus-presentation difference of each picture of
    /// `offset_window`, one entry a picture, the latest's last.
    offsets: VecDeque<(Instant, i128)>,
    /// The start and the smallest difference of each [`LAG_STRETCH`], for a little longer than
    /// [`MAX_LIVE_STREAM_LAG_WINDOW`]: what the lag of a picture is counted from. Never the whole
    /// stream's smallest, since the two clocks drift apart.
    fastest: VecDeque<(Instant, i128)>,
    /// Whether the reader thread waits for its next packet, or has one it is not done with, and since
    /// when ([`LiveStreamSource::intake`]).
    waiting: bool,
    intake_since: Instant,
    video: Option<(u32, u32)>,
    sessions: u64,
    ended: Option<StreamEnd>,
}

impl SlotState {
    fn new(epoch: Instant, offset_window: Duration) -> Self {
        Self {
            epoch,
            offset_window,
            latest: None,
            next_sequence: 1,
            offsets: VecDeque::new(),
            fastest: VecDeque::new(),
            waiting: false,
            intake_since: epoch,
            video: None,
            sessions: 0,
            ended: None,
        }
    }

    fn session(&mut self, width: u32, height: u32) {
        self.video = Some((width, height));
        self.sessions = self.sessions.saturating_add(1);
    }

    /// Keeps `picture` as the latest frame and returns its sequence.
    pub(crate) fn publish(
        &mut self,
        picture: StreamPicture,
        device_pts_us: u64,
        received_at: Instant,
    ) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        let offset = signed_micros(self.epoch, received_at) - i128::from(device_pts_us);
        self.offsets.push_back((received_at, offset));
        while self.offsets.len() > 1
            && self.offsets.front().is_some_and(|(arrived, _)| {
                received_at.saturating_duration_since(*arrived) > self.offset_window
            })
        {
            self.offsets.pop_front();
        }
        self.note_fastest(received_at, offset);
        self.latest = Some(SlotFrame {
            picture: Arc::new(picture),
            stamp: FrameStreamStamp {
                sequence,
                device_pts_us,
                received_at,
            },
        });
        sequence
    }

    fn note_fastest(&mut self, received_at: Instant, offset: i128) {
        match self.fastest.back_mut() {
            Some((from, smallest))
                if received_at.saturating_duration_since(*from) < LAG_STRETCH =>
            {
                *smallest = offset.min(*smallest);
            }
            _ => self.fastest.push_back((received_at, offset)),
        }
        while self.fastest.front().is_some_and(|(from, _)| {
            received_at.saturating_duration_since(*from) > MAX_LIVE_STREAM_LAG_WINDOW + LAG_STRETCH
        }) {
            self.fastest.pop_front();
        }
    }

    /// [`LiveStreamSource::arrival`]. The picture's own stretch is always among those its lag is
    /// counted from, so a lag is never negative.
    fn arrival(
        &self,
        sequence: u64,
        lag_window: Duration,
        at: Instant,
    ) -> Option<LiveStreamArrival> {
        let latest = self.next_sequence.checked_sub(1)?;
        let since = usize::try_from(latest.checked_sub(sequence)?).ok()?;
        let index = self.offsets.len().checked_sub(since)?.checked_sub(1)?;
        let (arrived, offset) = *self.offsets.get(index)?;
        let reach = lag_window.saturating_add(LAG_STRETCH);
        let smallest = self
            .fastest
            .iter()
            .filter(|(from, _)| arrived.saturating_duration_since(*from) < reach)
            .map(|(_, smallest)| *smallest)
            .min()?;
        let lag_us = offset.saturating_sub(smallest).max(0);
        Some(LiveStreamArrival {
            ago: at.saturating_duration_since(arrived),
            lag: Duration::from_micros(u64::try_from(lag_us).unwrap_or(u64::MAX)),
        })
    }

    /// [`LiveStreamSource::intake`].
    fn intake(&self, at: Instant) -> LiveStreamIntake {
        let span = at.saturating_duration_since(self.intake_since);
        if self.waiting {
            LiveStreamIntake::Waiting(span)
        } else {
            LiveStreamIntake::Busy(span)
        }
    }

    fn end(&mut self, end: StreamEnd) {
        if self.ended.is_none() {
            self.ended = Some(end);
        }
    }

    /// #398 R1 §5.2 (RD-3i): whether `frame` meets `floor`. A sequence floor needs a newer
    /// frame. A time floor needs a frame that arrived after it and whose encode time, estimated
    /// on the conservative side, is not earlier: the device clock's offset is the smallest
    /// arrival-minus-presentation difference in the window (no frame arrives before it is
    /// encoded), less `margin` for the transport latency that smallest difference still holds.
    fn meets(&self, frame: &SlotFrame, floor: &CaptureFloor, margin: Duration) -> bool {
        if floor
            .after_sequence
            .is_some_and(|sequence| frame.stamp.sequence <= sequence)
        {
            return false;
        }
        let Some(after) = floor.after else {
            return true;
        };
        if frame.stamp.received_at < after {
            return false;
        }
        let Some(offset) = self.offsets.iter().map(|(_, offset)| *offset).min() else {
            return false;
        };
        let margin = i128::try_from(margin.as_micros()).unwrap_or(i128::MAX);
        let encoded_no_earlier_than = i128::from(frame.stamp.device_pts_us)
            .saturating_add(offset)
            .saturating_sub(margin);
        encoded_no_earlier_than >= signed_micros(self.epoch, after)
    }
}

fn signed_micros(epoch: Instant, at: Instant) -> i128 {
    match at.checked_duration_since(epoch) {
        Some(since) => i128::try_from(since.as_micros()).unwrap_or(i128::MAX),
        None => -i128::try_from(epoch.duration_since(at).as_micros()).unwrap_or(i128::MAX),
    }
}

/// How a fresh-frame wait reads the time and blocks. Production blocks on the condition
/// variable; a test clock advances its own time and delivers scripted arrivals.
pub(crate) trait SlotClock {
    fn now(&self) -> Instant;

    fn wait<'a>(
        &self,
        ready: &Condvar,
        state: MutexGuard<'a, SlotState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, SlotState>, FreshWaitFailure>;
}

struct SystemSlotClock;

impl SlotClock for SystemSlotClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wait<'a>(
        &self,
        ready: &Condvar,
        state: MutexGuard<'a, SlotState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, SlotState>, FreshWaitFailure> {
        let timeout = deadline.saturating_duration_since(Instant::now());
        ready
            .wait_timeout(state, timeout)
            .map(|(state, _)| state)
            .map_err(|_| FreshWaitFailure::Poisoned)
    }
}

/// The latest frame of one stream, shared by its reader thread and its captures.
pub(crate) struct FrameSlot {
    state: Mutex<SlotState>,
    ready: Condvar,
}

impl FrameSlot {
    pub(crate) fn new(epoch: Instant, offset_window: Duration) -> Self {
        Self {
            state: Mutex::new(SlotState::new(epoch, offset_window)),
            ready: Condvar::new(),
        }
    }

    /// Changes the state and wakes every waiting capture. A poisoned state is left alone; the
    /// waiting capture reports it.
    pub(crate) fn update(&self, change: impl FnOnce(&mut SlotState)) {
        if let Ok(mut state) = self.state.lock() {
            change(&mut state);
        }
        self.ready.notify_all();
    }

    /// The reader thread waits for its next packet from `at` on, or (`waiting` false) has it. Wakes
    /// nobody, since no frame came of it; a poisoned state is left alone as [`Self::update`] leaves
    /// it.
    fn note_intake(&self, waiting: bool, at: Instant) {
        if let Ok(mut state) = self.state.lock() {
            state.waiting = waiting;
            state.intake_since = at;
        }
    }

    fn video(&self) -> Option<(u32, u32)> {
        self.state.lock().ok().and_then(|state| state.video)
    }

    /// The console's live view, S6: how the stream ended, `None` while it lives.
    fn ended(&self) -> Result<Option<StreamEnd>, FreshWaitFailure> {
        self.state
            .lock()
            .map(|state| state.ended)
            .map_err(|_| FreshWaitFailure::Poisoned)
    }

    fn sessions(&self) -> Result<u64, FreshWaitFailure> {
        self.state
            .lock()
            .map(|state| state.sessions)
            .map_err(|_| FreshWaitFailure::Poisoned)
    }

    /// #398 R1 §5.2 (RD-3i): the latest frame once it meets `floor` (any frame without one),
    /// waiting at most `wait`. A stream that ended fails at once.
    pub(crate) fn wait_fresh(
        &self,
        floor: Option<CaptureFloor>,
        wait: Duration,
        margin: Duration,
        clock: &dyn SlotClock,
    ) -> Result<SlotFrame, FreshWaitFailure> {
        self.wait_fresh_until(floor, clock.now() + wait, margin, clock)
    }

    /// Workflow #402 SCRCPY-STILL: a capture with a floor. It waits up to [`RESET_QUIET_WAIT`]
    /// for a frame that meets the floor; when none comes, it sends the server one video reset
    /// through `control` as soon as `gate` allows one (never before it may, and at most one
    /// for this capture), then waits for a frame that meets the floor until `fresh_wait` has
    /// passed since the capture started. Every frame, a frame of the session the reset started
    /// too, is delivered only when it meets the floor by the same checks ([`SlotState::meets`]).
    /// A reset `control` refuses ends the stream (`StreamEnd::ControlClosed`).
    pub(crate) fn wait_fresh_or_reset(
        &self,
        floor: CaptureFloor,
        fresh_wait: Duration,
        margin: Duration,
        gate: &mut ResetGate,
        control: &mut dyn ResetVideo,
        clock: &dyn SlotClock,
    ) -> Result<SlotFrame, FreshWaitFailure> {
        let started = clock.now();
        let deadline = started + fresh_wait;
        let quiet_until = started + fresh_wait.min(RESET_QUIET_WAIT);
        match self.wait_fresh_until(Some(floor), quiet_until, margin, clock) {
            Err(FreshWaitFailure::Stale { .. }) => {}
            delivered_or_ended => return delivered_or_ended,
        }
        loop {
            let now = clock.now();
            if now >= deadline {
                break;
            }
            let sessions = self.sessions()?;
            let allowed = gate.earliest(sessions, fresh_wait, now);
            if allowed <= now {
                gate.sent(now, sessions);
                if control.reset_video().is_err() {
                    self.update(|state| state.end(StreamEnd::ControlClosed));
                }
                break;
            }
            match self.wait_fresh_until(Some(floor), allowed.min(deadline), margin, clock) {
                Err(FreshWaitFailure::Stale { .. }) => {}
                delivered_or_ended => return delivered_or_ended,
            }
        }
        self.wait_fresh_until(Some(floor), deadline, margin, clock)
    }

    /// [`Self::wait_fresh`] up to the instant `deadline` of `clock`.
    fn wait_fresh_until(
        &self,
        floor: Option<CaptureFloor>,
        deadline: Instant,
        margin: Duration,
        clock: &dyn SlotClock,
    ) -> Result<SlotFrame, FreshWaitFailure> {
        let mut state = self.state.lock().map_err(|_| FreshWaitFailure::Poisoned)?;
        loop {
            if let Some(end) = state.ended {
                return Err(FreshWaitFailure::Ended(end));
            }
            if let Some(frame) = &state.latest
                && floor
                    .as_ref()
                    .is_none_or(|floor| state.meets(frame, floor, margin))
            {
                return Ok(frame.clone());
            }
            if clock.now() >= deadline {
                return Err(FreshWaitFailure::Stale {
                    latest_sequence: state.latest.as_ref().map(|frame| frame.stamp.sequence),
                });
            }
            state = clock.wait(&self.ready, state, deadline)?;
        }
    }
}

/// The console's live view, S3 (the coordinator's rulings of 12-20 on S3): a stream's slot read
/// through its [`LiveStream`]. A wait takes the slot's latest picture once its sequence is above
/// the reader's, sharing it (no copy, no conversion), and reads the time and blocks through
/// `clock` as a capture's wait does. A slot that ended, or whose lock was poisoned, answers that
/// the stream ended. Each picture carries the geometry its size gives with the display and the
/// crop the open read ([`stream_geometry`]).
pub(crate) struct SlotLiveSource<C> {
    slot: Arc<FrameSlot>,
    natural: (u32, u32),
    natural_crop: Option<ScrcpyCrop>,
    clock: C,
}

impl<C: SlotClock + Send + Sync> LiveStreamSource for SlotLiveSource<C> {
    fn wait_newer(&self, after_sequence: u64, timeout: Duration) -> LiveStreamWait {
        let now = self.clock.now();
        // A timeout past the clock's range waits none.
        let deadline = now.checked_add(timeout).unwrap_or(now);
        let newer = CaptureFloor {
            after: None,
            after_sequence: Some(after_sequence),
        };
        match self
            .slot
            .wait_fresh_until(Some(newer), deadline, Duration::ZERO, &self.clock)
        {
            Ok(frame) => {
                let geometry =
                    stream_geometry(self.natural, self.natural_crop, frame.picture.dimensions());
                LiveStreamWait::Picture(LiveStreamPicture::of_stream(
                    frame.stamp.sequence,
                    frame.picture,
                    frame.stamp.received_at,
                    geometry,
                ))
            }
            Err(FreshWaitFailure::Stale { .. }) => LiveStreamWait::Unchanged,
            Err(FreshWaitFailure::Ended(_) | FreshWaitFailure::Poisoned) => LiveStreamWait::Ended,
        }
    }

    fn video_size(&self) -> Result<Option<CaptureExtent>, LiveStreamEnded> {
        let state = self.slot.state.lock().map_err(|_| LiveStreamEnded)?;
        if state.ended.is_some() {
            return Err(LiveStreamEnded);
        }
        Ok(state
            .video
            .and_then(|(width, height)| CaptureExtent::new(width, height)))
    }

    /// Answered from the slot's own times after the stream ended too: a picture taken just before
    /// came as it came.
    fn arrival(
        &self,
        sequence: u64,
        lag_window: Duration,
        at: Instant,
    ) -> Option<LiveStreamArrival> {
        let state = self.slot.state.lock().ok()?;
        state.arrival(sequence, lag_window, at)
    }

    /// Nothing comes out of a slot whose lock was poisoned: as one stuck for ever.
    fn intake(&self, at: Instant) -> LiveStreamIntake {
        self.slot
            .state
            .lock()
            .map_or(LiveStreamIntake::Busy(Duration::MAX), |state| {
                state.intake(at)
            })
    }
}

/// The console's live view, S3: the handle a backend hands of its stream, and the slot it reads,
/// which every close of the backend ends (the coordinator's rulings of 12-20 on S3, item 2).
struct LiveHandle {
    slot: Arc<FrameSlot>,
    stream: LiveStream,
}

impl LiveHandle {
    fn of(slot: &Arc<FrameSlot>, natural: (u32, u32), natural_crop: Option<ScrcpyCrop>) -> Self {
        Self {
            slot: Arc::clone(slot),
            stream: LiveStream::new(Arc::new(SlotLiveSource {
                slot: Arc::clone(slot),
                natural,
                natural_crop,
                clock: SystemSlotClock,
            })),
        }
    }

    /// The stream ends: from now on the handle answers so, and a reader waiting on it wakes.
    fn end(self) {
        self.slot.update(|state| state.end(StreamEnd::SocketClosed));
    }
}

/// Workflow #402 SCRCPY-STILL: when a stream's next video reset may be sent. Never while the
/// last one is in flight: sent, with no capture session started since, and less than the
/// capture's whole wait (`fresh_wait`) since it was sent (by then no capture waits for it any
/// more, so it counts as lost). Never within [`RESET_MIN_INTERVAL`] of the last one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResetGate {
    last: Option<SentReset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SentReset {
    at: Instant,
    /// The sessions the stream had started when the reset was sent.
    sessions: u64,
}

impl ResetGate {
    /// The earliest instant a reset may be sent, `now` when one may be sent at once; `sessions`
    /// is how many capture sessions the stream has started so far.
    pub(crate) fn earliest(&self, sessions: u64, fresh_wait: Duration, now: Instant) -> Instant {
        let Some(last) = self.last else {
            return now;
        };
        let spaced = last.at + RESET_MIN_INTERVAL;
        let landed = if sessions > last.sessions {
            last.at
        } else {
            last.at + fresh_wait
        };
        spaced.max(landed).max(now)
    }

    /// Records a reset sent at `at`, when the stream had started `sessions` sessions.
    pub(crate) fn sent(&mut self, at: Instant, sessions: u64) {
        self.last = Some(SentReset { at, sessions });
    }
}

/// The video sizes the server may send: the requested (cropped or full) size, upright or
/// rotated by a quarter turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExpectedVideo {
    width: u32,
    height: u32,
}

impl ExpectedVideo {
    pub(crate) fn of(crop: Option<ScrcpyCrop>, natural: (u32, u32)) -> Self {
        let (width, height) = crop.map_or(natural, |crop| (crop.width, crop.height));
        Self { width, height }
    }

    fn accepts(self, width: u32, height: u32) -> bool {
        (width, height) == (self.width, self.height) || (width, height) == (self.height, self.width)
    }
}

/// Reads the stream after its header: session packets (the video size of each capture session)
/// and media packets (config or frame), one per call.
pub(crate) struct StreamPump {
    expected: ExpectedVideo,
    video: Option<(u32, u32)>,
}

impl StreamPump {
    pub(crate) fn new(expected: ExpectedVideo) -> Self {
        Self {
            expected,
            video: None,
        }
    }

    /// `now` reads the time, as a packet has come and as the wait for the next one begins: that wait
    /// is the only time the stream counts as quiet, and not one spent on a packet.
    pub(crate) fn pump_one(
        &mut self,
        reader: &mut dyn Read,
        decoder: &mut dyn StreamDecoder,
        slot: &FrameSlot,
        now: &dyn Fn() -> Instant,
    ) -> Result<(), StreamEnd> {
        let mut header = [0u8; PACKET_HEADER_BYTES];
        slot.note_intake(true, now());
        read_stream(reader, &mut header)?;
        slot.note_intake(false, now());
        let flags_and_pts = u64::from_be_bytes([
            header[0], header[1], header[2], header[3], header[4], header[5], header[6], header[7],
        ]);
        let last = u32::from_be_bytes([header[8], header[9], header[10], header[11]]);
        if flags_and_pts & SESSION_PACKET_FLAG != 0 {
            let width = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
            let height = last;
            if !self.expected.accepts(width, height) {
                return Err(StreamEnd::VideoSizeMismatch);
            }
            self.video = Some((width, height));
            slot.update(|state| state.session(width, height));
            return Ok(());
        }
        let Some(video) = self.video else {
            return Err(StreamEnd::ProtocolInvalid);
        };
        if last == 0 || last > MAX_PACKET_BYTES {
            return Err(StreamEnd::ProtocolInvalid);
        }
        let mut payload = vec![0u8; last as usize];
        read_stream(reader, &mut payload)?;
        let received_at = now();
        let picture = decoder.decode(&payload)?;
        if flags_and_pts & CONFIG_PACKET_FLAG != 0 {
            return Ok(());
        }
        if let Some(picture) = picture {
            if picture.dimensions() != video {
                return Err(StreamEnd::VideoSizeMismatch);
            }
            let device_pts_us = flags_and_pts & PTS_MASK;
            slot.update(|state| {
                state.publish(picture, device_pts_us, received_at);
            });
        }
        Ok(())
    }

    /// Pumps packets until the stream ends, then records the end in `slot`, so every capture
    /// from then on fails with it and no frame of the ended stream is delivered (#398 R1 §5.4).
    /// Returns the end.
    pub(crate) fn run(
        &mut self,
        reader: &mut dyn Read,
        decoder: &mut dyn StreamDecoder,
        slot: &FrameSlot,
        now: &dyn Fn() -> Instant,
    ) -> StreamEnd {
        let end = loop {
            if let Err(end) = self.pump_one(reader, decoder, slot, now) {
                break end;
            }
        };
        slot.update(|state| state.end(end));
        end
    }
}

fn read_stream(reader: &mut dyn Read, buffer: &mut [u8]) -> Result<(), StreamEnd> {
    reader
        .read_exact(buffer)
        .map_err(|_| StreamEnd::SocketClosed)
}

fn run_stream(mut socket: TcpStream, slot: Arc<FrameSlot>, expected: ExpectedVideo) {
    match h264::OpenH264Decoder::open() {
        Err(end) => slot.update(|state| state.end(end)),
        Ok(mut decoder) => {
            StreamPump::new(expected).run(&mut socket, &mut decoder, &slot, &Instant::now);
        }
    }
}

struct StreamHandle {
    slot: Arc<FrameSlot>,
    socket: TcpStream,
    reader: JoinHandle<()>,
}

/// Workflow #402 SCRCPY-STILL: the control channel of one stream. `sender` sends the video
/// reset and nothing else; `socket` is kept only to shut the channel down; `drain` reads and
/// drops what the device sends.
struct ControlHandle {
    sender: ResetOnlyControl<TcpStream>,
    socket: TcpStream,
    drain: JoinHandle<()>,
    gate: ResetGate,
}

impl ControlHandle {
    fn open(socket: TcpStream) -> DeviceResult<Self> {
        let duplicate = |socket: &TcpStream| {
            socket.try_clone().map_err(|error| {
                start_failure(
                    crate::codes::DeviceStage::CaptureScrcpySocket.location(),
                    error,
                )
            })
        };
        let mut device_messages = duplicate(&socket)?;
        let shutdown = duplicate(&socket)?;
        let drain = thread::Builder::new()
            .name("scrcpy-control".to_owned())
            .spawn(move || {
                drain_device_messages(&mut device_messages);
            })
            .map_err(|error| {
                start_failure(
                    crate::codes::DeviceStage::CaptureScrcpyStreamSpawn.location(),
                    error,
                )
            })?;
        Ok(Self {
            sender: ResetOnlyControl::new(socket),
            socket: shutdown,
            drain,
            gate: ResetGate::default(),
        })
    }
}

/// #402 RD-3: the scrcpy stream capture backend. Explicit selection only, on a handset or (#402
/// SCRCPY-EMU) an emulator (`CaptureBackendChoice::allowed_on`).
pub struct ScrcpyBackend {
    adb_config: AdbConfig,
    config: ScrcpyConfig,
    /// Workflow #398 RD-1a: adb gets [`DeviceTarget::adb_arg`]; records and text get
    /// [`DeviceTarget::label`]. The raw serial is never kept in a field of its own.
    target: DeviceTarget,
    crop: Option<ScrcpyCrop>,
    /// The number that names the server's socket on the device.
    scid: u32,
    /// The local port of a capture's forward, which its close removes.
    forward_port: Option<u16>,
    /// The console's live view, S6 ([`display`]): whether adb may hold a forward to this stream's
    /// own socket; it is removed by that socket's name. Never set for a capture.
    views_forward: bool,
    child: Option<Child>,
    stream: Option<StreamHandle>,
    control: Option<ControlHandle>,
    /// The console's live view, S3: the handle of the stream's slot this backend hands, until its
    /// close ends it.
    live: Option<LiveHandle>,
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

/// The console's live view, S6: refuses the next step of an open that was given up.
fn unless_stopped(stopped: StopCheck<'_>, step: Location) -> DeviceResult<()> {
    if stopped.is_some_and(|stopped| stopped()) {
        return Err(start_failure(step, "the open was given up"));
    }
    Ok(())
}

/// The console's live view, S6: waits until a read of `socket` answers at once (bytes, the end or
/// a failure, which the read tells); `false` once `stopped` answers true or `deadline` passes
/// first. Nothing is read from the socket, which blocks again afterwards.
fn wait_readable(socket: &TcpStream, deadline: Instant, stopped: &dyn Fn() -> bool) -> bool {
    if socket.set_nonblocking(true).is_err() {
        return true;
    }
    let mut first = [0u8; 1];
    let readable = loop {
        match socket.peek(&mut first) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            _ => break true,
        }
        if stopped() || Instant::now() >= deadline {
            break false;
        }
        thread::sleep(READABLE_POLL_INTERVAL);
    };
    // A socket that does not block again fails the read that follows, which says so.
    let _ = socket.set_nonblocking(false);
    readable
}

impl ScrcpyBackend {
    /// Pushes the verified server, forwards its socket, starts it, connects its video and
    /// control sockets and waits for its first frame. A failure after the forward closes what
    /// was opened.
    pub fn open(
        adb_config: AdbConfig,
        target: DeviceTarget,
        config: ScrcpyConfig,
    ) -> DeviceResult<Self> {
        config.validate()?;
        let server = checked_server(EMBEDDED_SERVER)?;
        let serial = target.adb_arg();
        let adb = Adb::new(adb_config.clone());
        verify_adb_device(&adb, &target, &serial, CaptureBackendName::Scrcpy)?;
        let natural = parse_wm_size(&adb.screen_size(&serial)?)?;
        let crop = aligned_crop(natural.width, natural.height, config.size_alignment);
        if crop.is_some_and(|crop| crop.width == 0 || crop.height == 0) {
            return Err(start_failure(
                crate::codes::DeviceStage::CaptureScrcpyCrop.location(),
                "the display is smaller than the size alignment",
            ));
        }
        push_server(server, &|local| {
            adb.push(&serial, local, &config.remote_path)
        })?;
        let scid = next_scid();
        let forwarded = adb
            .forward(&serial, "tcp:0", &format!("{SOCKET_NAME_PREFIX}{scid:08x}"))
            .map_err(|error| {
                start_failure_from(
                    error,
                    crate::codes::DeviceStage::CaptureScrcpyForward.location(),
                )
            })?;
        let port = parse_forward_port(&forwarded.stdout)?;
        let mut backend = Self {
            adb_config,
            config,
            target,
            crop,
            scid,
            forward_port: Some(port),
            views_forward: false,
            child: None,
            stream: None,
            control: None,
            live: None,
            close_result: None,
        };
        match backend.start(&adb, port, (natural.width, natural.height), None) {
            Ok(()) => Ok(backend),
            Err(primary) => match backend.close_once(DeviceCloseAuthority::LocalOnly) {
                Ok(_) => Err(primary),
                Err(cleanup) => Err(primary.merge_resource_cleanup(cleanup)),
            },
        }
    }

    /// Starts the server behind the forward at `port`, connects to it and waits for its first
    /// frame. `stopped`: an open for the views, given up once it answers true.
    fn start(
        &mut self,
        adb: &Adb,
        port: u16,
        natural: (u32, u32),
        stopped: StopCheck<'_>,
    ) -> DeviceResult<()> {
        let arguments = server_arguments(&self.config, self.scid, self.crop);
        let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
        let child = adb
            .shell_spawn(&self.target.adb_arg(), &arguments)
            .map_err(|error| {
                start_failure_from(
                    error,
                    crate::codes::DeviceStage::CaptureScrcpyServerSpawn.location(),
                )
            })?;
        self.child = Some(child);
        let deadline = Instant::now() + self.config.start_timeout;
        // The server accepts the video socket, sends its connection byte on it, then accepts the
        // control socket (with `control=true` alone), and only then sends the stream header on the
        // video socket.
        let mut socket = self.connect(port, deadline, stopped)?;
        let control = if self.config.control {
            Some(connect_control(port, deadline, self.config.fresh_wait)?)
        } else {
            None
        };
        read_stream_header(&mut socket, deadline, stopped)?;
        self.control = control.map(ControlHandle::open).transpose()?;
        socket.set_read_timeout(None).map_err(|error| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpySocket.location(),
                error,
            )
        })?;
        let shutdown = socket.try_clone().map_err(|error| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpySocket.location(),
                error,
            )
        })?;
        let slot = Arc::new(FrameSlot::new(Instant::now(), self.config.offset_window));
        let reader_slot = Arc::clone(&slot);
        let expected = ExpectedVideo::of(self.crop, natural);
        let reader = thread::Builder::new()
            .name("scrcpy-stream".to_owned())
            .spawn(move || run_stream(socket, reader_slot, expected))
            .map_err(|error| {
                start_failure(
                    crate::codes::DeviceStage::CaptureScrcpyStreamSpawn.location(),
                    error,
                )
            })?;
        self.stream = Some(StreamHandle {
            slot: Arc::clone(&slot),
            socket: shutdown,
            reader,
        });
        self.live = Some(LiveHandle::of(&slot, natural, self.crop));
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = stopped.map_or(remaining, |_| remaining.min(STOP_CHECK_INTERVAL));
            match slot.wait_fresh(None, wait, self.config.fresh_margin, &SystemSlotClock) {
                Ok(_) => return Ok(()),
                Err(FreshWaitFailure::Stale { .. }) if wait < remaining => {
                    unless_stopped(
                        stopped,
                        crate::codes::DeviceStage::CaptureScrcpyFirstFrame.location(),
                    )?;
                }
                Err(FreshWaitFailure::Stale { .. }) => {
                    return Err(start_failure(
                        crate::codes::DeviceStage::CaptureScrcpyFirstFrame.location(),
                        "no frame arrived within the start timeout",
                    ));
                }
                Err(failure) => return Err(self.fresh_failure(failure)),
            }
        }
    }

    /// Connects through the forward until the server answers with its dummy byte. Before the
    /// server listens, adb accepts and then closes the connection; that is retried.
    fn connect(
        &mut self,
        port: u16,
        deadline: Instant,
        stopped: StopCheck<'_>,
    ) -> DeviceResult<TcpStream> {
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        loop {
            unless_stopped(
                stopped,
                crate::codes::DeviceStage::CaptureScrcpyConnect.location(),
            )?;
            if let Some(child) = self.child.as_mut()
                && let Ok(Some(_)) = child.try_wait()
            {
                return Err(start_failure(
                    crate::codes::DeviceStage::CaptureScrcpyServerExited.location(),
                    "the scrcpy server exited before it accepted the connection",
                ));
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(|| {
                    start_failure(
                        crate::codes::DeviceStage::CaptureScrcpyConnect.location(),
                        "the scrcpy server did not accept the connection within the start timeout",
                    )
                })?;
            let bound = stopped.map_or(remaining, |_| remaining.min(STOP_CHECK_INTERVAL));
            if let Ok(mut stream) = TcpStream::connect_timeout(&address, bound) {
                if let Some(asked) = stopped
                    && !wait_readable(&stream, deadline, asked)
                {
                    // The checks above say why: given up, or the deadline passed.
                    continue;
                }
                stream.set_read_timeout(Some(remaining)).map_err(|error| {
                    start_failure(
                        crate::codes::DeviceStage::CaptureScrcpySocket.location(),
                        error,
                    )
                })?;
                let mut dummy = [0u8; 1];
                match stream.read(&mut dummy) {
                    Ok(1) if dummy[0] == 0 => return Ok(stream),
                    Ok(1) => {
                        return Err(start_failure(
                            crate::codes::DeviceStage::CaptureScrcpyConnect.location(),
                            "the scrcpy server's first byte is not the connection byte",
                        ));
                    }
                    _ => {}
                }
            }
            thread::sleep(CONNECT_RETRY_DELAY.min(remaining));
        }
    }

    fn fresh_failure(&mut self, failure: FreshWaitFailure) -> DeviceError {
        match failure {
            FreshWaitFailure::Ended(end) => {
                let exited = self
                    .child
                    .as_mut()
                    .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))));
                end.error(exited)
            }
            FreshWaitFailure::Stale { latest_sequence } => coded_error(
                StreamCaptureCode::CaptureFrameStale,
                DeviceErrorSeverity::Transient,
                format!(
                    "no frame encoded after the capture floor arrived within {} ms (latest sequence {latest_sequence:?})",
                    self.config.fresh_wait.as_millis()
                ),
            )
            .with_diagnostic(DeviceErrorCategory::Response, crate::codes::DeviceStage::CaptureScrcpyFreshWait.location()),
            FreshWaitFailure::Poisoned => coded_error(
                StreamCaptureCode::ScrcpyStreamEnded,
                DeviceErrorSeverity::Transient,
                "the stream state lock was poisoned",
            )
            .with_diagnostic(DeviceErrorCategory::Native, crate::codes::DeviceStage::CaptureScrcpyStreamState.location()),
        }
    }

    fn release(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        // The console's live view, S3 (the coordinator's rulings of 12-20 on S3, item 2): first of
        // all, the handle this backend handed answers that the stream ended, whatever the rest of
        // the close meets, and a reader waiting on it wakes now.
        if let Some(live) = self.live.take() {
            live.end();
        }
        let mut outcome = DeviceResourceCloseOutcome::confirmed(0);
        let mut failure: Option<DeviceError> = None;
        let stream = self.stream.take();
        let control = self.control.take();
        // Closing the socket ends the server's encoder and the reader's blocking read.
        if let Some(stream) = &stream
            && let Err(error) = stream.socket.shutdown(Shutdown::Both)
            && error.kind() != ErrorKind::NotConnected
        {
            fold_failure(
                &mut failure,
                DeviceError::fatal(format!("failed to close the scrcpy video socket: {error}")),
            );
        }
        // Closing the control socket ends the server's controller and the drain's blocking read.
        if let Some(control) = &control
            && let Err(error) = control.socket.shutdown(Shutdown::Both)
            && error.kind() != ErrorKind::NotConnected
        {
            fold_failure(
                &mut failure,
                DeviceError::fatal(format!(
                    "failed to close the scrcpy control socket: {error}"
                )),
            );
        }
        if let Some(child) = self.child.as_mut() {
            match stop_child(child, SERVER_STOP_TIMEOUT, "scrcpy") {
                Ok(stopped) => {
                    outcome = outcome.combine(stopped);
                    self.child = None;
                }
                Err(error) => {
                    if error.resource_quiescence() == Some(DeviceResourceQuiescence::Confirmed) {
                        self.child = None;
                    }
                    fold_failure(&mut failure, error);
                }
            }
        }
        if let Some(port) = self.forward_port.take() {
            let local = format!("tcp:{port}");
            let serial = self.target.adb_arg();
            if let Err(error) = Adb::new(self.adb_config.clone()).run(&[
                "-s",
                serial.as_str(),
                "forward",
                "--remove",
                local.as_str(),
            ]) {
                fold_failure(&mut failure, error);
            }
        }
        if let Some(stream) = stream {
            match stream.reader.join() {
                Ok(()) => outcome = outcome.combine(DeviceResourceCloseOutcome::confirmed(1)),
                Err(_) => fold_failure(
                    &mut failure,
                    DeviceError::fatal("the scrcpy stream reader panicked")
                        .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
                ),
            }
        }
        if let Some(control) = control {
            match control.drain.join() {
                Ok(()) => outcome = outcome.combine(DeviceResourceCloseOutcome::confirmed(1)),
                Err(_) => fold_failure(
                    &mut failure,
                    DeviceError::fatal("the scrcpy control reader panicked")
                        .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
                ),
            }
        }
        match failure {
            None => Ok(outcome),
            Some(error) => Err(error.with_close_outcome(&outcome)),
        }
    }
}

impl CaptureBackend for ScrcpyBackend {
    fn observe_geometry(&mut self, deadline: Instant) -> DeviceResult<CaptureGeometryObservation> {
        require_geometry_open(&self.close_result)?;
        let Some(video) = self.stream.as_ref().and_then(|stream| stream.slot.video()) else {
            return Ok(CaptureGeometryObservation::Unknown(
                CaptureGeometryUnknownReason::ProducerUnavailable,
            ));
        };
        let observation = read_adb_capture_geometry(
            &Adb::new(self.adb_config.clone()),
            &self.target.adb_arg(),
            &self.target.label(),
            CaptureBackendName::Scrcpy,
            deadline,
        )?;
        Ok(match observation {
            CaptureGeometryObservation::Observed(mut geometry) => {
                geometry.frame_transform = stream_frame_transform(
                    self.crop,
                    video,
                    geometry.logical_display_extent,
                    geometry.rotation,
                );
                CaptureGeometryObservation::Observed(geometry)
            }
            other => other,
        })
    }

    fn capture(&mut self) -> DeviceResult<Frame> {
        self.capture_fresh(None)
    }

    fn capture_timed(&mut self) -> DeviceResult<Frame> {
        self.capture_fresh(None)
    }

    fn capture_fresh(&mut self, floor: Option<CaptureFloor>) -> DeviceResult<Frame> {
        let Some(slot) = self.stream.as_ref().map(|stream| Arc::clone(&stream.slot)) else {
            return Err(DeviceError::fatal(
                "scrcpy capture after the stream was closed",
            ));
        };
        let started = Instant::now();
        let picked = match (floor, self.control.as_mut()) {
            (Some(floor), Some(control)) => slot.wait_fresh_or_reset(
                floor,
                self.config.fresh_wait,
                self.config.fresh_margin,
                &mut control.gate,
                &mut control.sender,
                &SystemSlotClock,
            ),
            (floor, _) => slot.wait_fresh(
                floor,
                self.config.fresh_wait,
                self.config.fresh_margin,
                &SystemSlotClock,
            ),
        };
        let picked = match picked {
            Ok(picked) => picked,
            Err(failure) => return Err(self.fresh_failure(failure)),
        };
        let acquired = Instant::now().checked_duration_since(started);
        let mut frame = picked.into_frame()?;
        frame.capture_acquire_us = acquired.and_then(|span| u64::try_from(span.as_micros()).ok());
        Ok(frame)
    }

    /// The console's live view, S3: the handle of the stream's slot, the same stream from the open
    /// to the close; none once closed.
    fn live_stream(&self) -> Option<LiveStream> {
        self.live.as_ref().map(|live| live.stream.clone())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        let result = self.release();
        self.close_result = Some(result.clone());
        result
    }
}

impl Drop for ScrcpyBackend {
    fn drop(&mut self) {
        let first_close = self.close_result.is_none();
        if let Err(error) = self.close_once(DeviceCloseAuthority::LocalOnly) {
            if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed)
                && let Some(owned) = self.child.take()
            {
                std::mem::forget(owned);
            }
            if first_close && !thread::panicking() {
                panic!("{error}");
            }
        }
    }
}

/// Workflow #402 SCRCPY-STILL: connects the control socket, once, after the video socket has
/// its connection byte (the server is listening then and sends no such byte on a second socket).
/// A write that cannot finish within `write_bound` (one capture's whole wait) fails.
fn connect_control(port: u16, deadline: Instant, write_bound: Duration) -> DeviceResult<TcpStream> {
    let socket_failure = |error: std::io::Error| {
        start_failure(
            crate::codes::DeviceStage::CaptureScrcpySocket.location(),
            error,
        )
    };
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyConnect.location(),
                "the scrcpy server did not accept the control connection within the start timeout",
            )
        })?;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let socket = TcpStream::connect_timeout(&address, remaining).map_err(|error| {
        start_failure(
            crate::codes::DeviceStage::CaptureScrcpyConnect.location(),
            error,
        )
    })?;
    socket.set_nodelay(true).map_err(socket_failure)?;
    socket
        .set_write_timeout(Some(write_bound))
        .map_err(socket_failure)?;
    Ok(socket)
}

/// The console's live view, S6: before a read of the stream header of an open for the views, waits
/// for it to have bytes; a capture's open (`stopped` none) goes on to its read.
fn await_header(socket: &TcpStream, deadline: Instant, stopped: StopCheck<'_>) -> DeviceResult<()> {
    let Some(asked) = stopped else {
        return Ok(());
    };
    if wait_readable(socket, deadline, asked) {
        return Ok(());
    }
    let step = crate::codes::DeviceStage::CaptureScrcpyHeader.location();
    unless_stopped(stopped, step)?;
    Err(start_failure(
        step,
        "the scrcpy stream header did not arrive within the start timeout",
    ))
}

fn read_stream_header(
    socket: &mut TcpStream,
    deadline: Instant,
    stopped: StopCheck<'_>,
) -> DeviceResult<()> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyHeader.location(),
                "the scrcpy stream header did not arrive within the start timeout",
            )
        })?;
    socket.set_read_timeout(Some(remaining)).map_err(|error| {
        start_failure(
            crate::codes::DeviceStage::CaptureScrcpySocket.location(),
            error,
        )
    })?;
    // The device name field is read and dropped; nothing of it is kept.
    await_header(socket, deadline, stopped)?;
    let mut device_name = [0u8; DEVICE_NAME_FIELD_BYTES];
    socket.read_exact(&mut device_name).map_err(|error| {
        start_failure(
            crate::codes::DeviceStage::CaptureScrcpyHeader.location(),
            error,
        )
    })?;
    await_header(socket, deadline, stopped)?;
    let mut codec = [0u8; 4];
    socket.read_exact(&mut codec).map_err(|error| {
        start_failure(
            crate::codes::DeviceStage::CaptureScrcpyHeader.location(),
            error,
        )
    })?;
    match u32::from_be_bytes(codec) {
        H264_CODEC_ID => Ok(()),
        other => Err(start_failure(
            crate::codes::DeviceStage::CaptureScrcpyHeader.location(),
            format!("the scrcpy server sent codec id {other:#010x}, not H.264"),
        )),
    }
}

/// Pushes `server` through `push`, which is given the path of a checked local copy of it.
fn push_server(
    server: &[u8],
    push: &dyn Fn(&str) -> DeviceResult<CommandOutput>,
) -> DeviceResult<()> {
    let local = LocalServerCopy::write(server)?;
    let pushed = push(&local.path.to_string_lossy());
    let removed = local.remove();
    pushed.map_err(|error| {
        start_failure_from(
            error,
            crate::codes::DeviceStage::CaptureScrcpyServerPush.location(),
        )
    })?;
    removed
}

/// A file copy of the embedded server for `adb push`, checked against the pin on disk so the
/// bytes pushed are the pinned server, and removed after the push.
struct LocalServerCopy {
    path: PathBuf,
}

impl LocalServerCopy {
    fn write(server: &[u8]) -> DeviceResult<Self> {
        let directory = std::env::temp_dir().join("actingcommand-scrcpy");
        fs::create_dir_all(&directory).map_err(|error| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyServerLocalCopy.location(),
                error,
            )
        })?;
        let path = directory.join(format!(
            "scrcpy-server-v{SCRCPY_SERVER_VERSION}-{}-{}.jar",
            std::process::id(),
            LOCAL_COPY_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, server).map_err(|error| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyServerLocalCopy.location(),
                error,
            )
        })?;
        let copy = Self { path };
        let written = match fs::read(&copy.path) {
            Ok(written) => written,
            Err(error) => {
                let primary = start_failure(
                    crate::codes::DeviceStage::CaptureScrcpyServerLocalCopy.location(),
                    error,
                );
                return Err(match copy.remove() {
                    Ok(()) => primary,
                    Err(cleanup) => primary.merge_resource_cleanup(cleanup),
                });
            }
        };
        if let Err(primary) = checked_server(&written) {
            return Err(match copy.remove() {
                Ok(()) => primary,
                Err(cleanup) => primary.merge_resource_cleanup(cleanup),
            });
        }
        Ok(copy)
    }

    fn remove(self) -> DeviceResult<()> {
        fs::remove_file(&self.path).map_err(|error| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyServerLocalCopy.location(),
                error,
            )
        })
    }
}

/// #402 RD-3: the server bytes, only when their SHA-256 is the pinned one.
///
/// A mismatch is an error, not fatal (coordinator ruling 10-13, board #403 direction): only the
/// scrcpy capture backend of the instance that opens it is unavailable, and the Runtime goes on.
/// The refusal is therefore not a non-transient device error, which the host would treat as
/// fatal on a capture open, and it is raised before anything is opened on the device.
pub(crate) fn checked_server(bytes: &[u8]) -> DeviceResult<&[u8]> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        digest.push(char::from(HEX[usize::from(byte >> 4)]));
        digest.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    if digest == SCRCPY_SERVER_SHA256 {
        Ok(bytes)
    } else {
        Err(coded_error(
            StreamCaptureCode::ScrcpyServerDigestMismatch,
            DeviceErrorSeverity::Transient,
            "the scrcpy server this build carries does not match the pinned SHA-256",
        )
        .with_diagnostic(
            DeviceErrorCategory::BackendLaunch,
            crate::codes::DeviceStage::CaptureScrcpyServerDigest.location(),
        ))
    }
}

fn parse_forward_port(stdout: &str) -> DeviceResult<u16> {
    stdout
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| {
            start_failure(
                crate::codes::DeviceStage::CaptureScrcpyForward.location(),
                "adb forward did not report the local port it allocated",
            )
        })
}

fn next_scid() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    let counter = SCID_COUNTER.fetch_add(1, Ordering::Relaxed);
    (std::process::id().rotate_left(13) ^ nanos ^ counter.wrapping_mul(0x9E37_79B9)) & 0x7FFF_FFFF
}

fn coded_error(
    code: StreamCaptureCode,
    severity: DeviceErrorSeverity,
    detail: impl Display,
) -> DeviceError {
    DeviceError::with_severity(severity, format!("{}: {detail}", code.as_str()))
        .with_stream_capture_code(code)
}

/// `scrcpy_server_start_failed` is a transient device error (coordinator ruling 10-13, the
/// instance-level rule of board #403): only the open of that instance's capture backend, and so
/// that instance's run, fails and the ladder handles it; the host never treats it as fatal for
/// the Runtime. A device resource left unconfirmed keeps its own handling.
fn start_failure(step: Location, detail: impl Display) -> DeviceError {
    coded_error(
        StreamCaptureCode::ScrcpyServerStartFailed,
        DeviceErrorSeverity::Transient,
        detail,
    )
    .with_diagnostic(DeviceErrorCategory::BackendLaunch, step)
}

/// An adb step of the start failed: `scrcpy_server_start_failed`, transient as in
/// [`start_failure`], keeping the adb error's resource summary.
fn start_failure_from(error: DeviceError, step: Location) -> DeviceError {
    let code = StreamCaptureCode::ScrcpyServerStartFailed;
    let message = format!("{}: {}", code.as_str(), error.message());
    error
        .with_severity_and_message(DeviceErrorSeverity::Transient, message)
        .with_diagnostic(DeviceErrorCategory::BackendLaunch, step)
        .with_stream_capture_code(code)
}

fn fold_failure(failure: &mut Option<DeviceError>, error: DeviceError) {
    *failure = Some(match failure.take() {
        Some(primary) => primary.merge_resource_cleanup(error),
        None => error,
    });
}
