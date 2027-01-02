// SPDX-License-Identifier: AGPL-3.0-only

//! #402 RD-3 / #398 R1 RD-3i logic tests: a fake stream (protocol bytes in memory), a fake
//! decoder, a scripted clock and a fake snapshot backend. No device, no adb, no real time.

use super::control::RESET_VIDEO_TYPE;
use super::*;
use crate::{CaptureBackendChoice, DeviceKind, DeviceSerial};
use actingcommand_contract::{
    CaptureGeometry, CaptureGeometrySource, CaptureRotationSource, CaptureWmSizeKind,
    TaskGeometryConclusion, TaskGeometryFrame, TaskGeometryObservation,
};
use std::cell::{Cell, RefCell};
use std::io::{self, Cursor, Write};
use std::sync::OnceLock;
use std::sync::mpsc;

/// One instant for the gates of this module to count their own clocks' times from: an `Instant`
/// has no other source than the system's, so it is taken here once; nothing is measured against
/// it.
pub(super) fn counted_from() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

/// A decoder that turns every media packet into a picture of `size` whose pixels repeat the
/// packet's first byte; config packets (first byte 0) give none; a packet starting with 0xEE
/// fails to decode.
struct FakeDecoder {
    size: (u32, u32),
}

impl StreamDecoder for FakeDecoder {
    fn decode(&mut self, packet: &[u8]) -> Result<Option<StreamPicture>, StreamEnd> {
        match packet.first().copied() {
            Some(0) | None => Ok(None),
            Some(0xEE) => Err(StreamEnd::DecodeFailed),
            Some(value) => Ok(Some(picture(self.size, value))),
        }
    }
}

fn picture((width, height): (u32, u32), value: u8) -> StreamPicture {
    StreamPicture::rgb8(width, height, vec![value; (width * height * 3) as usize])
}

pub(super) fn session_packet(width: u32, height: u32) -> Vec<u8> {
    let mut packet = 0x8000_0000u32.to_be_bytes().to_vec();
    packet.extend_from_slice(&width.to_be_bytes());
    packet.extend_from_slice(&height.to_be_bytes());
    packet
}

pub(super) fn media_packet(pts: u64, config: bool, payload: &[u8]) -> Vec<u8> {
    let flags = if config { CONFIG_PACKET_FLAG } else { pts };
    let mut packet = flags.to_be_bytes().to_vec();
    packet.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    packet.extend_from_slice(payload);
    packet
}

/// Runs the reader loop the stream thread runs over `bytes` until the stream ends; returns how
/// it ended (the loop records the end in `slot`).
fn pump_all(
    bytes: Vec<u8>,
    expected: ExpectedVideo,
    decoded: (u32, u32),
    slot: &FrameSlot,
) -> StreamEnd {
    let mut reader = Cursor::new(bytes);
    let mut decoder = FakeDecoder { size: decoded };
    let base = Instant::now();
    let tick = Cell::new(0u64);
    let arrival = || {
        tick.set(tick.get() + 1);
        base + Duration::from_millis(tick.get())
    };
    StreamPump::new(expected).run(&mut reader, &mut decoder, slot, &arrival)
}

#[test]
fn fake_stream_publishes_each_decoded_frame_with_its_sequence_and_presentation_time() {
    let slot = FrameSlot::new(Instant::now(), Duration::from_secs(10));
    let mut bytes = session_packet(1080, 2336);
    bytes.extend(media_packet(0, true, &[0, 0, 0, 1, 0x67]));
    bytes.extend(media_packet(1_000, false, &[7]));
    bytes.extend(media_packet(2_000, false, &[9]));
    let expected = ExpectedVideo::of(aligned_crop(1080, 2340, 8), (1080, 2340));
    assert_eq!(
        pump_all(bytes, expected, (1080, 2336), &slot),
        StreamEnd::SocketClosed
    );
    let latest = slot
        .wait_fresh(None, Duration::ZERO, Duration::ZERO, &SystemSlotClock)
        .expect_err("a stream that ended delivers nothing");
    assert_eq!(latest, FreshWaitFailure::Ended(StreamEnd::SocketClosed));
    let state = slot.state.lock().expect("slot state");
    let frame = state.latest.as_ref().expect("latest frame");
    assert_eq!(frame.stamp().sequence, 2);
    assert_eq!(frame.stamp().device_pts_us, 2_000);
    assert_eq!(frame.picture.dimensions(), (1080, 2336));
    assert_eq!(state.video, Some((1080, 2336)));
}

/// One way a stream stops: its bytes, the decoded size, the end and the code a capture gets.
type StreamEndCase = (
    &'static str,
    Vec<u8>,
    (u32, u32),
    StreamEnd,
    StreamCaptureCode,
);

/// Each way a stream stops ends it with the code its failure requires, and a capture on the
/// ended stream gets that code instead of a frame. Coordinator rulings 10-13 09:0x and 09:2x
/// (the instance-level rule of board #403: every scrcpy code is instance-level):
/// `scrcpy_stream_ended` and `scrcpy_video_size_mismatch` fail only this instance's run and the
/// ladder handles them (errors of class `environment_fault`); the capture's error is a transient
/// device error, never the non-transient one the host treats as fatal for the Runtime.
#[test]
fn fake_stream_ends_with_the_code_its_failure_requires() {
    use actingcommand_contract::outcome::{Category, LadderClass};
    for code in [
        StreamCaptureCode::ScrcpyStreamEnded,
        StreamCaptureCode::ScrcpyVideoSizeMismatch,
    ] {
        assert_eq!(code.category(), Category::Error, "{}", code.as_str());
        assert_eq!(
            code.ladder_class(),
            LadderClass::EnvironmentFault,
            "{}",
            code.as_str()
        );
    }
    let crop = aligned_crop(1080, 2340, 8);
    let expected = ExpectedVideo::of(crop, (1080, 2340));
    let session = session_packet(1080, 2336);
    let cases: Vec<StreamEndCase> = vec![
        (
            "a session of another size than the unscaled crop",
            session_packet(1080, 2328),
            (1080, 2328),
            StreamEnd::VideoSizeMismatch,
            StreamCaptureCode::ScrcpyVideoSizeMismatch,
        ),
        (
            "a decoded picture of another size than the session",
            [session.clone(), media_packet(1, false, &[5])].concat(),
            (540, 1168),
            StreamEnd::VideoSizeMismatch,
            StreamCaptureCode::ScrcpyVideoSizeMismatch,
        ),
        (
            "a media packet before any session",
            media_packet(1, false, &[5]),
            (1080, 2336),
            StreamEnd::ProtocolInvalid,
            StreamCaptureCode::ScrcpyStreamEnded,
        ),
        (
            "a packet the decoder rejects",
            [session.clone(), media_packet(1, false, &[0xEE])].concat(),
            (1080, 2336),
            StreamEnd::DecodeFailed,
            StreamCaptureCode::ScrcpyStreamEnded,
        ),
        (
            "a socket that closes mid-packet",
            [
                session.clone(),
                media_packet(1, false, &[5, 5, 5])[..14].to_vec(),
            ]
            .concat(),
            (1080, 2336),
            StreamEnd::SocketClosed,
            StreamCaptureCode::ScrcpyStreamEnded,
        ),
    ];
    for (case, bytes, decoded, end, code) in cases {
        let slot = FrameSlot::new(Instant::now(), Duration::from_secs(10));
        assert_eq!(pump_all(bytes, expected, decoded, &slot), end, "{case}");
        let failure = slot
            .wait_fresh(None, Duration::ZERO, Duration::ZERO, &SystemSlotClock)
            .expect_err(case);
        assert_eq!(failure, FreshWaitFailure::Ended(end), "{case}");
        let error = detached_backend(Duration::from_secs(2)).fresh_failure(failure);
        assert!(
            error.message().starts_with(code.as_str()),
            "{case}: {}",
            error.message()
        );
        assert_eq!(error.severity(), DeviceErrorSeverity::Transient, "{case}");
    }
}

/// A clock that only moves when a capture waits: each wait delivers the next scripted arrival
/// that falls before the deadline, or jumps to the deadline.
struct ScriptedClock {
    now: Cell<Instant>,
    arrivals: RefCell<VecDeque<(Instant, u64, u8)>>,
}

impl SlotClock for ScriptedClock {
    fn now(&self) -> Instant {
        self.now.get()
    }

    fn wait<'a>(
        &self,
        _ready: &Condvar,
        mut state: MutexGuard<'a, SlotState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, SlotState>, FreshWaitFailure> {
        let next = self.arrivals.borrow_mut().pop_front();
        match next {
            Some((at, pts, value)) if at <= deadline => {
                self.now.set(at);
                state.publish(picture((4, 4), value), pts, at);
            }
            Some(later) => {
                self.arrivals.borrow_mut().push_front(later);
                self.now.set(deadline);
            }
            None => self.now.set(deadline),
        }
        Ok(state)
    }
}

const MARGIN: Duration = Duration::from_millis(30);

/// One stream: frame 1 arrives 10 ms after the epoch with presentation time 1 s (so the device
/// clock reads 990 ms behind the host). The input completes at 100 ms. Frame 2 was encoded at
/// 60 ms but arrives late, at 150 ms; frame 3 was encoded at 290 ms and arrives at 300 ms.
fn stream_after_input(fresh_wait: Duration) -> (FrameSlot, ScriptedClock, CaptureFloor, Duration) {
    let epoch = Instant::now();
    let slot = FrameSlot::new(epoch, Duration::from_secs(10));
    slot.update(|state| {
        state.publish(
            picture((4, 4), 1),
            1_000_000,
            epoch + Duration::from_millis(10),
        );
    });
    let input_completed = epoch + Duration::from_millis(100);
    let clock = ScriptedClock {
        now: Cell::new(input_completed),
        arrivals: RefCell::new(VecDeque::from([
            (epoch + Duration::from_millis(150), 1_050_000, 2),
            (epoch + Duration::from_millis(300), 1_280_000, 3),
        ])),
    };
    let floor = CaptureFloor {
        after: Some(input_completed),
        after_sequence: Some(1),
    };
    (slot, clock, floor, fresh_wait)
}

#[test]
fn rd3i_t2_a_stream_delivers_only_a_frame_encoded_after_the_floor_within_fresh_wait() {
    // fresh_wait 500 ms: frame 2 (encoded before the input) is passed over, frame 3 delivered.
    let (slot, clock, floor, wait) = stream_after_input(Duration::from_millis(500));
    let delivered = slot
        .wait_fresh(Some(floor), wait, MARGIN, &clock)
        .expect("frame 3 arrives within 500 ms");
    assert_eq!(delivered.stamp().sequence, 3);
    assert_eq!(delivered.stamp().device_pts_us, 1_280_000);

    // fresh_wait 150 ms, the same stream: frame 3 arrives after the deadline, so the capture
    // fails capture_frame_stale and never hands back frame 2.
    let (slot, clock, floor, wait) = stream_after_input(Duration::from_millis(150));
    let failure = slot
        .wait_fresh(Some(floor), wait, MARGIN, &clock)
        .expect_err("no fresh frame within 150 ms");
    assert_eq!(
        failure,
        FreshWaitFailure::Stale {
            latest_sequence: Some(2)
        }
    );
    let mut backend = detached_backend(Duration::from_millis(150));
    let error = backend.fresh_failure(failure);
    assert!(
        error
            .message()
            .starts_with(StreamCaptureCode::CaptureFrameStale.as_str()),
        "{}",
        error.message()
    );
    assert_eq!(error.severity(), DeviceErrorSeverity::Transient);
}

#[test]
fn rd3i_t2_a_sequence_floor_never_hands_back_the_frame_already_delivered() {
    let epoch = Instant::now();
    let slot = FrameSlot::new(epoch, Duration::from_secs(10));
    slot.update(|state| {
        state.publish(picture((4, 4), 1), 1_000, epoch);
    });
    let polled = CaptureFloor {
        after: None,
        after_sequence: Some(1),
    };
    let quiet = ScriptedClock {
        now: Cell::new(epoch),
        arrivals: RefCell::new(VecDeque::new()),
    };
    assert_eq!(
        slot.wait_fresh(Some(polled), Duration::from_millis(200), MARGIN, &quiet)
            .expect_err("frame 1 was delivered already"),
        FreshWaitFailure::Stale {
            latest_sequence: Some(1)
        }
    );
    let repeating = ScriptedClock {
        now: Cell::new(epoch),
        arrivals: RefCell::new(VecDeque::from([(
            epoch + Duration::from_millis(100),
            101_000,
            1,
        )])),
    };
    let next = slot
        .wait_fresh(Some(polled), Duration::from_millis(200), MARGIN, &repeating)
        .expect("the repeated frame is a new frame");
    assert_eq!(next.stamp().sequence, 2);
}

/// A backend with no device behind it, for the error mapping.
fn detached_backend(fresh_wait: Duration) -> ScrcpyBackend {
    detached_backend_on(DeviceTarget::default(), fresh_wait)
}

/// [`detached_backend`] for `target`.
fn detached_backend_on(target: DeviceTarget, fresh_wait: Duration) -> ScrcpyBackend {
    ScrcpyBackend {
        adb_config: AdbConfig::default(),
        config: ScrcpyConfig {
            fresh_wait,
            ..ScrcpyConfig::default()
        },
        target,
        crop: None,
        scid: 0,
        forward_port: None,
        views_forward: false,
        child: None,
        stream: None,
        control: None,
        live: None,
        close_result: None,
    }
}

/// A snapshot backend: every capture is a new acquisition.
struct SnapshotBackend {
    captures: u8,
}

impl CaptureBackend for SnapshotBackend {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.captures += 1;
        Frame::from_pixels(
            2,
            2,
            vec![self.captures; 12],
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

#[test]
fn rd3i_t1_a_snapshot_backend_meets_any_floor_exactly_as_capture_timed() {
    let floor = CaptureFloor {
        after: Some(Instant::now()),
        after_sequence: Some(41),
    };
    let mut fresh = SnapshotBackend { captures: 0 };
    let mut timed = SnapshotBackend { captures: 0 };
    for _ in 0..2 {
        let by_floor = fresh.capture_fresh(Some(floor)).expect("fresh capture");
        let by_timed = timed.capture_timed().expect("timed capture");
        assert_eq!(by_floor.pixels, by_timed.pixels);
        assert_eq!(
            (by_floor.width, by_floor.height),
            (by_timed.width, by_timed.height)
        );
        assert_eq!(by_floor.backend_name, by_timed.backend_name);
        assert_eq!(by_floor.stream, None);
        assert!(by_floor.capture_acquire_us().is_some());
    }
    assert_eq!(fresh.captures, 2);

    // The primed frame of an explicitly opened snapshot backend is returned for a floor too,
    // exactly as the first plain capture returns it.
    let primed_frame = Frame::from_pixels(
        2,
        2,
        vec![9; 12],
        PixelFormat::Rgb8,
        CaptureBackendName::AdbScreencap,
    )
    .expect("primed frame");
    let mut primed = super::super::PrimedCaptureBackend {
        inner: Box::new(SnapshotBackend { captures: 0 }),
        primed: Some(primed_frame),
        close_result: None,
    };
    let first = primed.capture_fresh(Some(floor)).expect("primed capture");
    assert_eq!(first.pixels, vec![9; 12]);
    let second = primed.capture_fresh(Some(floor)).expect("next capture");
    assert_eq!(second.pixels, vec![1; 12]);
}

#[test]
fn rd3i_t4_a_cropped_stream_records_its_crop_and_an_unrecorded_one_is_judged_as_before() {
    let crop = aligned_crop(1080, 2340, 8).expect("2340 is not a multiple of 8");
    assert_eq!(
        crop,
        ScrcpyCrop {
            x: 0,
            y: 2,
            width: 1080,
            height: 2336
        }
    );
    assert_eq!(aligned_crop(1080, 1920, 8), None);
    let display = CaptureExtent::new(1080, 2340).expect("display");
    let rotation = CaptureRotationObservation::Observed {
        rotation: CaptureRotation::R0,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    };
    let transform = stream_frame_transform(Some(crop), (1080, 2336), display, rotation);
    assert_eq!(
        transform,
        Some(CaptureFrameTransform::Crop(CaptureFrameCrop {
            x: 0,
            y: 2,
            width: 1080,
            height: 2336
        }))
    );
    // A quarter turn transposes the natural-orientation crop.
    let landscape = CaptureExtent::new(2340, 1080).expect("display");
    let turned = CaptureRotationObservation::Observed {
        rotation: CaptureRotation::R90,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    };
    assert_eq!(
        stream_frame_transform(Some(crop), (2336, 1080), landscape, turned),
        Some(CaptureFrameTransform::Crop(CaptureFrameCrop {
            x: 2,
            y: 0,
            width: 2336,
            height: 1080
        }))
    );

    let geometry = |frame_transform| CaptureGeometry {
        backend: CaptureBackendName::Scrcpy,
        source: CaptureGeometrySource::AdbDefaultDisplay {
            serial: "handset:neutral.handset".to_owned(),
            wm_extent: display,
            wm_size_kind: CaptureWmSizeKind::Physical,
        },
        logical_display_extent: display,
        rotation,
        sampled_at: SystemTime::UNIX_EPOCH,
        frame_transform,
        safe_insets: None,
    };
    let frame = CaptureExtent::new(1080, 2336).expect("frame");
    let recorded = geometry(transform);
    assert!(recorded.frame_matches_display(frame));
    let encoded = serde_json::to_string(&recorded).expect("serialize geometry");
    assert_eq!(
        serde_json::from_str::<CaptureGeometry>(&encoded).expect("deserialize geometry"),
        recorded
    );

    // The same frame without a recorded transform is a frame that differs from its display.
    let unrecorded = geometry(None);
    assert!(!unrecorded.frame_matches_display(frame));
    let frame_id = *actingcommand_contract::IdentifierIssuer::new()
        .expect("ids")
        .mint_frame_id()
        .expect("frame id")
        .transport();
    let conclusion = TaskGeometryObservation::assess(
        &TaskGeometryFrame {
            frame_id,
            extent: frame,
            backend: CaptureBackendName::Scrcpy,
            captured_at: SystemTime::UNIX_EPOCH,
            producer: CaptureGeometryObservation::Unknown(
                CaptureGeometryUnknownReason::ProducerObservationAbsent,
            ),
        },
        &CaptureGeometryObservation::Observed(unrecorded),
    );
    assert!(
        matches!(conclusion, TaskGeometryConclusion::AspectMismatch { .. }),
        "{conclusion:?}"
    );
}

/// #402 SCRCPY-EMU (adapted and renamed from "only a handset may select it"): the owner's
/// direction is to try scrcpy on an emulator first, so an emulator may select it too; it stays
/// out of every automatic order, and every other capture backend stays an emulator's.
#[test]
fn rd3i_t5_scrcpy_is_never_an_automatic_candidate_and_either_device_kind_may_select_it() {
    assert!(!super::super::AUTO_CAPTURE_BACKEND_ORDER.contains(&CaptureBackendName::Scrcpy));
    assert_eq!(
        CaptureBackendChoice::parse("scrcpy").expect("scrcpy parses"),
        CaptureBackendChoice::Scrcpy
    );
    assert!(CaptureBackendChoice::Scrcpy.allowed_on(DeviceKind::Emulator));
    assert!(CaptureBackendChoice::Scrcpy.allowed_on(DeviceKind::Handset));
    for choice in [
        CaptureBackendChoice::Adb,
        CaptureBackendChoice::DroidcastRaw,
        CaptureBackendChoice::NemuIpc,
    ] {
        assert!(choice.allowed_on(DeviceKind::Emulator), "{choice:?}");
    }
}

/// Workflow #402 SCRCPY-STILL: the control channel is open (`control=true`, for the video reset
/// alone) and the server deletes its pushed file (`cleanup=true`); every other switch is as
/// before, so nothing the server's clean-up would restore is ever changed.
#[test]
fn server_arguments_change_no_device_setting_and_never_downsample() {
    let config = ScrcpyConfig::default();
    let arguments = server_arguments(&config, 0x0123_abcd, aligned_crop(1080, 2340, 8));
    let expected = [
        "CLASSPATH=/data/local/tmp/actingcommand-scrcpy-server.jar".to_owned(),
        "app_process".to_owned(),
        "/".to_owned(),
        "com.genymobile.scrcpy.Server".to_owned(),
        SCRCPY_SERVER_VERSION.to_owned(),
        "scid=0123abcd".to_owned(),
        "log_level=warn".to_owned(),
        "video=true".to_owned(),
        "audio=false".to_owned(),
        "control=true".to_owned(),
        "tunnel_forward=true".to_owned(),
        "video_codec=h264".to_owned(),
        "video_bit_rate=8000000".to_owned(),
        "max_size=0".to_owned(),
        "min_size_alignment=8".to_owned(),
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
        "crop=1080:2336:0:2".to_owned(),
    ];
    assert_eq!(arguments, expected);
    let switched_on = arguments
        .iter()
        .filter(|argument| argument.ends_with("=true"))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        switched_on,
        [
            "video=true",
            "control=true",
            "tunnel_forward=true",
            "cleanup=true",
            "send_device_meta=true",
            "send_frame_meta=true",
            "send_dummy_byte=true",
            "send_stream_meta=true",
        ]
    );
    for forbidden in [
        "screen_off_timeout",
        "display_ime_policy",
        "display_id",
        "new_display",
        "turn_screen_off",
        "max_fps",
        "angle",
    ] {
        assert!(
            arguments
                .iter()
                .all(|argument| !argument.starts_with(&format!("{forbidden}="))),
            "{forbidden}"
        );
    }
}

/// Coordinator ruling 10-13 (board #403 direction): a server that is not the pinned one makes
/// only this instance's scrcpy capture backend unavailable, with its code; it never stops the
/// Runtime. The code is an error of class `none`; the refusal is not the non-transient device
/// error the host treats as fatal on a capture open, and it holds no device resource.
#[test]
fn a_server_that_is_not_the_pinned_one_makes_only_this_instance_backend_unavailable() {
    use actingcommand_contract::outcome::{Category, LadderClass};
    let code = StreamCaptureCode::ScrcpyServerDigestMismatch;
    assert_eq!(code.category(), Category::Error);
    assert_eq!(code.ladder_class(), LadderClass::NotApplicable);
    let error = checked_server(b"not the pinned server").expect_err("refused");
    assert!(
        error.message().starts_with(code.as_str()),
        "{}",
        error.message()
    );
    assert_eq!(error.severity(), DeviceErrorSeverity::Transient);
    assert!(error.resource_quiescence().is_none());
    assert!(error.resource_close_causes().is_empty());
}

/// Coordinator ruling 10-13 (the instance-level rule of board #403): a scrcpy server that does
/// not start fails only the open of this instance's capture backend, and so only its run, with
/// its code; the ladder handles it (an error of class `environment_fault`) and the Runtime goes
/// on. The open's error is a transient device error, never the non-transient one the host
/// treats as fatal on a capture open, also when the failing step is an adb command.
#[test]
fn a_server_that_does_not_start_fails_only_this_instance_run() {
    use actingcommand_contract::outcome::{Category, LadderClass};
    let code = StreamCaptureCode::ScrcpyServerStartFailed;
    assert_eq!(code.category(), Category::Error);
    assert_eq!(code.ladder_class(), LadderClass::EnvironmentFault);
    let failures = [
        (
            "adb forward reports no local port",
            parse_forward_port("").expect_err("no port"),
        ),
        (
            "an adb step of the start fails",
            start_failure_from(
                DeviceError::fatal("adb push exited with status 1"),
                crate::codes::DeviceStage::CaptureScrcpyServerPush.location(),
            ),
        ),
    ];
    for (case, error) in failures {
        assert!(
            error.message().starts_with(code.as_str()),
            "{case}: {}",
            error.message()
        );
        assert_eq!(error.severity(), DeviceErrorSeverity::Transient, "{case}");
    }
}

/// Workflow #398 RD-1a (model-398 v1.1 §3.5 rules 1 and 2; #717 acceptance, follow-up 2): the
/// scrcpy backend hands adb the serial of a target addressed by one, and every error text it
/// makes names that device only by its label: an adb step of the start whose adb text names the
/// serial, every stream end, a stale capture, a poisoned stream and a capture after close. The
/// search covers the serial as given and in lowercase, in the message, `Display` and `Debug`.
#[test]
fn scrcpy_error_texts_name_a_serial_device_only_by_its_label() {
    const SERIAL: &str = "TESTSERIAL0010";
    const TOKEN: &str = "[device:handset:neutral.scrcpy]";
    let target = DeviceTarget {
        serial: Some(DeviceSerial::handset(SERIAL, "neutral.scrcpy")),
        ..DeviceTarget::default()
    };
    assert_eq!(target.adb_arg(), SERIAL);
    let mut backend = detached_backend_on(target, Duration::from_secs(2));
    let adb_text = format!(
        "adb -s {SERIAL} forward tcp:0 localabstract:scrcpy_00000001 failed with exit code 1\n\
         stdout:\n\nstderr:\nerror: device '{SERIAL}' not found\n"
    );
    let adb_steps = [
        start_failure_from(
            DeviceError::fatal(adb_text.clone()),
            crate::codes::DeviceStage::CaptureScrcpyForward.location(),
        ),
        start_failure_from(
            DeviceError::transient(adb_text),
            crate::codes::DeviceStage::CaptureScrcpyServerPush.location(),
        ),
    ];
    for error in &adb_steps {
        assert!(error.message().contains(TOKEN), "{}", error.message());
    }
    let mut errors = adb_steps.to_vec();
    for end in [
        StreamEnd::SocketClosed,
        StreamEnd::ProtocolInvalid,
        StreamEnd::DecoderUnavailable,
        StreamEnd::DecodeFailed,
        StreamEnd::VideoSizeMismatch,
        StreamEnd::ControlClosed,
    ] {
        errors.push(backend.fresh_failure(FreshWaitFailure::Ended(end)));
    }
    errors.push(backend.fresh_failure(FreshWaitFailure::Stale {
        latest_sequence: Some(3),
    }));
    errors.push(backend.fresh_failure(FreshWaitFailure::Poisoned));
    errors.push(backend.capture_fresh(None).expect_err("no stream is open"));
    let lowercase = SERIAL.to_ascii_lowercase();
    for error in &errors {
        for text in [
            error.message().to_owned(),
            format!("{error}"),
            format!("{error:?}"),
        ] {
            assert!(!text.contains(SERIAL), "{text}");
            assert!(!text.to_ascii_lowercase().contains(&lowercase), "{text}");
        }
    }
}

// Workflow #402 SCRCPY-STILL: a still screen sends no frame; a capture with a floor asks the
// server for a new capture session (the video reset) and still takes only a frame that meets
// the floor.

/// The video size of the still-screen streams.
const STILL_VIDEO: (u32, u32) = (8, 16);
/// The key frame flag of a media packet's header.
const KEY_FRAME_FLAG: u64 = 1 << 61;
/// The whole wait of a capture in these streams (the default `fresh_wait`).
const FRESH_WAIT: Duration = Duration::from_secs(2);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// The device presentation time of a frame encoded at host time `encoded`: the still stream's
/// first frame (presentation time 1 s) arrived 10 ms after the epoch with no latency, so the
/// device clock reads 990 ms ahead of the time since the epoch.
fn pts_at(epoch: Instant, encoded: Instant) -> u64 {
    u64::try_from(encoded.duration_since(epoch).as_micros()).expect("a short test") + 990_000
}

/// A stream that sent its first session (`STILL_VIDEO`), its codec configuration and one key
/// frame (sequence 1, arrived 10 ms after the epoch), then went still. Returns the slot and the
/// pump that read it.
fn still_stream(epoch: Instant) -> (FrameSlot, StreamPump) {
    let slot = FrameSlot::new(epoch, Duration::from_secs(10));
    let mut pump = StreamPump::new(ExpectedVideo::of(None, STILL_VIDEO));
    let mut decoder = FakeDecoder { size: STILL_VIDEO };
    let arrival = epoch + ms(10);
    for packet in [
        session_packet(STILL_VIDEO.0, STILL_VIDEO.1),
        media_packet(0, true, &[0, 0, 0, 1, 0x67]),
        media_packet(1_000_000 | KEY_FRAME_FLAG, false, &[1]),
    ] {
        pump.pump_one(&mut Cursor::new(packet), &mut decoder, &slot, &|| arrival)
            .expect("the first session");
    }
    (slot, pump)
}

/// The server's answer to one reset: the size its decoder gives and the packets it sends, each
/// with the host time it arrives.
struct Answer {
    decoded: (u32, u32),
    packets: Vec<(Instant, Vec<u8>)>,
}

/// The usual answer: a new session of `size`, its codec configuration and a key frame of the
/// screen as it is (pixels `value`), encoded 30 ms after the reset and arrived 10 ms later.
fn new_session(epoch: Instant, size: (u32, u32), value: u8) -> impl FnMut(Instant) -> Answer {
    move |reset_at| {
        let encoded = reset_at + ms(30);
        let arrived = encoded + ms(10);
        Answer {
            decoded: size,
            packets: vec![
                (arrived, session_packet(size.0, size.1)),
                (arrived, media_packet(0, true, &[0, 0, 0, 1, 0x67])),
                (
                    arrived,
                    media_packet(pts_at(epoch, encoded) | KEY_FRAME_FLAG, false, &[value]),
                ),
            ],
        }
    }
}

/// The server behind a scripted stream. A reset goes through the backend's own control sender
/// (so what it writes is the real message); then the server's answer is read by the stream's
/// own pump into the slot, as the reader thread would read it, and a stream end it meets is
/// recorded in the slot as the reader thread records it.
struct ScriptedServer<'a> {
    control: ResetOnlyControl<Vec<u8>>,
    pump: StreamPump,
    decoder: FakeDecoder,
    slot: &'a FrameSlot,
    clock: &'a ScriptedClock,
    answer: Box<dyn FnMut(Instant) -> Answer + 'a>,
    resets: Vec<Instant>,
}

impl<'a> ScriptedServer<'a> {
    fn new(
        slot: &'a FrameSlot,
        pump: StreamPump,
        clock: &'a ScriptedClock,
        answer: impl FnMut(Instant) -> Answer + 'a,
    ) -> Self {
        Self {
            control: ResetOnlyControl::new(Vec::new()),
            pump,
            decoder: FakeDecoder { size: STILL_VIDEO },
            slot,
            clock,
            answer: Box::new(answer),
            resets: Vec::new(),
        }
    }

    /// When each reset was sent, and every byte the control sender wrote.
    fn into_sent(self) -> (Vec<Instant>, Vec<u8>) {
        (self.resets, self.control.into_inner())
    }
}

impl ResetVideo for ScriptedServer<'_> {
    fn reset_video(&mut self) -> io::Result<()> {
        self.control.reset_video()?;
        let at = self.clock.now();
        self.resets.push(at);
        let answer = (self.answer)(at);
        self.decoder.size = answer.decoded;
        for (arrival, packet) in answer.packets {
            let pumped = self.pump.pump_one(
                &mut Cursor::new(packet),
                &mut self.decoder,
                self.slot,
                &|| arrival,
            );
            if let Err(end) = pumped {
                self.slot.update(|state| state.end(end));
                break;
            }
        }
        Ok(())
    }
}

/// A clock at `now` with no scripted arrival: the screen stays still.
fn still_clock(now: Instant) -> ScriptedClock {
    ScriptedClock {
        now: Cell::new(now),
        arrivals: RefCell::new(VecDeque::new()),
    }
}

/// The floor of the first capture after an input that completed at `input_completed`, the
/// stream having delivered frame 1.
fn after_input(input_completed: Instant) -> CaptureFloor {
    CaptureFloor {
        after: Some(input_completed),
        after_sequence: Some(1),
    }
}

/// A still screen: after the first frame no frame comes. A capture with a floor waits the quiet
/// wait, sends exactly one reset (the one-byte message), and takes the key frame of the session
/// the reset started, which passes both checks on its own: it arrived after the input completed
/// and its estimated encode time is not earlier.
#[test]
fn still_a_still_screen_gets_exactly_one_reset_and_the_new_session_frame_passes_both_checks() {
    let epoch = Instant::now();
    let (slot, pump) = still_stream(epoch);
    let input_completed = epoch + ms(100);
    let clock = still_clock(input_completed);
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, STILL_VIDEO, 2));
    let mut gate = ResetGate::default();
    let delivered = slot
        .wait_fresh_or_reset(
            after_input(input_completed),
            FRESH_WAIT,
            MARGIN,
            &mut gate,
            &mut server,
            &clock,
        )
        .expect("the key frame of the new session");
    let reset_at = input_completed + RESET_QUIET_WAIT;
    assert_eq!(delivered.stamp().sequence, 2);
    assert_eq!(delivered.stamp().received_at, reset_at + ms(40));
    assert_eq!(
        delivered.stamp().device_pts_us,
        pts_at(epoch, reset_at + ms(30))
    );
    assert_eq!(delivered.picture.dimensions(), STILL_VIDEO);
    {
        let state = slot.state.lock().expect("slot state");
        assert_eq!(state.sessions, 2);
        assert!(delivered.stamp().received_at > input_completed);
        let by_time_only = CaptureFloor {
            after: Some(input_completed),
            after_sequence: None,
        };
        assert!(state.meets(&delivered, &by_time_only, MARGIN));
    }
    let (resets, sent) = server.into_sent();
    assert_eq!(resets, [reset_at]);
    assert_eq!(sent, [RESET_VIDEO_TYPE]);
}

/// Workflow #515 S2a: a session bounds every capture after an input by it, so the usual floor
/// names the input's moment and no sequence, the same one until the next input. On a still screen
/// the first capture gets the frame its reset brought. Asked again with that floor, long after the
/// interval that would allow another reset, a capture takes the same frame at once: it waits
/// nothing and resets nothing.
#[test]
fn still_the_same_time_floor_asked_again_takes_its_frame_at_once_and_resets_no_more() {
    let epoch = Instant::now();
    let (slot, pump) = still_stream(epoch);
    let input_completed = epoch + ms(100);
    let clock = still_clock(input_completed);
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, STILL_VIDEO, 2));
    let mut gate = ResetGate::default();
    let floor = CaptureFloor {
        after: Some(input_completed),
        after_sequence: None,
    };
    let first = slot
        .wait_fresh_or_reset(floor, FRESH_WAIT, MARGIN, &mut gate, &mut server, &clock)
        .expect("the key frame of the new session");
    assert_eq!(first.stamp().sequence, 2);

    let asked_again = clock.now() + RESET_MIN_INTERVAL + FRESH_WAIT;
    clock.now.set(asked_again);
    let second = slot
        .wait_fresh_or_reset(floor, FRESH_WAIT, MARGIN, &mut gate, &mut server, &clock)
        .expect("the frame the first capture got");
    assert_eq!(second.stamp(), first.stamp());
    assert_eq!(clock.now(), asked_again, "it waited nothing");
    let (resets, sent) = server.into_sent();
    assert_eq!(resets, [input_completed + RESET_QUIET_WAIT]);
    assert_eq!(sent, [RESET_VIDEO_TYPE]);
}

/// The frames a reset brings are judged as any other: the answer here is old on purpose. A
/// frame that arrived before the input completed, or one that arrived after it but was encoded
/// before it, is not delivered; the capture waits its whole wait, sends no second reset and
/// fails `capture_frame_stale`.
#[test]
fn still_frames_after_a_reset_pass_the_same_two_checks_and_old_ones_end_stale() {
    let epoch = Instant::now();
    let input_completed = epoch + ms(100);
    let cases = [
        (
            "arrived before the input completed",
            epoch + ms(80),
            epoch + ms(90),
        ),
        (
            "arrived after the input completed, encoded before it",
            epoch + ms(60),
            epoch + ms(400),
        ),
    ];
    for (case, encoded, arrived) in cases {
        let (slot, pump) = still_stream(epoch);
        let clock = still_clock(input_completed);
        let answer = move |_reset_at: Instant| Answer {
            decoded: STILL_VIDEO,
            packets: vec![
                (arrived, session_packet(STILL_VIDEO.0, STILL_VIDEO.1)),
                (
                    arrived,
                    media_packet(pts_at(epoch, encoded) | KEY_FRAME_FLAG, false, &[2]),
                ),
            ],
        };
        let mut server = ScriptedServer::new(&slot, pump, &clock, answer);
        let failure = slot
            .wait_fresh_or_reset(
                after_input(input_completed),
                FRESH_WAIT,
                MARGIN,
                &mut ResetGate::default(),
                &mut server,
                &clock,
            )
            .expect_err(case);
        assert_eq!(
            failure,
            FreshWaitFailure::Stale {
                latest_sequence: Some(2)
            },
            "{case}"
        );
        assert_eq!(clock.now(), input_completed + FRESH_WAIT, "{case}");
        {
            let state = slot.state.lock().expect("slot state");
            let frame = state.latest.as_ref().expect("the reset's frame");
            assert_eq!(frame.stamp().received_at, arrived, "{case}");
            let by_time_only = CaptureFloor {
                after: Some(input_completed),
                after_sequence: None,
            };
            assert!(!state.meets(frame, &by_time_only, MARGIN), "{case}");
        }
        let error = detached_backend(FRESH_WAIT).fresh_failure(failure);
        assert!(
            error
                .message()
                .starts_with(StreamCaptureCode::CaptureFrameStale.as_str()),
            "{case}: {}",
            error.message()
        );
        let (resets, sent) = server.into_sent();
        assert_eq!(resets, [input_completed + RESET_QUIET_WAIT], "{case}");
        assert_eq!(sent, [RESET_VIDEO_TYPE], "{case}");
    }
}

/// A screen that is moving sends a frame within the quiet wait: the capture takes it and sends
/// no reset.
#[test]
fn still_a_moving_screen_gets_its_frame_without_a_reset() {
    let epoch = Instant::now();
    let (slot, pump) = still_stream(epoch);
    let input_completed = epoch + ms(100);
    let clock = ScriptedClock {
        now: Cell::new(input_completed),
        arrivals: RefCell::new(VecDeque::from([(
            epoch + ms(150),
            pts_at(epoch, epoch + ms(140)),
            2,
        )])),
    };
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, STILL_VIDEO, 3));
    let delivered = slot
        .wait_fresh_or_reset(
            after_input(input_completed),
            FRESH_WAIT,
            MARGIN,
            &mut ResetGate::default(),
            &mut server,
            &clock,
        )
        .expect("the frame of the moving screen");
    assert_eq!(delivered.stamp().sequence, 2);
    assert_eq!(delivered.stamp().received_at, epoch + ms(150));
    assert!(clock.now() < input_completed + RESET_QUIET_WAIT);
    let (resets, sent) = server.into_sent();
    assert!(resets.is_empty());
    assert!(sent.is_empty());
}

/// Captures in a row on a still screen: each needs a reset, and the resets are never closer
/// than the minimum interval, so each capture after the first waits for the moment it may send
/// one. A capture whose whole wait ends before that moment sends none and fails stale. A reset
/// stays in flight (no session started since it) until a whole fresh wait passed.
#[test]
fn still_captures_in_a_row_reset_no_more_often_than_the_minimum_interval() {
    let epoch = Instant::now();
    let (slot, pump) = still_stream(epoch);
    let clock = still_clock(epoch + ms(100));
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, STILL_VIDEO, 2));
    let mut gate = ResetGate::default();
    let mut last = 1;
    for capture in 0..5 {
        let began = clock.now();
        let floor = CaptureFloor {
            after: None,
            after_sequence: Some(last),
        };
        let delivered = slot
            .wait_fresh_or_reset(floor, FRESH_WAIT, MARGIN, &mut gate, &mut server, &clock)
            .expect("each capture gets the frame its reset brings");
        assert!(delivered.stamp().sequence > last, "capture {capture}");
        last = delivered.stamp().sequence;
        assert!(clock.now() - began <= FRESH_WAIT, "capture {capture}");
    }
    let began = clock.now();
    let short = slot
        .wait_fresh_or_reset(
            CaptureFloor {
                after: None,
                after_sequence: Some(last),
            },
            ms(500),
            MARGIN,
            &mut gate,
            &mut server,
            &clock,
        )
        .expect_err("no reset may be sent within 500 ms of the last one");
    assert_eq!(
        short,
        FreshWaitFailure::Stale {
            latest_sequence: Some(last)
        }
    );
    assert_eq!(clock.now(), began + ms(500));
    let (resets, sent) = server.into_sent();
    assert_eq!(resets.len(), 5);
    assert_eq!(resets[0], epoch + ms(100) + RESET_QUIET_WAIT);
    for pair in resets.windows(2) {
        assert_eq!(pair[1] - pair[0], RESET_MIN_INTERVAL);
    }
    assert_eq!(sent, [RESET_VIDEO_TYPE; 5]);

    let sent_at = epoch;
    let mut gate = ResetGate::default();
    assert_eq!(gate.earliest(1, FRESH_WAIT, sent_at), sent_at);
    gate.sent(sent_at, 1);
    // A session started since: the minimum interval alone holds the next reset back.
    assert_eq!(
        gate.earliest(2, FRESH_WAIT, sent_at + ms(10)),
        sent_at + RESET_MIN_INTERVAL
    );
    // None started since: the reset is in flight until a whole fresh wait passed.
    assert_eq!(
        gate.earliest(1, FRESH_WAIT, sent_at + ms(1500)),
        sent_at + FRESH_WAIT
    );
    assert_eq!(
        gate.earliest(1, FRESH_WAIT, sent_at + ms(3000)),
        sent_at + ms(3000)
    );
}

/// The session a reset starts is judged by the size rule of every session: the same size or its
/// quarter turn goes on (the frame has the turned size), any other size ends the stream with
/// `scrcpy_video_size_mismatch`, at once and for every capture after it.
#[test]
fn still_a_new_session_after_a_reset_is_judged_by_the_size_rule() {
    let epoch = Instant::now();
    let input_completed = epoch + ms(100);
    let turned = (STILL_VIDEO.1, STILL_VIDEO.0);
    {
        let (slot, pump) = still_stream(epoch);
        let clock = still_clock(input_completed);
        let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, turned, 2));
        let delivered = slot
            .wait_fresh_or_reset(
                after_input(input_completed),
                FRESH_WAIT,
                MARGIN,
                &mut ResetGate::default(),
                &mut server,
                &clock,
            )
            .expect("a quarter turn goes on");
        assert_eq!(delivered.picture.dimensions(), turned);
        assert_eq!(slot.video(), Some(turned));
    }
    let (slot, pump) = still_stream(epoch);
    let clock = still_clock(input_completed);
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, (8, 8), 2));
    let failure = slot
        .wait_fresh_or_reset(
            after_input(input_completed),
            FRESH_WAIT,
            MARGIN,
            &mut ResetGate::default(),
            &mut server,
            &clock,
        )
        .expect_err("another size ends the stream");
    assert_eq!(
        failure,
        FreshWaitFailure::Ended(StreamEnd::VideoSizeMismatch)
    );
    assert_eq!(clock.now(), input_completed + RESET_QUIET_WAIT);
    let error = detached_backend(FRESH_WAIT).fresh_failure(failure);
    assert!(
        error
            .message()
            .starts_with(StreamCaptureCode::ScrcpyVideoSizeMismatch.as_str()),
        "{}",
        error.message()
    );
    assert_eq!(
        slot.wait_fresh(None, Duration::ZERO, MARGIN, &clock)
            .expect_err("the stream ended"),
        FreshWaitFailure::Ended(StreamEnd::VideoSizeMismatch)
    );
}

/// What the device sends on the control channel, read in chunks as they come.
struct DeviceChannel {
    chunks: mpsc::Receiver<Vec<u8>>,
    pending: Cursor<Vec<u8>>,
}

impl Read for DeviceChannel {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.pending.read(buffer)?;
            if read > 0 || buffer.is_empty() {
                return Ok(read);
            }
            match self.chunks.recv() {
                Ok(chunk) => self.pending = Cursor::new(chunk),
                Err(_) => return Ok(0),
            }
        }
    }
}

/// A control channel whose reads fail.
struct BrokenChannel;

impl Read for BrokenChannel {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from(ErrorKind::ConnectionReset))
    }
}

/// What the device sends on the control channel (its clipboard, an acknowledgement) is read
/// and dropped on its own thread, which keeps nothing of it but a count: while that thread
/// still waits for more, a capture on a still screen takes its frame. A channel that fails ends
/// the drain.
#[test]
fn still_device_messages_on_the_control_channel_are_dropped_and_never_hold_up_a_capture() {
    let (device, chunks) = mpsc::channel::<Vec<u8>>();
    let drain = thread::spawn(move || {
        let mut channel = DeviceChannel {
            chunks,
            pending: Cursor::new(Vec::new()),
        };
        drain_device_messages(&mut channel)
    });
    let mut clipboard = vec![0u8];
    clipboard.extend_from_slice(&6u32.to_be_bytes());
    clipboard.extend_from_slice(b"secret");
    let mut acknowledgement = vec![1u8];
    acknowledgement.extend_from_slice(&7u64.to_be_bytes());
    device.send(clipboard.clone()).expect("the clipboard");
    device
        .send(acknowledgement.clone())
        .expect("the acknowledgement");

    let epoch = Instant::now();
    let (slot, pump) = still_stream(epoch);
    let input_completed = epoch + ms(100);
    let clock = still_clock(input_completed);
    let mut server = ScriptedServer::new(&slot, pump, &clock, new_session(epoch, STILL_VIDEO, 2));
    let delivered = slot
        .wait_fresh_or_reset(
            after_input(input_completed),
            FRESH_WAIT,
            MARGIN,
            &mut ResetGate::default(),
            &mut server,
            &clock,
        )
        .expect("the capture does not wait for the control channel");
    assert_eq!(delivered.stamp().sequence, 2);
    assert!(!drain.is_finished());

    drop(device);
    let dropped = drain.join().expect("the drain thread");
    assert_eq!(dropped, (clipboard.len() + acknowledgement.len()) as u64);
    assert_eq!(drain_device_messages(&mut BrokenChannel), 0);
}

/// The control sender sends nothing but the video reset: each call writes the one byte of
/// `RESET_VIDEO` (type 17 of the pinned server's protocol, no payload) and nothing else, and it
/// has no other way to write. A reset the control socket refuses ends the stream at once with
/// `scrcpy_stream_ended`.
#[test]
fn still_the_control_channel_sends_nothing_but_the_video_reset() {
    assert_eq!(RESET_VIDEO_TYPE, 17);
    let mut control = ResetOnlyControl::new(Vec::<u8>::new());
    for _ in 0..3 {
        control.reset_video().expect("a reset into memory");
    }
    assert_eq!(control.into_inner(), [17u8, 17, 17]);

    struct RefusingSocket;
    impl Write for RefusingSocket {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(ErrorKind::ConnectionReset))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let epoch = Instant::now();
    let (slot, _pump) = still_stream(epoch);
    let input_completed = epoch + ms(100);
    let clock = still_clock(input_completed);
    let mut refused = ResetOnlyControl::new(RefusingSocket);
    let failure = slot
        .wait_fresh_or_reset(
            after_input(input_completed),
            FRESH_WAIT,
            MARGIN,
            &mut ResetGate::default(),
            &mut refused,
            &clock,
        )
        .expect_err("the refused reset ends the stream");
    assert_eq!(failure, FreshWaitFailure::Ended(StreamEnd::ControlClosed));
    assert_eq!(clock.now(), input_completed + RESET_QUIET_WAIT);
    let error = detached_backend(FRESH_WAIT).fresh_failure(failure);
    assert!(
        error
            .message()
            .starts_with(StreamCaptureCode::ScrcpyStreamEnded.as_str()),
        "{}",
        error.message()
    );
    assert_eq!(error.severity(), DeviceErrorSeverity::Transient);
}
