// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-B in the host (the owner's ruling of 2026-12-03: the special resolutions
//! first, no package's declaration changed; `contracts/display-adapter.md` sections 2, 8 and 10;
//! `contracts/runtime-config.md`, "An instance's display layout"): an instance's own display
//! layout rule, and every tap and drag of a run on a translated frame sent under the frame's map.
//!
//! A synthetic `neutral` game, server `test`, with a 1280x720 package of four inputs: from `home`
//! a tap drawn in (100, 300, 40, 40), its centre in the first third; from `second` one in
//! (420, 300, 40, 40), across the first third line, its centre (440) in the middle third; from
//! `third` one in (1180, 300, 40, 40), its centre in the last third; from `fourth` a swipe from
//! (100, 100, 40, 40) to (1180, 580, 40, 40). The device's frames show the page of their input
//! count in their 3x3 top-left block, where the nine-grid puts the page's mark (0, 0, 1, 1) on
//! every frame. Under the instance's rule (by height, on the screen) 1560x720 is a translation of
//! scale 1 whose room across is 280 (the middle moved by 140, the end by 280) and 1334x750 one of
//! scale 25/24 whose scale frame is 1281x720 (room 1: the middle moved by 0, the end by 1). Every
//! expected device point is worked out from the base point the effect intent records by the
//! contract's hand rule (`by_hand`), never by the code under test.

use super::gate_392_da3::{InputRun, run};
use super::*;
use actingcommand_contract::{
    ConfigSettingChange, DisplayArea, DisplayMapKind, DisplayScaleBy, RuntimeConfigManifest,
    TaskGeometryDisplayMap,
};
use actingcommand_ledger_forensics::{
    ForensicEventFilter, ForensicEventsRequest, ForensicOutput, ForensicReport, ForensicRequest,
    MAX_FORENSIC_EVENTS,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
const GAME: &str = "neutral";
const PAGES: [[u8; 3]; 5] = [
    [255, 0, 0],
    [0, 255, 0],
    [255, 0, 255],
    [255, 255, 0],
    [0, 0, 255],
];
/// The device-state sampler's interval and fact lifetime: an hour, so no sample reads the device
/// while a test runs.
const QUIET_MS: u64 = 3_600_000;
/// The base boxes the four inputs are drawn in, in order (the swipe's two).
const LEFT: (i32, i32, i32, i32) = (100, 300, 40, 40);
const MIDDLE: (i32, i32, i32, i32) = (420, 300, 40, 40);
const RIGHT: (i32, i32, i32, i32) = (1180, 300, 40, 40);
const FROM: (i32, i32, i32, i32) = (100, 100, 40, 40);
const TO: (i32, i32, i32, i32) = (1180, 580, 40, 40);
/// Fix round 1: the side of the icon a click follows, four flat quadrants, dark at the top left and
/// the bottom right.
const ICON: usize = 48;
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];

fn icon_pixel(across: usize, down: usize) -> [u8; 3] {
    if (across < ICON / 2) == (down < ICON / 2) {
        DARK
    } else {
        BRIGHT
    }
}

/// The instance's rule as its `instances[]` entry writes it: by height, on the screen.
pub(super) fn by_height() -> Value {
    json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"})
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration manifest actingd assembles over the defaults file for the one instance
/// `instance`, whose entry writes `rule` as its `display_layout` when given.
pub(super) fn manifest(instance: InstanceId, rule: Option<Value>) -> RuntimeConfigManifest {
    manifest_with_model(instance, rule, None)
}

/// Workflow #392 DA-2b-C1 fix round 1: [`manifest`] whose entry also declares the device model
/// `model` (`display_safe_area.model`) when given.
pub(super) fn manifest_with_model(
    instance: InstanceId,
    rule: Option<Value>,
    model: Option<&str>,
) -> RuntimeConfigManifest {
    manifest_with_section(instance, (rule, model), None)
}

/// [`manifest_with_model`] over a file that also holds `section`, a top-level member and its value.
pub(super) fn manifest_with_section(
    instance: InstanceId,
    (rule, model): (Option<Value>, Option<&str>),
    section: Option<(&str, Value)>,
) -> RuntimeConfigManifest {
    let id = instance_text(instance);
    let mut entry = json!({ "instance_id": id.clone() });
    if let Some(rule) = rule {
        entry["display_layout"] = rule;
    }
    if let Some(model) = model {
        entry["display_safe_area"] = json!({ "model": model });
    }
    let mut file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": [entry],
    });
    if let Some((member, value)) = section {
        file[member] = value;
    }
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[id], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A host whose one instance is an emulator's endpoint with frames and display of
/// `width`x`height` (rotation `r0`), whose entry writes `rule`, reading the standard packs of
/// `root` when given.
fn device_host(
    temp: &TempDir,
    size: (u32, u32),
    root: Option<&Path>,
    rule: Option<Value>,
) -> (RuntimeHost, Arc<FakeState>, InstanceId) {
    device_host_with(temp, size, root, rule, (ALIAS, true, None))
}

/// [`device_host`] whose one instance is `alias`, its frames showing, with `icon`, [`ICON`] at that
/// device pixel too. With `endpoint` the instance is an emulator's endpoint, as [`device_host`]'s
/// is. Fix round 2: without, it is a physical instance with no device endpoint, as the existing
/// scheduled-run fixtures register the scheduler's fixture instance
/// (`admitted_physical_run_fixture`, `ladder_fixture`): a configured policy instance on a device
/// endpoint is withheld from the scheduler until the start's backend self-check passes
/// (`instance_unavailable`, `self_check`), and a frame's size and map do not depend on the
/// endpoint.
pub(super) fn device_host_with(
    temp: &TempDir,
    (width, height): (u32, u32),
    root: Option<&Path>,
    rule: Option<Value>,
    (alias, endpoint, icon): (&str, bool, Option<(usize, usize)>),
) -> (RuntimeHost, Arc<FakeState>, InstanceId) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((width, height));
    let row = width as usize;
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = PAGES[inputs.min(PAGES.len() - 1)];
            let mut pixels = (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, page)))
                .collect::<Vec<_>>();
            if let Some((left, top)) = icon {
                pixels.extend((0..ICON).flat_map(move |down| {
                    (0..ICON).map(move |across| {
                        ((top + down) * row + left + across, icon_pixel(across, down))
                    })
                }));
            }
            pixels
        },
    ));
    let registered = instance_id();
    let resolved = actingcommand_execution_kernel::ResolvedExecutionInstance::new(
        registered,
        "127.0.0.1:16384",
    );
    let resolved = if endpoint {
        resolved.with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
            "127.0.0.1",
            16384,
            false,
        ))
    } else {
        resolved
    };
    let provider = FakeProvider::one(alias, registered, Arc::clone(&state))
        .with_resolved_override(Arc::new(std::sync::Mutex::new(resolved)));
    let host = RuntimeHost::start(
        config(temp)
            .with_standard_packs_root(root.map(Path::to_path_buf))
            .with_config_manifest(manifest(registered, rule)),
        Arc::new(provider),
    )
    .expect("runtime host with a device instance");
    (host, state, registered)
}

/// The 1280x720 route package of the four inputs (see the module header).
fn package() -> Vec<u8> {
    package_first(LEFT)
}

/// [`package`] whose first tap, from `home`, is drawn in `first` (fix round 1: a one-pixel box).
fn package_first(first: (i32, i32, i32, i32)) -> Vec<u8> {
    let space = json!({"width": 1280, "height": 720});
    let control = json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": "neutral.test.task",
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
        "max_steps": 5
    });
    let rect = |(x, y, width, height): (i32, i32, i32, i32)| json!({"x": x, "y": y, "width": width, "height": height});
    let press = |id: &str, from: &str, to: &str, at: (i32, i32, i32, i32)| {
        let mut click = rect(at);
        click["kind"] = json!("rect");
        json!({"id": id, "from": from, "to": to, "click": click,
               "unguarded_trusted_coordinate": true, "retryable": false})
    };
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [
            press("left", "home", "second", first),
            press("middle", "second", "third", MIDDLE),
            press("right", "third", "fourth", RIGHT),
            {"id": "swipe", "from": "fourth", "to": "terminal",
             "click": {"kind": "drag", "from_rect": rect(FROM), "to_rect": rect(TO),
                       "duration_ms": 300},
             "unguarded_trusted_coordinate": true, "retryable": false}
        ]
    });
    let names = ["home", "second", "third", "fourth", "terminal"];
    let recognition = json!({
        "schema_version": "0.3",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": names.iter().zip(PAGES).map(|(name, colour)| json!({
            "type": "color", "id": format!("page/{name}"),
            "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": colour
        })).collect::<Vec<_>>()
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": names.iter().map(|name| json!({
            "id": format!("neutral/{name}"), "required": [format!("page/{name}")],
            "optional": [], "forbidden": []
        })).collect::<Vec<_>>()
    });
    let manifest = json!({"schema_version": "0.3", "entry_task_id": "task"});
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in [
        ("control.json", control),
        ("resources/manifest.json", manifest),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// The standard-pack root `<temporary>/packs/` with the game root `neutral/`: a `bundle.json`
/// listing one package no run here uses, and `display-layout.json` scaling by `scale_by` on the
/// screen.
pub(super) fn game_root(temp: &TempDir, scale_by: &str) -> PathBuf {
    super::gate_392_da2a::pack_root(
        temp,
        &json!({
            "schema_version": "actingcommand.display-layout.v1",
            "game": GAME,
            "scale": {"by": scale_by, "area": "screen"},
            "anchor_area": "screen",
            "correction": {"radius_px": 16}
        }),
    )
}

/// A frame's map by the contract's hand rule: the scale factor `num / den` on both axes and the
/// room across of its scale space (by height on the screen: no room down).
#[derive(Clone, Copy)]
struct Hand {
    num: i64,
    den: i64,
    room: i64,
}

const WIDE: Hand = Hand {
    num: 1,
    den: 1,
    room: 280,
};
const NEAR: Hand = Hand {
    num: 25,
    den: 24,
    room: 1,
};

impl Hand {
    /// `v · s` to the nearest, halves up.
    fn nearest(self, value: i64) -> i64 {
        (2 * value * self.num + self.den).div_euclid(2 * self.den)
    }

    /// `v · s` rounded up and down.
    fn ceil(self, value: i64) -> i64 {
        -(-value * self.num).div_euclid(self.den)
    }

    fn floor(self, value: i64) -> i64 {
        (value * self.num).div_euclid(self.den)
    }

    /// The device pixel of the base point `(x, y)` drawn in the base box `(bx, by, w, h)`: the box
    /// and the point move across by the share of the room of the box centre's third (nothing, half
    /// rounded down, all), each to the nearest device pixel, a pixel outside the box's inward
    /// device box going to its nearest pixel (section 10, "Points").
    fn device(self, (x, y): (i32, i32), (bx, by, w, h): (i32, i32, i32, i32)) -> (i32, i32) {
        let twice_centre = 3 * (2 * i64::from(bx) + i64::from(w));
        let shift = if twice_centre < 2 * 1280 {
            0
        } else if twice_centre > 4 * 1280 {
            self.room
        } else {
            self.room / 2
        };
        let axis = |value: i64, start: i64, length: i64| {
            let left = self.ceil(start);
            let right = self.floor(start + length);
            self.nearest(value).clamp(left, right - 1)
        };
        let narrow = |value: i64| i32::try_from(value).expect("a device pixel");
        (
            narrow(axis(
                i64::from(x) + shift,
                i64::from(bx) + shift,
                i64::from(w),
            )),
            narrow(axis(i64::from(y), i64::from(by), i64::from(h))),
        )
    }

    /// The device input of the base input `action` drawn in `boxes` (one per point).
    fn input(self, action: &InputAction, boxes: &[(i32, i32, i32, i32)]) -> InputAction {
        match (action, boxes) {
            (InputAction::Tap { x, y }, [drawn]) => {
                let (x, y) = self.device((*x, *y), *drawn);
                InputAction::Tap { x, y }
            }
            (
                InputAction::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms,
                },
                [from, to],
            ) => {
                let (x1, y1) = self.device((*x1, *y1), *from);
                let (x2, y2) = self.device((*x2, *y2), *to);
                InputAction::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms: *duration_ms,
                }
            }
            other => panic!("a tap or a swipe drawn in its boxes: {other:?}"),
        }
    }
}

fn assert_completed(run: &InputRun, case: &str) {
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{case}: {:?}",
        run.receipt
    );
}

/// A base input an effect intent records, with its base boxes (fix round 1: named for clippy's
/// `type_complexity`).
type Drawn = (InputAction, Vec<(i32, i32, i32, i32)>);

/// The base inputs the run's effect intents record, with their base boxes.
fn drawn(run: &InputRun) -> Vec<Drawn> {
    run.effects
        .iter()
        .map(|effect| {
            (
                effect.action.clone(),
                effect.boxes.clone().unwrap_or_default(),
            )
        })
        .collect()
}

/// The display map a record of the instance's rule by height on the screen names for a scale of
/// `num / den` whose scale space is `width` x 720.
pub(super) fn by_height_record(num: u32, den: u32, width: u32) -> TaskGeometryDisplayMap {
    TaskGeometryDisplayMap {
        kind: DisplayMapKind::Translate,
        scale_num: num,
        scale_den: den,
        scale_width: width,
        scale_height: 720,
        base_width: 1280,
        base_height: 720,
        scale_by: DisplayScaleBy::Height,
        scale_area: Some(DisplayArea::Screen),
        anchor_area: DisplayArea::Screen,
        insets_source: None,
        declared: true,
    }
}

/// The task evidence of `run` as `actingledger task-evidence` reads it from its first record: the
/// state of each input's relation to its step, and whether a `source_mismatch` was reported.
fn task_evidence(temp: &TempDir, run: &InputRun) -> (Vec<&'static str>, bool) {
    let request = ForensicRequest::task_evidence(
        temp.path(),
        ForensicEventsRequest::new(
            ForensicEventFilter::default(),
            run.first_sequence - 1,
            None,
            MAX_FORENSIC_EVENTS,
        )
        .expect("a task evidence page"),
    );
    let ForensicOutput::Machine(ForensicReport::TaskEvidence(report)) =
        actingcommand_ledger_forensics::run(request).expect("the task evidence")
    else {
        panic!("a task evidence report");
    };
    (
        report
            .inputs
            .iter()
            .map(|input| input.source_step.state)
            .collect(),
        report.gaps.contains(&"source_mismatch"),
    )
}

/// The work order's first test: an instance whose entry writes the rule by height on the screen,
/// on a game root without `display-layout.json`, on 1560x720 and 1334x750 frames. Each run
/// recognises its pages on the translated frames and completes on `terminal`; its effect intents
/// keep the base inputs and boxes, and every input the device receives, and its input intent
/// records, is the base input by the hand rule: the three taps with their boxes' centres in the
/// first, the middle and the last third (the middle one's box across the first third line, its
/// point moved with it) and both ends of the swipe. The run's geometry record names the rule and
/// the map (a translation, 1/1 on 1560x720 and 25/24 on 1281x720, by height on the screen,
/// declared), and the task evidence pairs every input with its step, `linked`, no
/// `source_mismatch`.
#[test]
fn da2b_b_an_instances_rule_maps_every_tap_and_drag_of_a_translated_run() {
    for (size, hand, record) in [
        ((1560, 720), WIDE, by_height_record(1, 1, 1560)),
        ((1334, 750), NEAR, by_height_record(25, 24, 1281)),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state, _) = device_host(&temp, size, None, Some(by_height()));
        let run = run(&host, &temp, "translated", &package());
        host.close().expect("close runtime host");
        assert_completed(&run, &format!("{size:?}"));
        let drawn = drawn(&run);
        assert_eq!(
            drawn
                .iter()
                .map(|(_, boxes)| boxes.clone())
                .collect::<Vec<_>>(),
            [vec![LEFT], vec![MIDDLE], vec![RIGHT], vec![FROM, TO]],
            "{size:?}"
        );
        let expected = drawn
            .iter()
            .map(|(action, boxes)| hand.input(action, boxes))
            .collect::<Vec<_>>();
        assert_eq!(run.inputs, expected, "{size:?}: the input intents");
        assert_eq!(
            *state.input_actions.lock().expect("fake input actions"),
            expected,
            "{size:?}: the device"
        );
        assert_eq!(
            run.effects
                .iter()
                .map(|effect| effect
                    .frame_extent
                    .map(|extent| (extent.width(), extent.height())))
                .collect::<Vec<_>>(),
            [Some(size); 4],
            "{size:?}"
        );
        assert_eq!(
            run.geometry
                .first()
                .and_then(|observation| observation.display_map),
            Some(record),
            "{size:?}"
        );
        assert_eq!(
            task_evidence(&temp, &run),
            (vec!["linked"; 4], false),
            "{size:?}"
        );
    }
}

/// Workflow #522 S1: the device pixel of the base point `(x, y)` drawn in the base box
/// `(bx, by, w, h)` under the factor 1735 (347/200) on 2400x1080, by the contract's hand rule: along
/// each axis the box and the point move by the share of the room of the box centre's third
/// (nothing, half rounded down, all; the room 103 across and -98 down), then to the nearest device
/// pixel, a pixel outside the box's inward device box going to its nearest pixel.
fn by_factor_1735((x, y): (i32, i32), (bx, by, w, h): (i32, i32, i32, i32)) -> (i32, i32) {
    let axis = |value: i32, start: i32, length: i32, side: i64, room: i64| {
        let twice_centre = 3 * (2 * i64::from(start) + i64::from(length));
        let shift = if twice_centre < 2 * side {
            0
        } else if twice_centre > 4 * side {
            room
        } else {
            room.div_euclid(2)
        };
        let value = i64::from(value) + shift;
        let start = i64::from(start) + shift;
        let end = start + i64::from(length);
        let nearest = (2 * value * 347 + 200).div_euclid(400);
        let low = -(-start * 347).div_euclid(200);
        let high = (end * 347).div_euclid(200);
        i32::try_from(nearest.clamp(low, high - 1)).expect("a device pixel")
    };
    (axis(x, bx, w, 1280, 103), axis(y, by, h, 720, -98))
}

/// Workflow #522 S1: the device input of the base input `action` drawn in `boxes` (one per point)
/// under the factor 1735 on 2400x1080 ([`by_factor_1735`]).
fn by_factor_1735_input(action: &InputAction, boxes: &[(i32, i32, i32, i32)]) -> InputAction {
    match (action, boxes) {
        (InputAction::Tap { x, y }, [drawn]) => {
            let (x, y) = by_factor_1735((*x, *y), *drawn);
            InputAction::Tap { x, y }
        }
        (
            InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            },
            [from, to],
        ) => {
            let (x1, y1) = by_factor_1735((*x1, *y1), *from);
            let (x2, y2) = by_factor_1735((*x2, *y2), *to);
            InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms: *duration_ms,
            }
        }
        other => panic!("a tap or a swipe drawn in its boxes: {other:?}"),
    }
}

/// Workflow #522 S1 (the coordinator's ruling of 12-14, items 1 to 3, 6 and 9): an instance whose
/// entry writes the rule by the factor 1735 on the screen (`scale.by` `factor`,
/// `scale.factor_milli` 1735, `anchor_area` `screen`), on a game root without
/// `display-layout.json`, on 2400x1080. The frame gate passes the translation of 347/200, its scale
/// frame 1383x622 (a room of 103 across and of -98 down); the run recognises its pages and
/// completes on `terminal`; its effect intents keep the base inputs and boxes, and every input the
/// device receives, and its input intent records, is the base input by the hand rule
/// ([`by_factor_1735`]): the left tap's box in the first third across and the middle down, the
/// middle one's across the first third line, moved with its centre, the right one's in the last
/// third across, and the swipe from the first third both ways to the last third both ways. The
/// run's geometry record names `factor`, 347/200, the scale space 1383x622 and no scale area, and
/// the task evidence, building the map again from that record, pairs every input with its step,
/// `linked`, no `source_mismatch`.
#[test]
fn s1_an_instances_rule_by_a_factor_maps_every_tap_and_drag_of_a_run_on_2400x1080() {
    let temp = TempDir::new().expect("tempdir");
    let rule = json!({"scale": {"by": "factor", "factor_milli": 1735}, "anchor_area": "screen"});
    let (host, state, _) = device_host(&temp, (2400, 1080), None, Some(rule));
    let run = run(&host, &temp, "by-factor", &package());
    host.close().expect("close runtime host");
    assert_completed(&run, "2400x1080");
    let drawn = drawn(&run);
    assert_eq!(
        drawn
            .iter()
            .map(|(_, boxes)| boxes.clone())
            .collect::<Vec<_>>(),
        [vec![LEFT], vec![MIDDLE], vec![RIGHT], vec![FROM, TO]]
    );
    let expected = drawn
        .iter()
        .map(|(action, boxes)| by_factor_1735_input(action, boxes))
        .collect::<Vec<_>>();
    assert_eq!(run.inputs, expected, "the input intents");
    assert_eq!(
        *state.input_actions.lock().expect("fake input actions"),
        expected,
        "the device"
    );
    assert_eq!(
        run.effects
            .iter()
            .map(|effect| effect
                .frame_extent
                .map(|extent| (extent.width(), extent.height())))
            .collect::<Vec<_>>(),
        [Some((2400, 1080)); 4]
    );
    assert_eq!(
        run.geometry
            .first()
            .and_then(|observation| observation.display_map),
        Some(TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 347,
            scale_den: 200,
            scale_width: 1383,
            scale_height: 622,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        })
    );
    assert_eq!(task_evidence(&temp, &run), (vec!["linked"; 4], false));
}

/// A game root's own `display-layout.json` decides over the instance's rule: the game scales by
/// width, the instance by height. On 1560x720 the game's rule makes a translation whose anchor area
/// (1280x591) is lower than the base; the run's geometry record names the game's rule (by width,
/// declared), its factor 39/32 and its scale space 1280x591, not the instance's (by height, 1/1,
/// 1560x720). The instance's rule alone completes the same run (the first test). Until Workflow #522
/// S1 the frame gate refused that frame before any input (`translation_unsupported`); from it the
/// gate passes it (the coordinator's ruling of 12-14, item 3), so this test no longer reads the
/// run's end, only which rule its map was built by.
#[test]
fn da2b_b_a_game_layout_decides_over_the_instances_rule() {
    let temp = TempDir::new().expect("tempdir");
    let root = game_root(&temp, "width");
    let (host, _, _) = device_host(&temp, (1560, 720), Some(&root), Some(by_height()));
    let run = run(&host, &temp, "game-decides", &package());
    host.close().expect("close runtime host");
    let map = run
        .geometry
        .first()
        .and_then(|observation| observation.display_map)
        .expect("the record names the game's map");
    assert_eq!((map.scale_by, map.declared), (DisplayScaleBy::Width, true));
    assert_eq!(
        (
            map.kind,
            map.scale_num,
            map.scale_den,
            map.scale_width,
            map.scale_height
        ),
        (DisplayMapKind::Translate, 39, 32, 1280, 591)
    );
}

/// Without a rule a run is as before, byte for byte, and the same package gives the same inputs on
/// 1280x720 and 2560x1440 with the rule or without: on 1280x720 the device receives the base inputs
/// themselves and the run's records name no map; on 2560x1440 twice them, the record naming the
/// pure scale (`declared` with the rule, not without). Without a rule 1560x720 is refused at its
/// first frame as before, `display_map_unresolved` (`layout_undeclared`), with no input.
#[test]
fn da2b_b_without_a_rule_and_on_the_base_and_a_pure_scale_a_run_is_as_before() {
    let mut sent = Vec::new();
    for size in [(1280, 720), (2560, 1440)] {
        for rule in [None, Some(by_height())] {
            let ruled = rule.is_some();
            let temp = TempDir::new().expect("tempdir");
            let (host, state, _) = device_host(&temp, size, None, rule);
            let run = run(&host, &temp, "as-before", &package());
            host.close().expect("close runtime host");
            assert_completed(&run, &format!("{size:?} {ruled}"));
            let k = i32::try_from(size.0 / 1280).expect("a whole factor");
            let expected = drawn(&run)
                .iter()
                .map(|(action, _)| match action {
                    InputAction::Tap { x, y } => InputAction::Tap { x: x * k, y: y * k },
                    InputAction::Swipe {
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    } => InputAction::Swipe {
                        x1: x1 * k,
                        y1: y1 * k,
                        x2: x2 * k,
                        y2: y2 * k,
                        duration_ms: *duration_ms,
                    },
                    other => panic!("a tap or a swipe: {other:?}"),
                })
                .collect::<Vec<_>>();
            assert_eq!(run.inputs, expected, "{size:?} {ruled}");
            assert_eq!(
                *state.input_actions.lock().expect("fake input actions"),
                expected,
                "{size:?} {ruled}"
            );
            let maps = run
                .geometry
                .iter()
                .map(|observation| {
                    observation
                        .display_map
                        .map(|map| (map.kind, map.scale_num, map.scale_den, map.declared))
                })
                .collect::<Vec<_>>();
            let named = if k == 1 {
                None
            } else {
                Some((DisplayMapKind::Scale, 2_u32, 1_u32, ruled))
            };
            assert_eq!(maps, [named], "{size:?} {ruled}");
            sent.push(run.inputs.len());
        }
    }
    assert_eq!(sent, [4; 4]);

    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = device_host(&temp, (1560, 720), None, None);
    let run = run(&host, &temp, "undeclared", &package());
    host.close().expect("close runtime host");
    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    let outcome = run.receipt.outcome();
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem").and_then(Value::as_str),
        Some("layout_undeclared")
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "no input");
}

/// Sets (`Some`) or clears (`None`) the instance's three keys in one instruction.
fn configure(host: &RuntimeHost, instance: InstanceId, rule: Option<[&str; 3]>) {
    let id = instance_text(instance);
    let changes = ["scale.by", "scale.area", "anchor_area"]
        .iter()
        .enumerate()
        .map(|(at, member)| ConfigSettingChange {
            key: format!("instance.{id}.display_layout.{member}"),
            value: rule.map(|words| json!(words[at])),
        })
        .collect();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::ConfigureSettings {
                    expected_version: None,
                    changes,
                },
            ),
            ConnectionId::new(392).expect("connection"),
        )
        .expect("configure receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// The rule is settable while the Runtime runs and the next run's preparation reads it: an instance
/// without one on 1560x720 is refused `layout_undeclared` with no input; the instruction that sets
/// the three keys (by height, on the screen) makes the next run translate, send its four inputs and
/// complete; clearing it makes the run after refused again.
#[test]
fn da2b_b_the_rule_is_settable_and_the_next_run_reads_it() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, instance) = device_host(&temp, (1560, 720), None, None);
    let before = run(&host, &temp, "before", &package());
    configure(&host, instance, Some(["height", "screen", "screen"]));
    let set = run(&host, &temp, "set", &package());
    let sent = state.input_count.load(Ordering::Acquire);
    configure(&host, instance, None);
    let cleared = run(&host, &temp, "cleared", &package());
    host.close().expect("close runtime host");
    for (refused, case) in [(&before, "before"), (&cleared, "cleared")] {
        assert_eq!(
            refused.receipt.state(),
            RuntimeReceiptState::Failed,
            "{case}"
        );
        assert_eq!(
            refused
                .receipt
                .outcome()
                .value("display_problem")
                .and_then(Value::as_str),
            Some("layout_undeclared"),
            "{case}"
        );
    }
    assert_completed(&set, "set");
    assert_eq!(sent, 4, "the set run's four inputs, and none before");
    assert_eq!(state.input_count.load(Ordering::Acquire), 4, "none after");
    assert_eq!(
        set.geometry
            .first()
            .and_then(|observation| observation.display_map),
        Some(by_height_record(1, 1, 1560))
    );
}

/// Fix round 1, review item 1: a run the scheduler dispatches maps under the instance's rule as a
/// direct run does (every way a run of the instance is prepared settles its declaration in one
/// place). The scheduler's fixture instance (fix round 2: with no device endpoint, so no backend
/// self-check withholds it from the scheduler), whose entry writes the rule by height on the
/// screen, on 1560x720 frames: a dispatched run of the four-input package completes; its effect
/// intents keep the base inputs and boxes, the device receives each by the hand rule (the middle
/// tap moved by 140 with its box, the right one and the swipe's end by 280), and its geometry
/// record names the translation, declared. Before this round the scheduled run took the game's
/// declaration only and was refused `layout_undeclared` here.
#[test]
fn da2b_b_fix1_a_scheduled_run_maps_under_the_instances_rule() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = device_host_with(
        &temp,
        (1560, 720),
        None,
        Some(by_height()),
        (POLICY_INSTANCE_ALIAS, false, None),
    );
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate the policy catalog");
    let (_, intent, reasons) = evaluated_policy_dispatch(&host, PolicyTrigger::FactsChanged);
    record_policy_approval(&host, &intent);
    let path = temp.path().join("scheduled.zip");
    fs::write(&path, package()).expect("write the scheduled package");
    let request = ContainedTaskRequest::new(path.to_string_lossy().into_owned())
        .expect("contained task request");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(
            &intent,
            &reasons,
            &policy_context(&host, &intent),
            &request,
        )
        .expect("the scheduled admission")
    else {
        panic!("a policy run context")
    };
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the scheduled run settles");
    let events = host
        .query_persisted_events_for_test(EventQuery {
            run_id: Some(context.run_id()),
            ..EventQuery::default()
        })
        .expect("the scheduled run's records");
    host.close().expect("close runtime host");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let (effects, inputs, geometry) = super::gate_392_da3::input_records(&events);
    let drawn = effects
        .iter()
        .map(|effect| {
            (
                effect.action.clone(),
                effect.boxes.clone().unwrap_or_default(),
            )
        })
        .collect::<Vec<Drawn>>();
    assert_eq!(
        drawn
            .iter()
            .map(|(_, boxes)| boxes.clone())
            .collect::<Vec<_>>(),
        [vec![LEFT], vec![MIDDLE], vec![RIGHT], vec![FROM, TO]]
    );
    let expected = drawn
        .iter()
        .map(|(action, boxes)| WIDE.input(action, boxes))
        .collect::<Vec<_>>();
    assert_eq!(inputs, expected, "the input intents");
    assert_eq!(
        *state.input_actions.lock().expect("fake input actions"),
        expected,
        "the device"
    );
    assert_eq!(
        geometry
            .first()
            .and_then(|observation| observation.display_map),
        Some(by_height_record(1, 1, 1560))
    );
}

/// Fix round 1, section 1 (the coordinator's ruling of 2026-12-03, replacing DA-NEAREST's
/// `collapsed`; so in production before it): on a 1334x750 device without a rule (667/640 across,
/// 25/24 down) a package whose first step taps the one-pixel box (22, 234, 1, 1) runs. The box has
/// no whole device pixel inward (22.93 .. 23.97 across, 243.75 .. 244.79 down); its device box is
/// the pixel holding its centre, (23, 244) (22.5 · 667/640 = 23.45, 234.5 · 25/24 = 244.27), where
/// the tap (22, 234) rounds too, so the device receives (23, 244). The run sends its four inputs
/// and completes, and the task evidence pairs each with its step, `linked`, no `source_mismatch`.
/// Until this round every run of it ended `display_map_unresolved` (`collapsed`) at
/// `display_input_map` with nothing sent.
#[test]
fn da2b_b_fix1_a_one_pixel_tap_on_1334x750_without_a_rule_is_sent_at_its_centres_pixel() {
    const ONE: (i32, i32, i32, i32) = (22, 234, 1, 1);
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = device_host(&temp, (1334, 750), None, None);
    let run = run(&host, &temp, "one-pixel", &package_first(ONE));
    host.close().expect("close runtime host");
    assert_completed(&run, "1334x750");
    assert_eq!(
        drawn(&run).first(),
        Some(&(InputAction::Tap { x: 22, y: 234 }, vec![ONE]))
    );
    let device = InputAction::Tap { x: 23, y: 244 };
    assert_eq!(run.inputs.first(), Some(&device), "the input intent");
    assert_eq!(run.inputs.len(), 4);
    assert_eq!(
        state
            .input_actions
            .lock()
            .expect("fake input actions")
            .first(),
        Some(&device),
        "the device"
    );
    assert_eq!(task_evidence(&temp, &run), (vec!["linked"; 4], false));
}

/// Fix round 1: a 1280x720 package of one guarded step from `home` (the first page colour) to
/// `terminal` (the second, what the device shows after one input) whose click is `click`, following
/// the template `icon` ([`ICON`]) its guard finds in the base region (`region_x`, 280, 88, 88).
/// Fix round 2: a task of schema `0.9` goes with the phased control schema (`Lab-1y.control.v2`),
/// as the admission requires (`contained_task_phases_invalid` otherwise).
fn follow_package(region_x: u32, click: Value) -> Vec<u8> {
    let space = json!({"width": 1280, "height": 720});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.follow",
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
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
        "operations": [{
            "id": "open", "from": "home", "to": "terminal", "click": click,
            "guard": {"page_id": "home", "target_id": "icon",
                      "expected_rect": {"x": 0, "y": 0, "width": 1280, "height": 720},
                      "verify_template": "icon"}
        }]
    });
    let mark = json!({"x": 0, "y": 0, "width": 1, "height": 1});
    let recognition = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": PAGES[0]},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": PAGES[1]},
            {"type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
             "region": {"x": region_x, "y": 280, "width": 88, "height": 88}, "threshold": 0.9}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let icon = Frame::from_pixels(
        ICON as u32,
        ICON as u32,
        (0..ICON)
            .flat_map(|down| (0..ICON).flat_map(move |across| icon_pixel(across, down)))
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
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&contents).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// The outcomes of the failed terminals of `host`'s ledger.
pub(super) fn failed_terminals(
    host: &RuntimeHost,
) -> Vec<actingcommand_contract::outcome::Outcome> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::TaskFailed),
        ..EventQuery::default()
    })
    .expect("the failed terminals")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
            TaskSemanticFact::TerminalCommitted {
                outcome: Some(outcome),
                ..
            } => Some(outcome.clone()),
            _ => None,
        },
        _ => None,
    })
    .collect()
}

/// Fix round 1, review item 4 (the host's half of review item 2 and section 2): on a 1560x720
/// device under the instance's rule (by height on the screen; s = 1, room 280), a click that follows
/// the icon its guard found leaves where the icon was found:
/// - a `target` click on the icon drawn at (760, 300), in the middle's stretch, is drawn in the base
///   box (620, 300, 48, 48) (moved by 140), the effect intent's sampling region, and the device
///   receives the drawn point moved by 140 with its box, inside (760 .. 808, 300 .. 348);
/// - an `offset` click (200, 0, 20, 20) on the icon drawn at (380, 300), in the start's stretch:
///   the box found plus the offset, (580, 300, 20, 20), goes back to the base box
///   (440, 300, 20, 20), and the device receives the drawn point moved by 140, inside
///   (580 .. 600, 300 .. 320), the found position plus the offset (before this round 140 further).
#[test]
fn da2b_b_fix1_a_click_that_follows_a_found_icon_leaves_where_it_was_found() {
    for (icon_x, region_x, click, base) in [
        (
            760,
            600,
            json!({"kind": "target", "target_id": "icon"}),
            (620, 300, 48, 48),
        ),
        (
            380,
            360,
            json!({"kind": "offset", "target_id": "icon",
                   "offset": {"x": 200, "y": 0, "width": 20, "height": 20}}),
            (440, 300, 20, 20),
        ),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state, _) = device_host_with(
            &temp,
            (1560, 720),
            None,
            Some(by_height()),
            (ALIAS, true, Some((icon_x, 300))),
        );
        let run = run(&host, &temp, "follow", &follow_package(region_x, click));
        host.close().expect("close runtime host");
        assert_completed(&run, &format!("{icon_x}"));
        let drawn = drawn(&run);
        let [(action, boxes)] = drawn.as_slice() else {
            panic!("{icon_x}: one effect intent, {drawn:?}");
        };
        assert_eq!(boxes, &vec![base], "{icon_x}: the base box");
        let expected = WIDE.input(action, boxes);
        assert_eq!(
            run.inputs,
            std::slice::from_ref(&expected),
            "{icon_x}: the input intent"
        );
        assert_eq!(
            *state.input_actions.lock().expect("fake input actions"),
            std::slice::from_ref(&expected),
            "{icon_x}: the device"
        );
        let InputAction::Tap { x, y } = expected else {
            panic!("{icon_x}: a tap, {expected:?}");
        };
        let found = if icon_x == 760 { 760 } else { 580 };
        let side = if icon_x == 760 { 48 } else { 20 };
        assert!(
            (found..found + side).contains(&x) && (300..300 + side).contains(&y),
            "{icon_x}: ({x}, {y}) where it was found"
        );
    }
}

/// Fix round 1, review item 4: a run whose click follows a found box lying wholly in the room
/// between two zones' stretches ends there, and its records say so. On the 1560x720 device under
/// the instance's rule, the icon drawn at (380, 300) and the `offset` click (100, 0, 20, 20): the
/// box (480, 300, 20, 20), every centre of every part of it between 426 2/3 and 566 2/3, has no base
/// box: the run fails `display_map_unresolved` (`between_zones`) at `display_input_map`, its
/// terminal record carries that outcome, no effect intent is recorded and nothing is sent.
#[test]
fn da2b_b_fix1_a_run_ending_between_zones_sends_nothing_and_records_why() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = device_host_with(
        &temp,
        (1560, 720),
        None,
        Some(by_height()),
        (ALIAS, true, Some((380, 300))),
    );
    let click = json!({"kind": "offset", "target_id": "icon",
                       "offset": {"x": 100, "y": 0, "width": 20, "height": 20}});
    let run = run(&host, &temp, "between", &follow_package(360, click));
    let terminals = failed_terminals(&host);
    host.close().expect("close runtime host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    let between = |outcome: &actingcommand_contract::outcome::Outcome| {
        outcome.code().as_str() == "display_map_unresolved"
            && outcome.value("display_problem").and_then(Value::as_str) == Some("between_zones")
            && outcome.value("stage").and_then(Value::as_str) == Some("display_input_map")
    };
    assert!(between(run.receipt.outcome()), "{:?}", run.receipt);
    assert!(
        terminals.iter().any(between),
        "the terminal record: {terminals:?}"
    );
    assert!(
        run.effects.is_empty(),
        "no effect intent: {:?}",
        run.effects
    );
    assert!(run.inputs.is_empty(), "no input intent");
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}

/// Workflow #522 C2b: the instance's rule as its entry writes it by `calibrated`, its anchors on the
/// screen.
fn by_calibration() -> Value {
    json!({"scale": {"by": "calibrated"}, "anchor_area": "screen"})
}

/// Workflow #522 C2b: whether `outcome` is the end of a run of a calibrated instance at a frame of
/// `size` (width, height): `display_map_unresolved` with `calibration_undeclared` at
/// `display_calibration` and the frame's size.
fn calibration_undeclared(
    outcome: &actingcommand_contract::outcome::Outcome,
    (width, height): (u32, u32),
) -> bool {
    let word = |key: &str| outcome.value(key).and_then(Value::as_str);
    let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
    outcome.code().as_str() == "display_map_unresolved"
        && word("display_problem") == Some("calibration_undeclared")
        && word("stage") == Some("display_calibration")
        && number("frame_width") == Some(u64::from(width))
        && number("frame_height") == Some(u64::from(height))
}

/// Workflow #522 C2b: the receipt of one instruction that sets `key` to `value`.
pub(super) fn configure_key(host: &RuntimeHost, key: &str, value: Value) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    host.process_request_for_test(
        &runtime_request(
            &ids,
            RuntimeOperation::ConfigureSettings {
                expected_version: None,
                changes: vec![ConfigSettingChange {
                    key: key.to_owned(),
                    value: Some(value),
                }],
            },
        ),
        ConnectionId::new(522).expect("connection"),
    )
    .expect("configure receipt")
}

/// Workflow #522 C2b (`contracts/runtime-config.md`, "An instance's display layout"; the
/// coordinator's rulings of 12-20 on the first-run calibration, items 4, 5 and 14): an instance
/// whose entry writes the rule by `calibrated` on the screen, on a game root without
/// `display-layout.json`, without any calibration declaration. A run on 1560x720, and one on
/// 1280x720, the package's own base, which a run without a rule maps as the identity, each fail at
/// their first frame: the receipt and the run's terminal record carry `display_map_unresolved` with
/// `calibration_undeclared` at `display_calibration` and the frame's size; the run recorded no effect
/// intent and no geometry record, the ledger holds no input record of any kind, and the device
/// received nothing.
#[test]
fn c2b_a_calibrated_instance_ends_each_run_at_its_first_frame_before_any_input() {
    for size in [(1560, 720), (1280, 720)] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state, _) = device_host(&temp, size, None, Some(by_calibration()));
        let run = run(&host, &temp, "calibrated", &package());
        let terminals = failed_terminals(&host);
        let input_records = host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger's records")
            .iter()
            .filter(|event| matches!(event.payload(), EventPayload::Input(_)))
            .count();
        host.close().expect("close runtime host");
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{size:?}: {:?}",
            run.receipt
        );
        assert!(
            calibration_undeclared(run.receipt.outcome(), size),
            "{size:?}: {:?}",
            run.receipt
        );
        assert!(
            terminals
                .iter()
                .any(|outcome| calibration_undeclared(outcome, size)),
            "{size:?}: the terminal record, {terminals:?}"
        );
        assert!(run.effects.is_empty(), "{size:?}: no effect intent");
        assert!(run.inputs.is_empty(), "{size:?}: no input intent");
        assert!(run.geometry.is_empty(), "{size:?}: no geometry record");
        assert_eq!(input_records, 0, "{size:?}: no input record");
        assert_eq!(
            state.input_count.load(Ordering::Acquire),
            0,
            "{size:?}: nothing sent"
        );
    }
}

/// Workflow #522 C2b, item 9: the calibration's generation is settable while the Runtime runs. On
/// the calibrated instance an instruction that sets
/// `instance.<id>.display_layout.calibration.generation` to 3 completes and one of -1 is denied
/// `config_value_invalid`; the next run on 1560x720 still ends at its first frame with
/// `calibration_undeclared`, nothing sent.
#[test]
fn c2b_the_generation_is_settable_while_the_runtime_runs() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, instance) = device_host(&temp, (1560, 720), None, Some(by_calibration()));
    let key = format!(
        "instance.{}.display_layout.calibration.generation",
        instance_text(instance)
    );
    let set = configure_key(&host, &key, json!(3));
    let refused = configure_key(&host, &key, json!(-1));
    let after = run(&host, &temp, "after", &package());
    host.close().expect("close runtime host");
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(refused.outcome().code().as_str(), "config_value_invalid");
    assert_eq!(
        after.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        after.receipt
    );
    assert!(
        calibration_undeclared(after.receipt.outcome(), (1560, 720)),
        "{:?}",
        after.receipt
    );
    assert!(after.inputs.is_empty(), "no input intent");
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}
