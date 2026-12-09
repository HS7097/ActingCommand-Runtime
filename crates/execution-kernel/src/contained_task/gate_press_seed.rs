// SPDX-License-Identifier: AGPL-3.0-only

// One seed per press step (`contracts/linear-steps.md`, "Pressing on one page", "One seed per step";
// `contracts/resource-declarations.md`, "One seed per step"): a press step asks the runtime for its
// action seed once, at its first press, which draws from that seed; each later press draws from the
// seed with its own number mixed in, so no two presses of the step draw from one seed and a replay
// draws them all again. A step whose count is 1, the maximum's one press among them, asks once and
// draws from the step's seed, as before.
//
// The packages are synthetic `neutral` packages admitted by the kernel's whole admission
// (`PreparedContainedTask::load`, the declaration gate included), in the fixture of LR-1's gate
// (`gate_477_lr1.rs`): a frame is 2 x 1, pixel 0 names the page (home, list, done). The path taps
// from home into the list (`open`, a trusted point at pixel 0), presses on the list (`plus`, a
// trusted box over the whole frame, so each press draws its point from a seed, the list before and
// after it) and taps from the list to done (`start`, a trusted point at pixel 0). The runs play
// scripted frames on the kernel's scripted clock: the device shows `screens[n]` after `n` inputs.
// The runtime around it hands each step's seed out once per run, as the host does: a second ask for
// one step's seed is an error, so a path that asks again fails these tests. It has no touch
// configuration, so a box is drawn uniformly (`xorshift64_uniform_rect_v1`), which `uniform_tap`
// writes again from its contract (`contracts/resource-declarations.md`, "Touch sampling").

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 2;
const STEP_MS: u64 = 5_000;
const ARRIVAL_MS: u64 = 1_000;
const TASK_MS: u64 = 60_000;
const INSTANCE: &str = "neutral.instance";
const DONE_PAGE: &str = "neutral/done";

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DONE: [u8; 3] = [255, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];

// The error of a second ask for one step's seed in one run.
const SEED_ASKED_AGAIN: &str = "a step's action seed asked for again in one run";

// The action seed the runtime hands the step `step_index`.
fn step_seed(step_index: u32) -> u64 {
    0x0123_4567_89ab_cdef ^ (u64::from(step_index) << 32)
}

// `plus`'s box: the whole frame, from its origin.
const PLUS_BOX: (u64, u64) = (WIDTH as u64, 1);

// `xorshift64_uniform_rect_v1` in `plus`'s box, from its contract: the state starts as the seed
// (`0x9e3779b97f4a7c15` for 0), each value is the next xorshift64 output; the tap is at the box's
// x plus the next value mod its width, and its y plus the next mod its height.
fn uniform_tap(seed: u64) -> InputAction {
    uniform_tap_in(seed, PLUS_BOX)
}

fn uniform_tap_in(seed: u64, (width, height): (u64, u64)) -> InputAction {
    let mut state = if seed == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        seed
    };
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let x = next() % width;
    let y = next() % height;
    InputAction::Tap {
        x: i32::try_from(x).expect("x in the box"),
        y: i32::try_from(y).expect("y in the box"),
    }
}

// A screen of the page `page`.
fn screen(page: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(WIDTH, 1, &[page, BLACK])
}

// The screens of the path with `presses` presses: home; the list after `open` and after each press;
// done after `start`.
fn screens(presses: usize) -> Vec<Vec<ScriptedFrame>> {
    let mut screens = vec![vec![screen(HOME)]];
    screens.extend((0..=presses).map(|_| vec![screen(LIST)]));
    screens.push(vec![screen(DONE)]);
    screens
}

// A trusted tap `id` at pixel 0 from `from` to `to`, expected within the arrival budget.
fn tap(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 0, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// The path, `plus` a trusted box over the whole frame that stays on the list, pressing as `presses`
// says.
fn press_task(presses: Value) -> Value {
    let plus = json!({"id": "plus", "from": "list", "to": "list",
                      "click": {"kind": "rect", "x": 0, "y": 0, "width": WIDTH, "height": 1},
                      "unguarded_trusted_coordinate": true,
                      "expect_after": {"page_id": "list", "timeout_ms": ARRIVAL_MS},
                      "presses": presses});
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 3,
        "operations": [tap("open", "home", "list"), plus, tap("start", "list", "done")]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The package of `task`: its linear control, its pages told by pixel 0, its recognition pack.
fn package(task: &Value) -> Vec<u8> {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.press_seed",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": STEP_MS,
        "timeout_ms": TASK_MS,
        "max_steps": 3
    });
    let pages = ["home", "list", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", HOME),
            colour("page/list", LIST),
            colour("page/done", DONE)
        ]
    });
    let entries = [
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&json!({"schema_version": "0.3", "pages": pages})),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    PreparedContainedTask::load(INSTANCE, &package(task))
        .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The run's normal end on done after the path's three steps, with no key of the kernel's.
fn completed() -> ContainedTaskOutcome {
    ContainedTaskOutcome {
        outcome: TaskOutcome::Success,
        final_page: Some(DONE_PAGE.to_owned()),
        executed_steps: 3,
        selected_scheduling_outcome: None,
        designated_effect_caps: Vec::new(),
    }
}

// The scripted device behind a runtime that hands each step's action seed out once per run, as the
// host does, and keeps every ask; every other answer is the scripted runtime's.
struct SeedDevice {
    script: ScriptedRuntime,
    asked: Vec<(u32, String)>,
}

impl SeedDevice {
    fn new(screens: Vec<Vec<ScriptedFrame>>) -> Self {
        Self {
            script: ScriptedRuntime::new(screens),
            asked: Vec::new(),
        }
    }
}

impl ContainedTaskRuntime for SeedDevice {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        self.script.capture()
    }

    fn action_seed(
        &mut self,
        step_index: u32,
        operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        let step = (step_index, operation_label.to_owned());
        if self.asked.contains(&step) {
            return Err(SEED_ASKED_AGAIN);
        }
        self.asked.push(step);
        Ok(Some(step_seed(step_index)))
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.script.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.script.record(trace)
    }

    fn sampling_supported(&self) -> bool {
        self.script.sampling_supported()
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.script.step_pacing()
    }

    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        self.script.step_action_gap()
    }

    fn is_bookkeeping_failure(error: &Self::Error) -> bool {
        <ScriptedRuntime as ContainedTaskRuntime>::is_bookkeeping_failure(error)
    }

    fn monotonic_now(&mut self) -> Instant {
        self.script.monotonic_now()
    }

    fn pause(&mut self, duration: Duration) {
        self.script.pause(duration);
    }
}

// The asks of a run of the path: each step's seed once, in path order.
fn asked_once() -> Vec<(u32, String)> {
    ["open", "plus", "start"]
        .into_iter()
        .zip(0..)
        .map(|(operation, step_index)| (step_index, operation.to_owned()))
        .collect()
}

// Each effect intent of `plus`, in order: the seed it drew from and its input.
fn presses_of(device: &SeedDevice) -> Vec<(u64, InputAction)> {
    device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                operation_label,
                action,
                sampling,
                ..
            } if operation_label == "plus" => {
                let sampling = sampling
                    .as_ref()
                    .unwrap_or_else(|| panic!("a press of a box draws from a seed: {action:?}"));
                Some((sampling.action_seed(), action.clone()))
            }
            _ => None,
        })
        .collect()
}

// How often `plus` started.
fn plus_started(device: &SeedDevice) -> usize {
    device
        .script
        .traces()
        .iter()
        .filter(|trace| {
            matches!(trace, ContainedTaskTrace::StepStarted { operation_label, .. }
                if operation_label == "plus")
        })
        .count()
}

// `plus` declares 4. It starts once and presses four times, and the runtime is asked for each
// step's seed once, `plus`'s by its first press: Completed on done after three steps and six inputs.
// The first press draws from `plus`'s seed itself; the four presses' seeds are pairwise different,
// each press's input the uniform draw of its own seed. A second run of the same package on a device
// that hands out the same seeds draws the same four presses again.
#[test]
fn press_seed_t1_four_presses_ask_for_the_seed_once_and_each_draws_from_its_own() {
    let prepared = admitted("four presses", &press_task(json!(4)));
    let mut device = SeedDevice::new(screens(4));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed());
    assert_eq!(device.asked, asked_once());
    assert_eq!(plus_started(&device), 1);
    assert_eq!(
        device.script.inputs().len(),
        6,
        "{:?}",
        device.script.inputs()
    );
    let presses = presses_of(&device);
    assert_eq!(presses.len(), 4, "{presses:?}");
    assert_eq!(presses[0].0, step_seed(1), "{presses:?}");
    let seeds = presses
        .iter()
        .map(|(seed, _)| *seed)
        .collect::<BTreeSet<_>>();
    assert_eq!(seeds.len(), 4, "{presses:?}");
    for (seed, action) in &presses {
        assert_eq!(action, &uniform_tap(*seed), "seed {seed}");
    }

    let mut replay = SeedDevice::new(screens(4));
    prepared
        .run(&mut replay)
        .unwrap_or_else(|error| panic!("the replay: expected a normal end, got {error:?}"));
    assert_eq!(presses_of(&replay), presses);
    assert_eq!(replay.asked, asked_once());
}

// `plus` declares 1, and (Workflow #506 S4) the maximum, one press in a run without a dispatch.
// Each run asks for each step's seed once and is Completed on done after three steps; `plus`
// starts once and presses once, from its own seed, and the run's three inputs are `open`'s tap,
// the uniform draw of `plus`'s seed and `start`'s tap, as a press step of one press drew them before.
#[test]
fn press_seed_t2_a_count_of_one_and_the_maximum_draw_from_the_steps_seed_as_before() {
    for (case, presses) in [
        ("a count of 1", json!(1)),
        ("the maximum", json!({"maximum": true})),
    ] {
        let prepared = admitted(case, &press_task(presses));
        let mut device = SeedDevice::new(screens(1));

        let outcome = prepared
            .run(&mut device)
            .unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));

        assert_eq!(outcome, completed(), "{case}");
        assert_eq!(device.asked, asked_once(), "{case}");
        assert_eq!(plus_started(&device), 1, "{case}");
        assert_eq!(
            presses_of(&device),
            vec![(step_seed(1), uniform_tap(step_seed(1)))],
            "{case}"
        );
        assert_eq!(
            device.script.inputs().to_vec(),
            vec![
                InputAction::Tap { x: 0, y: 0 },
                uniform_tap(step_seed(1)),
                InputAction::Tap { x: 0, y: 0 },
            ],
            "{case}"
        );
    }
}
