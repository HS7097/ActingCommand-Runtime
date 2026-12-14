// SPDX-License-Identifier: AGPL-3.0-only

// READ-LOUD (contracts/resource-readings.md, "A list that must be read whole"; the coordinator's
// rulings L1 to L4 and its tests T1 and T3), the host's half on scheduled runs. A scheduled run
// whose list gives no reading fails with `contained_task_list_reading_unresolved`: it settles as a
// failure of its task, no outcome of it says it recorded its list, the list's record from before
// stays byte for byte and the rule that stops on that outcome is not stopped by it. A scheduled run
// whose list is read whole, without a row of a key no card shows, succeeds, publishes its list,
// and the pool that reads the rows of the list counts that key 0; the rule is then stopped.
//
// The package is a page graph of game `neutral`, server `test`, 64 x 60 pixels: the step
// `read_members` reads the list page's cards, each card's `member` by its name and its `count`, into
// `inventory.list.example_kind_r`, then `leave` taps to the detail page, the terminal of its one
// mapping, `fields_recorded`. The list shows seven cards in one column, card k at content
// y 10 + 12 k: a noise marker (the anchor template, 8 x 6 px) at x 4, its signature patch at x 12,
// its count patch at x 16 and its name patch at x 20, each 4 px high; the scripted provider reads a
// count from the count patch's red level and a name from the name patch's. The device shows the
// list at the content offsets 0, 24 and 48, one viewport after each of the scan's two drags, the
// start mark on the first and the end mark on the last, then the detail page after `leave`'s tap
// (Workflow #428 S168-LK's three viewports). The runs are dispatched by the policy from the budget
// fixture's one task, `fixture.observe`, whose `feedback_stop` is its own outcome
// `fields_recorded`, as `adopt` derives it for a reading package; the policy instance stands alone
// on the host's fake provider, a display of the package's resolution, and the host evaluates and
// runs on the wall clock (D2-S4's chain host). Every name is made up.

use super::gate_373_nav6::b43_recorded_failure;
use super::gate_428_s168_4::{completed, publications};
use super::gate_450_fl2::{process, run_request_on};
use super::*;
use crate::pool_list_rows::list_rows_reading;
use actingcommand_contract::FactScalar;
use actingcommand_policy::{GivenReadingState, PolicyEvaluation, PoolListRow};
use serde_json::{Value, json};

/// The policy task the runs are dispatched for, and the outcome its `feedback_stop` reads.
pub(super) const TASK: &str = "fixture.observe";
pub(super) const OUTCOME_KEY: &str = "fields_recorded";
/// The code of a run whose list gives no reading.
pub(super) const LIST_UNRESOLVED: &str = "contained_task_list_reading_unresolved";

const WIDTH: u32 = 64;
const HEIGHT: u32 = 60;
const LIST_KEY: &str = "inventory.list.example_kind_r";
const VALID_FOR_MS: u64 = 86_400_000;
// The names the provider reads, by kind, and the business IDs they map to.
const NAMES: [&str; 8] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel",
];
const MEMBERS: [&str; 8] = [
    "member-a", "member-b", "member-c", "member-d", "member-e", "member-f", "member-g", "member-h",
];
// The width of the name's target, by which the provider tells a name's read from a count's.
const NAME_WIDTH: i32 = 5;
// The confidence every patch is read at, in hundredths, and the red level that reads nothing.
const SURE: u8 = 99;
const UNREADABLE: u8 = 250;
// The anchor template's size.
const MARKER: (u32, u32) = (8, 6);

const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 160];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BACKGROUND: [u8; 3] = [30, 31, 32];

// ---- The screens.

// Deterministic pixel noise, the SEL-L3 gate's: the cards' anchor template.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        state.to_le_bytes()[0]
    };
    [next(), next(), next()]
}

// Card k's signature: a colour of its own.
fn signature(slot: u32) -> [u8; 3] {
    [u8::try_from(8 * slot + 4).expect("signature level"), 60, 90]
}

// The red level the name of `kind` is read from.
fn name_level(kind: u32) -> u8 {
    u8::try_from(40 + 20 * kind).expect("name level")
}

// The red level the count `count` is read from.
fn count_level(count: i64) -> u8 {
    u8::try_from(40 + count).expect("count level")
}

// One card: its place in the list, the kind its name reads (`None`: a name that reads as nothing)
// and its count.
#[derive(Debug, Clone, Copy)]
struct Card {
    slot: u32,
    kind: Option<u32>,
    count: i64,
}

#[derive(Debug, Clone)]
enum Screen {
    // The list moved up by `offset` pixels, its end mark shown where `end`.
    List {
        offset: u32,
        end: bool,
        cards: Vec<Card>,
    },
    Detail,
}

fn pixel(screen: &Screen, x: u32, y: u32) -> [u8; 3] {
    let (offset, end, cards) = match screen {
        Screen::Detail => return if (x, y) == (0, 0) { DETAIL } else { BACKGROUND },
        Screen::List { offset, end, cards } => (*offset, *end, cards),
    };
    if y == 0 && x < 4 {
        return match x {
            0 => LIST,
            1 if offset == 0 => GREEN,
            2 if end => BLUE,
            3 => GREEN,
            _ => BACKGROUND,
        };
    }
    let content = y + offset;
    for card in cards {
        let top = 10 + 12 * card.slot;
        if !(top..top + MARKER.1).contains(&content) {
            continue;
        }
        let within = content - top;
        match x {
            4..=11 => return noise(x - 4, within),
            12..=15 if within < 4 => return signature(card.slot),
            16..=19 if within < 4 => return [count_level(card.count), SURE, 90],
            20..=24 if within < 4 => {
                return [card.kind.map_or(UNREADABLE, name_level), SURE, 90];
            }
            _ => {}
        }
    }
    BACKGROUND
}

// Every pixel of `screen`, by its row-major index, as the fake device paints it.
fn render(screen: &Screen) -> Vec<(usize, [u8; 3])> {
    (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| pixel(screen, x, y)))
        .enumerate()
        .collect()
}

// The count card k shows.
fn count_of(kind: u32) -> i64 {
    5 + i64::from(kind)
}

// Seven cards, slot k of kind `kinds[k]`; the card at `unread` (a slot) has a name that reads as
// nothing.
fn cards(kinds: [u32; 7], unread: Option<u32>) -> Vec<Card> {
    (0_u32..)
        .zip(kinds)
        .map(|(slot, kind)| Card {
            slot,
            kind: (unread != Some(slot)).then_some(kind),
            count: count_of(kind),
        })
        .collect()
}

// The list's three viewports (content offsets 0, 24 and 48, the end mark on the last), then the
// detail page after `leave`'s tap.
fn three_viewports(cards: &[Card]) -> Vec<Screen> {
    let mut screens = [(0, false), (24, false), (48, true)]
        .map(|(offset, end)| Screen::List {
            offset,
            end,
            cards: cards.to_vec(),
        })
        .to_vec();
    screens.push(Screen::Detail);
    screens
}

// ---- The scripted provider.

// Reads a card's count from its count patch (a region 4 wide) and its name from its name patch (a
// region `NAME_WIDTH` wide), with the confidence of the patch's green level, in hundredths.
#[derive(Debug)]
struct CardReads;

impl VisionProvider for CardReads {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let x = usize::try_from(request.region.x + 1).expect("x");
        let y = usize::try_from(request.region.y + 1).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let at = (y * width + x) * 3;
        let red = request.frame.rgb8_pixels[at];
        let hundredths = request.frame.rgb8_pixels[at + 1];
        let text = if request.region.width == NAME_WIDTH {
            (0_u32..)
                .zip(NAMES)
                .find(|(kind, _)| name_level(*kind) == red)
                .map_or_else(String::new, |(_, name)| name.to_owned())
        } else if (40..UNREADABLE).contains(&red) {
            (red - 40).to_string()
        } else {
            "?".to_owned()
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text,
            blocks: Vec::new(),
            confidence: Some(f32::from(hundredths) / 100.0),
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// ---- The device.

// What the device shows for the run about to start: the screens in order, one more after each
// input the run makes, the last one staying; `base` is the device's input count at the start.
struct Plan {
    base: usize,
    screens: Vec<Screen>,
}

impl Plan {
    fn pixels(&self, inputs: usize) -> Vec<(usize, [u8; 3])> {
        let index = inputs
            .saturating_sub(self.base)
            .min(self.screens.len().saturating_sub(1));
        render(&self.screens[index])
    }
}

// One device instance: a display of the package's resolution observed (Workflow #392 DA-A), on
// which the fake paints its plan.
struct Device {
    state: Arc<FakeState>,
    plan: Arc<std::sync::Mutex<Plan>>,
}

impl Device {
    fn new() -> Self {
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        *state
            .physical_task_extent
            .lock()
            .expect("fake physical task extent") = Some((WIDTH, HEIGHT));
        let plan = Arc::new(std::sync::Mutex::new(Plan {
            base: 0,
            screens: vec![Screen::Detail],
        }));
        let painted = Arc::clone(&plan);
        *state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                painted.lock().expect("plan").pixels(inputs)
            }));
        Self { state, plan }
    }

    // The next run sees `screens`, one more after each of its inputs.
    fn shows(&self, screens: Vec<Screen>) {
        let mut plan = self.plan.lock().expect("plan");
        plan.base = self.inputs();
        plan.screens = screens;
    }

    fn inputs(&self) -> usize {
        self.state.input_count.load(Ordering::Acquire)
    }
}

// ---- The package.

fn json_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("package JSON")
}

// The scan of the list, S168-LK's: a vertical drag forward of 12 to 48 px, no rewind, the tracking
// area the frame below its first row.
fn scan() -> Value {
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag",
                    "from": {"x": 20, "y": 40, "width": 20, "height": 10},
                    "to": {"x": 20, "y": 14, "width": 20, "height": 10},
                    "duration_ms": 300, "min_content_step_px": 12, "max_content_step_px": 48},
        "reposition": {"kind": "drag",
                       "from": {"x": 20, "y": 50, "width": 20, "height": 10},
                       "to": {"x": 20, "y": 8, "width": 20, "height": 10},
                       "duration_ms": 300, "max_content_step_px": 56},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
                  "edge_margin_px": 2,
                  "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 1,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 20, "columns": 1,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    })
}

// The cards as a `repeated_anchor` layout on the list page: the key feature `member` read from the
// name patch, and the count.
fn card_layout() -> Value {
    let entries = MEMBERS
        .iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 24, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
        "unknown_identity": "reject",
        "features": [
            {"name": "member", "value": "identity", "target": "card/name",
             "offset": {"x": 16, "y": 0},
             "identity": {
                 "entries": entries,
                 "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                 "minimum_confidence_milli": 800}}},
            {"name": "count", "value": "ocr_integer", "target": "card/count",
             "offset": {"x": 12, "y": 0},
             "integer": {"min": 0, "max": 99, "minimum_confidence_milli": 800}}
        ]
    })
}

// The package: `read_members` reads the list (its key `id`, its column `count`), and `leave` taps
// to the detail page, the terminal of its one mapping, `fields_recorded`.
fn package() -> Vec<u8> {
    let space = json!({"width": WIDTH, "height": HEIGHT});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.list.loud",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 32_000,
        "timeout_ms": 120_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "target_page": "detail",
        "scheduling_outcome": {"mappings": [
            {"outcome_key": OUTCOME_KEY, "effect": "no_designated_effect",
             "terminal_pages": ["detail"]}
        ]},
        "candidate_layouts": [card_layout()],
        "operations": [
            {
                "id": "read_members",
                "from": "list",
                "to": "list",
                "guard": {
                    "page_id": "list",
                    "target_id": "guard/list",
                    "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                    "color_probe": "guard/list"
                },
                "read_list": {"layout_id": "layout/cards", "key_feature": "member",
                              "key_column": "id",
                              "columns": [{"column": "count", "feature": "count"}],
                              "fact_key": LIST_KEY, "valid_for_ms": VALID_FOR_MS,
                              "scan": scan()}
            },
            {
                "id": "leave",
                "from": "list",
                "to": "detail",
                "click": {"kind": "point", "x": 40, "y": 50},
                "unguarded_trusted_coordinate": true,
                "retryable": false
            }
        ]
    });
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id, "region": {"x": x, "y": 0, "width": 1, "height": 1},
               "expected": expected})
    };
    let ocr = |id: &str, width: i32| {
        json!({"type": "ocr", "id": id, "region": {"x": 0, "y": 0, "width": width, "height": 4},
               "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
               "expected": ["0"], "case_sensitive": true, "minimum_confidence": 0.1,
               "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("check/list_start", 1, GREEN),
            colour("check/list_end", 2, BLUE),
            colour("guard/list", 3, GREEN),
            {"type": "template", "id": "ui/card", "template_path": "recognition/assets/card.png",
             "region": "full_frame", "threshold": 0.95},
            ocr("card/count", 4),
            ocr("card/name", NAME_WIDTH)
        ],
        "candidate_layouts": [card_layout()]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/list", "required": ["page/list"], "optional": [], "forbidden": []},
            {"id": "neutral/detail", "required": ["page/detail"], "optional": [],
             "forbidden": []}
        ]
    });
    let marker = Frame::from_pixels(
        MARKER.0,
        MARKER.1,
        (0..MARKER.1)
            .flat_map(|y| (0..MARKER.0).flat_map(move |x| noise(x, y)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("marker frame")
    .png_for_artifact()
    .expect("marker PNG");
    let entries = [
        ("control.json", json_bytes(&control)),
        (
            "resources/manifest.json",
            json_bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", json_bytes(&task)),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(&pack),
        ),
        ("resources/recognition/assets/card.png", marker),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(&pages),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in entries {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&bytes).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// ---- The scheduled runs.

/// The budget fixture's one task (due at every evaluation, no cooldown, an activity window open all
/// day), its `feedback_stop` its own outcome [`OUTCOME_KEY`] being true, as `adopt` derives it for a
/// package that reads, with room in its budgets for every run of a test.
pub(super) fn read_loud_sources() -> CatalogSources {
    let mut sources = budget_policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["feedback_stop"] = json!({
        "kind": "outcome",
        "task_id": TASK,
        "outcome_key": OUTCOME_KEY,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true}
    });
    tasks["tasks"][0]["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 300_000
    });
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("the activity fixture");
    activity["profiles"][0]["daily_budget"] = json!(48);
    activity["profiles"][0]["max_window_iterations"] = json!(48);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("the activity bytes");
    sources
}

/// The fixture's facts without an outcome of the caller's: the outcomes the policy reads are the
/// Runtime's own.
fn facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts
}

/// A host whose policy dispatches [`read_loud_sources`]'s task on the policy instance alone, its
/// device `state` read by `names`; the package's path and request. The host runs on the wall clock,
/// on which the fake device stamps its frames, so a list observed on one is never ahead of the
/// Runtime's time (`fact_observation_in_future`); its instance's day boundary is off (Workflow
/// #386 SR-4a2, as D2-S4's chain host's).
pub(super) struct Scheduled {
    pub(super) host: RuntimeHost,
    pub(super) path: PathBuf,
    pub(super) request: ContainedTaskRequest,
}

impl Scheduled {
    pub(super) fn start(
        root: &TempDir,
        package: &[u8],
        state: &Arc<FakeState>,
        instance: InstanceId,
        names: Arc<dyn VisionProvider>,
    ) -> Self {
        let path = root.path().join("scheduled.zip");
        fs::write(&path, package).expect("write the package");
        let request = ContainedTaskRequest::new(path.to_string_lossy().into_owned())
            .expect("scheduled request");
        let host = RuntimeHost::start(
            config(root)
                .with_policy_inputs(PolicyInputSnapshot::new(facts(), policy_resources()))
                .with_config_manifest(day_boundary_off_manifest(&instance))
                .with_procedure_manifest(procedure_manifest_with_primary(
                    package,
                    vec!["after_observation".to_owned()],
                )),
            Arc::new(
                FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, Arc::clone(state))
                    .with_vision_provider(names),
            ),
        )
        .expect("runtime host");
        host.activate_policy_catalog(&read_loud_sources())
            .expect("activate the catalog");
        Self {
            host,
            path,
            request,
        }
    }

    /// One full policy cycle over [`facts`] at the wall clock's current instant (D2-S4's
    /// `evaluate_now`; the trigger `recovery` makes it a full one whatever the cycle before).
    fn evaluate_now(&self, seed: u64) -> PolicyEvaluation {
        let now = unix_ms_now().expect("wall clock");
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &facts(),
                &policy_resources(),
                EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                },
                seed,
                PolicyTrigger::Recovery,
            )
            .expect("evaluate the policy")
            .evaluation
            .expect("a full evaluation")
    }

    /// The policy evaluated now, its dispatch of [`TASK`] admitted and run as a scheduled run: the
    /// run's context and its answer.
    pub(super) fn dispatch(
        &self,
        seed: u64,
    ) -> (Box<PolicyRunContext>, RuntimeHostResult<RuntimeReceipt>) {
        let evaluation = self.evaluate_now(seed);
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == TASK)
            .cloned()
            .unwrap_or_else(|| panic!("the task's dispatch: {evaluation:#?}"));
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .cloned()
            .expect("the dispatch's reason chain");
        record_policy_approval(&self.host, &intent);
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &reasons,
                &policy_context(&self.host, &intent),
                &self.request,
            )
            .expect("policy admission")
        else {
            panic!("expected one policy run context")
        };
        let answer = self
            .host
            .run_scheduled_contained_task(&context, &self.request);
        (context, answer)
    }

    /// The next round of the policy, a full cycle now.
    pub(super) fn next_round(&self, seed: u64) -> PolicyEvaluation {
        self.evaluate_now(seed)
    }

    /// The reasons of [`TASK`]'s decision on the policy instance in `evaluation`.
    pub(super) fn reasons(evaluation: &PolicyEvaluation) -> Vec<String> {
        let decisions = evaluation
            .decisions
            .iter()
            .filter(|decision| {
                decision.task_id == TASK
                    && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
            })
            .collect::<Vec<_>>();
        assert!(
            !decisions.is_empty(),
            "the task's decision: {evaluation:#?}"
        );
        decisions
            .iter()
            .flat_map(|decision| decision.reasons.iter())
            .map(|reason| reason.outcome.code().as_str().to_owned())
            .collect()
    }

    /// The pair's latest run as the outcome projection holds it: its run and whether it failed.
    pub(super) fn latest_run(&self) -> (RunId, bool) {
        let snapshot = self
            .host
            .policy_outcome_key_snapshot_for_test()
            .expect("the outcome snapshot");
        let latest = snapshot
            .completed_runs
            .get(&(TASK.to_owned(), POLICY_INSTANCE_ALIAS.to_owned()))
            .expect("the pair's latest run");
        (
            latest.run_id,
            matches!(
                latest.execution_outcome,
                PolicyExecutionOutcome::Failed { .. }
            ),
        )
    }

    /// The types of the records of the run `run_id`.
    pub(super) fn run_record_types(&self, run_id: RunId) -> Vec<EventType> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                run_id: Some(run_id),
                ..EventQuery::default()
            })
            .expect("the run's records")
            .iter()
            .map(PersistedEvent::event_type)
            .collect()
    }
}

// The rows of a list's record.
fn rows_of(record: &FactRecord) -> Vec<BTreeMap<String, FactScalar>> {
    match &record.content {
        FactContent::Inline {
            value: ContractFactValue::RecordList(rows),
        } => rows.clone(),
        other => panic!("a record list, got {other:?}"),
    }
}

// The row `{id, count}` of the card of `kind`.
fn row(kind: u32) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        (
            "id".to_owned(),
            FactScalar::String(MEMBERS[usize::try_from(kind).expect("a kind")].to_owned()),
        ),
        ("count".to_owned(), FactScalar::Integer(count_of(kind))),
    ])
}

// The list's record as the instance's fact store holds it.
fn record(host: &RuntimeHost) -> Option<FactRecord> {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
    .into_iter()
    .find(|record| record.key == LIST_KEY)
}

// Test T1: after a direct run published the list of the seven cards read whole, a run the policy
// dispatches over the same three viewports, two real drags, whose card 4 (the first card the middle
// viewport brings in) has a name that reads as nothing, fails with
// `contained_task_list_reading_unresolved`: `read_members`, the list's key, `list_position_unread`,
// the count 1 and the stage `read_list`, after its two drags and before `leave`. The run's records
// hold `task.failed` and no completed terminal, so no outcome of it says `fields_recorded`; the
// pair's latest run is this failed one; the list's record from before stays byte for byte and
// nothing more is published; and the next round of the policy does not stop the task by its
// `feedback_stop` (`feedback_stop_true`), which a run that recorded its list would (test T3): its
// decision says `task_eligible`, which the evaluator writes only when the stop is false (the pair's
// latest run failed, so no outcome of the pair is projected). READ-LOUD fix round 1: the direct run
// is processed in process (`gate_450_fl2`'s `run_request_on` and `process`), with no client's
// bounded wait for the receipt.
#[test]
fn read_loud_t1_a_scheduled_list_with_an_unread_name_in_its_middle_screen_fails_its_run() {
    const KINDS: [u32; 7] = [0, 1, 2, 3, 4, 5, 6];
    let root = TempDir::new().expect("tempdir");
    let device = Device::new();
    let fixture = Scheduled::start(
        &root,
        &package(),
        &device.state,
        instance_id(),
        Arc::new(CardReads),
    );
    device.shows(three_viewports(&cards(KINDS, None)));
    let (direct, _) = run_request_on(POLICY_INSTANCE_ALIAS, &fixture.path);
    completed(&fixture.host, &process(&fixture.host, &direct));
    let before = publications(&fixture.host, LIST_KEY);
    let [published] = before.as_slice() else {
        panic!("one publication of the list: {before:#?}");
    };
    assert_eq!(
        rows_of(published),
        KINDS.iter().map(|kind| row(*kind)).collect::<Vec<_>>()
    );
    let stored = record(&fixture.host).expect("the list's record");

    device.shows(three_viewports(&cards(KINDS, Some(4))));
    let inputs = device.inputs();
    let (context, answer) = fixture.dispatch(41);
    let error = answer.expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), LIST_UNRESOLVED, "{error:?}");
    assert_eq!(device.inputs() - inputs, 2, "the scan's two drags, no tap");
    let failure = b43_recorded_failure(&fixture.host, context.run_id());
    assert_eq!(
        actingcommand_contract::scheduled_failure_code_str(&failure.outcome).as_str(),
        LIST_UNRESOLVED
    );
    for (key, value) in [
        ("reading_id", json!("read_members")),
        ("fact_key", json!(LIST_KEY)),
        ("reading_problem", json!("list_position_unread")),
        ("count", json!(1)),
        ("stage", json!("read_list")),
    ] {
        assert_eq!(failure.outcome.value(key), Some(&value), "{key}");
    }
    let types = fixture.run_record_types(context.run_id());
    assert!(types.contains(&EventType::TaskFailed), "{types:?}");
    assert!(!types.contains(&EventType::TaskCompleted), "{types:?}");
    assert_eq!(fixture.latest_run(), (context.run_id(), true));
    assert_eq!(publications(&fixture.host, LIST_KEY), before);
    assert_eq!(record(&fixture.host).as_ref(), Some(&stored));

    let reasons = Scheduled::reasons(&fixture.next_round(42));
    assert!(
        !reasons.iter().any(|code| code == "feedback_stop_true"),
        "{reasons:?}"
    );
    assert!(
        reasons.iter().any(|code| code == "task_eligible"),
        "{reasons:?}"
    );
    assert!(
        fixture
            .host
            .fatal_error()
            .expect("runtime health")
            .is_none()
    );
    fixture.host.close().expect("close the host");
}

// Test T3: a run the policy dispatches over the same three viewports, two real drags, whose seven
// cards are read whole and show no card of `member-e` (card 4 shows `member-h`), succeeds and
// publishes its list: seven rows, none of `member-e`. The pool that reads the rows of the list
// (#455 P2's `list_rows_reading`, the one computation the host gives the evaluator) reads
// `member-e` as 0, known, observed and expiring as the list, and `member-a` with `member-e` as
// `member-a`'s count. The run's outcome `fields_recorded` is projected, so the next round of the
// policy stops the task by its `feedback_stop` (`feedback_stop_true`).
#[test]
fn read_loud_t3_a_scheduled_list_read_whole_without_a_row_succeeds_and_its_pool_reads_it_0() {
    const KINDS: [u32; 7] = [0, 1, 2, 3, 7, 5, 6];
    let root = TempDir::new().expect("tempdir");
    let device = Device::new();
    let fixture = Scheduled::start(
        &root,
        &package(),
        &device.state,
        instance_id(),
        Arc::new(CardReads),
    );
    device.shows(three_viewports(&cards(KINDS, None)));
    let inputs = device.inputs();
    let (context, answer) = fixture.dispatch(51);
    let receipt = answer.expect("the scheduled run completes");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        receipt.outcome()
    );
    fixture
        .host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("complete the scheduled run");
    assert_eq!(
        device.inputs() - inputs,
        3,
        "the scan's two drags and leave's tap"
    );
    assert_eq!(fixture.latest_run(), (context.run_id(), false));

    let published = publications(&fixture.host, LIST_KEY);
    let [list] = published.as_slice() else {
        panic!("one publication of the list: {published:#?}");
    };
    let mut expected = KINDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        rows_of(list),
        expected.iter().map(|kind| row(*kind)).collect::<Vec<_>>(),
        "seven rows, none of member-e"
    );
    let reading = |keys: &[&str]| {
        let rows = keys
            .iter()
            .map(|key| PoolListRow {
                key: (*key).to_owned(),
                factor: 1,
            })
            .collect::<Vec<_>>();
        list_rows_reading("id", "count", &rows, 500, Some(list))
    };
    let read = |value: u64| GivenReadingState::Read {
        value,
        observed_at_unix_ms: list.observed_at_unix_ms,
        expires_at_unix_ms: list.expires_at_unix_ms,
    };
    assert_eq!(
        reading(&[MEMBERS[4]]),
        read(0),
        "member-e, which no card shows"
    );
    assert_eq!(
        reading(&[MEMBERS[0], MEMBERS[4]]),
        read(u64::try_from(count_of(0)).expect("a count"))
    );

    let reasons = Scheduled::reasons(&fixture.next_round(52));
    assert!(
        reasons.iter().any(|code| code == "feedback_stop_true"),
        "{reasons:?}"
    );
    assert!(
        fixture
            .host
            .fatal_error()
            .expect("runtime health")
            .is_none()
    );
    fixture.host.close().expect("close the host");
}
