// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 S2a (`contracts/backend-open-observation.md`, "Stream backends and frame
//! freshness" and "First actual capture in the opening request"): the session's worker bounds every
//! capture after an input by that input's completion, whoever asked for the capture, and keeps the
//! opens a capture backend reports on its frame. The backends are scripted: the input reads the
//! moment it was done as its last act, the stream holds a frame of before every input and stamps
//! the next one when it is asked for one, and both write down what they were asked. Nothing sleeps
//! or waits; instants of the one host clock are only compared with each other.

use super::*;
use crate::ExecutionKernel;
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, BackendOpenReport, BackendOpenSource,
    IdentifierIssuer, InstanceId,
};
use actingcommand_device::{
    BackendOpenObservation, CaptureBackendName, CaptureFloor, DeviceResourceCloseOutcome,
    FrameMemoryBudget, FrameStreamStamp, OpenedBackend, PixelFormat,
};

const ALIAS: &str = "node.a";

/// What the scripted backends were asked and what they are to do next.
#[derive(Default)]
struct Script {
    /// When each input was done, read by the input itself as its last act.
    inputs: Vec<Instant>,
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
        script.inputs.push(Instant::now());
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
                received_at: Instant::now(),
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
    /// When the stream's first frame arrived: before every input of the test.
    first_frame: Instant,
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
            Box::new(ScriptedStream {
                script: Arc::clone(&self.script),
                latest: FrameStreamStamp {
                    sequence: 1,
                    device_pts_us: 0,
                    received_at: self.first_frame,
                },
            })
        } else {
            Box::new(ScriptedSnapshot { captures: 0 })
        };
        let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
        report.source = BackendOpenSource::Native;
        Ok(OpenedBackend::new(backend, report))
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

/// One tap: the moment the input was done, by the input itself, and one after its answer came.
struct Tapped {
    done: Instant,
    answered: Instant,
}

struct Bench {
    kernel: ExecutionKernel,
    script: Arc<Mutex<Script>>,
    instance: InstanceId,
}

impl Bench {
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
                first_frame: Instant::now(),
            })),
            script,
            instance,
        }
    }

    /// Never held across a call of the kernel, whose backends take it on the session's thread.
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().expect("script")
    }

    fn tap(&self) -> Tapped {
        self.kernel
            .input(ALIAS, InputAction::Tap { x: 1, y: 2 }, step_witness())
            .expect("the tap");
        let answered = Instant::now();
        let done = *self.script().inputs.last().expect("the tap was done");
        Tapped { done, answered }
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

/// The backend was asked for a frame no older than `tapped`, and for no more than that.
fn assert_bounded_by(tapped: &Tapped, floor: Option<CaptureFloor>, after_sequence: Option<u64>) {
    let floor = floor.expect("a capture after an input has a floor");
    let after = floor.after.expect("the floor names the input's moment");
    assert!(
        after >= tapped.done,
        "the floor is earlier than the input's end"
    );
    assert!(
        after <= tapped.answered,
        "the floor is later than the input's answer"
    );
    assert_eq!(floor.after_sequence, after_sequence);
}

// The stream holds frame 1, of before every input. A capture before the tap gets it, with no floor.
// After the tap a capture without a frame, a monitor probe's and a Lab operation's or an observe's,
// none of whose callers gives a floor, are each asked with the tap's moment and get frame 2; so is
// a capture once the lease that tapped ended. The second tap bounds the captures after it.
#[test]
fn s2a_every_capture_after_an_input_is_bounded_by_it_whoever_asked() {
    let bench = Bench::new(true);
    assert_eq!(sequence(&bench.capture()), 1);

    let tapped = bench.tap();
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

    let floors = bench.floors();
    assert_eq!(floors.len(), 5);
    assert_eq!(floors[0], None);
    for floor in &floors[1..] {
        assert_bounded_by(&tapped, *floor, None);
    }

    let again = bench.tap();
    assert_eq!(sequence(&bench.capture()), 3);
    assert_bounded_by(&again, bench.floors()[5], None);
    bench.close();
}

// The opens an instance's resume makes: the capture opened after a tap takes its first frame under
// the tap's floor, as any capture.
#[test]
fn s2a_an_explicit_open_after_an_input_is_bounded_by_it_too() {
    let bench = Bench::new(true);
    let tapped = bench.tap();
    bench
        .kernel
        .open_instance_backends(ALIAS, (), budget())
        .expect("the capture opens");
    let floors = bench.floors();
    assert_eq!(floors.len(), 1);
    assert_bounded_by(&tapped, floors[0], None);
    bench.close();
}

// No input was done: none asked for stays none, a run's own floors arrive member for member, and an
// input its backend refused before it sent anything bounds nothing.
#[test]
fn s2a_without_an_input_the_callers_floor_goes_on_as_it_came() {
    let bench = Bench::new(true);
    let polled = CaptureFloor {
        after: None,
        after_sequence: Some(1),
    };
    let own = CaptureFloor {
        after: Some(Instant::now()),
        after_sequence: Some(2),
    };
    bench.capture();
    bench.capture_at(polled);
    bench.capture_at(own);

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
    bench.capture();

    assert_eq!(bench.floors(), [None, Some(polled), Some(own), None]);
    bench.close();
}

// A run's own moment later than the session's arrives as the run gave it; an earlier one, and a
// floor that names a sequence alone, are raised to the input's moment, the sequence kept.
#[test]
fn s2a_the_later_of_the_callers_floor_and_the_inputs_is_asked_for() {
    let bench = Bench::new(true);
    let early = Instant::now();
    let tapped = bench.tap();
    let late = CaptureFloor {
        after: Some(tapped.answered + Duration::from_secs(3_600)),
        after_sequence: Some(7),
    };
    bench.capture_at(late);
    bench.capture_at(CaptureFloor {
        after: Some(early),
        after_sequence: Some(1),
    });
    bench.capture_at(CaptureFloor {
        after: None,
        after_sequence: Some(2),
    });

    let floors = bench.floors();
    assert_eq!(floors.len(), 3);
    assert_eq!(floors[0], Some(late));
    assert_bounded_by(&tapped, floors[1], Some(1));
    assert_bounded_by(&tapped, floors[2], Some(2));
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
        tapped.tap();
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
