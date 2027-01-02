// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #531 (since 0.12.205; `ledger` 22; contracts/performance-timing-signals.md, "The parts of
// an acquisition"): what the capture of an iOS handset says of its own parts, and where each number
// comes from. `acib` is scripted behind the launcher, whose time moves on by one step each time it is
// read, so nothing sleeps and no clock is read; the last test alone starts a real child, this test
// executable on an ignored entry that works until the system counted enough CPU time of it. The
// answers are the F-3a gate's (`answer`, `refused`). The key is a neutral fake.

use super::gate_479_f3a::{answer, refused, small_picture};
use super::*;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Mutex;

const KEY: &str = "sha256:531000000000000000000000000000000000000000000000000000000000a531";
const SALT: &str = "neutral-installation-secret-531";
/// How far the launcher's time moves on each time it is read.
const STEP: Duration = Duration::from_millis(3);

/// One scripted child: what it prints, whether it ends with status 0, and the CPU time the system
/// says it used.
struct Ask {
    output: Vec<u8>,
    success: bool,
    cpu: Option<Duration>,
}

impl Ask {
    fn giving(output: Vec<u8>, cpu: Option<u64>) -> Self {
        Self {
            output,
            success: true,
            cpu: cpu.map(Duration::from_millis),
        }
    }

    fn refusing(cpu: Option<u64>) -> Self {
        Self {
            output: refused("screenshot_failed", None),
            success: false,
            cpu: cpu.map(Duration::from_millis),
        }
    }
}

struct Launcher {
    asks: Mutex<VecDeque<Ask>>,
    time: Mutex<Duration>,
}

impl AcibLauncher for Launcher {
    fn launch(&self, _command: &AcibCommand) -> io::Result<Box<dyn AcibProcess>> {
        let ask = self
            .asks
            .lock()
            .expect("asks")
            .pop_front()
            .expect("an ask for every launch");
        Ok(Box::new(ScriptedChild {
            output: Some(ask.output),
            success: ask.success,
            cpu: ask.cpu,
        }))
    }

    fn now(&self) -> Duration {
        let mut time = self.time.lock().expect("time");
        *time += STEP;
        *time
    }

    fn pause(&self, _span: Duration) {}
}

/// A scripted child that has ended with its answer when first looked at.
struct ScriptedChild {
    output: Option<Vec<u8>>,
    success: bool,
    cpu: Option<Duration>,
}

impl AcibProcess for ScriptedChild {
    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output
            .take()
            .map(|bytes| Box::new(Cursor::new(bytes)) as Box<dyn Read + Send>)
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(io::empty()))
    }

    fn ended(&mut self) -> io::Result<Option<bool>> {
        Ok(Some(self.success))
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&mut self, _span: Duration) -> io::Result<()> {
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }

    fn cpu_time(&self) -> Option<Duration> {
        self.cpu
    }
}

/// The frame of one capture whose children do what `asks` say, in turn.
fn captured(asks: Vec<Ask>) -> Frame {
    let source = AcibCaptureSource::new(
        Some(std::env::current_exe().expect("the test executable")),
        AcibKeySalt::new(SALT),
    )
    .with_launcher(Arc::new(Launcher {
        asks: Mutex::new(asks.into()),
        time: Mutex::new(Duration::ZERO),
    }));
    open_acib_screen_capture(&source, KEY)
        .backend
        .capture()
        .expect("a frame")
}

/// An answer that gives the small picture, its line with `elapsed` where its times belong.
fn answer_with(elapsed: &str) -> Vec<u8> {
    let picture = small_picture();
    let mut answer = format!(
        "{{\"command\":\"screenshot\",\"device\":3,\"via\":\"screen_capture\",\"format\":\"png\",\"width\":2,\"height\":1,\"bytes\":{}{elapsed},\"out\":\"-\"}}\n",
        picture.len()
    )
    .into_bytes();
    answer.extend_from_slice(&picture);
    answer
}

/// The request and the whole command are `acib`'s own numbers, from its line (401 and 977); the
/// decoding is what the launcher's time went on by between its start and its end, one step, and not
/// the capture's; the CPU time is the child's. An iOS handset's frame has no age told and no stream.
#[test]
fn ct_acib_1_the_request_and_the_command_are_the_lines_and_the_decoding_is_timed_alone() {
    let frame = captured(vec![Ask::giving(answer(&small_picture()), Some(31))]);
    assert_eq!(frame.pixels, [10, 20, 30, 40, 50, 60]);
    assert_eq!(
        frame.capture_timing(),
        Some(CaptureTiming {
            frame_age_us: None,
            stream_first_frame_us: None,
            decode_us: Some(3_000),
            acib_request_ms: Some(401),
            acib_command_ms: Some(977),
            child_cpu_us: Some(31_000),
        })
    );
}

/// The CPU time is that of every child the capture started: of a refused ask's too (15 ms and
/// 31 ms), while the two times of the line are those of the child that gave the picture. When that of
/// one of them cannot be read there is none, rather than the other's alone.
#[test]
fn ct_acib_2_the_cpu_time_is_every_childs_or_none() {
    let timing = |asks| captured(asks).capture_timing().expect("a timing");
    let gives = |cpu| Ask::giving(answer(&small_picture()), cpu);
    let both = timing(vec![Ask::refusing(Some(15)), gives(Some(31))]);
    assert_eq!(both.child_cpu_us, Some(46_000));
    assert_eq!(
        (both.acib_request_ms, both.acib_command_ms),
        (Some(401), Some(977))
    );
    for asks in [
        vec![Ask::refusing(None), gives(Some(31))],
        vec![Ask::refusing(Some(15)), gives(None)],
    ] {
        assert_eq!(timing(asks).child_cpu_us, None);
    }
}

/// A line that says nothing of its times, or nothing that is a whole number, gives its picture all
/// the same, and the numbers it does not say are absent.
#[test]
fn ct_acib_3_a_line_without_its_times_gives_the_frame_and_none_of_them() {
    for (elapsed, request, command) in [
        ("", None, None),
        (",\"elapsed_ms\":null", None, None),
        (",\"elapsed_ms\":977", None, None),
        (
            ",\"elapsed_ms\":{\"request\":\"401\",\"command\":977}",
            None,
            Some(977),
        ),
        (
            ",\"elapsed_ms\":{\"request\":401,\"command\":-1}",
            Some(401),
            None,
        ),
    ] {
        let frame = captured(vec![Ask::giving(answer_with(elapsed), None)]);
        assert_eq!(frame.pixels, [10, 20, 30, 40, 50, 60], "{elapsed}");
        let timing = frame.capture_timing().expect("its decoding");
        assert_eq!(
            (timing.acib_request_ms, timing.acib_command_ms),
            (request, command),
            "{elapsed}"
        );
    }
}

// ---- a real child ----

/// The environment variable that makes [`ct_acib_child_entry`] work.
#[cfg(windows)]
const CHILD_WORKS: &str = "ACTINGCOMMAND_531_CHILD_WORKS";
/// How much CPU time that child uses before it ends.
#[cfg(windows)]
const WORKED: Duration = Duration::from_millis(100);

/// Test 4's child: this test executable started again on this entry, which works (without a clock)
/// until the system counted [`WORKED`] of CPU time of its process, and ends.
#[test]
#[ignore]
#[cfg(windows)]
fn ct_acib_child_entry() {
    if std::env::var_os(CHILD_WORKS).is_none() {
        return;
    }
    // SAFETY: no argument; the answer is this process's own pseudo handle, never closed.
    let own = unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() };
    let mut mixed = 1_u64;
    while crate::adb::process_cpu_time(own).expect("its own CPU time") < WORKED {
        for _ in 0..100_000 {
            mixed = std::hint::black_box(
                mixed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1),
            );
        }
    }
}

/// Of a real child that ended, the system says the CPU time it used itself: no less than the
/// [`WORKED`] it counted of itself before it ended, which a child that only waited would not have.
#[test]
#[cfg(windows)]
fn ct_acib_4_a_real_childs_own_cpu_time_is_read_after_it_ended() {
    let command = AcibCommand {
        program: std::env::current_exe().expect("the test executable"),
        arguments: [
            "--ignored",
            "--exact",
            "capture::acib::gate_531_capture_timing::ct_acib_child_entry",
            "--nocapture",
        ]
        .map(str::to_owned)
        .to_vec(),
        environment: vec![(CHILD_WORKS, AcibKeySalt::new("1"))],
    };
    let bounds = AcibBounds::runtime();
    let (ended, cpu) = run_measured_child(
        &SystemAcibLauncher,
        &command,
        Duration::from_secs(120),
        bounds.poll,
        bounds.line_limit,
    )
    .map_err(|refused| refused.problem)
    .expect("a child that ends");
    assert!(ended.success, "its one test passed");
    let cpu = cpu.expect("the system says it");
    assert!(cpu >= WORKED, "{cpu:?}");
}
