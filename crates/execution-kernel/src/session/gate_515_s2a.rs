// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 S2a (`contracts/backend-open-observation.md`, "Stream backends and frame
//! freshness" and "First actual capture in the opening request"): the session's worker bounds every
//! capture after an input by that input's completion, whoever asked for the capture, and keeps the
//! opens a capture backend reports on its frame. The backends are scripted and run on one clock the
//! gate moves: the session reads it through its provider (`session_now`), each input moves it on by
//! the time it takes, and the stream holds a frame of before every input, stamps the next one on it
//! when it is asked for one, and writes down every floor it was asked with. Nothing sleeps or waits
//! and no floor comes from a real clock, so each is asserted as the exact value it has to be.

use super::*;
use crate::ExecutionKernel;
// The instant every time here is counted from: the crate's tests' own (`tests::counted_from`),
// taken once and never used to measure anything; this gate reads no clock of its own.
use crate::tests::counted_from as origin;
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, BackendOpenReport, BackendOpenSource,
    IdentifierIssuer, InstanceId,
};
use actingcommand_device::{
    BackendOpenObservation, CaptureBackendName, CaptureFloor, DeviceResourceCloseOutcome,
    FrameMemoryBudget, FrameStreamStamp, OpenedBackend, PixelFormat,
};

const ALIAS: &str = "node.a";

/// How long a scripted input takes: it returns this much later than it started, so a moment read
/// before the input is told apart from the one it returned at.
const INPUT_TAKES_MS: u64 = 40;

/// The instant the gate's clock reads `ms` milliseconds after its zero.
fn at(ms: u64) -> Instant {
    origin() + Duration::from_millis(ms)
}

/// A floor of `after_ms` on the gate's clock and of `after_sequence`.
fn floor(after_ms: Option<u64>, after_sequence: Option<u64>) -> CaptureFloor {
    CaptureFloor {
        after: after_ms.map(at),
        after_sequence,
    }
}

/// The gate's clock, what the scripted backends were asked and what they are to do next.
#[derive(Default)]
struct Script {
    /// The clock, in milliseconds. The test sets it and an input moves it on; nothing else does.
    now_ms: u64,
    /// The next input is refused before anything is sent, as one its backend does not perform.
    refuse_input: bool,
    /// The floor each capture of the stream was asked with, in order.
    floors: Vec<Option<CaptureFloor>>,
    /// The stream started itself again for its next frame, which carries that open's report.
    restarted: bool,
}

struct ScriptedInput {
    script: Arc<Mutex<Script>>,
}

impl ScriptedInput {
    fn act(&self) -> DeviceResult<()> {
        let mut script = self.script.lock().expect("script");
        if std::mem::take(&mut script.refuse_input) {
            return Err(
                DeviceError::transient("the scripted input does not perform this")
                    .with_input_unsupported(),
            );
        }
        script.now_ms += INPUT_TAKES_MS;
        Ok(())
    }
}

impl InputBackend for ScriptedInput {
    fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        self.act()
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        self.act()
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        self.act()
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        self.act()
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        self.act()
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        self.act()
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The report of an open the stream made itself.
fn restart_report() -> BackendOpenReport {
    let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
    report.source = BackendOpenSource::Native;
    report.requested = "scripted_stream".into();
    report.status = BackendObservationStatus::Passed;
    report
}

/// A stream backend: it hands over the latest frame it holds when that frame meets the floor, else
/// the next one, which arrives as it is asked for.
struct ScriptedStream {
    script: Arc<Mutex<Script>>,
    latest: FrameStreamStamp,
}

impl CaptureBackend for ScriptedStream {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.capture_fresh(None)
    }

    fn capture_fresh(&mut self, floor: Option<CaptureFloor>) -> DeviceResult<Frame> {
        let mut script = self.script.lock().expect("script");
        script.floors.push(floor);
        let too_old = floor.is_some_and(|floor| {
            floor
                .after
                .is_some_and(|after| self.latest.received_at < after)
                || floor
                    .after_sequence
                    .is_some_and(|sequence| self.latest.sequence <= sequence)
        });
        if too_old {
            self.latest = FrameStreamStamp {
                sequence: self.latest.sequence + 1,
                device_pts_us: 0,
                received_at: at(script.now_ms),
            };
        }
        let mut frame = Frame::from_pixels(
            2,
            1,
            vec![0; 6],
            PixelFormat::Rgb8,
            CaptureBackendName::Scrcpy,
        )?;
        frame.stream = Some(self.latest);
        if std::mem::take(&mut script.restarted) {
            frame
                .backend_open_observations
                .push(BackendOpenObservation::new(restart_report()));
        }
        Ok(frame)
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// A snapshot backend: every capture takes a new picture, by the trait's own `capture_fresh`.
struct ScriptedSnapshot {
    captures: u8,
}

impl CaptureBackend for ScriptedSnapshot {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.captures += 1;
        Frame::from_pixels(
            2,
            1,
            vec![self.captures; 6],
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

struct ScriptedProvider {
    instance: ResolvedExecutionInstance,
    script: Arc<Mutex<Script>>,
    /// The instance's capture backend is the stream, else the snapshot backend.
    stream: bool,
}

impl ExecutionBackendProvider for ScriptedProvider {
    fn instance_aliases(&self) -> Vec<String> {
        vec![ALIAS.to_owned()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == ALIAS).then(|| self.instance.clone())
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        let backend: Box<dyn InputBackend> = Box::new(ScriptedInput {
            script: Arc::clone(&self.script),
        });
        Ok(OpenedBackend::unobserved(backend, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        let backend: Box<dyn CaptureBackend> = if self.stream {
            // Its first frame arrived at the clock's zero, before every input of a gate.
            Box::new(ScriptedStream {
                script: Arc::clone(&self.script),
                latest: FrameStreamStamp {
                    sequence: 1,
                    device_pts_us: 0,
                    received_at: at(0),
                },
            })
        } else {
            Box::new(ScriptedSnapshot { captures: 0 })
        };
        let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
        report.source = BackendOpenSource::Native;
        Ok(OpenedBackend::new(backend, report))
    }

    fn session_now(&self) -> Instant {
        at(self.script.lock().expect("script").now_ms)
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("no test here controls an application"))
    }
}

/// A scheduler-shaped step witness for driving the kernel's input directly.
#[cfg(test)]
fn step_witness() -> Arc<FencedWrite> {
    let issuer = IdentifierIssuer::new().expect("ids");
    Arc::new(actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    ))
}

fn budget() -> FrameMemoryBudget {
    FrameMemoryBudget::new(|| Ok(1 << 20))
}

struct Bench {
    kernel: ExecutionKernel,
    script: Arc<Mutex<Script>>,
    instance: InstanceId,
}

impl Bench {
    /// The clock at its zero, nothing opened yet.
    fn new(stream: bool) -> Self {
        let instance = *IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance")
            .transport();
        let script = Arc::new(Mutex::new(Script::default()));
        Self {
            kernel: ExecutionKernel::new(Arc::new(ScriptedProvider {
                instance: ResolvedExecutionInstance::new(instance, "scripted"),
                script: Arc::clone(&script),
                stream,
            })),
            script,
            instance,
        }
    }

    /// Never held across a call of the kernel, whose backends take it on the session's thread.
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().expect("script")
    }

    /// Sets the clock to `ms`.
    fn clock(&self, ms: u64) {
        self.script().now_ms = ms;
    }

    /// One tap that starts at `ms`; it returns, the clock with it, [`INPUT_TAKES_MS`] later.
    fn tap_from(&self, ms: u64) {
        self.clock(ms);
        self.kernel
            .input(ALIAS, InputAction::Tap { x: 1, y: 2 }, step_witness())
            .expect("the tap");
    }

    fn capture(&self) -> Frame {
        self.kernel.capture(ALIAS).expect("a capture")
    }

    /// A run's capture, the one entry whose caller gives a floor of its own.
    fn capture_at(&self, floor: CaptureFloor) -> Frame {
        self.kernel
            .capture_frame_retained_with_geometry_session_and_registration_guard(
                ALIAS,
                None,
                Some(floor),
                (),
                budget(),
            )
            .expect("a run's capture")
            .0
    }

    fn floors(&self) -> Vec<Option<CaptureFloor>> {
        self.script().floors.clone()
    }

    fn close(&self) {
        self.kernel.close().expect("the kernel closes");
    }
}

fn sequence(frame: &Frame) -> u64 {
    frame.stream.expect("a stream's frame").sequence
}

fn reports(observations: &[BackendOpenObservation]) -> Vec<BackendOpenReport> {
    observations
        .iter()
        .map(|observation| observation.report.clone())
        .collect()
}

// The stream holds frame 1, of before every input. A capture before the tap gets it, with no floor.
// The tap starts at 100 and returns at 140; from 200 on a capture without a frame, a monitor
// probe's and a Lab operation's or an observe's, none of whose callers gives a floor, are each asked
// with 140, neither the tap's start nor their own moment, and get frame 2; so is a capture once the
// lease that tapped ended. The second tap, returned at 340, bounds the capture after it.
#[test]
fn s2a_every_capture_after_an_input_is_bounded_by_it_whoever_asked() {
    let bench = Bench::new(true);
    assert_eq!(sequence(&bench.capture()), 1);

    bench.tap_from(100);
    bench.clock(200);
    let frame_id = *IdentifierIssuer::new()
        .expect("issuer")
        .mint_frame_id()
        .expect("frame")
        .transport();
    let captured = [
        bench.kernel.capture(ALIAS),
        bench.kernel.capture_retained_with_registration_guard(
            ALIAS,
            FrameOwner::Observer,
            (),
            budget(),
        ),
        bench.kernel.capture_frame_retained_with_registration_guard(
            ALIAS,
            Some(frame_id),
            FrameOwner::Lease,
            (),
            budget(),
        ),
    ];
    for frame in captured {
        assert_eq!(sequence(&frame.expect("a capture after the tap")), 2);
    }
    bench
        .kernel
        .forget_input_frames(bench.instance)
        .expect("the lease ends");
    assert_eq!(sequence(&bench.capture()), 2);

    let first_tap = Some(floor(Some(100 + INPUT_TAKES_MS), None));
    assert_eq!(
        bench.floors(),
        [None, first_tap, first_tap, first_tap, first_tap]
    );

    bench.tap_from(300);
    assert_eq!(sequence(&bench.capture()), 3);
    let second_tap = Some(floor(Some(300 + INPUT_TAKES_MS), None));
    assert_eq!(
        bench.floors(),
        [None, first_tap, first_tap, first_tap, first_tap, second_tap]
    );
    bench.close();
}

// The opens an instance's resume makes: the capture opened after a tap takes its first frame under
// the moment the tap returned at, as any capture.
#[test]
fn s2a_an_explicit_open_after_an_input_is_bounded_by_it_too() {
    let bench = Bench::new(true);
    bench.tap_from(100);
    bench.clock(200);
    bench
        .kernel
        .open_instance_backends(ALIAS, (), budget())
        .expect("the capture opens");
    assert_eq!(
        bench.floors(),
        [Some(floor(Some(100 + INPUT_TAKES_MS), None))]
    );
    bench.close();
}

// No input was done: none asked for stays none, a run's own floors arrive member for member, and an
// input its backend refused before it sent anything bounds nothing.
#[test]
fn s2a_without_an_input_the_callers_floor_goes_on_as_it_came() {
    let bench = Bench::new(true);
    let polled = floor(None, Some(1));
    let own = floor(Some(10), Some(2));
    bench.clock(20);
    bench.capture();
    bench.capture_at(polled);
    bench.capture_at(own);

    bench.clock(100);
    bench.script().refuse_input = true;
    let refused = bench
        .kernel
        .input_prepared_retained_with_registration_guard(
            ALIAS,
            bench
                .kernel
                .prepare_input(InputAction::Tap { x: 1, y: 2 })
                .expect("the tap's plan"),
            step_witness(),
            (),
        )
        .expect_err("the input is refused");
    assert!(refused.input_refused_holding_nothing());
    bench.clock(200);
    bench.capture();

    assert_eq!(bench.floors(), [None, Some(polled), Some(own), None]);
    bench.close();
}

// The tap starts at 100 and returns at 140. A run's own moment one millisecond later arrives as the
// run gave it; one of before the tap returned, and a floor that names a sequence alone, are raised to
// 140, each with its own sequence kept.
#[test]
fn s2a_the_later_of_the_callers_floor_and_the_inputs_is_asked_for() {
    let bench = Bench::new(true);
    let started = 100;
    let returned = started + INPUT_TAKES_MS;
    bench.tap_from(started);
    bench.clock(200);
    let later = floor(Some(returned + 1), Some(7));
    bench.capture_at(later);
    bench.capture_at(floor(Some(started), Some(1)));
    bench.capture_at(floor(None, Some(2)));

    assert_eq!(
        bench.floors(),
        [
            Some(later),
            Some(floor(Some(returned), Some(1))),
            Some(floor(Some(returned), Some(2))),
        ]
    );
    bench.close();
}

// A snapshot backend, tapped before each capture and never tapped: the same pictures, one new one
// for each capture, and the same members and open reports on the frames.
#[test]
fn s2a_a_snapshot_backend_answers_after_an_input_as_without_one() {
    let untouched = Bench::new(false);
    let tapped = Bench::new(false);
    for picture in 1..=2_u8 {
        let plain = untouched.capture();
        tapped.tap_from(100 * u64::from(picture));
        let after_tap = tapped.capture();
        assert_eq!(after_tap.pixels, vec![picture; 6]);
        assert_eq!(after_tap.pixels, plain.pixels);
        assert_eq!(
            (after_tap.width, after_tap.height),
            (plain.width, plain.height)
        );
        assert_eq!(after_tap.pixel_format, plain.pixel_format);
        assert_eq!(after_tap.original_png, plain.original_png);
        assert_eq!(after_tap.backend_name, plain.backend_name);
        assert_eq!(after_tap.geometry, plain.geometry);
        assert_eq!(after_tap.selection, plain.selection);
        assert_eq!(after_tap.stream, None);
        assert_eq!(
            reports(&after_tap.backend_open_observations),
            reports(&plain.backend_open_observations)
        );
    }
    untouched.close();
    tapped.close();
}

// A stream that started itself again inside a capture reports that open on its frame. It is kept
// after the open the kernel made for the same capture, on a session whose backend was open already
// it stands alone, and it goes with the failure when the frame is refused by its memory admission.
// Each takes the session's generation; the kernel completes the check of its own open alone.
#[test]
fn s2a_an_open_the_capture_backend_made_itself_is_kept() {
    let bench = Bench::new(true);
    let mut opened = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
    opened.source = BackendOpenSource::Native;
    opened.capture_check = BackendObservationStatus::Passed;
    opened.frame_width = Some(2);
    opened.frame_height = Some(1);
    opened.session_generation = 1;
    let mut restarted = restart_report();
    restarted.session_generation = 1;

    bench.script().restarted = true;
    let first = bench.capture();
    assert_eq!(
        reports(&first.backend_open_observations),
        [opened, restarted.clone()]
    );
    let quiet = bench.capture();
    assert!(quiet.backend_open_observations.is_empty());

    bench.script().restarted = true;
    let later = bench.capture();
    assert_eq!(
        reports(&later.backend_open_observations),
        std::slice::from_ref(&restarted)
    );

    bench.script().restarted = true;
    let refused = bench
        .kernel
        .capture_retained_with_registration_guard(
            ALIAS,
            FrameOwner::Observer,
            (),
            FrameMemoryBudget::new(|| Ok(0)),
        )
        .expect_err("a budget of nothing admits no frame");
    assert_eq!(
        reports(refused.failure_context().backend_open_observations()),
        std::slice::from_ref(&restarted)
    );
    bench.close();
}
