// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-TOUCH) The phone's display service and its HID service (board #479), through the `idevice`
//! library's `display_stream` feature (idevice 0.1.68, `services/core_device/display_stream/` and
//! `services/core_device/hid.rs`), step by step as the library's own examples take them
//! (`tools/src/coredevice_stream.rs` 37-135, `tools/src/hid.rs` 421-459).
//!
//! `hid-probe` only reads: the display service's media support information and its media stream
//! server's status, and the HID service's list of surfaces, each within `--wait-ms`. `stream`
//! starts the screen's media stream (the audio stream, then the video stream, on one session),
//! holds it, reads the server's status and, when permitted, stops and checks it. USB-only
//! diagnostics require an external media window and [`finish_usb`]. `tap`, `long-tap`,
//! `swipe` and `drag` start the stream (the phone drops every synthetic HID event while no media
//! stream of the display service is on: `hid.rs` 1-11), hold it [`STREAM_SETTLE`], connect the HID
//! service and read its list of surfaces, then hand the HID service to `gesture.rs`'s runner as
//! its pad, which lifts every contact, sends the gesture and lifts its contact however it ends;
//! then the stream is stopped. From the start of the stream to the gesture's end everything is
//! bounded by the command's deadline less [`gesture::RESERVE_MS`], the lift by the deadline less
//! the time kept for the stop and the line, the stop by the deadline less the line's margin: the
//! command ends what it started before its own deadline cuts it. (ACIB-FRONT) `release` takes the
//! same steps without a gesture: the clearing alone, then the stop of every stream, an earlier
//! run's too (an `acib` killed in a gesture leaves its stream and its press on the phone, as
//! seen on a phone on 2026-12-01).
//!
//! (ACIB-WAYS) Three ways a command line may ask for in place of these steps, none of which changes
//! a command that does not name them: `--streams video` makes one socket and starts the video
//! stream alone; `--clearing off` sends no clearing before the press; `stream --leave-on` sends no
//! stop of a stream it started whole, and a gesture's `--stream kept` starts and stops none: it
//! reads the display service's status first and touches only when that says a stream is on. The
//! steps after the display service's connection are written once, against a [`Screen`]: the phone
//! ([`Phone`]) or, in the tests, a screen that records what each way asks.
//!
//! Except for the bounded `--usb-only` format sample, the datagrams sent to the two sockets inside the
//! tunnel are taken off them and counted, their bytes dropped unread, every [`DRAIN_INTERVAL`]
//! while the command waits and around the stop. The display answers give their shape or, on the
//! USB-only path, only the occupancy, counts and video evidence. Of a HID surface its number and usages, never its
//! product's name; of an error only its kind. The library's hardware buttons, keyboard, scrolling,
//! edge gestures and its whole Indigo client, and its raw HID reports, are never called (README,
//! "Calls this program never makes"): every report goes through `send_multitouch` to the main
//! touchscreen.

use crate::answer::{
    CommandName, ErrorKind, Failure, HidProbe, Line, Occupancy, Part, PartOutcome, Problem,
    ReleaseLine, Stage, StreamFacts, StreamLine, Surface, Surfaces, Touch, UsbSettlement,
    whole_milliseconds,
};
use crate::args::Target;
use crate::bridge::{self, Context};
use crate::gesture::{
    self, Leg, Pad, Phase, Report, StreamWay, StreamWays, Streams, TouchRequest, Unsent,
};
use crate::usb_decode::{DecodeEvidence, DecodeInput};
use crate::usb_video::{VideoEvidence, VideoSample};
use idevice::provider::RsdProvider;
use idevice::services::core_device::hid::{
    DIGITIZER_SURFACE_MAIN_TOUCHSCREEN, HidSurface, TouchscreenContact, UniversalHidServiceClient,
};
use idevice::services::core_device::{
    CallInfoBlob, DisplayServiceClient, build_screen_audio_offer, build_screen_video_offer,
    build_start_audio_parameters, build_start_video_parameters,
};
use idevice::services::rsd::RsdHandshake;
use idevice::tcp::handle::{AdapterHandle, UdpSocketHandle};
use idevice::usbmuxd::UsbmuxdDevice;
use idevice::{IdeviceError, ReadWrite, RsdService};
use std::time::Duration;
use tokio::time::Instant;

/// The client of the display service inside the tunnel (`com.apple.coredevice.displayservice`).
type Display = DisplayServiceClient<Box<dyn ReadWrite>>;
/// The client of the HID service inside the tunnel
/// (`com.apple.coredevice.hid.universalhidservice`).
type Hid = UniversalHidServiceClient<Box<dyn ReadWrite>>;
/// A problem of a command of this module, with its error's kind where the library gave one.
type Trouble = (Problem, Option<ErrorKind>);

/// What this program, the controller, says it supports, as the library's example sends it for
/// screen sharing (`tools/src/coredevice_stream.rs` 18-21: not the phone's own mask).
const CLIENT_SUPPORTED_FEATURES: u64 = 140;
/// The phone's main display, the example's `display_id` (`tools/src/hid.rs` 431).
const MAIN_DISPLAY: i64 = 1;
/// The ports the example names for the phone's side of the audio and the video stream
/// (`coredevice_stream.rs` 89, 111).
const AUDIO_SENDER_PORT: u16 = 50_000;
const VIDEO_SENDER_PORT: u16 = 50_001;
/// How this program describes itself in the offers: the example's values, those of an offer the
/// phone accepted (`coredevice_stream.rs` 65-75): a model and versions of Apple's software, not
/// this computer's.
const CONTROLLER_MODEL: &str = "Mac17,7";
const CONTROLLER_FRAMEWORK: &str = "2205.3.1";
const CONTROLLER_SYSTEM: &str = "25F71";
/// How long a gesture holds the stream before it connects the HID service: the example's wait,
/// for the phone to match its HID surfaces against the stream (`tools/src/hid.rs` 447-449).
const STREAM_SETTLE: Duration = Duration::from_millis(300);
/// How often the stream's sockets are emptied while a command waits.
const DRAIN_INTERVAL: Duration = Duration::from_millis(100);
/// The most datagrams one emptying of a socket takes.
const MOST_TAKEN: u64 = 100_000;
/// The time kept before the command's deadline for a read after the stop, the last step.
const LAST_MARGIN: Duration = Duration::from_millis(100);
/// How far a command whose deadline the clock cannot reach (`--timeout-ms` beyond it) reads its
/// deadline to be.
const FAR: Duration = Duration::from_secs(86_400);
/// What a surface's product name is shown as.
const WITHHELD: &str = "withheld";

/// The instants a command of this module keeps to, from its deadline: the gesture's and the
/// stream's start and hold (less [`gesture::RESERVE_MS`]), the lift's (less the time kept for the
/// stop and the line), the stop's (less the line's margin) and the last read's.
#[derive(Debug, Clone, Copy)]
struct Deadlines {
    gesture: Instant,
    lift: Instant,
    stop: Instant,
    last: Instant,
}

impl Deadlines {
    /// The instants of the command of `context`.
    fn of(context: &Context) -> Self {
        let now = Instant::now();
        let end = context.deadline.unwrap_or(now + FAR);
        let before = |ms: u64| end.checked_sub(Duration::from_millis(ms)).unwrap_or(now);
        Self {
            gesture: before(gesture::RESERVE_MS),
            lift: before(gesture::STOP_RESERVE_MS + gesture::LINE_MARGIN_MS),
            stop: before(gesture::LINE_MARGIN_MS),
            last: end.checked_sub(LAST_MARGIN).unwrap_or(now),
        }
    }
}

/// How a connection to a service inside the tunnel failed.
#[derive(Debug, Clone, Copy)]
enum Unconnected {
    /// The discovery handshake lists no such service.
    NotListed,
    /// The connection to its port failed.
    Unreachable(ErrorKind),
    /// The library's handshake on it failed.
    Handshake(ErrorKind),
}

impl Unconnected {
    /// The word of a part that could not connect.
    fn outcome(self) -> (PartOutcome, Option<ErrorKind>) {
        match self {
            Self::NotListed => (PartOutcome::ServiceNotListed, None),
            Self::Unreachable(kind) => (PartOutcome::ServiceUnreachable, Some(kind)),
            Self::Handshake(kind) => (PartOutcome::HandshakeFailed, Some(kind)),
        }
    }

    /// The problem of a command that could not connect.
    fn problem(self) -> Trouble {
        match self {
            Self::NotListed => (Problem::ServiceNotListed, None),
            Self::Unreachable(kind) => (Problem::ServiceUnreachable, Some(kind)),
            Self::Handshake(kind) => (Problem::ServiceHandshakeFailed, Some(kind)),
        }
    }
}

/// The device `target` names, the tunnel to it and its discovery handshake: the stages `usbmuxd`,
/// `proxy_tunnel` and `discovery_handshake`, as `running`, `launch` and `stop` take them. Nothing
/// is changed on the phone; a step that fails refuses the command, as every command's does.
async fn tunnel_to(
    target: &Target,
    context: &Context,
) -> Result<(UsbmuxdDevice, AdapterHandle, RsdHandshake), Failure> {
    context.enter(Stage::Usbmuxd);
    let device = bridge::locate(target, context).await?;
    let record = bridge::paired_record(&device).await?;
    context.enter(Stage::ProxyTunnel);
    let proxy = bridge::proxy_service(&device, &record).await?;
    let (tunnel, handshake) =
        bridge::open_tunnel(proxy, || context.enter(Stage::DiscoveryHandshake)).await?;
    Ok((device, tunnel, handshake))
}

/// The service `C` inside the tunnel: a connection to the port the handshake names for it, and
/// the library's handshake on it.
async fn connect<C: RsdService>(
    tunnel: &mut AdapterHandle,
    handshake: &RsdHandshake,
) -> Result<C, Unconnected> {
    let port =
        bridge::port_of(handshake, &C::rsd_service_name()).map_err(|_| Unconnected::NotListed)?;
    let stream = tunnel
        .connect_to_service_port(port)
        .await
        .map_err(|error| Unconnected::Unreachable(bridge::service_error_kind(&error)))?;
    C::from_stream(stream)
        .await
        .map_err(|error| Unconnected::Handshake(bridge::service_error_kind(&error)))
}

/// [`connect`] as a part of `hid-probe`, by `by`: `not_asked` when `by` has come, `no_answer`
/// when it comes first.
async fn connected<C: RsdService>(
    by: Instant,
    tunnel: &mut AdapterHandle,
    handshake: &RsdHandshake,
) -> Result<C, Part> {
    if Instant::now() >= by {
        return Err(Part::outcome_only(PartOutcome::NotAsked, None));
    }
    match tokio::time::timeout_at(by, connect::<C>(tunnel, handshake)).await {
        Ok(Ok(client)) => Ok(client),
        Ok(Err(unconnected)) => {
            let (outcome, kind) = unconnected.outcome();
            Err(Part::outcome_only(outcome, kind))
        }
        Err(_) => Err(Part::outcome_only(PartOutcome::NoAnswer, None)),
    }
}

/// One read-only request of the display service, by `by`, as a part ([`read_value`]).
async fn read<V: serde::Serialize>(
    by: Instant,
    request: impl Future<Output = Result<V, IdeviceError>>,
) -> Part {
    read_value(by, request).await.0
}

/// One read-only request of the display service, by `by`, as a part: the shape of its answer
/// (turned into JSON; one that cannot be is `failed` with `answer_unreadable`), its error's kind,
/// `no_answer` when `by` comes first, `not_asked` when it has come. The request is not sent before
/// it is waited for. (ACIB-WAYS) Beside the part, the answer turned into JSON, when there is one.
async fn read_value<V: serde::Serialize>(
    by: Instant,
    request: impl Future<Output = Result<V, IdeviceError>>,
) -> (Part, Option<serde_json::Value>) {
    match read_by(by, request).await {
        Ok(answer) => match serde_json::to_value(answer) {
            Ok(value) => (Part::answered(&value), Some(value)),
            Err(_) => (
                Part::outcome_only(PartOutcome::Failed, Some(ErrorKind::AnswerUnreadable)),
                None,
            ),
        },
        Err(part) => (part, None),
    }
}

async fn read_by<V>(
    by: Instant,
    request: impl Future<Output = Result<V, IdeviceError>>,
) -> Result<V, Part> {
    if Instant::now() >= by {
        return Err(Part::outcome_only(PartOutcome::NotAsked, None));
    }
    match tokio::time::timeout_at(by, request).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(error)) => Err(Part::outcome_only(
            PartOutcome::Failed,
            Some(bridge::service_error_kind(&error)),
        )),
        Err(_) => Err(Part::outcome_only(PartOutcome::NoAnswer, None)),
    }
}

/// Check the native plist types: an empty Data value would also become [] through JSON.
/// No session entry, key or arbitrary field of this response crosses the USB boundary.
async fn usb_status(display: &mut Display, by: Instant) -> Part {
    let status = match read_by(by, display.get_media_stream_server_status()).await {
        Ok(status) => status,
        Err(mut part) => {
            part.occupancy = Some(Occupancy::Unknown);
            return part;
        }
    };
    let fields = status.as_dictionary();
    let running = fields
        .and_then(|d| d.get("running"))
        .and_then(|v| v.as_boolean());
    let sessions = fields
        .and_then(|d| d.get("sessions"))
        .and_then(|v| v.as_array())
        .map(Vec::len);
    // Admit only the observed status envelope. Do not guess what an extra configuration
    // belongs to, or treat the list entries as authenticated session identifiers.
    let known = fields.is_some_and(|fields| {
        fields.iter().all(|(key, value)| match key.as_str() {
            "running" | "sessions" | "runDurationSeconds" => true,
            STREAM_CONFIG => {
                value.as_dictionary().is_some_and(|d| d.is_empty())
                    || value.as_array().is_some_and(Vec::is_empty)
            }
            _ => false,
        })
    });
    occupancy(running, sessions, known)
}

fn occupancy(running: Option<bool>, sessions: Option<usize>, known: bool) -> Part {
    let state = match (running, sessions, known) {
        (Some(false), Some(0), true) => Occupancy::Idle,
        (Some(true), Some(1..), true) => Occupancy::Occupied,
        _ => Occupancy::Unknown,
    };
    Part {
        outcome: PartOutcome::Answered,
        error_kind: None,
        shape: None,
        occupancy: Some(state),
        sessions,
    }
}

fn idle(status: &Part) -> bool {
    status.outcome == PartOutcome::Answered
        && status.error_kind.is_none()
        && status.occupancy == Some(Occupancy::Idle)
        && status.sessions == Some(0)
}

fn preflight_problem(status: &Part) -> Option<Problem> {
    if idle(status) {
        None
    } else if status.occupancy == Some(Occupancy::Occupied) {
        Some(Problem::StreamOccupied)
    } else {
        Some(Problem::StreamStatusUnknown)
    }
}

/// The HID service's list of surfaces, by `by`: each surface's number and usages, of its product's
/// name only that it has one, and whether the main touchscreen (257) is among them.
async fn surfaces(by: Instant, hid: &mut Hid, usb_only: bool) -> Surfaces {
    let unread = |outcome, error_kind| Surfaces {
        outcome,
        error_kind,
        surfaces: None,
        touchscreen: None,
    };
    if Instant::now() >= by {
        return unread(PartOutcome::NotAsked, None);
    }
    match tokio::time::timeout_at(by, hid.list_connected_services()).await {
        Ok(Ok(listed)) => Surfaces {
            outcome: PartOutcome::Answered,
            error_kind: None,
            touchscreen: Some(listed.iter().any(is_main_touchscreen)),
            surfaces: (!usb_only).then(|| listed.iter().map(surface).collect()),
        },
        Ok(Err(error)) => unread(
            PartOutcome::Failed,
            Some(bridge::service_error_kind(&error)),
        ),
        Err(_) => unread(PartOutcome::NoAnswer, None),
    }
}

/// Whether `listed` is the main touchscreen.
fn is_main_touchscreen(listed: &HidSurface) -> bool {
    listed.service_id == DIGITIZER_SURFACE_MAIN_TOUCHSCREEN
}

/// What a line shows of the surface `listed`.
fn surface(listed: &HidSurface) -> Surface {
    Surface {
        service_id: listed.service_id,
        usage_page: listed.primary_usage_page,
        usage: listed.primary_usage,
        product: listed.product.as_ref().map(|_| WITHHELD),
    }
}

/// `hid-probe`, read-only: in the tunnel, the display service (`display_connection`), its media
/// support information (`media_support`) and its media stream server's status (`stream_status`);
/// then the HID service (`hid_connection`) and its list of surfaces (`hid_surfaces`). Each step is
/// waited for `wait_ms`, and none after the command's deadline less a margin; a step that fails
/// is its part's word, and the steps after it go on.
pub async fn probe(target: &Target, wait_ms: u64, context: &Context) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let usb_only = target.usb_only();
    let wait = Duration::from_millis(wait_ms);
    let last = Deadlines::of(context).last;
    let by = || (Instant::now() + wait).min(last);
    context.enter(Stage::DisplayConnection);
    let (media_support, stream_status) =
        match connected::<Display>(by(), &mut tunnel, &handshake).await {
            Ok(mut display) => {
                context.enter(Stage::MediaSupport);
                let support = if usb_only {
                    match read_by(by(), display.get_media_support_info()).await {
                        Ok(_) => Part::outcome_only(PartOutcome::Answered, None),
                        Err(part) => part,
                    }
                } else {
                    read(by(), display.get_media_support_info()).await
                };
                context.enter(Stage::StreamStatus);
                let status = if usb_only {
                    usb_status(&mut display, by()).await
                } else {
                    read(by(), display.get_media_stream_server_status()).await
                };
                (support, status)
            }
            Err(part) => {
                let mut status = part.clone();
                status.occupancy = usb_only.then_some(Occupancy::Unknown);
                (part, status)
            }
        };
    context.enter(Stage::HidConnection);
    let hid_surfaces = match connected::<Hid>(by(), &mut tunnel, &handshake).await {
        Ok(mut hid) => {
            context.enter(Stage::HidSurfaces);
            surfaces(by(), &mut hid, usb_only).await
        }
        Err(part) => Surfaces {
            outcome: part.outcome,
            error_kind: part.error_kind,
            surfaces: None,
            touchscreen: None,
        },
    };
    Ok(Line::HidProbe(HidProbe {
        command: CommandName::HidProbe,
        device: (!usb_only).then_some(device.device_id),
        usb_only: usb_only.then_some(true),
        wait_ms,
        media_support,
        problem: if usb_only {
            preflight_problem(&stream_status)
        } else {
            None
        },
        stream_status,
        hid_surfaces,
        stage_ms: None,
    }))
}

/// (ACIB-WAYS) What the steps of `stream`, the gestures and `release` ask of the phone once the
/// display service is connected, one request at a time: the clock, the stages, the stream's
/// sockets and starts, its stop, the server's status, the HID service and its reports. A [`Phone`]
/// asks the phone; the tests have a screen of their own, which records each request and keeps a
/// clock of its own, so that what each way sends is held without a phone.
trait Screen {
    /// Now.
    fn now(&self) -> Instant;
    /// The command enters `stage`.
    fn enter(&mut self, stage: Stage);
    /// Returns once `at` has come (at once when it has), the stream's sockets emptied every
    /// [`DRAIN_INTERVAL`] meanwhile, their datagrams counted in `facts`.
    async fn idle_until(&mut self, at: Instant, facts: &mut StreamFacts);
    /// Count the queued datagrams in `facts`, sampling only an explicit USB video request.
    async fn drain(&mut self, facts: &mut StreamFacts);
    /// A socket inside the tunnel for the stream of `leg`, kept for the command.
    async fn bind(&mut self, leg: Leg) -> Result<(), Trouble>;
    /// The start of the stream of `leg`, on the command's one session, to its socket: once its
    /// request is built, `start_sent` in `facts`, and once it is answered the leg's own
    /// (`audio_started`, `video_started`).
    async fn start(&mut self, leg: Leg, facts: &mut StreamFacts) -> Result<(), Trouble>;
    /// Private local session used on this same control connection, never a device status field.
    fn usb_session(&self) -> Option<&str>;
    /// The display service's stop of every stream, its answer dropped unread.
    async fn stop(&mut self) -> Result<(), ErrorKind>;
    /// The display service's status of its media stream server, by `by` ([`read_value`]).
    async fn status(&mut self, by: Instant) -> (Part, Option<serde_json::Value>);
    /// Freeze the format result and the optional verification input before the stop.
    fn finish_sample(&mut self) -> (Option<VideoEvidence>, Option<DecodeInput>);
    /// The HID service connected (`hid_connection`) and its list of surfaces read
    /// (`hid_surfaces`), which must hold the main touchscreen.
    async fn touchscreen(&mut self) -> Result<(), Trouble>;
    /// `report` sent to the main touchscreen, given up when `by` comes while it is written.
    async fn send(&mut self, report: Report, by: Instant) -> Result<(), Unsent>;
}

/// The phone as a [`Screen`]: the display service's client, the tunnel and its handshake (for the
/// stream's sockets and the HID service), the stream's two sockets, the session both legs share (a
/// random UUID's text, as the library's example makes one, read into the library's own type at
/// each start), and the HID service once it listed the main touchscreen.
struct Phone<'a> {
    display: Display,
    tunnel: &'a mut AdapterHandle,
    handshake: &'a RsdHandshake,
    context: &'a Context,
    audio: Option<UdpSocketHandle>,
    video: Option<UdpSocketHandle>,
    video_sample: Option<VideoSample>,
    session: Option<String>,
    hid: Option<Hid>,
}

impl<'a> Phone<'a> {
    fn new(
        display: Display,
        tunnel: &'a mut AdapterHandle,
        handshake: &'a RsdHandshake,
        context: &'a Context,
    ) -> Self {
        Self {
            display,
            tunnel,
            handshake,
            context,
            audio: None,
            video: None,
            video_sample: None,
            session: None,
            hid: None,
        }
    }
}

impl Screen for Phone<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn enter(&mut self, stage: Stage) {
        self.context.enter(stage);
    }

    async fn idle_until(&mut self, at: Instant, facts: &mut StreamFacts) {
        loop {
            self.drain(facts).await;
            let now = Instant::now();
            if now >= at {
                break;
            }
            tokio::time::sleep_until(at.min(now + DRAIN_INTERVAL)).await;
        }
    }

    async fn drain(&mut self, facts: &mut StreamFacts) {
        facts.audio_datagrams +=
            taken(self.audio.as_ref(), self.video_sample.as_mut(), Leg::Audio).await;
        facts.video_datagrams +=
            taken(self.video.as_ref(), self.video_sample.as_mut(), Leg::Video).await;
    }

    async fn bind(&mut self, leg: Leg) -> Result<(), Trouble> {
        let unbound = |_: std::io::Error| {
            (
                Problem::StreamStartFailed,
                Some(ErrorKind::ConnectionFailed),
            )
        };
        let socket = self.tunnel.bind_udp(0).await.map_err(unbound)?;
        match leg {
            Leg::Audio => self.audio = Some(socket),
            Leg::Video => self.video = Some(socket),
        }
        Ok(())
    }

    /// As the library's example takes it, each offer describing this program as the example's
    /// does ([`call_info`]); only the USB sample reads the video answer.
    async fn start(&mut self, leg: Leg, facts: &mut StreamFacts) -> Result<(), Trouble> {
        let failed = |error: IdeviceError| {
            (
                Problem::StreamStartFailed,
                Some(bridge::service_error_kind(&error)),
            )
        };
        let socket = match leg {
            Leg::Audio => self.audio.as_ref(),
            Leg::Video => self.video.as_ref(),
        };
        let port = socket.map(|socket| socket.local_port()).ok_or((
            Problem::StreamStartFailed,
            Some(ErrorKind::ConnectionFailed),
        ))?;
        let (receiver, sender) = (
            self.tunnel.host_ip().to_string(),
            self.tunnel.peer_ip().to_string(),
        );
        // The session both legs share, made at the first start and read from its text into the
        // library's own type at each.
        let text = self
            .session
            .get_or_insert_with(|| bridge::uuid_text(bridge::random_uuid()));
        let session = identifier(text.as_str())
            .ok_or((Problem::StreamStartFailed, Some(ErrorKind::Other)))?;
        let described = call_info();
        let call = bridge::uuid_text(bridge::random_uuid()).to_uppercase();
        let answered = match leg {
            Leg::Audio => {
                let offer = build_screen_audio_offer(&call, &described).map_err(failed)?;
                let audio_start = build_start_audio_parameters(
                    &receiver,
                    port,
                    &sender,
                    AUDIO_SENDER_PORT,
                    offer,
                    CLIENT_SUPPORTED_FEATURES,
                    session,
                );
                facts.start_sent = true;
                self.display.start_media_stream(audio_start).await
            }
            Leg::Video => {
                let offer =
                    build_screen_video_offer(&call, &described, random_ssrc()).map_err(failed)?;
                let video_start = build_start_video_parameters(
                    &receiver,
                    port,
                    &sender,
                    VIDEO_SENDER_PORT,
                    offer,
                    CLIENT_SUPPORTED_FEATURES,
                    MAIN_DISPLAY,
                    session,
                );
                facts.start_sent = true;
                self.display.start_media_stream(video_start).await
            }
        };
        let answer = answered.map_err(failed)?;
        if leg == Leg::Video
            && let Some(sample) = &mut self.video_sample
        {
            sample.answer(
                answer
                    .as_dictionary()
                    .and_then(|fields| fields.get("negotiatorAnswer"))
                    .and_then(|value| value.as_data()),
            );
        }
        match leg {
            Leg::Audio => facts.audio_started = true,
            Leg::Video => facts.video_started = true,
        }
        Ok(())
    }

    fn usb_session(&self) -> Option<&str> {
        // One Phone owns one display client and one tunnel. There is no reconnect or lookup
        // between the starts and the status read that immediately precedes a USB stop.
        self.session.as_deref()
    }

    /// The library's `stop_media_stream`, which asks the display service to stop every stream
    /// (`stopAll`: idevice 0.1.68, `services/core_device/display_stream/client.rs` 59-68), one an
    /// earlier run left among them.
    async fn stop(&mut self) -> Result<(), ErrorKind> {
        match self.display.stop_media_stream().await {
            Ok(_) => Ok(()),
            Err(error) => Err(bridge::service_error_kind(&error)),
        }
    }

    async fn status(&mut self, by: Instant) -> (Part, Option<serde_json::Value>) {
        if self.video_sample.is_some() {
            (usb_status(&mut self.display, by).await, None)
        } else {
            read_value(by, self.display.get_media_stream_server_status()).await
        }
    }

    fn finish_sample(&mut self) -> (Option<VideoEvidence>, Option<DecodeInput>) {
        match &mut self.video_sample {
            Some(sample) => (Some(sample.evidence()), sample.take_decode_input()),
            None => (None, None),
        }
    }

    async fn touchscreen(&mut self) -> Result<(), Trouble> {
        self.context.enter(Stage::HidConnection);
        let mut client = connect::<Hid>(self.tunnel, self.handshake)
            .await
            .map_err(Unconnected::problem)?;
        self.context.enter(Stage::HidSurfaces);
        let listed = client.list_connected_services().await.map_err(|error| {
            (
                Problem::HidSurfacesFailed,
                Some(bridge::service_error_kind(&error)),
            )
        })?;
        if !listed.iter().any(is_main_touchscreen) {
            return Err((Problem::TouchscreenNotListed, None));
        }
        self.hid = Some(client);
        Ok(())
    }

    /// With the library's `send_multitouch`, to the main touchscreen (no HID service connected,
    /// which the steps before never leave a gesture with, is `other`).
    async fn send(&mut self, report: Report, by: Instant) -> Result<(), Unsent> {
        let Some(hid) = self.hid.as_mut() else {
            return Err(Unsent::Failed(ErrorKind::Other));
        };
        let contacts: Vec<TouchscreenContact> = report
            .contacts()
            .into_iter()
            .map(|(identity, touching, point)| TouchscreenContact {
                identity,
                touching,
                x: point.x,
                y: point.y,
            })
            .collect();
        match tokio::time::timeout_at(by, hid.send_multitouch(&contacts, None)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(Unsent::Failed(bridge::service_error_kind(&error))),
            Err(_) => Err(Unsent::Late),
        }
    }
}

/// The problem of a start, or of the steps after it before a gesture's press, that the deadline
/// cut: a start sent and not answered to the video stream's (the last leg either way),
/// `stream_start_unanswered`; else `no_time_left`.
fn cut(facts: &StreamFacts) -> Trouble {
    if facts.start_sent && !facts.video_started {
        (Problem::StreamStartUnanswered, None)
    } else {
        (Problem::NoTimeLeft, None)
    }
}

/// The start (`stream_start`): a socket inside the tunnel for each leg `streams` names, then each
/// leg started, in their order (the audio stream, then the video stream, on one session; ACIB-WAYS:
/// of `video`, the video stream alone). The USB command binds every answer to the same
/// client session. Neither an attempted start nor one answered leg permits a global stop.
async fn start_stream<S: Screen>(
    screen: &mut S,
    facts: &mut StreamFacts,
    streams: Streams,
    mut usb_session: Option<&mut String>,
) -> Result<(), Trouble> {
    screen.enter(Stage::StreamStart);
    for &leg in streams.legs() {
        screen.bind(leg).await?;
    }
    for &leg in streams.legs() {
        screen.start(leg, facts).await?;
        if let Some(owner) = usb_session.as_deref_mut() {
            let current = screen
                .usb_session()
                .filter(|id| !id.is_empty())
                .ok_or((Problem::StreamOwnershipUnconfirmed, None))?;
            if owner.is_empty() {
                owner.push_str(current);
            } else if owner.as_str() != current {
                return Err((Problem::StreamOwnershipUnconfirmed, None));
            }
        }
    }
    Ok(())
}

/// The stop (`stream_stop`), once a start was sent, by `by` ([`stop_every_stream`]). Nothing when
/// no start was sent.
async fn stop_stream<S: Screen>(
    screen: &mut S,
    facts: &mut StreamFacts,
    by: Instant,
) -> Option<Trouble> {
    if !facts.start_sent {
        return None;
    }
    stop_every_stream(screen, facts, by).await
}

/// (ACIB-FRONT) The stop of [`stop_stream`], sent whether or not this command's own start was: the
/// display service's stop of every stream, its answer dropped unread; the problem of a stop that
/// failed or was not answered in time.
async fn stop_every_stream<S: Screen>(
    screen: &mut S,
    facts: &mut StreamFacts,
    by: Instant,
) -> Option<Trouble> {
    screen.drain(facts).await;
    let trouble = stop_once(screen, facts, by).await;
    screen.drain(facts).await;
    trouble
}

/// The USB caller has just checked the same connection. Do not wait on a drain or make
/// another request between that decision and its one stop attempt.
async fn stop_once<S: Screen>(
    screen: &mut S,
    facts: &mut StreamFacts,
    by: Instant,
) -> Option<Trouble> {
    screen.enter(Stage::StreamStop);
    let trouble = if screen.now() >= by {
        Some((Problem::StreamStopUnanswered, None))
    } else {
        match tokio::time::timeout_at(by, screen.stop()).await {
            Ok(Ok(())) => None,
            Ok(Err(kind)) => {
                facts.stop_error_kind = Some(kind);
                Some((Problem::StreamStopFailed, Some(kind)))
            }
            Err(_) => Some((Problem::StreamStopUnanswered, None)),
        }
    };
    facts.stopped = Some(trouble.is_none());
    trouble
}

/// (ACIB-WAYS) The member of the display service's status that holds the negotiated stream: the
/// library's description of the request (idevice 0.1.68, `services/core_device/display_stream/
/// client.rs`, `get_media_stream_server_status`) says the status holds the whole negotiated
/// `streamConfig` while a session is on.
const STREAM_CONFIG: &str = "streamConfig";

/// (ACIB-WAYS) Whether the display service's status, its answer turned into JSON, says a stream is
/// on: it is a dictionary whose member [`STREAM_CONFIG`] is a dictionary or a list that is not
/// empty. Anything else (no such member, an empty one, a null, an answer that is no dictionary)
/// does not say so. Read from the library's description alone: what the phone answers while a
/// stream another run left is on is to be seen on the phone (README).
fn stream_on(status: &serde_json::Value) -> bool {
    match status.get(STREAM_CONFIG) {
        Some(serde_json::Value::Object(members)) => !members.is_empty(),
        Some(serde_json::Value::Array(items)) => !items.is_empty(),
        _ => false,
    }
}

/// The datagrams `socket` holds now, counted and, on the USB video socket alone, sampled: each
/// one ready is taken; when none is, the task yields once (the tunnel's own task may hold more)
/// and takes on, and stops at the next that is not ready, or at [`MOST_TAKEN`].
async fn taken(
    socket: Option<&UdpSocketHandle>,
    mut sample: Option<&mut VideoSample>,
    leg: Leg,
) -> u64 {
    let Some(socket) = socket else {
        return 0;
    };
    let mut count = 0;
    let mut yielded = false;
    while count < MOST_TAKEN {
        match tokio::time::timeout(Duration::ZERO, socket.recv()).await {
            Ok(Ok(datagram)) => {
                if leg == Leg::Video
                    && let Some(sample) = &mut sample
                {
                    sample.datagram(&datagram.data);
                }
                count += 1;
                yielded = false;
            }
            Ok(Err(_)) => {
                if let Some(sample) = &mut sample {
                    sample.read_failed();
                }
                break;
            }
            Err(_) if yielded => break,
            Err(_) => {
                tokio::task::yield_now().await;
                yielded = true;
            }
        }
    }
    count
}

/// An identifier in the library's own type `T` (the UUID of a media session), read from `text`, the
/// text of a random UUID.
fn identifier<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.parse().ok()
}

/// A random synchronization source of the video offer (the example's: any value, `acib` sends no
/// RTCP: `coredevice_stream.rs` 102-104).
fn random_ssrc() -> u32 {
    let bytes = bridge::random_uuid();
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// How this program describes itself in an offer ([`CONTROLLER_MODEL`]).
fn call_info() -> CallInfoBlob {
    CallInfoBlob {
        call_id: 0,
        client_version: 1,
        device_type: CONTROLLER_MODEL.to_owned(),
        framework_version: CONTROLLER_FRAMEWORK.to_owned(),
        os_version: CONTROLLER_SYSTEM.to_owned(),
        device_name: None,
        audio_device_uid: None,
    }
}

/// `stream`: in the tunnel, the display service (`display_connection`); then [`streamed`].
pub async fn stream(
    target: &Target,
    hold_ms: u64,
    ways: StreamWays,
    verify_decode: bool,
    context: &Context,
) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = stream_line(device.device_id, hold_ms, ways, target.usb_only());
    line.decode = verify_decode.then(DecodeEvidence::default);
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Stream(line));
        }
    };
    let mut phone = Phone::new(display, &mut tunnel, &handshake, context);
    phone.video_sample = target.usb_only().then(|| VideoSample::new(verify_decode));
    if target.usb_only() {
        // Keep a partial receipt even if a step overruns its own wait. This margin is
        // inside the command deadline and outside every read/stop/decode deadline.
        let by = deadlines.last + LAST_MARGIN / 2;
        if tokio::time::timeout_at(by, streamed(&mut phone, ways, deadlines, &mut line))
            .await
            .is_err()
        {
            line.problem.get_or_insert(Problem::DeadlinePassed);
        }
    } else {
        streamed(&mut phone, ways, deadlines, &mut line).await;
    }
    Ok(Line::Stream(line))
}

/// The line of `stream` before its steps: (ACIB-WAYS) naming `streams` when it is not the default,
/// and `leave_on` when it was given.
fn stream_line(device: u32, hold_ms: u64, ways: StreamWays, usb_only: bool) -> StreamLine {
    StreamLine {
        command: CommandName::Stream,
        device: (!usb_only).then_some(device),
        usb_only: usb_only.then_some(true),
        hold_ms,
        streams: gesture::unless_default(ways.streams),
        leave_on: ways.leave_on.then_some(true),
        held_ms: None,
        stream: StreamFacts::default(),
        preflight: None,
        video_evidence: None,
        cleanup: usb_only.then(|| UsbSettlement::NotStarted.into()),
        decode: None,
        status: None,
        stopped_status: None,
        problem: None,
        error_kind: None,
        stage_ms: None,
    }
}

/// `stream`'s steps once the display service is connected: the stream started ([`start_stream`],
/// of the legs `ways` names) by the deadline less the reserve; held `hold_ms` (`stream_hold`, no
/// later than that); the server's status read (`stream_status`); the stream stopped (`stream_stop`)
/// and the status read again (`stopped_status`). USB requires the ownership check in
/// [`finish_usb`]; the legacy paths retain their own start/stop rules.
/// (ACIB-WAYS) With `--leave-on`, a stream started whole is left on once its status is read: no
/// stop is sent, `stopped` is false and the status is not read again; a start that failed or was
/// cut is stopped as ever.
async fn streamed<S: Screen>(
    screen: &mut S,
    ways: StreamWays,
    deadlines: Deadlines,
    line: &mut StreamLine,
) {
    let usb_only = line.usb_only == Some(true);
    let mut owner = String::new();
    let mut decode_input = None;
    if usb_only {
        screen.enter(Stage::StreamPreflight);
        let status = screen.status(deadlines.gesture).await.0;
        line.problem = preflight_problem(&status);
        line.preflight = Some(status);
        if line.problem.is_some() {
            return;
        }
    }
    let started = if screen.now() >= deadlines.gesture {
        Err((Problem::NoTimeLeft, None))
    } else {
        if usb_only {
            line.cleanup = Some(UsbSettlement::Interrupted.into());
        }
        tokio::time::timeout_at(
            deadlines.gesture,
            start_stream(
                screen,
                &mut line.stream,
                ways.streams,
                usb_only.then_some(&mut owner),
            ),
        )
        .await
        .unwrap_or_else(|_| Err(cut(&line.stream)))
    };
    if started.is_ok() {
        screen.enter(Stage::StreamHold);
        let holding = screen.now();
        let until = (holding + Duration::from_millis(line.hold_ms)).min(deadlines.gesture);
        screen.idle_until(until, &mut line.stream).await;
        line.held_ms = Some(whole_milliseconds(
            screen.now().saturating_duration_since(holding),
        ));
        if usb_only {
            (line.video_evidence, decode_input) = screen.finish_sample();
            if !line.video_evidence.as_ref().is_some_and(|evidence| {
                evidence.confirmed() && evidence.sampled_datagrams() <= line.stream.video_datagrams
            }) || (line.decode.is_some()
                && !decode_input.as_ref().is_some_and(DecodeInput::complete))
            {
                line.problem = Some(Problem::VideoEvidenceIncomplete);
            }
        }
        screen.enter(Stage::StreamStatus);
        line.status = Some(screen.status(deadlines.lift).await.0);
    }
    if usb_only {
        if let Err((problem, kind)) = started {
            line.problem = Some(problem);
            line.error_kind = kind;
            line.cleanup = Some(
                if line.stream.start_sent {
                    UsbSettlement::Withheld
                } else {
                    UsbSettlement::NotStarted
                }
                .into(),
            );
            return;
        }
        finish_usb(screen, ways.streams, &owner, deadlines, line).await;
        if line.problem.is_none() && line.decode.is_some() {
            screen.enter(Stage::VideoDecode);
            let evidence = DecodeEvidence::verify(decode_input, deadlines.last.into_std());
            if !evidence.confirmed() {
                line.problem = Some(Problem::VideoDecodeFailed);
            }
            line.decode = Some(evidence);
        }
        return;
    }

    let left_on = ways.leave_on && started.is_ok();
    let stopped = if left_on {
        line.stream.stopped = Some(false);
        None
    } else {
        stop_stream(screen, &mut line.stream, deadlines.stop).await
    };
    if line.stream.start_sent && !left_on {
        screen.enter(Stage::StoppedStatus);
        line.stopped_status = Some(screen.status(deadlines.last).await.0);
    }
    (line.problem, line.error_kind) = split(started.err().or(stopped));
}

/// Only for an independently authorized, installation-exclusive media window. This operation
/// cannot acquire that authority. No server-side session token or selective stop is assumed.
async fn finish_usb<S: Screen>(
    screen: &mut S,
    streams: Streams,
    owner: &str,
    deadlines: Deadlines,
    line: &mut StreamLine,
) {
    line.cleanup = Some(UsbSettlement::Withheld.into());
    let same = !owner.is_empty() && screen.usb_session() == Some(owner);
    let started = line.stream.start_sent
        && line.stream.video_started
        && line.stream.audio_started == (streams == Streams::AudioVideo);
    if !same || !started {
        line.problem
            .get_or_insert(Problem::StreamOwnershipUnconfirmed);
        return;
    }
    if line.status.as_ref().is_some_and(idle) {
        line.cleanup = Some(UsbSettlement::AlreadyIdle.into());
        line.problem
            .get_or_insert(Problem::StreamActivityUnconfirmed);
        return;
    }
    let active = line.status.as_ref().is_some_and(|status| {
        status.outcome == PartOutcome::Answered
            && status.error_kind.is_none()
            && status.occupancy == Some(Occupancy::Occupied)
            && status.sessions == Some(streams.legs().len())
    });
    if !active {
        line.problem
            .get_or_insert(Problem::StreamActivityUnconfirmed);
        return;
    }
    if line.problem.is_some()
        || !line.preflight.as_ref().is_some_and(idle)
        || !line
            .video_evidence
            .as_ref()
            .is_some_and(VideoEvidence::confirmed)
    {
        line.problem
            .get_or_insert(Problem::StreamOwnershipUnconfirmed);
        return;
    }
    if screen.now() >= deadlines.stop {
        line.problem = Some(Problem::StreamStopUnanswered);
        return;
    }
    line.cleanup = Some(UsbSettlement::StopUnconfirmed.into());
    if let Some((problem, kind)) = stop_once(screen, &mut line.stream, deadlines.stop).await {
        line.problem = Some(problem);
        line.error_kind = kind;
        return;
    }
    line.cleanup = Some(UsbSettlement::IdleUnconfirmed.into());
    screen.enter(Stage::StoppedStatus);
    let after = screen.status(deadlines.last).await.0;
    if idle(&after) && screen.usb_session() == Some(owner) {
        line.cleanup = Some(UsbSettlement::ConfirmedIdle.into());
    } else {
        line.problem = Some(Problem::StreamIdleUnconfirmed);
    }
    line.stopped_status = Some(after);
}

/// The problem and the error's kind of `trouble`, apart.
fn split(trouble: Option<Trouble>) -> (Option<Problem>, Option<ErrorKind>) {
    match trouble {
        None => (None, None),
        Some((problem, kind)) => (Some(problem), kind),
    }
}

/// The steps of a gesture before its press, all by the gesture's deadline: the stream started
/// ([`start_stream`], of the legs `streams` names), held [`STREAM_SETTLE`] (`stream_settle`), the
/// HID service connected (`hid_connection`) and its list of surfaces read (`hid_surfaces`), which
/// must hold the main touchscreen ([`Screen::touchscreen`]).
async fn prepare<S: Screen>(
    screen: &mut S,
    facts: &mut StreamFacts,
    streams: Streams,
) -> Result<(), Trouble> {
    start_stream(screen, facts, streams, None).await?;
    screen.enter(Stage::StreamSettle);
    let settled = screen.now() + STREAM_SETTLE;
    screen.idle_until(settled, facts).await;
    screen.touchscreen().await
}

/// The HID service of a [`Screen`] as the runner's pad: its clock from `epoch`; its waits empty
/// the stream's sockets; each report sent to the main touchscreen ([`Screen::send`]), given up when
/// its deadline has come or comes while it is written; each phase entered as its stage
/// (`release_all`, `gesture`, `release`).
struct OnScreen<'a, S> {
    screen: &'a mut S,
    facts: &'a mut StreamFacts,
    epoch: Instant,
}

impl<S: Screen> Pad for OnScreen<'_, S> {
    fn now(&self) -> Duration {
        self.screen.now().saturating_duration_since(self.epoch)
    }

    fn enter(&mut self, phase: Phase) {
        self.screen.enter(match phase {
            Phase::Clearing => Stage::ReleaseAll,
            Phase::Pressing => Stage::Gesture,
            Phase::Lifting => Stage::Release,
        });
    }

    async fn wait_until(&mut self, at: Duration) {
        self.screen.idle_until(self.epoch + at, self.facts).await;
    }

    async fn send(&mut self, report: Report, by: Duration) -> Result<(), Unsent> {
        let by = self.epoch + by;
        if self.screen.now() > by {
            return Err(Unsent::Late);
        }
        self.screen.send(report, by).await
    }
}

/// `tap`, `long-tap`, `swipe` and `drag`: in the tunnel, the display service
/// (`display_connection`); then [`touched`]. The line names the problem of the first step that
/// failed, a lift not sent before any other, and the stop's only when nothing before it failed.
pub async fn touch(
    target: &Target,
    request: &TouchRequest,
    context: &Context,
) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = touch_line(device.device_id, request);
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Touch(line));
        }
    };
    let mut phone = Phone::new(display, &mut tunnel, &handshake, context);
    touched(&mut phone, request, deadlines, &mut line).await;
    Ok(Line::Touch(line))
}

/// The line of a gesture before its steps: (ACIB-WAYS) naming each way that is not the default.
fn touch_line(device: u32, request: &TouchRequest) -> Touch {
    let ways = request.ways;
    Touch {
        command: request.command,
        device,
        frame: request.frame,
        orientation: request.orientation,
        points: request.gesture.points(),
        planned_ms: request.repeat.span_ms(&request.gesture),
        repeat: (request.repeat.count > 1).then_some(request.repeat.count),
        streams: gesture::unless_default(ways.streams),
        clearing: gesture::unless_default(ways.clearing),
        stream_way: gesture::unless_default(ways.stream),
        stream_status: None,
        gesture: None,
        stream: StreamFacts::default(),
        problem: None,
        error_kind: None,
        stage_ms: None,
    }
}

/// A gesture's steps once the display service is connected: by the gesture's deadline the steps
/// before the press ([`prepare`]); then the gesture through `gesture.rs`'s runner
/// ([`gesture::perform_with`]: the clearing, the touches, the lift however they ended); then the
/// stream stopped, whatever came before ([`stop_stream`]). (ACIB-WAYS) Of `tap --repeat` the
/// presses are all sent in this one gesture, the stream started once before them and stopped once
/// after; of `--streams video` the
/// stream is the video stream alone; of `--clearing off` the runner sends no clearing; of
/// `--stream kept` no stream is started or stopped: in place of the start and the settle, the
/// display service's status is read (`stream_status`, by the gesture's deadline), and only when it
/// says a stream is on ([`stream_on`]) is the HID service connected and the gesture sent; when it
/// does not, `stream_not_on`, and when it was not read, its part says why; either way not one
/// report is sent.
async fn touched<S: Screen>(
    screen: &mut S,
    request: &TouchRequest,
    deadlines: Deadlines,
    line: &mut Touch,
) {
    let ways = request.ways;
    let mut facts = StreamFacts::default();
    // The steps before the press: `Err(None)` when a status not read stops them, its part on the
    // line saying why.
    let prepared: Result<(), Option<Trouble>> = if screen.now() >= deadlines.gesture {
        Err(Some((Problem::NoTimeLeft, None)))
    } else if ways.stream == StreamWay::Kept {
        screen.enter(Stage::StreamStatus);
        let (status, answer) = screen.status(deadlines.gesture).await;
        line.stream_status = Some(status);
        match answer.as_ref().map(stream_on) {
            None => Err(None),
            Some(false) => Err(Some((Problem::StreamNotOn, None))),
            Some(true) => tokio::time::timeout_at(deadlines.gesture, screen.touchscreen())
                .await
                .unwrap_or(Err((Problem::NoTimeLeft, None)))
                .map_err(Some),
        }
    } else {
        let steps = prepare(screen, &mut facts, ways.streams);
        tokio::time::timeout_at(deadlines.gesture, steps)
            .await
            .unwrap_or_else(|_| Err(cut(&facts)))
            .map_err(Some)
    };
    let ready = prepared.is_ok();
    let mut trouble = prepared.err().flatten();
    if ready {
        let epoch = screen.now();
        let mut pad = OnScreen {
            screen: &mut *screen,
            facts: &mut facts,
            epoch,
        };
        let performed = gesture::perform_with(
            &mut pad,
            &request.gesture,
            deadlines.gesture.saturating_duration_since(epoch),
            deadlines.lift.saturating_duration_since(epoch),
            ways.clearing,
            request.repeat,
        )
        .await;
        trouble = performed.problem();
        line.gesture = Some(performed);
    }
    // Of `kept` no start was sent, so no stop is.
    let stopped = stop_stream(screen, &mut facts, deadlines.stop).await;
    line.stream = facts;
    (line.problem, line.error_kind) = split(trouble.or(stopped));
}

/// (ACIB-FRONT) `release`: what ends a gesture, and no gesture. In the tunnel, the display service
/// (`display_connection`); then [`released`]. Nothing pressed and no stream left on is the same
/// run, answered alike. The line names the problem of the first step that failed, the stop's only
/// when nothing before it failed.
pub async fn release(
    target: &Target,
    streams: Streams,
    context: &Context,
) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = release_line(device.device_id, streams);
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Release(line));
        }
    };
    let mut phone = Phone::new(display, &mut tunnel, &handshake, context);
    released(&mut phone, streams, deadlines, &mut line).await;
    Ok(Line::Release(line))
}

/// The line of `release` before its steps: (ACIB-WAYS) naming `streams` when it is not the default.
fn release_line(device: u32, streams: Streams) -> ReleaseLine {
    ReleaseLine {
        command: CommandName::Release,
        device,
        streams: gesture::unless_default(streams),
        cleared: false,
        clear_error_kind: None,
        stream: StreamFacts::default(),
        stopped_status: None,
        problem: None,
        error_kind: None,
        stage_ms: None,
    }
}

/// `release`'s steps once the display service is connected: as a gesture takes them, by the
/// gesture's deadline, the steps before the press ([`prepare`]: a stream of its own started,
/// ACIB-WAYS: of the legs `streams` names, for the phone drops a synthetic touch while no stream is
/// on, so the clearing reaches it whether or not an earlier run left a stream on); then the
/// clearing alone (`release_all`: every contact identity, 0 to 4, lifted, by the lift's deadline:
/// [`gesture::release_all`]); then the stop of every stream (`stream_stop`, sent whether or not
/// this command's own start was: [`stop_every_stream`]) and the status read again
/// (`stopped_status`).
async fn released<S: Screen>(
    screen: &mut S,
    streams: Streams,
    deadlines: Deadlines,
    line: &mut ReleaseLine,
) {
    let mut facts = StreamFacts::default();
    let prepared = if screen.now() >= deadlines.gesture {
        Err((Problem::NoTimeLeft, None))
    } else {
        let steps = prepare(screen, &mut facts, streams);
        tokio::time::timeout_at(deadlines.gesture, steps)
            .await
            .unwrap_or_else(|_| Err(cut(&facts)))
    };
    let mut trouble = prepared.err();
    if trouble.is_none() {
        let epoch = screen.now();
        let mut pad = OnScreen {
            screen: &mut *screen,
            facts: &mut facts,
            epoch,
        };
        let by = deadlines.lift.saturating_duration_since(epoch);
        let cleared = gesture::release_all(&mut pad, by).await;
        line.cleared = cleared.cleared;
        line.clear_error_kind = cleared.error_kind;
        trouble = cleared.problem();
    }
    let stopped = stop_every_stream(screen, &mut facts, deadlines.stop).await;
    screen.enter(Stage::StoppedStatus);
    line.stopped_status = Some(screen.status(deadlines.last).await.0);
    line.stream = facts;
    (line.problem, line.error_kind) = split(trouble.or(stopped));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{self, Request};
    use Asked::{Bind, Start, Status, Stop, Touchscreen};

    /// A request the tests' screen was asked, in its order.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Asked {
        Bind(Leg),
        Start(Leg),
        Stop,
        Status,
        Touchscreen,
    }

    /// A screen of the tests (ACIB-WAYS): a clock of its own (`base` and the time `passed`, which
    /// only its waits move on), each request it was asked, each stage entered and each report sent
    /// with the time it was sent at (`sent_at`, from `base`); every request answered, its status
    /// with `status` (`None`: a read the connection failed).
    struct TestScreen {
        base: Instant,
        passed: Duration,
        status: Option<serde_json::Value>,
        usb_statuses: std::collections::VecDeque<Part>,
        video: Option<VideoEvidence>,
        decode_input: Option<DecodeInput>,
        session: Option<&'static str>,
        replace_control: bool,
        fail_start: Option<Leg>,
        fail_stop: bool,
        asked: Vec<Asked>,
        stages: Vec<Stage>,
        sent: Vec<Report>,
        sent_at: Vec<Duration>,
    }

    impl TestScreen {
        fn new(status: Option<serde_json::Value>) -> Self {
            Self {
                base: Instant::now(),
                passed: Duration::ZERO,
                status,
                usb_statuses: Default::default(),
                video: None,
                decode_input: None,
                session: Some("local"),
                replace_control: false,
                fail_start: None,
                fail_stop: false,
                asked: Vec::new(),
                stages: Vec::new(),
                sent: Vec::new(),
                sent_at: Vec::new(),
            }
        }

        /// The instants of a command of 30 s that started at `base`, as [`Deadlines::of`] reads
        /// them.
        fn deadlines(&self) -> Deadlines {
            let end = self.base + Duration::from_secs(30);
            let before = |ms: u64| end - Duration::from_millis(ms);
            Deadlines {
                gesture: before(gesture::RESERVE_MS),
                lift: before(gesture::STOP_RESERVE_MS + gesture::LINE_MARGIN_MS),
                stop: before(gesture::LINE_MARGIN_MS),
                last: end - LAST_MARGIN,
            }
        }
    }

    impl Screen for TestScreen {
        fn now(&self) -> Instant {
            self.base + self.passed
        }

        fn enter(&mut self, stage: Stage) {
            self.stages.push(stage);
        }

        async fn idle_until(&mut self, at: Instant, facts: &mut StreamFacts) {
            if let Some(video) = self.video {
                facts.video_datagrams = video.sampled_datagrams();
            }
            self.passed = self.passed.max(at.saturating_duration_since(self.base));
        }

        async fn drain(&mut self, _facts: &mut StreamFacts) {}

        async fn bind(&mut self, leg: Leg) -> Result<(), Trouble> {
            self.asked.push(Bind(leg));
            Ok(())
        }

        async fn start(&mut self, leg: Leg, facts: &mut StreamFacts) -> Result<(), Trouble> {
            self.asked.push(Start(leg));
            facts.start_sent = true;
            if self.fail_start == Some(leg) {
                return Err((
                    Problem::StreamStartFailed,
                    Some(ErrorKind::ConnectionFailed),
                ));
            }
            match leg {
                Leg::Audio => facts.audio_started = true,
                Leg::Video => facts.video_started = true,
            }
            Ok(())
        }

        fn usb_session(&self) -> Option<&str> {
            self.session
        }

        async fn stop(&mut self) -> Result<(), ErrorKind> {
            self.asked.push(Stop);
            if self.fail_stop {
                return Err(ErrorKind::ConnectionFailed);
            }
            Ok(())
        }

        async fn status(&mut self, _by: Instant) -> (Part, Option<serde_json::Value>) {
            self.asked.push(Status);
            if self.replace_control && self.stages.last() == Some(&Stage::StreamStatus) {
                self.session = Some("replacement");
            }
            if let Some(part) = self.usb_statuses.pop_front() {
                return (part, None);
            }
            match &self.status {
                Some(value) => (Part::answered(value), Some(value.clone())),
                None => (
                    Part::outcome_only(PartOutcome::Failed, Some(ErrorKind::ConnectionFailed)),
                    None,
                ),
            }
        }

        fn finish_sample(&mut self) -> (Option<VideoEvidence>, Option<DecodeInput>) {
            (self.video, self.decode_input.take())
        }

        async fn touchscreen(&mut self) -> Result<(), Trouble> {
            self.asked.push(Touchscreen);
            Ok(())
        }

        async fn send(&mut self, report: Report, _by: Instant) -> Result<(), Unsent> {
            self.sent.push(report);
            self.sent_at.push(self.passed);
            Ok(())
        }
    }

    /// `future` run to its end on a current-thread runtime of its own, its timer on for the
    /// deadlines the steps keep (none comes: the screen answers at once and its clock is its own).
    fn on_a_runtime<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// The request of a command line that parses.
    fn parsed(line: &[&str]) -> Request {
        let arguments: Vec<String> = line.iter().map(|argument| (*argument).to_owned()).collect();
        args::parse(&arguments)
            .unwrap_or_else(|| panic!("{line:?} parses"))
            .request
    }

    /// A tap at 10,10 of a 750x1334 portrait frame, `ways` added to its command line.
    fn tap(ways: &[&str]) -> TouchRequest {
        let mut line = vec![
            "tap",
            "--device",
            "4",
            "--frame",
            "750x1334",
            "--orientation",
            "portrait",
            "--at",
            "10,10",
        ];
        line.extend_from_slice(ways);
        match parsed(&line) {
            Request::Touch { touch, .. } => touch,
            other => panic!("not a gesture: {other:?}"),
        }
    }

    /// The line of the gesture `request` run against `screen`.
    fn touched_on(screen: &mut TestScreen, request: &TouchRequest) -> Touch {
        let mut line = touch_line(4, request);
        let deadlines = screen.deadlines();
        on_a_runtime(touched(screen, request, deadlines, &mut line));
        line
    }

    /// The line of `stream`'s command line `line` run against a screen whose status is `{}`, and
    /// the screen.
    fn streamed_on(line: &[&str]) -> (TestScreen, StreamLine) {
        let Request::Stream { hold_ms, ways, .. } = parsed(line) else {
            panic!("not a stream: {line:?}");
        };
        let mut screen = TestScreen::new(Some(serde_json::json!({})));
        let mut answer = stream_line(4, hold_ms, ways, false);
        let deadlines = screen.deadlines();
        on_a_runtime(streamed(&mut screen, ways, deadlines, &mut answer));
        (screen, answer)
    }

    /// The line as JSON.
    fn value<T: serde::Serialize>(line: &T) -> serde_json::Value {
        serde_json::to_value(line).expect("a line serializes")
    }

    /// (ACIB-WAYS) `--streams video`: one socket and one start, the video stream's, no audio
    /// socket and no audio start, of a gesture, of `stream` and of `release` alike; the stream's
    /// `audio_started` false and `video_started` true, stopped as ever, no problem (status 0); the
    /// line names `streams` `video`. Without the option a gesture asks what it asked before (both
    /// sockets, the audio start, the video start, the HID service, the stop; the clearing, the
    /// press, the lift) and its line names no way.
    #[test]
    fn streams_video_starts_the_video_stream_alone() {
        let default = tap(&[]);
        let press = default.gesture.press;
        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &default);
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Touchscreen,
                Stop,
            ]
        );
        assert_eq!(
            screen.sent,
            [Report::LiftAll, Report::Touch(press), Report::Lift(press)]
        );
        assert_eq!(
            screen.stages,
            [
                Stage::StreamStart,
                Stage::StreamSettle,
                Stage::ReleaseAll,
                Stage::Gesture,
                Stage::Release,
                Stage::StreamStop,
            ]
        );
        assert!(line.stream.audio_started && line.stream.video_started);
        assert_eq!(line.problem, None);
        let shown = value(&line);
        for member in ["streams", "clearing", "stream_way", "stream_status"] {
            assert!(shown.get(member).is_none(), "{member} in {shown}");
        }

        let video = tap(&["--streams", "video"]);
        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &video);
        assert_eq!(
            screen.asked,
            [Bind(Leg::Video), Start(Leg::Video), Touchscreen, Stop]
        );
        assert_eq!(
            screen.sent,
            [Report::LiftAll, Report::Touch(press), Report::Lift(press)]
        );
        assert!(line.stream.start_sent);
        assert!(!line.stream.audio_started && line.stream.video_started);
        assert_eq!(line.stream.stopped, Some(true));
        assert_eq!(line.problem, None);
        assert!(Line::Touch(line.clone()).answered());
        let shown = value(&line);
        assert_eq!(shown["streams"], "video");
        assert_eq!(shown["stream"]["audio_started"], false);
        assert_eq!(shown["stream"]["video_started"], true);

        let (screen, line) = streamed_on(&["stream", "--device", "4", "--streams", "video"]);
        assert_eq!(
            screen.asked,
            [Bind(Leg::Video), Start(Leg::Video), Status, Stop, Status]
        );
        assert!(!line.stream.audio_started && line.stream.video_started);
        assert_eq!(line.streams, Some(Streams::Video));
        assert_eq!(line.problem, None);
        let legacy = value(&line);
        assert_eq!(legacy["device"], 4);
        for key in [
            "usb_only",
            "preflight",
            "video_evidence",
            "decode",
            "cleanup",
        ] {
            assert!(legacy.get(key).is_none());
        }

        // USB evidence is opt-in and must not start, stop or touch a busy or uncertain screen.
        let ways = StreamWays {
            streams: Streams::Video,
            leave_on: false,
        };
        let idle = occupancy(Some(false), Some(0), true);
        let busy = occupancy(Some(true), Some(1), true);
        for (status, problem) in [
            (busy.clone(), Problem::StreamOccupied),
            (occupancy(None, Some(0), true), Problem::StreamStatusUnknown),
            (
                occupancy(Some(false), None, true),
                Problem::StreamStatusUnknown,
            ),
            (
                occupancy(Some(false), Some(1), true),
                Problem::StreamStatusUnknown,
            ),
            (
                occupancy(Some(false), Some(0), false),
                Problem::StreamStatusUnknown,
            ),
            (
                Part::outcome_only(PartOutcome::NoAnswer, None),
                Problem::StreamStatusUnknown,
            ),
        ] {
            let mut screen = TestScreen::new(None);
            screen.usb_statuses.push_back(status);
            let mut answer = stream_line(4, 100, ways, true);
            let deadlines = screen.deadlines();
            on_a_runtime(streamed(&mut screen, ways, deadlines, &mut answer));
            assert_eq!(screen.asked, [Status]);
            assert_eq!(answer.problem, Some(problem));
            assert_eq!(answer.cleanup, Some(UsbSettlement::NotStarted.into()));
            assert!(!Line::Stream(answer).answered());
        }

        // This tests framing, not decodability. The fixture supplies an already parsed screen
        // group; a missing answer, PT 123 or parameter sets alone must not pass.
        let packet = |seq: u8, pt: u8, nal: u8| {
            let mut bytes = [0_u8; 16];
            bytes[..4].copy_from_slice(&[0x80, pt, 0, seq]);
            bytes[11..].copy_from_slice(&[7, nal << 1, 1, 0x80, 1]);
            bytes
        };
        let group = idevice::services::core_device::MediaNegotiationBlob::video_offer(7);
        let mut unknown = VideoSample::default();
        unknown.answer(Some(&[1, 2, 3]));
        let mut unsupported = VideoSample::default();
        unsupported.negotiated(&group);
        unsupported.datagram(&packet(1, 123, 32));
        assert!(!unsupported.evidence().confirmed());
        let mut sample = VideoSample::default();
        sample.negotiated(&group);
        let no_packets = sample.evidence();
        // The reported source of the first SR matches. Every later record must still be
        // checked, including records received after the sample has its marked picture.
        use idevice::services::core_device::display_stream::{
            ReportBlock, build_receiver_report, build_sdes,
        };
        let mut report = [0_u8; 28];
        report[..4].copy_from_slice(&[0x80, 200, 0, 6]);
        report[7] = 7;
        let mut control = report.to_vec();
        control.extend(build_sdes(7, "video"));
        sample.datagram(&control);
        for sample in [&mut sample, &mut unknown] {
            sample.datagram(&packet(1, 100, 32));
            sample.datagram(&packet(2, 100, 33));
            sample.datagram(&packet(3, 100, 34));
        }
        let no_picture = sample.evidence();
        sample.datagram(&packet(4, 100 | 0x80, 19));
        unknown.datagram(&packet(4, 100 | 0x80, 19));
        assert!(!unknown.evidence().confirmed());
        let padded = [0xa0, 201, 0, 2, 0, 0, 0, 7, 0, 0, 0, 4];
        sample.datagram(&[control.as_slice(), &padded].concat());
        let headers = sample.evidence();
        assert!(headers.confirmed());
        assert_eq!(value(&headers)["rtcp_packets"], 1);
        let mut other_report = report;
        other_report[7] = 8;
        let mut wrong_count = report;
        wrong_count[0] = 0x81;
        let bye = [0x81, 203, 0, 1, 0, 0, 0, 7];
        let mut mixed_sdes = build_sdes(7, "video");
        mixed_sdes.extend_from_slice(&build_sdes(8, "other")[4..]);
        mixed_sdes[..4].copy_from_slice(&[0x82, 202, 0, 6]); // Two 12-byte chunks.
        let rejected = [
            bye.to_vec(),
            other_report.to_vec(),
            wrong_count.to_vec(),
            mixed_sdes,
            build_receiver_report(
                7,
                &[ReportBlock {
                    source_ssrc: 8,
                    ..ReportBlock::default()
                }],
            ),
            report[..8].to_vec(),
            vec![0x80, 201, 0],
            [padded.as_slice(), &report].concat(),
        ]
        .map(|tail| {
            let mut observed = VideoSample::default();
            observed.negotiated(&group);
            observed.datagram(&packet(1, 100, 32));
            observed.datagram(&packet(2, 100, 33));
            observed.datagram(&packet(3, 100, 34));
            observed.datagram(&packet(4, 100 | 0x80, 19));
            assert!(observed.evidence().confirmed());
            observed.datagram(&[control.as_slice(), &tail].concat());
            observed.read_failed();
            let evidence = observed.evidence();
            assert_eq!(value(&evidence)["sample"], "unverified_source");
            evidence
        });
        let mut foreign = packet(5, 100, 1);
        foreign[11] = 8;
        sample.datagram(&foreign);
        let changed = sample.evidence();
        assert!(!changed.confirmed());
        for (video, active, after, problem, settlement) in [
            (
                no_packets,
                busy.clone(),
                idle.clone(),
                Some(Problem::VideoEvidenceIncomplete),
                UsbSettlement::Withheld,
            ),
            (
                no_picture,
                busy.clone(),
                idle.clone(),
                Some(Problem::VideoEvidenceIncomplete),
                UsbSettlement::Withheld,
            ),
            (
                changed,
                busy.clone(),
                idle.clone(),
                Some(Problem::VideoEvidenceIncomplete),
                UsbSettlement::Withheld,
            ),
            (
                rejected[0],
                idle.clone(),
                idle.clone(),
                Some(Problem::VideoEvidenceIncomplete),
                UsbSettlement::AlreadyIdle,
            ),
            (
                headers,
                occupancy(Some(true), Some(2), true),
                idle.clone(),
                Some(Problem::StreamActivityUnconfirmed),
                UsbSettlement::Withheld,
            ),
            (
                headers,
                occupancy(Some(true), Some(1), false),
                idle.clone(),
                Some(Problem::StreamActivityUnconfirmed),
                UsbSettlement::Withheld,
            ),
            (
                headers,
                Part::outcome_only(PartOutcome::NoAnswer, None),
                idle.clone(),
                Some(Problem::StreamActivityUnconfirmed),
                UsbSettlement::Withheld,
            ),
            (
                headers,
                idle.clone(),
                idle.clone(),
                Some(Problem::StreamActivityUnconfirmed),
                UsbSettlement::AlreadyIdle,
            ),
            (
                headers,
                busy.clone(),
                busy.clone(),
                Some(Problem::StreamIdleUnconfirmed),
                UsbSettlement::IdleUnconfirmed,
            ),
            (
                headers,
                busy.clone(),
                idle.clone(),
                None,
                UsbSettlement::ConfirmedIdle,
            ),
        ]
        .into_iter()
        .chain(rejected.map(|evidence| {
            (
                evidence,
                busy.clone(),
                idle.clone(),
                Some(Problem::VideoEvidenceIncomplete),
                UsbSettlement::Withheld,
            )
        })) {
            let mut screen = TestScreen::new(None);
            screen.usb_statuses = [idle.clone(), active, after].into();
            screen.video = Some(video);
            let mut answer = stream_line(4, 100, ways, true);
            let deadlines = screen.deadlines();
            on_a_runtime(streamed(&mut screen, ways, deadlines, &mut answer));
            if matches!(
                settlement,
                UsbSettlement::Withheld | UsbSettlement::AlreadyIdle
            ) {
                assert_eq!(
                    screen.asked,
                    [Status, Bind(Leg::Video), Start(Leg::Video), Status]
                );
                assert_eq!(answer.stream.stopped, None);
                assert!(answer.stopped_status.is_none());
            } else {
                assert_eq!(
                    screen.asked,
                    [
                        Status,
                        Bind(Leg::Video),
                        Start(Leg::Video),
                        Status,
                        Stop,
                        Status
                    ]
                );
                assert_eq!(answer.stream.stopped, Some(true));
            }
            assert_eq!(answer.cleanup, Some(settlement.into()));
            assert_eq!(answer.problem, problem);
            let shown = value(&answer);
            assert_eq!(
                shown["cleanup"]["block_media"],
                matches!(
                    settlement,
                    UsbSettlement::Withheld | UsbSettlement::IdleUnconfirmed
                )
            );
            assert!(shown.get("device").is_none());
            assert_eq!(shown["usb_only"], true);
            assert_eq!(shown["preflight"]["occupancy"], "idle");
            assert!(shown.get("decode").is_none());
            assert_eq!(Line::Stream(answer).answered(), problem.is_none());
        }

        let both = StreamWays::default();
        let mut screen = TestScreen::new(None);
        screen.usb_statuses = [
            idle.clone(),
            occupancy(Some(true), Some(2), true),
            idle.clone(),
        ]
        .into();
        screen.video = Some(headers);
        let mut answer = stream_line(4, 100, both, true);
        let deadlines = screen.deadlines();
        on_a_runtime(streamed(&mut screen, both, deadlines, &mut answer));
        assert_eq!(
            screen.asked,
            [
                Status,
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Status,
                Stop,
                Status
            ]
        );
        assert_eq!(answer.cleanup, Some(UsbSettlement::ConfirmedIdle.into()));
        assert!(Line::Stream(answer).answered());

        // A failed second leg can leave the first running. Keep that first failure, never
        // try to take over the server or even read back across an uncertain connection.
        let mut screen = TestScreen::new(None);
        screen.usb_statuses.push_back(idle.clone());
        screen.fail_start = Some(Leg::Video);
        let mut answer = stream_line(4, 100, both, true);
        let deadlines = screen.deadlines();
        on_a_runtime(streamed(&mut screen, both, deadlines, &mut answer));
        assert_eq!(
            screen.asked,
            [
                Status,
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video)
            ]
        );
        assert!(answer.stream.audio_started && !answer.stream.video_started);
        assert_eq!(answer.stream.stopped, None);
        assert_eq!(answer.problem, Some(Problem::StreamStartFailed));
        assert_eq!(answer.error_kind, Some(ErrorKind::ConnectionFailed));
        assert_eq!(answer.cleanup, Some(UsbSettlement::Withheld.into()));
        assert_eq!(value(&answer)["cleanup"]["block_media"], true);
        let interrupted = Line::deadline_passed(
            CommandName::Stream,
            None,
            None,
            Some(Stage::StreamStart),
            None,
        )
        .on_usb_stream(true, true);
        assert_eq!(value(&interrupted)["cleanup"]["state"], "interrupted");
        assert_eq!(value(&interrupted)["cleanup"]["block_media"], true);

        // Even matching counts and a good sample cannot move a stop to another control
        // connection. Nor does an unconfirmed stop permit another media request.
        for (replace, stop_failure, outcome, problem) in [
            (
                true,
                false,
                UsbSettlement::Withheld,
                Problem::StreamOwnershipUnconfirmed,
            ),
            (
                false,
                true,
                UsbSettlement::StopUnconfirmed,
                Problem::StreamStopFailed,
            ),
        ] {
            let mut screen = TestScreen::new(None);
            screen.usb_statuses = [idle.clone(), busy.clone(), idle.clone()].into();
            screen.replace_control = replace;
            screen.fail_stop = stop_failure;
            screen.video = Some(headers);
            let mut answer = stream_line(4, 100, ways, true);
            let deadlines = screen.deadlines();
            on_a_runtime(streamed(&mut screen, ways, deadlines, &mut answer));
            assert_eq!(answer.problem, Some(problem));
            assert_eq!(answer.cleanup, Some(outcome.into()));
            assert_eq!(value(&answer)["cleanup"]["block_media"], true);
            assert_eq!(answer.stream.stopped, stop_failure.then_some(false));
            assert!(answer.stopped_status.is_none());
            if replace {
                assert_eq!(
                    screen.asked,
                    [Status, Bind(Leg::Video), Start(Leg::Video), Status]
                );
            } else {
                assert_eq!(
                    screen.asked,
                    [Status, Bind(Leg::Video), Start(Leg::Video), Status, Stop]
                );
            }
        }

        // The exact same framing fixture is deliberately not a valid HEVC bitstream. A
        // verifier must feed it to the decoder only after the stop and idle readback.
        for after in [busy.clone(), idle.clone()] {
            let mut verify = VideoSample::new(true);
            verify.negotiated(&group);
            verify.datagram(&packet(1, 100, 32));
            verify.datagram(&packet(2, 100, 33));
            verify.datagram(&packet(3, 100, 34));
            verify.datagram(&packet(4, 100 | 0x80, 19));
            assert!(verify.evidence().confirmed());
            let mut screen = TestScreen::new(None);
            screen.usb_statuses = [idle.clone(), busy.clone(), after.clone()].into();
            screen.video = Some(verify.evidence());
            screen.decode_input = verify.take_decode_input();
            let mut answer = stream_line(4, 100, ways, true);
            answer.decode = Some(DecodeEvidence::default());
            let deadlines = screen.deadlines();
            on_a_runtime(streamed(&mut screen, ways, deadlines, &mut answer));
            assert_eq!(
                screen.asked,
                [
                    Status,
                    Bind(Leg::Video),
                    Start(Leg::Video),
                    Status,
                    Stop,
                    Status
                ]
            );
            let decode = value(&answer.decode);
            if after == idle {
                assert_eq!(answer.problem, Some(Problem::VideoDecodeFailed));
                assert_eq!(answer.cleanup, Some(UsbSettlement::ConfirmedIdle.into()));
                assert!(
                    screen
                        .stages
                        .ends_with(&[Stage::StoppedStatus, Stage::VideoDecode])
                );
                assert_eq!(decode["state"], "invalid_bitstream");
                assert_eq!(decode["measurement"]["output_frames"], 0);
                assert_eq!(decode["measurement"]["flush_frames"], 0);
                assert!(decode["measurement"].get("layout").is_none());
            } else {
                assert_eq!(answer.problem, Some(Problem::StreamIdleUnconfirmed));
                assert_eq!(answer.cleanup, Some(UsbSettlement::IdleUnconfirmed.into()));
                assert_eq!(screen.stages.last(), Some(&Stage::StoppedStatus));
                assert_eq!(decode["state"], "not_run");
                assert!(decode.get("measurement").is_none());
            }
            assert!(!Line::Stream(answer).answered());
        }
        let mut unverified = VideoSample::new(true);
        unverified.datagram(&packet(1, 100, 32));
        assert_eq!(value(&unverified.evidence())["sample"], "unverified_source");
        let mut wrong_source = VideoSample::new(true);
        wrong_source.negotiated(&group);
        let mut other = packet(1, 100, 32);
        other[11] = 8;
        wrong_source.datagram(&other);
        assert_eq!(value(&wrong_source.evidence())["source_matches"], false);
        assert_eq!(
            value(&wrong_source.evidence())["sample"],
            "unverified_source"
        );
        let mut partial = VideoSample::new(true);
        partial.negotiated(&group);
        for (seq, kind) in [(1, 32), (2, 33), (3, 34)] {
            partial.datagram(&packet(seq, 100, kind));
        }
        partial.datagram(&packet(4, 100 | 0x80, 19));
        assert!(partial.evidence().confirmed());
        let mut unfinished = packet(5, 100, 1);
        unfinished[7] = 1;
        partial.datagram(&unfinished);
        assert!(!partial.evidence().confirmed());
        assert_eq!(value(&partial.evidence())["sample"], "incomplete");
        let mut gap = VideoSample::new(true);
        gap.negotiated(&group);
        gap.datagram(&packet(1, 100, 32));
        gap.datagram(&packet(3, 100, 34));
        gap.read_failed();
        assert_eq!(value(&gap.evidence())["sample"], "discontinuity");

        let Request::Release { streams, .. } =
            parsed(&["release", "--device", "4", "--streams", "video"])
        else {
            panic!("release parses as release");
        };
        let mut screen = TestScreen::new(Some(serde_json::json!({})));
        let mut line = release_line(4, streams);
        let deadlines = screen.deadlines();
        on_a_runtime(released(&mut screen, streams, deadlines, &mut line));
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Video),
                Start(Leg::Video),
                Touchscreen,
                Stop,
                Status
            ]
        );
        assert_eq!(screen.sent, [Report::LiftAll]);
        assert!(!line.stream.audio_started && line.stream.video_started);
        assert_eq!(value(&line)["streams"], "video");
        assert_eq!(line.problem, None);
    }

    /// (ACIB-WAYS) `--clearing off`: the first report the HID service is sent is the press, then
    /// the lift of that contact, no clearing before them (no `release_all` stage); the gesture's
    /// `cleared` false and no problem (status 0); the line names `clearing` `off`; the stream is
    /// the gesture's own, started and stopped as before.
    #[test]
    fn clearing_off_sends_the_press_first() {
        let request = tap(&["--clearing", "off"]);
        let press = request.gesture.press;
        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &request);
        assert_eq!(screen.sent.first(), Some(&Report::Touch(press)));
        assert_eq!(screen.sent, [Report::Touch(press), Report::Lift(press)]);
        assert!(!screen.stages.contains(&Stage::ReleaseAll));
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Touchscreen,
                Stop,
            ]
        );
        let performed = line.gesture.clone().expect("the gesture was sent");
        assert!(!performed.cleared && performed.pressed);
        assert_eq!(performed.released, Some(true));
        assert_eq!(performed.problem(), None);
        assert_eq!(line.problem, None);
        assert!(Line::Touch(line.clone()).answered());
        let shown = value(&line);
        assert_eq!(shown["clearing"], "off");
        assert_eq!(shown["gesture"]["cleared"], false);
    }

    /// (ACIB-WAYS) `stream --leave-on`: the stream started, held and its status read, and no stop
    /// request (nor the status after one): `stopped` false, no `stopped_status`, no problem
    /// (status 0); the line names `leave_on` true. Without it the stop and the second status
    /// follow, `stopped` true.
    #[test]
    fn stream_leave_on_sends_no_stop() {
        let (screen, line) =
            streamed_on(&["stream", "--device", "4", "--leave-on", "--hold-ms", "0"]);
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Status,
            ]
        );
        assert!(!screen.asked.contains(&Stop));
        assert_eq!(line.stream.stopped, Some(false));
        assert!(line.status.is_some());
        assert_eq!(line.stopped_status, None);
        assert_eq!(line.problem, None);
        assert!(Line::Stream(line.clone()).answered());
        let shown = value(&line);
        assert_eq!(shown["leave_on"], true);
        assert_eq!(shown["stream"]["stopped"], false);
        assert!(shown.get("stopped_status").is_none(), "{shown}");

        let (screen, line) = streamed_on(&["stream", "--device", "4", "--hold-ms", "0"]);
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Status,
                Stop,
                Status,
            ]
        );
        assert_eq!(line.stream.stopped, Some(true));
        assert!(value(&line).get("leave_on").is_none());
    }

    /// (ACIB-WAYS) `tap --repeat 3 --every-ms 200`: in one stream and one HID connection the HID
    /// service is sent the clearing, then a press and a lift three times at the one point: each
    /// press held 50 ms, the presses 200 ms apart, all inside the stage `gesture`; the stream is
    /// started once and stopped once, after the last lift. The gesture's `reports` is 3 (the
    /// presses sent), the line's `repeat` 3 and `planned_ms` 450 (from the first press to the last
    /// lift), no problem (status 0).
    #[test]
    fn tap_repeat_presses_and_lifts_in_one_stream() {
        let request = tap(&["--repeat", "3", "--every-ms", "200"]);
        let press = request.gesture.press;
        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &request);
        assert_eq!(
            screen.sent,
            [
                Report::LiftAll,
                Report::Touch(press),
                Report::Lift(press),
                Report::Touch(press),
                Report::Lift(press),
                Report::Touch(press),
                Report::Lift(press),
            ]
        );
        assert_eq!(
            screen.asked,
            [
                Bind(Leg::Audio),
                Bind(Leg::Video),
                Start(Leg::Audio),
                Start(Leg::Video),
                Touchscreen,
                Stop,
            ]
        );
        // From the end of the stream's settle, when the gesture starts.
        let times: Vec<Duration> = screen
            .sent_at
            .iter()
            .map(|at| at.saturating_sub(STREAM_SETTLE))
            .collect();
        assert_eq!(
            times,
            [0, 0, 50, 200, 250, 400, 450].map(Duration::from_millis)
        );
        assert_eq!(
            screen.stages,
            [
                Stage::StreamStart,
                Stage::StreamSettle,
                Stage::ReleaseAll,
                Stage::Gesture,
                Stage::Release,
                Stage::StreamStop,
            ]
        );
        let performed = line.gesture.clone().expect("the gesture was sent");
        assert_eq!(performed.reports, 3);
        assert_eq!(performed.ended, Some(gesture::Ended::Completed));
        assert_eq!(performed.released, Some(true));
        assert_eq!(line.repeat, Some(3));
        assert_eq!(line.planned_ms, 450);
        assert_eq!(line.problem, None);
        assert!(Line::Touch(line.clone()).answered());
        let shown = value(&line);
        assert_eq!(shown["repeat"], 3);
        assert_eq!(shown["gesture"]["reports"], 3);

        // One press, the tap of before: its line names no `repeat`.
        let once = tap(&["--repeat", "1"]);
        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &once);
        assert_eq!(
            screen.sent,
            [Report::LiftAll, Report::Touch(press), Report::Lift(press)]
        );
        assert_eq!(line.planned_ms, gesture::TAP_HOLD_MS);
        assert!(value(&line).get("repeat").is_none());
    }

    /// (ACIB-WAYS) `--stream kept`: the display service's status is read first and no stream is
    /// started or stopped. A status that says a stream is on (a `streamConfig` that is not empty):
    /// the HID service connected and the gesture sent as ever (the clearing, the press, the lift),
    /// no problem (status 0), the line naming `stream_way` `kept` and `stream_status`. A status
    /// that does not (no `streamConfig`, an empty one, a null one, no dictionary): `stream_not_on`
    /// (status 1), the HID service not connected and not one report sent. A status not read: its
    /// part names why (`failed`, its kind), no problem, status 1, nothing sent.
    #[test]
    fn stream_kept_touches_only_under_a_stream_that_is_on() {
        let request = tap(&["--stream", "kept"]);
        let press = request.gesture.press;
        let on = serde_json::json!({"streamConfig": {"video": {"width": 750}}});
        let mut screen = TestScreen::new(Some(on));
        let line = touched_on(&mut screen, &request);
        assert_eq!(screen.asked, [Status, Touchscreen]);
        assert_eq!(
            screen.sent,
            [Report::LiftAll, Report::Touch(press), Report::Lift(press)]
        );
        assert_eq!(
            screen.stages,
            [
                Stage::StreamStatus,
                Stage::ReleaseAll,
                Stage::Gesture,
                Stage::Release,
            ]
        );
        assert_eq!(line.stream, StreamFacts::default());
        assert_eq!(line.problem, None);
        assert!(Line::Touch(line.clone()).answered());
        let shown = value(&line);
        assert_eq!(shown["stream_way"], "kept");
        assert_eq!(shown["stream_status"]["outcome"], "answered");

        for off in [
            serde_json::json!({}),
            serde_json::json!({"streamConfig": {}}),
            serde_json::json!({"streamConfig": null}),
            serde_json::json!(null),
        ] {
            let mut screen = TestScreen::new(Some(off.clone()));
            let line = touched_on(&mut screen, &request);
            assert_eq!(screen.asked, [Status], "{off}");
            assert!(screen.sent.is_empty(), "{off}");
            assert_eq!(line.problem, Some(Problem::StreamNotOn), "{off}");
            assert_eq!(line.gesture, None, "{off}");
            assert_eq!(line.stream, StreamFacts::default(), "{off}");
            assert!(!Line::Touch(line).answered(), "{off}");
        }

        let mut screen = TestScreen::new(None);
        let line = touched_on(&mut screen, &request);
        assert_eq!(screen.asked, [Status]);
        assert!(screen.sent.is_empty());
        assert_eq!(line.problem, None);
        assert_eq!(
            line.stream_status,
            Some(Part::outcome_only(
                PartOutcome::Failed,
                Some(ErrorKind::ConnectionFailed)
            ))
        );
        assert!(!Line::Touch(line).answered());
    }
}
