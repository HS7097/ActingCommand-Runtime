// SPDX-License-Identifier: AGPL-3.0-only

// One seed per step start (`contracts/linear-steps.md`, "Pressing on one page", "One seed per step";
// `contracts/resource-declarations.md`, "One seed per step"): each start of a step asks the runtime
// for its action seed once. A press step starts once: its first press asks for the seed and draws
// from it, and each later press draws from the seed with its own number mixed in, so no two presses
// of the step draw from one seed and a replay draws them all again. A step whose count is 1, the
// maximum's one press among them, asks once and draws from the step's seed, as before. A draw made
// again in one start, after the observation before its input ran past its sampling deadline and was
// made again, takes the start's first draw and asks for nothing: a press step's first press, a click
// step and a select step that does not scan alike.
//
// The packages are synthetic `neutral` packages admitted by the kernel's whole admission
// (`PreparedContainedTask::load`, the declaration gate included). The press and click packages are
// in the fixture of LR-1's gate (`gate_477_lr1.rs`): a frame is 2 x 1, pixel 0 names the page (home,
// list, done). The press path taps from home into the list (`open`, a trusted point at pixel 0),
// presses on the list (`plus`, a trusted box over the whole frame, so each press draws its point
// from a seed, the list before and after it) and taps from the list to done (`start`, a trusted
// point at pixel 0); the click path taps `open`, then `go`, a trusted box over the whole frame from
// the list to done. A sampled package also reads the list's page target on two frames 1 ms apart,
// so every observation of its runs is sampled and has a sampling deadline. The select package is in
// the fixture of K1's sampled select (`gate_463_k1.rs`): a frame is 4 x 1, pixel 0 the page (list,
// detail), pixel 1 the guard, pixels 2-3 one card, whose open mark (pixel 2) is read on two frames
// 1 ms apart; `pick` chooses the open card from the list into the detail page.
//
// The runs play scripted frames on the kernel's scripted clock: the device shows `screens[n]` after
// `n` inputs. The runtime around it hands the seed of each start of a step out once, as the host
// does (a step's start is its action; a retry or a new attempt is a new start with a new seed): a
// second ask in one start is an error, so a path that asks again fails these tests. It may move the
// clock past the step's window at the first ask of one start's seed, so that the draw just made runs
// past the sampling deadline. It has no touch configuration, so a box is drawn uniformly
// (`xorshift64_uniform_rect_v1`), which `uniform_tap_in` writes again from its contract
// (`contracts/resource-declarations.md`, "Touch sampling"); `contract_press_seed` writes the mix of a
// later press's number again from its contract's text.

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use crate::{
    OfflineDraw, OfflineReplayEnd, OfflineReplayFacts, offline_action_seed,
    replay_contained_task_drawn,
};
use actingcommand_contract::{InstanceFactContext, InstanceFactSnapshot};
use actingcommand_device::CaptureBackendName;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 2;
const STEP_MS: u64 = 5_000;
const ARRIVAL_MS: u64 = 1_000;
const TASK_MS: u64 = 60_000;
// One move of the clock by more than the step timeout ends the window in progress.
const PAST_WINDOW: Duration = Duration::from_secs(6);
const INSTANCE: &str = "neutral.instance";
const DONE_PAGE: &str = "neutral/done";
const LIST_PAGE: &str = "neutral/list";
const DETAIL_PAGE: &str = "neutral/detail";
// The seed of the offline runs.
const OFFLINE_SEED: u64 = 0x00c0_ffee_1234_5678;

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DONE: [u8; 3] = [255, 255, 0];
const DETAIL: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];

// The error of a second ask for the seed of one start of a step.
const SEED_ASKED_AGAIN: &str = "the seed of a step's start asked for again";
// The error of an ask for the seed of a step that has not started under that operation.
const STEP_NOT_STARTED: &str = "a seed asked for a step not started";

// The action seed the runtime hands the `start`-th start of a step in a run (from 0).
fn step_seed(start: u32) -> u64 {
    0x0123_4567_89ab_cdef ^ (u64::from(start) << 32)
}

// The seed press `k` (from 2) of a press step whose seed is `seed` draws from, as its contract
// writes it (`contracts/linear-steps.md`, "One seed per step"): the SplitMix64 finalizer, modulo
// 2^64, of the seed XOR 0x7072657373657321 XOR k times 0x9e3779b97f4a7c15.
fn contract_press_seed(seed: u64, k: u64) -> u64 {
    let mut z = seed ^ 0x7072_6573_7365_7321 ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z ^= z >> 30;
    z = z.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z ^= z >> 27;
    z = z.wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

// The seeds `presses` presses of a step whose seed is `seed` draw from, in order: the first the
// step's own, each later one the contract's mix of its number.
fn press_seeds(seed: u64, presses: u64) -> Vec<u64> {
    (1..=presses)
        .map(|k| {
            if k == 1 {
                seed
            } else {
                contract_press_seed(seed, k)
            }
        })
        .collect()
}

// A box over the whole 2 x 1 frame, from its origin: `plus`'s and `go`'s.
const WHOLE_BOX: (u64, u64, u64, u64) = (0, 0, WIDTH as u64, 1);
// The card's click box of the select package: pixels 2-3.
const CARD_BOX: (u64, u64, u64, u64) = (2, 0, 2, 1);

// `xorshift64_uniform_rect_v1` in the whole frame's box.
fn uniform_tap(seed: u64) -> InputAction {
    uniform_tap_in(seed, WHOLE_BOX)
}

// `xorshift64_uniform_rect_v1` in the box `(x, y, width, height)`, from its contract: the state
// starts as the seed (`0x9e3779b97f4a7c15` for 0), each value is the next xorshift64 output; the
// tap is at the box's x plus the next value mod its width, and its y plus the next mod its height.
fn uniform_tap_in(seed: u64, (x, y, width, height): (u64, u64, u64, u64)) -> InputAction {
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
    let x = x + next() % width;
    let y = y + next() % height;
    InputAction::Tap {
        x: i32::try_from(x).expect("x in the box"),
        y: i32::try_from(y).expect("y in the box"),
    }
}

// A screen of the page `page`.
fn screen(page: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(WIDTH, 1, &[page, BLACK])
}

// The screens of the press path with `presses` presses: home; the list after `open` and after each
// press; done after `start`.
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

// A trusted box `id` over the whole frame from `from` to `to`, expected within the arrival budget.
fn whole_box(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "rect", "x": 0, "y": 0, "width": WIDTH, "height": 1},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// The path of `operations` from home to done.
fn path_task(operations: Vec<Value>) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": operations.len(),
        "operations": operations
    })
}

// The press path, `plus` a trusted box over the whole frame that stays on the list, pressing as
// `presses` says.
fn press_task(presses: Value) -> Value {
    let mut plus = whole_box("plus", "list", "list");
    plus["presses"] = presses;
    path_task(vec![
        tap("open", "home", "list"),
        plus,
        tap("start", "list", "done"),
    ])
}

// The click path: `open`, then `go`, a trusted box over the whole frame from the list to done.
fn click_task() -> Value {
    path_task(vec![
        tap("open", "home", "list"),
        whole_box("go", "list", "done"),
    ])
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

fn zip_entries(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// A colour target `id` of one pixel at `x`.
fn colour(id: &str, x: u32, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": id,
           "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
}

// The linear control of a package `package_id` of `width` x 1 and `max_steps` operations.
fn control(package_id: &str, width: u32, max_steps: &Value) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": width, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": STEP_MS,
        "timeout_ms": TASK_MS,
        "max_steps": max_steps
    })
}

// The page set of `pages`, each told by its page target.
fn pages(pages: &[&str]) -> Value {
    let pages = pages
        .iter()
        .map(|page| {
            json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
                   "optional": [], "forbidden": []})
        })
        .collect::<Vec<_>>();
    json!({"schema_version": "0.3", "pages": pages})
}

// The package of the path `task`: its linear control, its pages told by pixel 0, its recognition
// pack; with `sampled`, the list's page target is read on two frames 1 ms apart.
fn package(task: &Value, sampled: bool) -> Vec<u8> {
    let mut pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", 0, HOME),
            colour("page/list", 0, LIST),
            colour("page/done", 0, DONE)
        ]
    });
    if sampled {
        pack["target_consensus"] = json!({
            "page/list": {"samples": [{"frame": 0}, {"frame": 1}], "k": 2,
                          "sample_interval_ms": 1}
        });
    }
    zip_entries(&[
        (
            "control.json",
            bytes(&control(
                "neutral.linear.press_seed",
                WIDTH,
                &task["max_steps"],
            )),
        ),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages(&["home", "list", "done"])),
        ),
    ])
}

fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    admitted_sampled(case, task, false)
}

fn admitted_sampled(case: &str, task: &Value, sampled: bool) -> PreparedContainedTask {
    PreparedContainedTask::load(INSTANCE, &package(task, sampled))
        .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// A screen of the select package: the page `page`, the guard and the open card.
fn card_screen(page: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(4, 1, &[page, GREEN, GREEN, BLACK])
}

// The select package: one step `pick` from the list (the entry) to the detail page, guarded, over
// the one card whose open mark is read on two frames 1 ms apart; its policy chooses the one open
// card.
fn select_package() -> PreparedContainedTask {
    let layout = json!({
        "id": "layout/card", "page_id": LIST_PAGE, "kind": "fixed_slots",
        "sample_interval_ms": 1,
        "features": [{"name": "open", "value": "passed",
                      "consensus": {"samples": [{"frame": 0}, {"frame": 1}],
                                    "aggregate": {"kind": "k_of_n", "k": 2}}}],
        "slots": [{"rect": {"x": 2, "y": 0, "width": 2, "height": 1},
                   "click": {"x": 2, "y": 0, "width": 2, "height": 1},
                   "targets": {"open": "card/open"}}]
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 4, "height": 1},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "candidate_layouts": [layout],
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": ARRIVAL_MS},
            "guard": {"page_id": "list", "target_id": "guard/ready",
                      "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                      "color_probe": "guard/ready"},
            "select": {"layout_id": "layout/card", "policy": {"path": "policies/select.json"}}
        }]
    });
    let policy = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "card",
        "applies_to": {
            "candidate_layout_id": "layout/card",
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "open", "value_type": {"type": "boolean"}}],
        "facts": [],
        "gates": [{"gate_id": "open",
                   "predicate": {"kind": "boolean_equals",
                                 "value": {"source": "field", "field": "open"},
                                 "expected": true},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "exactly_one", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 4, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("guard/ready", 1, GREEN),
            colour("card/open", 2, GREEN)
        ],
        "candidate_layouts": [layout]
    });
    let package = zip_entries(&[
        (
            "control.json",
            bytes(&control("neutral.linear.select_seed", 4, &json!(1))),
        ),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&policy),
        ),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages(&["list", "detail"])),
        ),
    ]);
    PreparedContainedTask::load(INSTANCE, &package)
        .unwrap_or_else(|error| panic!("the select package: refused: {error}"))
}

// The run's normal end on `page` after `executed_steps`, with no key of the kernel's.
fn completed_on(page: &str, executed_steps: u32) -> ContainedTaskOutcome {
    ContainedTaskOutcome {
        outcome: TaskOutcome::Success,
        final_page: Some(page.to_owned()),
        executed_steps,
        selected_scheduling_outcome: None,
        designated_effect_caps: Vec::new(),
    }
}

// The press path's normal end on done after its three steps.
fn completed() -> ContainedTaskOutcome {
    completed_on(DONE_PAGE, 3)
}

// The run ends with the sampling deadline's code before the input it drew for.
fn assert_deadline_failure(
    case: &str,
    result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
) {
    match result {
        Err(ContainedTaskRunError::Task(error)) => assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::RecognitionSampleDeadlineExceeded.as_str(),
            "{case}: {error}"
        ),
        other => panic!("{case}: expected the sampling deadline's failure, got {other:?}"),
    }
}

// The scripted device behind a runtime that hands the seed of each start of a step out once, as the
// host does, and keeps every ask; every other answer is the scripted runtime's. With `jump_at`, the
// first ask of the seed of that start (from 0, in the run's order) moves its clock past the step's
// window. With `snapshot`, a select step reads an empty fact snapshot.
struct SeedDevice {
    script: ScriptedRuntime,
    asked: Vec<(u32, String)>,
    // Each step index's start in effect and its operation, as the host keeps a step's action.
    starts: BTreeMap<u32, (u32, String)>,
    // How many starts the run recorded.
    started: u32,
    // The starts whose seed was handed out.
    handed: BTreeSet<u32>,
    jump_at: Option<u32>,
    snapshot: bool,
}

impl SeedDevice {
    fn new(screens: Vec<Vec<ScriptedFrame>>) -> Self {
        Self::on(ScriptedRuntime::new(screens), None)
    }

    // The same device, giving each step `retries` observe-only retries, whose first ask of the seed
    // of the start `jump_at` moves its clock past the step's window.
    fn jumping(screens: Vec<Vec<ScriptedFrame>>, retries: u32, jump_at: u32) -> Self {
        Self::on(
            ScriptedRuntime::new(screens).with_sample_timeout_retries(retries),
            Some(jump_at),
        )
    }

    fn on(script: ScriptedRuntime, jump_at: Option<u32>) -> Self {
        Self {
            script,
            asked: Vec::new(),
            starts: BTreeMap::new(),
            started: 0,
            handed: BTreeSet::new(),
            jump_at,
            snapshot: false,
        }
    }

    // The same device, reading an empty fact snapshot to a select step.
    fn with_snapshot(self) -> Self {
        Self {
            snapshot: true,
            ..self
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
        self.asked.push((step_index, operation_label.to_owned()));
        let start = match self.starts.get(&step_index) {
            Some((start, operation)) if operation == operation_label => *start,
            _ => return Err(STEP_NOT_STARTED),
        };
        if !self.handed.insert(start) {
            return Err(SEED_ASKED_AGAIN);
        }
        if self.jump_at == Some(start) {
            self.jump_at = None;
            self.script.pause(PAST_WINDOW);
        }
        Ok(Some(step_seed(start)))
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        if !self.snapshot {
            return self.script.selection_state(request);
        }
        Ok(SelectionState::Snapshot {
            snapshot: InstanceFactSnapshot {
                snapshot_id: "snapshot:test:empty".to_owned(),
                ledger_position: 1,
                context: InstanceFactContext {
                    instance_id: INSTANCE.to_owned(),
                    server_id: request.server,
                    game_id: request.game,
                },
                records: Vec::new(),
            },
            now_unix_ms: 1_000_000,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.script.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        if let ContainedTaskTrace::StepStarted {
            step_index,
            operation_label,
            ..
        } = &trace
        {
            self.starts
                .insert(*step_index, (self.started, operation_label.clone()));
            self.started += 1;
        }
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

// The asks of a run of the path of `operations`: each step's seed once, in path order.
fn asked_once_of(operations: &[&str]) -> Vec<(u32, String)> {
    operations
        .iter()
        .copied()
        .zip(0..)
        .map(|(operation, step_index)| (step_index, operation.to_owned()))
        .collect()
}

// The asks of a run of the press path.
fn asked_once() -> Vec<(u32, String)> {
    asked_once_of(&["open", "plus", "start"])
}

// Each effect intent of `operation`, in order: the seed it drew from and its input.
fn intents_of(device: &SeedDevice, operation: &str) -> Vec<(u64, InputAction)> {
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
            } if operation_label == operation => {
                let sampling = sampling
                    .as_ref()
                    .unwrap_or_else(|| panic!("a press of a box draws from a seed: {action:?}"));
                Some((sampling.action_seed(), action.clone()))
            }
            _ => None,
        })
        .collect()
}

// Each effect intent of `plus`, in order: the seed it drew from and its input.
fn presses_of(device: &SeedDevice) -> Vec<(u64, InputAction)> {
    intents_of(device, "plus")
}

// How often `operation` started.
fn started(device: &SeedDevice, operation: &str) -> usize {
    device
        .script
        .traces()
        .iter()
        .filter(|trace| {
            matches!(trace, ContainedTaskTrace::StepStarted { operation_label, .. }
                if operation_label == operation)
        })
        .count()
}

// How often `plus` started.
fn plus_started(device: &SeedDevice) -> usize {
    started(device, "plus")
}

// How many decision records a select step wrote.
fn selections(device: &SeedDevice) -> usize {
    device
        .script
        .traces()
        .iter()
        .filter(|trace| matches!(trace, ContainedTaskTrace::SelectionEvaluated { .. }))
        .count()
}

// `plus` declares 4. It starts once and presses four times, and the runtime is asked for each
// step's seed once, `plus`'s by its first press: Completed on done after three steps and six inputs.
// The first press draws from `plus`'s seed itself, and press k (from 2) from the contract's mix of
// that seed and k, written again here from the contract's text; the four presses' seeds are
// pairwise different, each press's input the uniform draw of its own seed. A second run of the same
// package on a device that hands out the same seeds draws the same four presses again.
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
    assert_eq!(
        presses.iter().map(|(seed, _)| *seed).collect::<Vec<_>>(),
        press_seeds(step_seed(1), 4),
        "{presses:?}"
    );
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

// `plus` declares 4 in the sampled package, and the first ask of `plus`'s seed, its first press's
// draw, moves the clock past the step's window, so that draw runs past the sampling deadline
// before the press. With one observe-only retry the list is observed again and the first press is
// drawn again, taking the same draw: the run is Completed on done after three steps and six inputs,
// the runtime asked for each step's seed once, `plus` started once, and its four presses drew from
// the seeds a run without the timeout draws from, each its uniform draw. With no retry the run ends
// with `recognition_sample_deadline_exceeded` before the first press, after `open`'s one input:
// the clock did run past the window at that draw.
#[test]
fn press_seed_t3_a_first_press_drawn_again_takes_the_one_seed_of_its_step() {
    let prepared = admitted_sampled("four presses, sampled", &press_task(json!(4)), true);
    let mut device = SeedDevice::jumping(screens(4), 1, 1);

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
    assert_eq!(
        presses,
        press_seeds(step_seed(1), 4)
            .into_iter()
            .map(|seed| (seed, uniform_tap(seed)))
            .collect::<Vec<_>>()
    );

    let mut device = SeedDevice::jumping(screens(4), 0, 1);
    assert_deadline_failure("no retry", prepared.run(&mut device));
    assert_eq!(
        device.script.inputs().to_vec(),
        vec![InputAction::Tap { x: 0, y: 0 }]
    );
    assert!(presses_of(&device).is_empty());
}

// The click path in the sampled package, the first ask of `go`'s seed moving the clock past the
// step's window, so the draw of `go`'s click runs past the sampling deadline before its input. With
// one observe-only retry the list is observed again and the click drawn again, taking the same draw:
// Completed on done after two steps, the runtime asked for each step's seed once, `go` started once,
// and its one input, the run's second, drew from `go`'s seed: the uniform draw of that seed. With no
// retry the run ends with `recognition_sample_deadline_exceeded` after `open`'s one input.
#[test]
fn press_seed_t4_a_click_step_drawn_again_takes_the_seed_of_its_start() {
    let prepared = admitted_sampled("a click step, sampled", &click_task(), true);
    let click_screens = || vec![vec![screen(HOME)], vec![screen(LIST)], vec![screen(DONE)]];
    let mut device = SeedDevice::jumping(click_screens(), 1, 1);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed_on(DONE_PAGE, 2));
    assert_eq!(device.asked, asked_once_of(&["open", "go"]));
    assert_eq!(started(&device, "go"), 1);
    assert_eq!(
        intents_of(&device, "go"),
        vec![(step_seed(1), uniform_tap(step_seed(1)))]
    );
    assert_eq!(
        device.script.inputs().to_vec(),
        vec![InputAction::Tap { x: 0, y: 0 }, uniform_tap(step_seed(1))]
    );

    let mut device = SeedDevice::jumping(click_screens(), 0, 1);
    assert_deadline_failure("no retry", prepared.run(&mut device));
    assert_eq!(
        device.script.inputs().to_vec(),
        vec![InputAction::Tap { x: 0, y: 0 }]
    );
}

// The select package, the first ask of `pick`'s seed (the draw of its tap, after its decision)
// moving the clock past the step's window. With one observe-only retry the selection is observed
// again on a fresh frame and made again (a second decision record) and the tap drawn again, taking
// the same draw: Completed on the detail page after one step, the runtime asked for `pick`'s seed
// once, `pick` started once, and its one tap drew from `pick`'s seed: the uniform draw of that seed
// in the card's click box. With no retry the run ends with `recognition_sample_deadline_exceeded`
// after one decision record, with no input.
#[test]
fn press_seed_t5_a_select_step_drawn_again_takes_the_seed_of_its_start() {
    let prepared = select_package();
    let card_screens = || vec![vec![card_screen(LIST)], vec![card_screen(DETAIL)]];
    let mut device = SeedDevice::jumping(card_screens(), 1, 0).with_snapshot();

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed_on(DETAIL_PAGE, 1));
    assert_eq!(device.asked, asked_once_of(&["pick"]));
    assert_eq!(started(&device, "pick"), 1);
    assert_eq!(selections(&device), 2);
    let card_tap = uniform_tap_in(step_seed(0), CARD_BOX);
    assert_eq!(
        intents_of(&device, "pick"),
        vec![(step_seed(0), card_tap.clone())]
    );
    assert_eq!(device.script.inputs().to_vec(), vec![card_tap]);

    let mut device = SeedDevice::jumping(card_screens(), 0, 0).with_snapshot();
    assert_deadline_failure("no retry", prepared.run(&mut device));
    assert_eq!(selections(&device), 1);
    assert!(
        device.script.inputs().is_empty(),
        "{:?}",
        device.script.inputs()
    );
}

// A saved frame of the press path's page `page`.
fn saved(page: [u8; 3]) -> Frame {
    Frame::from_pixels(
        WIDTH,
        1,
        [page, BLACK].concat(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("saved frame")
}

// The press path replayed offline (`actinglab replay`) with the seed `OFFLINE_SEED` over the frames
// a run of four presses captures: home, the list after `open` and after each press, done after
// `start`.
fn replayed(prepared: &PreparedContainedTask) -> crate::OfflineReplayResult {
    let mut frames = vec![saved(HOME)];
    frames.extend((0..=4).map(|_| saved(LIST)));
    frames.extend((0..3).map(|_| saved(DONE)));
    replay_contained_task_drawn(
        prepared,
        frames.into_iter().map(Ok::<_, Infallible>),
        OfflineReplayFacts::Empty { now_unix_ms: 1 },
        OfflineDraw {
            seed: OFFLINE_SEED,
            touch: None,
        },
    )
    .expect("the replay gives a result")
}

// `plus` declares 4, replayed offline with a seed. The replay is Completed on done after three
// steps and reports the run's seed; `plus` is one step with four inputs, the first drawn from the
// step's offline seed (`offline_action_seed` of the run's seed, the step index and the operation),
// press k (from 2) from the contract's mix of that seed and k: four pairwise different seeds, each
// input its seed's uniform draw. A second replay with the same seed reports the same steps.
#[test]
fn press_seed_t6_an_offline_replay_draws_each_press_from_its_own_seed_again() {
    let prepared = admitted("four presses, offline", &press_task(json!(4)));

    let first = replayed(&prepared);

    let OfflineReplayEnd::Completed {
        final_page,
        executed_steps,
        ..
    } = &first.end
    else {
        panic!("the replay completes: {:?}", first.end);
    };
    assert_eq!(
        (final_page.as_deref(), *executed_steps),
        (Some(DONE_PAGE), 3)
    );
    assert_eq!(first.seed, Some(OFFLINE_SEED));
    let plus = first
        .steps
        .iter()
        .filter(|step| step.operation_label == "plus")
        .collect::<Vec<_>>();
    let [plus] = plus.as_slice() else {
        panic!("one step of plus: {:?}", first.steps);
    };
    let drawn = plus
        .effects
        .iter()
        .map(|effect| {
            let sampling = effect
                .sampling
                .as_ref()
                .unwrap_or_else(|| panic!("a press of a box draws from a seed: {effect:?}"));
            (sampling.action_seed(), effect.action.clone())
        })
        .collect::<Vec<_>>();
    let expected = press_seeds(offline_action_seed(OFFLINE_SEED, 1, "plus"), 4);
    assert_eq!(
        drawn,
        expected
            .iter()
            .map(|seed| (*seed, uniform_tap(*seed)))
            .collect::<Vec<_>>()
    );
    assert_eq!(expected.iter().collect::<BTreeSet<_>>().len(), 4);

    let again = replayed(&prepared);
    assert_eq!(again.steps, first.steps);
    assert_eq!(again.end, first.end);
}
