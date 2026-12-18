// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-C1 (the coordinator's work order and its tests; `contracts/display-adapter.md`
//! section 11): the Lab's requests the Runtime serves, `observe --capture` and a Lab operation, take
//! the display layout rule a run of their instance takes (the game root's declaration, else the
//! instance's rule), read through the run's own frame gate; on a translation they speak the scale
//! frame, an element's press goes back to the base as a run's found box does and leaves through the
//! run's exit under the same rule, and a coordinate selection is refused before anything is sent.
//!
//! A synthetic `neutral` game, server `test`, and one 1280x720 package used both as a run's and as
//! the Lab's: page `home` (its mark (0, 0, 1, 1) the first colour) with two optional targets, the
//! template `icon` (48x48, four flat quadrants) searched in a region of the test's and the colour
//! `badge` whose declared click is (1180, 300, 40, 40), its centre (1200) in the last third; page
//! `terminal` (the second colour, what the device shows after one input); the navigation edges
//! `to_icon` and `to_badge` from `home` follow the two targets, and the task's operation `op_a` from
//! `home` to `terminal` is a `target_center` click on the icon its guard found, or a tap drawn in
//! (100, 300, 40, 40). Under the rule by height on the screen 1560x720 is a translation of scale 1
//! whose room across is 280 (the middle moved by 140, the end by 280), and 1334x750 one of scale
//! 25/24 whose scale frame is 1281x720 (room 1: the middle moved by 0, the end by 1). Every
//! expected point is worked out by the contract's hand rule in each test's comment, never by the
//! code under test; a test that compares with a run runs the same package on a run's host whose
//! frames are the same.
//!
//! Fix round 1 (the independent review; the coordinator's fix order): every package's template
//! threshold is 0.9, which clears the admission's floor for both icons here (`ccorr_normed`, the
//! default metric: the flat-field score of a template half 30 and half 230, about 0.792, plus
//! 0.05); a rule on the safe area takes the insets a run's frames of the instance take; the Lab
//! reads only the game root's declaration; and test 10 compares the Lab with a run where the score
//! is not full.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da3::input_records;
use super::gate_412_b3_s2 as lab;
use super::*;
use actingcommand_contract::page_projection::{
    ElementRole, Geometry, PageProjection, Point as ProjectionPoint, Rect as ProjectionRect,
};
use actingcommand_contract::{
    ContainedLabOperationRequest, ContainedObservationRequest, LabOperationEnd,
    LabOperationSelection, LabOperationStage, LabProjectionHint, ObservationFramePlan,
};
use actingcommand_runtime_client::{
    RuntimeClient, RuntimeClientResult, VerifiedLabOperation, VerifiedPageObservation,
};
use serde_json::{Value, json};

/// The Lab hosts' one instance (#412 Lab B-3 S2's alias).
const ALIAS: &str = lab::ALIAS;
/// The run hosts' one instance, which Workflow #392 DA-3's `run` presses on.
const RUN_ALIAS: &str = "neutral.instance";
pub(super) const GAME: &str = "neutral";
/// The colours of `home` (before any input) and `terminal` (after one), as the run hosts of
/// Workflow #392 DA-2b-B show them in their 3x3 top-left block.
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 255, 0];
/// The icon's side and its quadrants, dark at the top left and the bottom right.
pub(super) const ICON: usize = 48;
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];
pub(super) const BASE: (u32, u32) = (1280, 720);
/// A rectangle, `(x, y, width, height)`, in a package's or a frame's pixels.
type Area = (u32, u32, u32, u32);
/// The icon's search region on 1560x720: in the middle third, placed at (740, 280, 88, 88).
pub(super) const WIDE_REGION: Area = (600, 280, 88, 88);
/// Test 5's search region: on 1281x720 its corners place it at (830, 300, 48, 48) (830 in the
/// middle, its end 877 in the last third, moved by 1), the icon's own size, so the one place the
/// icon can be found there is that box. Fix round 1 (review item 1): a synthetic construction, a
/// region that once placed is exactly its template's size, so that the place the test works out by
/// hand is the only one the search has (a package's region leaves room around its template).
const EDGE_REGION: Area = (830, 300, 47, 48);
/// Fix round 1 (review item 4): test 10's search region, in the middle third with room around the
/// icon (a translation by height places it unmoved on 1281x720), and the textured icon's cell side,
/// its left and top device pixel on 1334x750 and its side there (48 · 25/24 = 50: the device shows
/// the package's icon at the display's scale).
const TEXTURED_REGION: Area = (576, 276, 96, 96);
const CELL: usize = 12;
const TEXTURED_AT: (usize, usize) = (625, 313);
const TEXTURED_SIDE: usize = 50;
/// The badge's declared click.
const BADGE_CLICK: Area = (1180, 300, 40, 40);
/// The seed the declared operation is given.
const SEED: u64 = 23;

/// Where a Lab host's frames show the icon: its left and top device pixel and its side.
type IconAt = (usize, usize, usize);

/// A Lab host on `temp` (the manual Runtime clock of #412 Lab B-3 S2) whose one instance's frames
/// and display are `size`, showing `home` before any input and `terminal` after one, and the icon
/// at `icon`; its configuration writes `rule` as the instance's display layout when given, and it
/// reads the standard packs of `packs` when given.
pub(super) fn lab_host(
    temp: &TempDir,
    size: (u32, u32),
    packs: Option<PathBuf>,
    rule: Option<Value>,
    icon: Option<IconAt>,
) -> (RuntimeHost, Arc<FakeState>) {
    lab_host_declaring(temp, size, packs, (rule, None), icon)
}

/// Fix round 1 (review item 2): [`lab_host`] whose configuration also declares the instance's
/// device model `model` (`display_safe_area.model`) when given.
pub(super) fn lab_host_declaring(
    temp: &TempDir,
    size: (u32, u32),
    packs: Option<PathBuf>,
    (rule, model): (Option<Value>, Option<&str>),
    icon: Option<IconAt>,
) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(size);
    let row = size.0 as usize;
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = if inputs > 0 { TERMINAL } else { HOME };
            let mut pixels = (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, page)))
                .collect::<Vec<_>>();
            if let Some((left, top, side)) = icon {
                pixels.extend((0..side).flat_map(move |down| {
                    (0..side).map(move |across| {
                        let colour = if (across < side / 2) == (down < side / 2) {
                            DARK
                        } else {
                            BRIGHT
                        };
                        ((top + down) * row + left + across, colour)
                    })
                }));
            }
            pixels
        },
    ));
    // One registry id for the instance and its configuration's entry.
    let registered = instance_id();
    let host = lab::start_with(
        temp,
        FakeProvider::one(ALIAS, registered, Arc::clone(&state)),
        da2b_b::manifest_with_model(registered, rule, model),
        packs,
    );
    (host, state)
}

/// Fix round 1 (review item 4): test 10's icon, a checkerboard of [`CELL`]-pixel cells, dark where
/// the cells' row and column sum is even: as the package's template draws it across and down a
/// pixel of its own.
fn checker(across: usize, down: usize) -> [u8; 3] {
    if (across / CELL + down / CELL).is_multiple_of(2) {
        DARK
    } else {
        BRIGHT
    }
}

/// The icon of the other tests: four flat quadrants, dark at the top left and the bottom right.
pub(super) fn quadrants(across: usize, down: usize) -> [u8; 3] {
    if (across < ICON / 2) == (down < ICON / 2) {
        DARK
    } else {
        BRIGHT
    }
}

/// Fix round 1 (review item 4): `state`'s frames (a row `row` pixels long) show `home` before any
/// input and `terminal` after one, and the textured icon ([`checker`]) at [`TEXTURED_AT`],
/// [`TEXTURED_SIDE`] pixels a side, each device pixel the template's pixel at its place scaled back
/// (nearest, rounded down).
fn show_textured_icon(state: &FakeState, row: usize) {
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = if inputs > 0 { TERMINAL } else { HOME };
            let mut pixels = (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, page)))
                .collect::<Vec<_>>();
            let (left, top) = TEXTURED_AT;
            pixels.extend((0..TEXTURED_SIDE).flat_map(move |down| {
                (0..TEXTURED_SIDE).map(move |across| {
                    (
                        (top + down) * row + left + across,
                        checker(across * ICON / TEXTURED_SIDE, down * ICON / TEXTURED_SIDE),
                    )
                })
            }));
            pixels
        },
    ));
}

/// A run's host (Workflow #392 DA-2b-B's: an emulator's endpoint, the same frames as
/// [`lab_host`]'s with the icon of [`ICON`] at `icon`).
fn run_host(
    temp: &TempDir,
    size: (u32, u32),
    packs: Option<&Path>,
    rule: Option<Value>,
    icon: Option<(usize, usize)>,
) -> (RuntimeHost, Arc<FakeState>) {
    let (host, state, _) =
        da2b_b::device_host_with(temp, size, packs, rule, (RUN_ALIAS, true, icon));
    (host, state)
}

/// `op_a` as a `target_center` click on the icon its guard found.
pub(super) fn centre_on_icon() -> Value {
    json!({
        "id": lab::OPERATION, "from": "home", "to": "terminal",
        "click": {"kind": "target_center", "target_id": "icon"},
        "guard": {"page_id": "home", "target_id": "icon",
                  "expected_rect": {"x": 0, "y": 0, "width": 1280, "height": 720},
                  "verify_template": "icon"}
    })
}

/// `op_a` as a tap drawn in (100, 300, 40, 40), its centre in the first third, with no guard.
pub(super) fn trusted_tap() -> Value {
    json!({
        "id": lab::OPERATION, "from": "home", "to": "terminal",
        "click": {"kind": "rect", "x": 100, "y": 300, "width": 40, "height": 40},
        "unguarded_trusted_coordinate": true, "retryable": false
    })
}

/// A rectangle as a package writes it.
fn rect((x, y, width, height): Area) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

/// The package (see the module header) whose icon is searched in `region` with `threshold` and
/// whose task's operation is `operation`.
pub(super) fn package(region: Area, threshold: f64, operation: Value) -> Vec<u8> {
    package_drawing(region, threshold, operation, quadrants)
}

/// [`package`] whose icon template is `draw` drawn across and down its [`ICON`] pixels (fix round
/// 1, review item 4: test 10's textured icon).
fn package_drawing(
    region: Area,
    threshold: f64,
    operation: Value,
    draw: fn(usize, usize) -> [u8; 3],
) -> Vec<u8> {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.da2b_c1",
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 30_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [operation]
    });
    let mark = rect((0, 0, 1, 1));
    let recognition = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": HOME},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": TERMINAL},
            {"type": "color", "id": "badge", "region": rect((1, 0, 1, 1)), "expected": HOME,
             "click": rect(BADGE_CLICK)},
            {"type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
             "region": rect(region), "threshold": threshold}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": ["badge", "icon"],
             "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let edge = |id: &str, target: &str| {
        json!({"id": id, "from_page": "neutral/home", "to_page": "neutral/terminal",
               "click": {"kind": "target", "target_id": target}, "source": "neutral/spec"})
    };
    let navigation = json!({
        "schema_version": "0.6",
        "game": GAME,
        "server": "test",
        "navigation": [edge("to_icon", "icon"), edge("to_badge", "badge")]
    });
    let icon = Frame::from_pixels(
        ICON as u32,
        ICON as u32,
        (0..ICON)
            .flat_map(|down| (0..ICON).flat_map(move |across| draw(across, down)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("the icon")
    .png_for_artifact()
    .expect("the icon's PNG");
    let json_bytes = |value: &Value| serde_json::to_vec(value).expect("package JSON");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in [
        ("control.json", json_bytes(&control)),
        (
            "resources/manifest.json",
            json_bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", json_bytes(&task)),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(&recognition),
        ),
        ("resources/recognition/assets/icon.png", icon),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(&pages),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json_bytes(&navigation),
        ),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&contents).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// `bytes` written as `<name>.zip` in `temp`.
pub(super) fn package_file(temp: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = temp.path().join(format!("{name}.zip"));
    fs::write(&path, bytes).expect("write the package");
    path
}

/// The ID of the projection element of the navigation edge `edge`.
fn element_id(edge: &str) -> String {
    serde_json::to_string(&(ElementRole::Navigate, "", "neutral/spec", edge)).expect("element ID")
}

/// One `observe --capture` of `package`, verified by the Lab client.
pub(super) fn observe(
    client: &RuntimeClient,
    package: &Path,
) -> RuntimeClientResult<VerifiedPageObservation> {
    client
        .begin_debug_session()
        .expect("debug session")
        .observe_contained_page(
            ALIAS,
            ContainedObservationRequest::new(package.to_str().expect("path"), Vec::new())
                .expect("observation request"),
            ObservationFramePlan::SINGLE,
        )
}

/// One Lab operation of `package` with `selection`, verified by the Lab client.
pub(super) fn press(
    client: &RuntimeClient,
    package: &Path,
    selection: LabOperationSelection,
) -> VerifiedLabOperation {
    client
        .begin_debug_session()
        .expect("debug session")
        .run_contained_lab_operation(
            ALIAS,
            ContainedLabOperationRequest {
                package_path: package.to_str().expect("path").to_owned(),
                selection,
                projection_hint: LabProjectionHint::default(),
                after: None,
            },
            ObservationFramePlan::SINGLE,
        )
        .expect("the client verifies the operation")
}

/// The element `edge`'s selection.
pub(super) fn element(edge: &str) -> LabOperationSelection {
    LabOperationSelection::Element {
        id: element_id(edge),
    }
}

/// A tap's geometry: its rectangle and its point.
pub(super) fn tap((x, y, width, height): Area, point: (u32, u32)) -> Geometry {
    Geometry::Tap {
        rect: ProjectionRect {
            x,
            y,
            width,
            height,
        },
        point: ProjectionPoint {
            x: point.0,
            y: point.1,
        },
    }
}

/// The input of the element `edge` of `projection`.
pub(super) fn element_input(projection: &PageProjection, edge: &str) -> Geometry {
    let id = element_id(edge);
    let element = projection
        .elements
        .iter()
        .find(|element| element["id"].as_str() == Some(id.as_str()))
        .unwrap_or_else(|| panic!("the element {edge}: {:?}", projection.elements));
    serde_json::from_value(element["input"].clone())
        .unwrap_or_else(|error| panic!("the input of {edge}: {error}"))
}

/// The score of the icon's evaluation that `projection`'s values hold, in milli as a run's records
/// count it (`score_milli`: floored, held to 0 ..= 1000).
fn icon_score_milli(projection: &PageProjection) -> u32 {
    let field = projection
        .fields
        .iter()
        .find(|field| field["target_id"] == "icon" && field["field"].is_null())
        .unwrap_or_else(|| panic!("the icon's values: {:?}", projection.fields));
    let score = field["value"]["evaluations"][0]["evaluation"]["template"]["score"]
        .as_f64()
        .unwrap_or_else(|| panic!("the icon's score: {field}"));
    (score * 1000.0).floor().clamp(0.0, 1000.0) as u32
}

/// The first recognition of a run's records `events` that found the icon: the best score of the
/// page it matched, in milli, and the icon's region, in device pixels.
pub(super) fn run_icon(events: &[PersistedEvent]) -> (u32, Area) {
    events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::RecognitionCompleted {
                    targets,
                    candidate_scores: Some(scores),
                    ..
                } => {
                    let icon = targets
                        .iter()
                        .find(|target| target.target_id == "icon" && target.passed)?;
                    let region = icon.region?;
                    let best = scores
                        .pages
                        .iter()
                        .find(|page| page.passed)?
                        .best_score_milli?;
                    Some((best, (region.x, region.y, region.width, region.height)))
                }
                _ => None,
            },
            _ => None,
        })
        .expect("a recognition of the run found the icon")
}

/// Work order test 1: on 1560x720 under the instance's rule by height on the screen,
/// `observe --capture` answers the scale frame, 1560x720 (`s` = 1, the device frame). The icon drawn
/// at (760, 300), in the middle's stretch, is found there: its element's box is (760, 300, 48, 48),
/// its base place (620, 300) moved by 140, its point the box's centre (784, 324); a run of the same
/// package on the same frame found it at the same box (its device box, `s` = 1) and its score, in
/// milli as the run's record counts it, is the run's. The badge's declared click (1180, 300, 40,
/// 40), its centre (1200) in the last third, is placed whole on the scale frame, moved by 280: (1460,
/// 300, 40, 40) and its point (1200, 320) with it, (1480, 320).
#[test]
fn da2b_c1_observe_on_a_translation_answers_the_scale_frame_with_the_runs_score() {
    let bytes = package(WIDE_REGION, 0.9, centre_on_icon());
    let run_temp = TempDir::new().expect("tempdir");
    let (runs, _) = run_host(
        &run_temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300)),
    );
    let run = super::gate_392_da3::run(&runs, &run_temp, "same-frame", &bytes);
    let run_events = runs
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let (run_score, run_region) = run_icon(&run_events);

    let temp = TempDir::new().expect("tempdir");
    let (host, _) = lab_host(
        &temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300, ICON)),
    );
    let path = package_file(&temp, "observe", &bytes);
    let client = lab::lab_client(&temp);
    let observed = observe(&client, &path).expect("the observation");
    drop(client);
    host.close().expect("close host");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        (1560, 720),
        "the scale frame"
    );
    assert_eq!(
        element_input(projection, "to_icon"),
        tap((620 + 140, 300, 48, 48), (784, 324)),
        "the icon as found, in scale-frame pixels"
    );
    assert_eq!(run_region, (760, 300, 48, 48), "where the run found it");
    assert_eq!(
        icon_score_milli(projection),
        run_score,
        "the run's score on the same frame"
    );
    assert_eq!(
        element_input(projection, "to_badge"),
        tap((1460, 300, 40, 40), (1480, 320)),
        "the declared click placed on the scale frame"
    );
}

/// Work order test 2: on the same device a Lab operation pressing the icon's element. Its prepared
/// `geometry` and `action` are the projection's, scale-frame pixels: (760, 300, 48, 48) and the tap
/// (784, 324). The box goes back to the base box (620, 300, 48, 48) (its centre's middle zone moves
/// it by 140), the tap to the base point the map places at the centre of the box that base box is
/// placed at, (644, 324); drawn in that base box, the tap moves with its zone by 140 and leaves at
/// `s` = 1 as (784, 324), inside the box it was found in. The input intent records that device
/// input, and the device receives it.
#[test]
fn da2b_c1_an_element_on_a_translation_is_pressed_inside_the_box_it_was_found_in() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host(
        &temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300, ICON)),
    );
    let path = package_file(
        &temp,
        "element",
        &package(WIDE_REGION, 0.9, centre_on_icon()),
    );
    let client = lab::lab_client(&temp);
    let verified = press(&client, &path, element("to_icon"));
    let intents = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::InputIntent),
            ..EventQuery::default()
        })
        .expect("the input intents");
    drop(client);
    host.close().expect("close host");
    let record = &verified.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    assert_eq!(
        record.prepared.geometry,
        Some(tap((760, 300, 48, 48), (784, 324))),
        "the element's box and point, in scale-frame pixels"
    );
    assert_eq!(
        record.prepared.action,
        Some(InputAction::Tap { x: 784, y: 324 }),
        "the prepared action, in scale-frame pixels"
    );
    let sent = state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();
    let [InputAction::Tap { x, y }] = sent.as_slice() else {
        panic!("one tap, got {sent:?}");
    };
    assert_eq!((*x, *y), (784, 324), "the device");
    assert!(
        (760..808).contains(x) && (300..348).contains(y),
        "({x}, {y}) inside the box it was found in"
    );
    assert_eq!(
        input_records(&intents).1,
        sent,
        "the input intent records the device input"
    );
}

/// Work order test 3: on the same device a Lab operation running `op_a`, the `target_center` click
/// on the icon its guard found, with a seed, is confirmed on `terminal`; its one attempt keeps the
/// kernel's base input, the centre tap of the base box (620, 300, 48, 48), (644, 324), and the
/// device receives what a run of the same package on the same frame sends, byte for byte: (784,
/// 324), the run's effect intent keeping the same base input. (A run's draw takes a seed derived
/// from its run; a `target_center` click draws nothing, so the run and the Lab, given any seed,
/// press the same point.)
#[test]
fn da2b_c1_a_declared_operation_on_a_translation_sends_what_a_run_sends() {
    let bytes = package(WIDE_REGION, 0.9, centre_on_icon());
    let run_temp = TempDir::new().expect("tempdir");
    let (runs, run_state) = run_host(
        &run_temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300)),
    );
    let run = super::gate_392_da3::run(&runs, &run_temp, "declared", &bytes);
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let run_sent = run_state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();

    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host(
        &temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300, ICON)),
    );
    let path = package_file(&temp, "declared", &bytes);
    let client = lab::lab_client(&temp);
    let verified = lab::run_operation(&client, &path, Some(SEED));
    drop(client);
    host.close().expect("close host");
    let record = &verified.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    let result = record
        .operation_result
        .as_ref()
        .expect("the declared operation's result");
    assert_eq!(result.end, LabOperationEnd::Confirmed);
    let [attempt] = result.attempts.as_slice() else {
        panic!("one attempt, got {:?}", result.attempts);
    };
    assert_eq!(
        attempt.action,
        InputAction::Tap { x: 644, y: 324 },
        "the attempt keeps the base input"
    );
    assert_eq!(
        run.effects
            .iter()
            .map(|effect| effect.action.clone())
            .collect::<Vec<_>>(),
        std::slice::from_ref(&attempt.action),
        "the run's effect intent: the same base input"
    );
    assert_eq!(run_sent, [InputAction::Tap { x: 784, y: 324 }], "the run's");
    assert_eq!(
        *state.input_actions.lock().expect("fake input actions"),
        run_sent,
        "the Lab sends what the run sends"
    );
}

/// Work order test 4: on the same device a coordinate selection (`--tap` (784, 324)) is refused
/// before anything is sent: the operation fails at its input with `display_map_unresolved`
/// (`translation_unsupported`) at `display_input_map`, the request writes no input intent and the
/// device receives nothing.
#[test]
fn da2b_c1_a_coordinate_press_on_a_translation_is_refused_before_any_input() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host(
        &temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        Some((760, 300, ICON)),
    );
    let path = package_file(&temp, "tap", &package(WIDE_REGION, 0.9, centre_on_icon()));
    let client = lab::lab_client(&temp);
    let verified = press(
        &client,
        &path,
        LabOperationSelection::Coordinates {
            action: InputAction::Tap { x: 784, y: 324 },
        },
    );
    let intents = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::InputIntent),
            ..EventQuery::default()
        })
        .expect("the input intents");
    drop(client);
    host.close().expect("close host");
    let record = &verified.operation().record;
    let failure = record.failure.as_ref().expect("the press is refused");
    assert_eq!(failure.stage, LabOperationStage::Input);
    assert_eq!(failure.code, "display_map_unresolved");
    let outcome = verified.receipt().outcome();
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem").and_then(Value::as_str),
        Some("translation_unsupported")
    );
    assert_eq!(
        outcome.value("stage").and_then(Value::as_str),
        Some("display_input_map")
    );
    assert!(record.input_intent.is_none(), "no input intent recorded");
    assert_eq!(intents.len(), 0, "no input intent written");
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}

/// Work order test 5: on 1334x750 under the same rule (25/24, scale frame 1281x720, room 1) the
/// operation's projection is 1281x720, not 1280x720. The icon is found at (830, 300, 48, 48) (the one
/// place its search region leaves), its centre 854 in the scale frame: the base box (830, ..) of its
/// size has its centre 854 in the last third and is placed at 831, the one at 829 its centre 853 in
/// the middle and placed at 829, so no base box of its size is placed there. By DA-2b-B's rule the
/// press takes its longest part that has one, cut from one end: (831, 300, 47, 48), the base box
/// (830, 300, 47, 48) moved by 1; the tap is the base point placed nearest the centre (854, 324) of
/// that part, 854 placed by its own zone at 855 and 853 at 853, so (853, 324); drawn in the base
/// box it moves with it by 1, (854, 324), and leaves as (890, 338) (854 · 25/24 = 889.58, 324 ·
/// 25/24 = 337.5, halves up), inside the part's device box (866 .. 914 by 313 .. 362). Fix round 1
/// (review item 1): the threshold is 0.9, which admission takes (the 0.3 before was below the
/// template's flat-field floor); the search region is pinned to that one place ([`EDGE_REGION`]),
/// so the hand rule above is unchanged, and the icon, drawn 48 device pixels a side and so
/// resampled a little smaller than its template, scores about 0.96 there.
#[test]
fn da2b_c1_on_1334x750_the_frame_is_1281_wide_and_a_box_across_a_third_line_is_pressed_in_its_part()
{
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host(
        &temp,
        (1334, 750),
        None,
        Some(da2b_b::by_height()),
        Some((866, 313, ICON)),
    );
    let path = package_file(&temp, "edge", &package(EDGE_REGION, 0.9, centre_on_icon()));
    let client = lab::lab_client(&temp);
    let verified = press(&client, &path, element("to_icon"));
    drop(client);
    host.close().expect("close host");
    let record = &verified.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    let before = record
        .prepared
        .before_projection
        .as_ref()
        .expect("the before projection");
    assert_eq!(
        (
            before.projection.frame.width,
            before.projection.frame.height
        ),
        (1281, 720),
        "the scale frame"
    );
    assert_eq!(
        record.prepared.geometry,
        Some(tap((830, 300, 48, 48), (854, 324))),
        "the element as found"
    );
    assert_eq!(
        record.prepared.action,
        Some(InputAction::Tap { x: 854, y: 324 })
    );
    let sent = state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();
    let [InputAction::Tap { x, y }] = sent.as_slice() else {
        panic!("one tap, got {sent:?}");
    };
    assert_eq!((*x, *y), (890, 338), "the device");
    assert!(
        (866..914).contains(x) && (313..362).contains(y),
        "({x}, {y}) inside the device box of the part with a base box"
    );
}

/// Work order test 6: without a rule, on 1334x750 (a display within a pixel of the base's shape) and
/// on 1920x1080 (3/2), both requests answer as before: the projection is of the base, the badge's
/// element is its declared click (1180, 300, 40, 40) and point (1200, 320) where it is declared, the
/// operation's prepared records keep them, and the device receives the base tap as the map built
/// without a rule (`lab_display_map`, untouched) sends it.
#[test]
fn da2b_c1_without_a_rule_both_requests_answer_as_before() {
    for size in [(1334, 750), (1920, 1080)] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state) = lab_host(&temp, size, None, None, None);
        let path = package_file(
            &temp,
            "as-before",
            &package(WIDE_REGION, 0.9, centre_on_icon()),
        );
        let client = lab::lab_client(&temp);
        let observed = observe(&client, &path).expect("the observation");
        let verified = press(&client, &path, element("to_badge"));
        drop(client);
        host.close().expect("close host");
        let projection = &observed.observation().projection;
        assert_eq!(
            (projection.frame.width, projection.frame.height),
            BASE,
            "{size:?}: the base"
        );
        assert_eq!(
            element_input(projection, "to_badge"),
            tap(BADGE_CLICK, (1200, 320)),
            "{size:?}: where it is declared"
        );
        let record = &verified.operation().record;
        assert!(record.failure.is_none(), "{size:?}: {:?}", record.failure);
        assert_eq!(
            record.prepared.geometry,
            Some(tap(BADGE_CLICK, (1200, 320))),
            "{size:?}"
        );
        let action = InputAction::Tap { x: 1200, y: 320 };
        assert_eq!(record.prepared.action.as_ref(), Some(&action), "{size:?}");
        let expected = actingcommand_execution_kernel::lab_display_map(BASE, size)
            .expect("the map without a rule")
            .send_input(
                &action,
                &[actingcommand_display_adapter::Rect::new(1180, 300, 40, 40)],
                actingcommand_contract::CaptureExtent::new(size.0, size.1),
            )
            .expect("the base tap leaves");
        assert_eq!(
            *state.input_actions.lock().expect("fake input actions"),
            [expected],
            "{size:?}: the device"
        );
    }
}

/// Work order test 7: a game root's own `display-layout.json` decides over the instance's rule for
/// the Lab as for a run. On 1334x750 the game scales by height (a translation, scale frame 1281x720)
/// and the instance by width (on its own a pure scale to the base). A run there records the game's
/// map (by height, 25/24, 1281x720, declared); the Lab's observation is 1281x720; the instance's
/// rule alone makes the Lab's observation 1280x720.
#[test]
fn da2b_c1_a_game_layout_decides_over_the_instances_rule_for_the_lab_as_for_a_run() {
    let by_width = json!({"scale": {"by": "width", "area": "screen"}, "anchor_area": "screen"});
    let bytes = package(WIDE_REGION, 0.9, trusted_tap());
    let run_temp = TempDir::new().expect("tempdir");
    let run_root = da2b_b::game_root(&run_temp, "height");
    let (runs, _) = run_host(
        &run_temp,
        (1334, 750),
        Some(&run_root),
        Some(by_width.clone()),
        None,
    );
    let run = super::gate_392_da3::run(&runs, &run_temp, "game-decides", &bytes);
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_eq!(
        run.geometry
            .first()
            .and_then(|observation| observation.display_map),
        Some(da2b_b::by_height_record(25, 24, 1281)),
        "the run's map: the game's"
    );
    for (packs, expected) in [(true, (1281, 720)), (false, BASE)] {
        let temp = TempDir::new().expect("tempdir");
        let root = packs.then(|| da2b_b::game_root(&temp, "height"));
        let (host, _) = lab_host(&temp, (1334, 750), root, Some(by_width.clone()), None);
        let path = package_file(&temp, "game-decides", &bytes);
        let client = lab::lab_client(&temp);
        let observed = observe(&client, &path).expect("the observation");
        drop(client);
        host.close().expect("close host");
        let frame = &observed.observation().projection.frame;
        assert_eq!(
            (frame.width, frame.height),
            expected,
            "with the game's declaration: {packs}"
        );
    }
}

/// The instance's rule by height measured on the safe area, as its `instances[]` entry writes it.
pub(super) fn by_height_on_the_safe_area() -> Value {
    json!({"scale": {"by": "height", "area": "safe_area"}, "anchor_area": "screen"})
}

/// Work order test 8: under an instance's rule that measures on the safe area (by height on the
/// safe area) on 1560x720, the instance declaring a device model. Until Workflow #522 S5 the Lab
/// read no insets for it (a frame read back from its picture records no rotation) and refused both
/// requests `safe_area_unavailable`. Workflow #522 S5 (renamed, its retirement in
/// `ci/retired-gates.toml`): the frame the Runtime captures for the request takes the insets the
/// model's declaration gives its display and rotation, as a run's frame does, and so the refusal a
/// run's frame gets when no file declares the model: the observation is refused and the element
/// operation fails at its before projection, each with `display_map_unresolved`
/// (`safe_area_model_undeclared`) at `display_map_build` with the frame's size, the setting the
/// model was read from and the directory, as Workflow #392 DA-4b-D's test 3 has a run end; nothing
/// is sent. An emulator that declares none takes 0 in the Lab as in a run (test 11).
#[test]
fn s5_a_model_no_file_declares_ends_a_lab_request_as_it_ends_a_run() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host_declaring(
        &temp,
        (1560, 720),
        None,
        (Some(by_height_on_the_safe_area()), Some("neutral-model-a")),
        Some((760, 300, ICON)),
    );
    let path = package_file(
        &temp,
        "safe-area",
        &package(WIDE_REGION, 0.9, centre_on_icon()),
    );
    let client = lab::lab_client(&temp);
    let Err(refused) = observe(&client, &path) else {
        panic!("the observation is refused");
    };
    let pressed = press(&client, &path, element("to_badge"));
    drop(client);
    host.close().expect("close host");
    let undeclared = |outcome: &actingcommand_contract::outcome::Outcome| {
        let text = |key: &str| outcome.value(key).and_then(Value::as_str);
        let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
        outcome.code().as_str() == "display_map_unresolved"
            && text("display_problem") == Some("safe_area_model_undeclared")
            && text("stage") == Some("display_map_build")
            && number("frame_width") == Some(1560)
            && number("frame_height") == Some(720)
            && text("config_key").is_some_and(|key| key.ends_with(".display_safe_area.model"))
            && text("path").is_some_and(|path| path.ends_with("display-safe-area"))
    };
    assert!(
        refused.receipt_outcome().is_some_and(undeclared),
        "the observation: {refused:?}"
    );
    let failure = pressed
        .operation()
        .record
        .failure
        .as_ref()
        .expect("the operation fails");
    assert_eq!(failure.stage, LabOperationStage::BeforeProjection);
    assert!(
        undeclared(pressed.receipt().outcome()),
        "the operation: {:?}",
        pressed.receipt()
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}

/// One run of `package` (written as `<name>.zip`) on the Lab host's instance; its receipt.
fn run_on_lab_host(
    host: &RuntimeHost,
    temp: &TempDir,
    name: &str,
    package: &[u8],
) -> RuntimeReceipt {
    let path = package_file(temp, name, package);
    let task_request = ContainedTaskRequest::new(path.display().to_string()).expect("task request");
    let mut client = TestClient::connect(host);
    client
        .stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("receipt timeout");
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            task_request,
        ),
    );
    client.send(&request)
}

/// Work order test 9: settling a Lab request's rule records nothing. On 1560x720 the game root
/// scales by height; after the Runtime read it at its start its registry gains a package. An
/// `observe --capture` (on the scale frame of the game's translation) and an element operation of
/// the instance add no `standard_pack_registered` record (no `standard_pack_read` record at all);
/// the next run's preparation of the same instance records the change, with the package it gained.
#[test]
fn da2b_c1_a_lab_request_records_no_standard_pack_registered() {
    let temp = TempDir::new().expect("tempdir");
    let root = da2b_b::game_root(&temp, "height");
    let (host, _) = lab_host(
        &temp,
        (1560, 720),
        Some(root.clone()),
        None,
        Some((760, 300, ICON)),
    );
    let at_start = super::gate_373_nav6::standard_pack_reads(&host).len();
    fs::write(
        root.join(GAME).join("bundle.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [
                {"package_id": "neutral.test.listed", "server": "test", "entry_task_id": "task",
                 "path": "packs/neutral.test.listed", "file_count": 3, "byte_count": 64},
                {"package_id": "neutral.test.gained", "server": "test", "entry_task_id": "task",
                 "path": "packs/neutral.test.gained", "file_count": 3, "byte_count": 64}
            ]
        }))
        .expect("bundle JSON"),
    )
    .expect("rewrite bundle.json");
    let bytes = package(WIDE_REGION, 0.9, trusted_tap());
    let path = package_file(&temp, "no-record", &bytes);
    let client = lab::lab_client(&temp);
    let observed = observe(&client, &path).expect("the observation");
    let pressed = press(&client, &path, element("to_badge"));
    drop(client);
    let after_lab = super::gate_373_nav6::standard_pack_reads(&host).len();
    // Whatever the run's end (the device shows `terminal` since the operation's tap), its
    // preparation read the root.
    let _receipt = run_on_lab_host(&host, &temp, "after-lab", &bytes);
    let after_run = super::gate_373_nav6::standard_pack_reads(&host);
    host.close().expect("close host");
    let frame = &observed.observation().projection.frame;
    assert_eq!(
        (frame.width, frame.height),
        (1560, 720),
        "the game's translation"
    );
    let record = &pressed.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    assert_eq!(after_lab, at_start, "no record from the Lab's requests");
    let [.., changed] = after_run.as_slice() else {
        panic!("the run's record: {after_run:?}");
    };
    assert_eq!(after_run.len(), at_start + 1, "the run records the change");
    assert_eq!(changed.code().as_str(), "standard_pack_registered");
    assert_eq!(
        changed.value("added_package_ids"),
        Some(&json!(["neutral.test.gained"]))
    );
}

/// Fix round 1, test 10 (review item 4): the same frame gives the Lab the run's number and the
/// run's place. On 1334x750 under the instance's rule by height on the screen (25/24, scale frame
/// 1281x720), the device shows the textured icon ([`checker`]) 50 pixels a side at (625, 313), the
/// package's 48-pixel icon at the display's scale; the package searches it in a region with room
/// around it ([`TEXTURED_REGION`], in the middle third, placed unmoved), threshold 0.9. The frame
/// resampled to 1281x720 shows the icon close to but not exactly its template, so the score is not
/// full (by the resample's arithmetic about 0.979 near (600, 301); the same frame brought to
/// 1280x720, as the Lab read it before this slice, about 0.990). A run of the package on the same
/// frames records its recognition; the Lab's `observe --capture` answers 1281x720 with the run's
/// score for the icon, in milli as the run's record counts it, and a Lab operation pressing the
/// icon's element sends one tap that lands inside the device box the run's record gives the icon.
#[test]
fn da2b_c1_on_a_resampled_frame_the_lab_reads_the_runs_score_and_presses_in_the_runs_box() {
    let bytes = package_drawing(TEXTURED_REGION, 0.9, centre_on_icon(), checker);
    let run_temp = TempDir::new().expect("tempdir");
    let (runs, run_state) = run_host(
        &run_temp,
        (1334, 750),
        None,
        Some(da2b_b::by_height()),
        None,
    );
    show_textured_icon(&run_state, 1334);
    let run = super::gate_392_da3::run(&runs, &run_temp, "textured", &bytes);
    let run_events = runs
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let (run_score, (left, top, width, height)) = run_icon(&run_events);
    assert!(
        run_score < 1000,
        "the resampled icon does not score full: {run_score}"
    );

    let temp = TempDir::new().expect("tempdir");
    let (host, state) = lab_host(&temp, (1334, 750), None, Some(da2b_b::by_height()), None);
    show_textured_icon(&state, 1334);
    let path = package_file(&temp, "textured", &bytes);
    let client = lab::lab_client(&temp);
    let observed = observe(&client, &path).expect("the observation");
    let verified = press(&client, &path, element("to_icon"));
    drop(client);
    host.close().expect("close host");
    let projection = &observed.observation().projection;
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        (1281, 720),
        "the scale frame"
    );
    assert_eq!(
        icon_score_milli(projection),
        run_score,
        "the run's score on the same frame"
    );
    let record = &verified.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    let sent = state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();
    let [InputAction::Tap { x, y }] = sent.as_slice() else {
        panic!("one tap, got {sent:?}");
    };
    let (x, y) = (i64::from(*x), i64::from(*y));
    let (left, top) = (i64::from(left), i64::from(top));
    assert!(
        (left..left + i64::from(width)).contains(&x) && (top..top + i64::from(height)).contains(&y),
        "({x}, {y}) inside the run's device box ({left}, {top}, {width}, {height})"
    );
}

/// Fix round 1, test 11 (review item 2): on a frame of the base's size an instance's rule by
/// height on the safe area takes, on an emulator that declares no device model, the insets a run's
/// frames take there, 0: the map is the identity and the Lab's `observe --capture` succeeds with
/// the projection an instance without a rule gets, the icon drawn at (620, 300) found there.
#[test]
fn da2b_c1_a_rule_on_the_safe_area_reads_an_emulators_frame_of_the_base_size_as_before() {
    let bytes = package(WIDE_REGION, 0.9, centre_on_icon());
    let mut projections = Vec::new();
    for rule in [Some(by_height_on_the_safe_area()), None] {
        let temp = TempDir::new().expect("tempdir");
        let (host, _) = lab_host(&temp, BASE, None, rule, Some((620, 300, ICON)));
        let path = package_file(&temp, "safe-area-base", &bytes);
        let client = lab::lab_client(&temp);
        let observed = observe(&client, &path).expect("the observation");
        drop(client);
        host.close().expect("close host");
        projections.push(observed.observation().projection.clone());
    }
    let [with_rule, without_rule] = projections.as_slice() else {
        panic!("two projections");
    };
    assert_eq!(
        (with_rule.frame.width, with_rule.frame.height),
        BASE,
        "the base"
    );
    assert_eq!(with_rule.page, "neutral/home");
    assert_eq!(
        element_input(with_rule, "to_icon"),
        tap((620, 300, 48, 48), (644, 324)),
        "the icon where it is drawn"
    );
    assert_eq!(with_rule, without_rule, "the projection without a rule");
}

/// Fix round 1, test 12 (review item 3): the Lab reads only the game root's display declaration.
/// The game root holds a `bundle.json` and a broken `navigation.json` (without `pages.json`) and no
/// `display-layout.json`, and the instance declares no rule: the Lab's `observe --capture` on
/// 1334x750 succeeds as without a root (the projection of the base, the page `home`), while a run of
/// the same package on the same instance is refused in its preparation, `standard_pack_root_invalid`.
#[test]
fn da2b_c1_a_broken_root_file_other_than_the_declaration_leaves_the_lab_as_it_was() {
    let temp = TempDir::new().expect("tempdir");
    let root = temp.path().join("packs");
    let game = root.join(GAME);
    fs::create_dir_all(&game).expect("game root");
    fs::write(
        game.join("bundle.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [
                {"package_id": "neutral.test.listed", "server": "test", "entry_task_id": "task",
                 "path": "packs/neutral.test.listed", "file_count": 3, "byte_count": 64}
            ]
        }))
        .expect("bundle JSON"),
    )
    .expect("write bundle.json");
    fs::write(game.join("navigation.json"), b"{ not navigation").expect("write navigation.json");
    let (host, _) = lab_host(&temp, (1334, 750), Some(root), None, None);
    let bytes = package(WIDE_REGION, 0.9, trusted_tap());
    let path = package_file(&temp, "broken-root", &bytes);
    let client = lab::lab_client(&temp);
    let observed = observe(&client, &path).expect("the observation");
    drop(client);
    let receipt = run_on_lab_host(&host, &temp, "broken-root-run", &bytes);
    host.close().expect("close host");
    let projection = &observed.observation().projection;
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        BASE,
        "the base, as without a rule"
    );
    assert_eq!(projection.page, "neutral/home");
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        "standard_pack_root_invalid",
        "{receipt:?}"
    );
}
