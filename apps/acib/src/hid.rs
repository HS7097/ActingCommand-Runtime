// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-TOUCH) The phone's display service and its HID service (board #479), through the `idevice`
//! library's `display_stream` feature (idevice 0.1.68, `services/core_device/display_stream/` and
//! `services/core_device/hid.rs`), step by step as the library's own examples take them
//! (`tools/src/coredevice_stream.rs` 37-135, `tools/src/hid.rs` 421-459).
//!
//! `hid-probe` only reads: the display service's media support information and its media stream
//! server's status, and the HID service's list of surfaces, each within `--wait-ms`. `stream`
//! starts the screen's media stream (the audio stream, then the video stream, on one session),
//! holds it, reads the server's status, stops it and reads the status again. `tap`, `long-tap`,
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
//! Of the stream nothing is read: the datagrams the phone sends to its two sockets inside the
//! tunnel are taken off them and counted, their bytes dropped unread, every [`DRAIN_INTERVAL`]
//! while the command waits and around the stop. Of the display service's answers only their shape
//! leaves this module (`answer.rs`, `Shape`); of a HID surface its number and usages, never its
//! product's name; of an error only its kind. The library's hardware buttons, keyboard, scrolling,
//! edge gestures and its whole Indigo client, and its raw HID reports, are never called (README,
//! "Calls this program never makes"): every report goes through `send_multitouch` to the main
//! touchscreen.

use crate::answer::{
    CommandName, ErrorKind, Failure, HidProbe, Line, Part, PartOutcome, Problem, ReleaseLine,
    Stage, StreamFacts, StreamLine, Surface, Surfaces, Touch, whole_milliseconds,
};
use crate::args::Target;
use crate::bridge::{self, Context};
use crate::gesture::{self, Pad, Phase, Report, TouchRequest, Unsent};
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
        return Err(Part::unanswered(PartOutcome::NotAsked, None));
    }
    match tokio::time::timeout_at(by, connect::<C>(tunnel, handshake)).await {
        Ok(Ok(client)) => Ok(client),
        Ok(Err(unconnected)) => {
            let (outcome, kind) = unconnected.outcome();
            Err(Part::unanswered(outcome, kind))
        }
        Err(_) => Err(Part::unanswered(PartOutcome::NoAnswer, None)),
    }
}

/// One read-only request of the display service, by `by`, as a part: the shape of its answer
/// (turned into JSON; one that cannot be is `failed` with `answer_unreadable`), its error's kind,
/// `no_answer` when `by` comes first, `not_asked` when it has come. The request is not sent before
/// it is waited for.
async fn read<V: serde::Serialize>(
    by: Instant,
    request: impl Future<Output = Result<V, IdeviceError>>,
) -> Part {
    if Instant::now() >= by {
        return Part::unanswered(PartOutcome::NotAsked, None);
    }
    match tokio::time::timeout_at(by, request).await {
        Ok(Ok(answer)) => match serde_json::to_value(answer) {
            Ok(value) => Part::answered(&value),
            Err(_) => Part::unanswered(PartOutcome::Failed, Some(ErrorKind::AnswerUnreadable)),
        },
        Ok(Err(error)) => Part::unanswered(
            PartOutcome::Failed,
            Some(bridge::service_error_kind(&error)),
        ),
        Err(_) => Part::unanswered(PartOutcome::NoAnswer, None),
    }
}

/// The HID service's list of surfaces, by `by`: each surface's number and usages, of its product's
/// name only that it has one, and whether the main touchscreen (257) is among them.
async fn surfaces(by: Instant, hid: &mut Hid) -> Surfaces {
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
            surfaces: Some(listed.iter().map(surface).collect()),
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
    let wait = Duration::from_millis(wait_ms);
    let last = Deadlines::of(context).last;
    let by = || (Instant::now() + wait).min(last);
    context.enter(Stage::DisplayConnection);
    let (media_support, stream_status) =
        match connected::<Display>(by(), &mut tunnel, &handshake).await {
            Ok(mut display) => {
                context.enter(Stage::MediaSupport);
                let support = read(by(), display.get_media_support_info()).await;
                context.enter(Stage::StreamStatus);
                let status = read(by(), display.get_media_stream_server_status()).await;
                (support, status)
            }
            Err(part) => (part.clone(), part),
        };
    context.enter(Stage::HidConnection);
    let hid_surfaces = match connected::<Hid>(by(), &mut tunnel, &handshake).await {
        Ok(mut hid) => {
            context.enter(Stage::HidSurfaces);
            surfaces(by(), &mut hid).await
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
        device: device.device_id,
        wait_ms,
        media_support,
        stream_status,
        hid_surfaces,
        stage_ms: None,
    }))
}

/// The screen's media stream of one command: the display service's client, the two sockets inside
/// the tunnel the phone sends the stream to, and what was done ([`StreamFacts`]).
struct Stream {
    client: Display,
    audio: Option<UdpSocketHandle>,
    video: Option<UdpSocketHandle>,
    facts: StreamFacts,
}

impl Stream {
    fn new(client: Display) -> Self {
        Self {
            client,
            audio: None,
            video: None,
            facts: StreamFacts::default(),
        }
    }

    /// The start (`stream_start`), as the library's example takes it: a socket for the audio
    /// stream and one for the video stream inside the tunnel, then the audio stream started and
    /// the video stream on the same session, each offer describing this program as the example's
    /// does ([`call_info`]). The answers are dropped unread. From the audio stream's start on, the
    /// stream is stopped whatever follows ([`Self::stop`]).
    async fn start(&mut self, tunnel: &AdapterHandle, context: &Context) -> Result<(), Trouble> {
        context.enter(Stage::StreamStart);
        let unbound = |_: std::io::Error| {
            (
                Problem::StreamStartFailed,
                Some(ErrorKind::ConnectionFailed),
            )
        };
        let audio = tunnel.bind_udp(0).await.map_err(unbound)?;
        let video = tunnel.bind_udp(0).await.map_err(unbound)?;
        let (receiver, sender) = (tunnel.host_ip().to_string(), tunnel.peer_ip().to_string());
        let (audio_port, video_port) = (audio.local_port(), video.local_port());
        self.audio = Some(audio);
        self.video = Some(video);
        let failed = |error: IdeviceError| {
            (
                Problem::StreamStartFailed,
                Some(bridge::service_error_kind(&error)),
            )
        };
        // The session both streams share, a random UUID as the library's example makes one, read
        // from its text into the library's own type.
        let session = identifier().ok_or((Problem::StreamStartFailed, Some(ErrorKind::Other)))?;
        let described = call_info();
        let call = bridge::uuid_text(bridge::random_uuid()).to_uppercase();
        let offer = build_screen_audio_offer(&call, &described).map_err(failed)?;
        let audio_start = build_start_audio_parameters(
            &receiver,
            audio_port,
            &sender,
            AUDIO_SENDER_PORT,
            offer,
            CLIENT_SUPPORTED_FEATURES,
            session,
        );
        self.facts.start_sent = true;
        self.client
            .start_media_stream(audio_start)
            .await
            .map_err(failed)?;
        self.facts.audio_started = true;
        let call = bridge::uuid_text(bridge::random_uuid()).to_uppercase();
        let offer = build_screen_video_offer(&call, &described, random_ssrc()).map_err(failed)?;
        let video_start = build_start_video_parameters(
            &receiver,
            video_port,
            &sender,
            VIDEO_SENDER_PORT,
            offer,
            CLIENT_SUPPORTED_FEATURES,
            MAIN_DISPLAY,
            session,
        );
        self.client
            .start_media_stream(video_start)
            .await
            .map_err(failed)?;
        self.facts.video_started = true;
        Ok(())
    }

    /// The problem of a start, or of the steps after it before a gesture's press, that the
    /// deadline cut: a start sent and not both answered, `stream_start_unanswered`; else
    /// `no_time_left`.
    fn cut(&self) -> Trouble {
        if self.facts.start_sent && !self.facts.video_started {
            (Problem::StreamStartUnanswered, None)
        } else {
            (Problem::NoTimeLeft, None)
        }
    }

    /// The datagrams the two sockets hold, taken off them and counted, their bytes dropped unread.
    async fn drain(&mut self) {
        self.facts.audio_datagrams += taken(self.audio.as_ref()).await;
        self.facts.video_datagrams += taken(self.video.as_ref()).await;
    }

    /// Returns once `at` has come, the sockets emptied every [`DRAIN_INTERVAL`] meanwhile.
    async fn idle_until(&mut self, at: Instant) {
        loop {
            self.drain().await;
            let now = Instant::now();
            if now >= at {
                break;
            }
            tokio::time::sleep_until(at.min(now + DRAIN_INTERVAL)).await;
        }
    }

    /// The stop (`stream_stop`), once a start was sent, by `by`: the display service's stop of
    /// every stream (the library's `stop_media_stream`), its answer dropped unread; the problem of
    /// a stop that failed or was not answered in time. Nothing when no start was sent.
    async fn stop(&mut self, by: Instant, context: &Context) -> Option<Trouble> {
        if !self.facts.start_sent {
            return None;
        }
        self.stop_every(by, context).await
    }

    /// (ACIB-FRONT) The stop of [`Self::stop`], sent whether or not this command's own start was:
    /// the library's `stop_media_stream` asks the display service to stop every stream
    /// (`stopAll`: idevice 0.1.68, `services/core_device/display_stream/client.rs` 59-68), one an
    /// earlier run left among them.
    async fn stop_every(&mut self, by: Instant, context: &Context) -> Option<Trouble> {
        self.drain().await;
        context.enter(Stage::StreamStop);
        let trouble = if Instant::now() >= by {
            Some((Problem::StreamStopUnanswered, None))
        } else {
            match tokio::time::timeout_at(by, self.client.stop_media_stream()).await {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => {
                    let kind = bridge::service_error_kind(&error);
                    self.facts.stop_error_kind = Some(kind);
                    Some((Problem::StreamStopFailed, Some(kind)))
                }
                Err(_) => Some((Problem::StreamStopUnanswered, None)),
            }
        };
        self.facts.stopped = Some(trouble.is_none());
        self.drain().await;
        trouble
    }
}

/// The datagrams `socket` holds now, taken off it and counted, their bytes dropped unread: each
/// one ready is taken; when none is, the task yields once (the tunnel's own task may hold more)
/// and takes on, and stops at the next that is not ready, or at [`MOST_TAKEN`].
async fn taken(socket: Option<&UdpSocketHandle>) -> u64 {
    let Some(socket) = socket else {
        return 0;
    };
    let mut count = 0;
    let mut yielded = false;
    while count < MOST_TAKEN {
        match tokio::time::timeout(Duration::ZERO, socket.recv()).await {
            Ok(Ok(_)) => {
                count += 1;
                yielded = false;
            }
            Ok(Err(_)) => break,
            Err(_) if yielded => break,
            Err(_) => {
                tokio::task::yield_now().await;
                yielded = true;
            }
        }
    }
    count
}

/// A random identifier in the library's own type `T` (the UUID of a media session), read from the
/// text of a random UUID.
fn identifier<T: std::str::FromStr>() -> Option<T> {
    bridge::uuid_text(bridge::random_uuid()).parse().ok()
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

/// `stream`: in the tunnel, the display service (`display_connection`); the stream started
/// (`stream_start`) by the deadline less the reserve; held `hold_ms` (`stream_hold`, no later than
/// that); the server's status read (`stream_status`); the stream stopped (`stream_stop`) and the
/// status read again (`stopped_status`). Whatever ended the start, a start sent is stopped.
pub async fn stream(target: &Target, hold_ms: u64, context: &Context) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = StreamLine {
        command: CommandName::Stream,
        device: device.device_id,
        hold_ms,
        held_ms: None,
        stream: StreamFacts::default(),
        status: None,
        stopped_status: None,
        problem: None,
        error_kind: None,
        stage_ms: None,
    };
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Stream(line));
        }
    };
    let mut stream = Stream::new(display);
    let started = if Instant::now() >= deadlines.gesture {
        Err((Problem::NoTimeLeft, None))
    } else {
        tokio::time::timeout_at(deadlines.gesture, stream.start(&tunnel, context))
            .await
            .unwrap_or_else(|_| Err(stream.cut()))
    };
    if started.is_ok() {
        context.enter(Stage::StreamHold);
        let holding = Instant::now();
        let until = (holding + Duration::from_millis(hold_ms)).min(deadlines.gesture);
        stream.idle_until(until).await;
        line.held_ms = Some(whole_milliseconds(holding.elapsed()));
        context.enter(Stage::StreamStatus);
        line.status = Some(
            read(
                deadlines.lift,
                stream.client.get_media_stream_server_status(),
            )
            .await,
        );
    }
    let stopped = stream.stop(deadlines.stop, context).await;
    if stream.facts.start_sent {
        context.enter(Stage::StoppedStatus);
        let status = stream.client.get_media_stream_server_status();
        line.stopped_status = Some(read(deadlines.last, status).await);
    }
    line.stream = stream.facts;
    (line.problem, line.error_kind) = split(started.err().or(stopped));
    Ok(Line::Stream(line))
}

/// The problem and the error's kind of `trouble`, apart.
fn split(trouble: Option<Trouble>) -> (Option<Problem>, Option<ErrorKind>) {
    match trouble {
        None => (None, None),
        Some((problem, kind)) => (Some(problem), kind),
    }
}

/// The steps of a gesture before its press, all by the gesture's deadline: the stream started
/// ([`Stream::start`]), held [`STREAM_SETTLE`] (`stream_settle`), the HID service connected
/// (`hid_connection`, kept in `hid`) and its list of surfaces read (`hid_surfaces`), which must
/// hold the main touchscreen.
async fn prepare(
    stream: &mut Stream,
    hid: &mut Option<Hid>,
    tunnel: &mut AdapterHandle,
    handshake: &RsdHandshake,
    context: &Context,
) -> Result<(), Trouble> {
    stream.start(tunnel, context).await?;
    context.enter(Stage::StreamSettle);
    stream.idle_until(Instant::now() + STREAM_SETTLE).await;
    context.enter(Stage::HidConnection);
    let mut client = connect::<Hid>(tunnel, handshake)
        .await
        .map_err(Unconnected::problem)?;
    context.enter(Stage::HidSurfaces);
    let listed = client.list_connected_services().await.map_err(|error| {
        (
            Problem::HidSurfacesFailed,
            Some(bridge::service_error_kind(&error)),
        )
    })?;
    if !listed.iter().any(is_main_touchscreen) {
        return Err((Problem::TouchscreenNotListed, None));
    }
    *hid = Some(client);
    Ok(())
}

/// The HID service as the runner's pad: its clock from `epoch`; its waits empty the stream's
/// sockets; each report sent with the library's `send_multitouch` to the main touchscreen, given
/// up when its deadline has come or comes while it is written; each phase entered as its stage
/// (`release_all`, `gesture`, `release`).
struct Touchscreen<'a> {
    hid: &'a mut Hid,
    stream: &'a mut Stream,
    context: &'a Context,
    epoch: Instant,
}

impl Pad for Touchscreen<'_> {
    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    fn enter(&mut self, phase: Phase) {
        self.context.enter(match phase {
            Phase::Clearing => Stage::ReleaseAll,
            Phase::Pressing => Stage::Gesture,
            Phase::Lifting => Stage::Release,
        });
    }

    async fn wait_until(&mut self, at: Duration) {
        self.stream.idle_until(self.epoch + at).await;
    }

    async fn send(&mut self, report: Report, by: Duration) -> Result<(), Unsent> {
        let by = self.epoch + by;
        if Instant::now() > by {
            return Err(Unsent::Late);
        }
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
        match tokio::time::timeout_at(by, self.hid.send_multitouch(&contacts, None)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(Unsent::Failed(bridge::service_error_kind(&error))),
            Err(_) => Err(Unsent::Late),
        }
    }
}

/// `tap`, `long-tap`, `swipe` and `drag`: in the tunnel, the display service
/// (`display_connection`); then by the gesture's deadline the steps before the press
/// ([`prepare`]); then the gesture through `gesture.rs`'s runner ([`gesture::perform`]: the
/// clearing, the touches, the lift however they ended); then the stream stopped, whatever came
/// before. The line names the problem of the first step that failed, a lift not sent before any
/// other, and the stop's only when nothing before it failed.
pub async fn touch(
    target: &Target,
    request: &TouchRequest,
    context: &Context,
) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = Touch {
        command: request.command,
        device: device.device_id,
        frame: request.frame,
        orientation: request.orientation,
        points: request.gesture.points(),
        planned_ms: request.gesture.duration_ms(),
        gesture: None,
        stream: StreamFacts::default(),
        problem: None,
        error_kind: None,
        stage_ms: None,
    };
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Touch(line));
        }
    };
    let mut stream = Stream::new(display);
    let mut hid = None;
    let prepared = if Instant::now() >= deadlines.gesture {
        Err((Problem::NoTimeLeft, None))
    } else {
        let steps = prepare(&mut stream, &mut hid, &mut tunnel, &handshake, context);
        tokio::time::timeout_at(deadlines.gesture, steps)
            .await
            .unwrap_or_else(|_| Err(stream.cut()))
    };
    let mut trouble = prepared.err();
    if let (None, Some(hid)) = (trouble, hid.as_mut()) {
        let epoch = Instant::now();
        let mut pad = Touchscreen {
            hid,
            stream: &mut stream,
            context,
            epoch,
        };
        let performed = gesture::perform(
            &mut pad,
            &request.gesture,
            deadlines.gesture.saturating_duration_since(epoch),
            deadlines.lift.saturating_duration_since(epoch),
        )
        .await;
        trouble = performed.problem();
        line.gesture = Some(performed);
    }
    let stopped = stream.stop(deadlines.stop, context).await;
    line.stream = stream.facts;
    (line.problem, line.error_kind) = split(trouble.or(stopped));
    Ok(Line::Touch(line))
}

/// (ACIB-FRONT) `release`: what ends a gesture, and no gesture. In the tunnel, the display service
/// (`display_connection`); then, as a gesture takes them, by the gesture's deadline, the steps
/// before the press ([`prepare`]: a stream of its own started, for the phone drops a synthetic
/// touch while no stream is on, so the clearing reaches it whether or not an earlier run left a
/// stream on); then the clearing alone (`release_all`: every contact identity, 0 to 4, lifted, by
/// the lift's deadline: [`gesture::release_all`]); then the stop of every stream (`stream_stop`,
/// sent once the display service is connected, whether or not this command's own start was) and
/// the status read again (`stopped_status`). Nothing pressed and no stream left on is the same
/// run, answered alike. The line names the problem of the first step that failed, the stop's only
/// when nothing before it failed.
pub async fn release(target: &Target, context: &Context) -> Result<Line, Failure> {
    let (device, mut tunnel, handshake) = tunnel_to(target, context).await?;
    let deadlines = Deadlines::of(context);
    let mut line = ReleaseLine {
        command: CommandName::Release,
        device: device.device_id,
        cleared: false,
        clear_error_kind: None,
        stream: StreamFacts::default(),
        stopped_status: None,
        problem: None,
        error_kind: None,
        stage_ms: None,
    };
    context.enter(Stage::DisplayConnection);
    let display = match connect::<Display>(&mut tunnel, &handshake).await {
        Ok(display) => display,
        Err(unconnected) => {
            (line.problem, line.error_kind) = split(Some(unconnected.problem()));
            return Ok(Line::Release(line));
        }
    };
    let mut stream = Stream::new(display);
    let mut hid = None;
    let prepared = if Instant::now() >= deadlines.gesture {
        Err((Problem::NoTimeLeft, None))
    } else {
        let steps = prepare(&mut stream, &mut hid, &mut tunnel, &handshake, context);
        tokio::time::timeout_at(deadlines.gesture, steps)
            .await
            .unwrap_or_else(|_| Err(stream.cut()))
    };
    let mut trouble = prepared.err();
    if let (None, Some(hid)) = (trouble, hid.as_mut()) {
        let epoch = Instant::now();
        let mut pad = Touchscreen {
            hid,
            stream: &mut stream,
            context,
            epoch,
        };
        let by = deadlines.lift.saturating_duration_since(epoch);
        let cleared = gesture::release_all(&mut pad, by).await;
        line.cleared = cleared.cleared;
        line.clear_error_kind = cleared.error_kind;
        trouble = cleared.problem();
    }
    let stopped = stream.stop_every(deadlines.stop, context).await;
    context.enter(Stage::StoppedStatus);
    let status = stream.client.get_media_stream_server_status();
    line.stopped_status = Some(read(deadlines.last, status).await);
    line.stream = stream.facts;
    (line.problem, line.error_kind) = split(trouble.or(stopped));
    Ok(Line::Release(line))
}
