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

/// The instance's rule as its `instances[]` entry writes it: by height, on the screen.
fn by_height() -> Value {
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
fn manifest(instance: InstanceId, rule: Option<Value>) -> RuntimeConfigManifest {
    let id = instance_text(instance);
    let mut entry = json!({ "instance_id": id.clone() });
    if let Some(rule) = rule {
        entry["display_layout"] = rule;
    }
    let file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": [entry],
    });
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
    (width, height): (u32, u32),
    root: Option<&Path>,
    rule: Option<Value>,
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
            (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, page)))
                .collect()
        },
    ));
    let registered = instance_id();
    let resolved = actingcommand_execution_kernel::ResolvedExecutionInstance::new(
        registered,
        "127.0.0.1:16384",
    )
    .with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
        "127.0.0.1",
        16384,
        false,
    ));
    let provider = FakeProvider::one(ALIAS, registered, Arc::clone(&state))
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
            press("left", "home", "second", LEFT),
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
fn game_root(temp: &TempDir, scale_by: &str) -> PathBuf {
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

/// The base inputs the run's effect intents record, with their base boxes.
fn drawn(run: &InputRun) -> Vec<(InputAction, Vec<(i32, i32, i32, i32)>)> {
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
fn by_height_record(num: u32, den: u32, width: u32) -> TaskGeometryDisplayMap {
    TaskGeometryDisplayMap {
        kind: DisplayMapKind::Translate,
        scale_num: num,
        scale_den: den,
        scale_width: width,
        scale_height: 720,
        base_width: 1280,
        base_height: 720,
        scale_by: DisplayScaleBy::Height,
        scale_area: DisplayArea::Screen,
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

/// A game root's own `display-layout.json` decides over the instance's rule: the game scales by
/// width, the instance by height. On 1560x720 the game's rule makes a translation whose anchor area
/// (1280x591) is lower than the base, which the frame gate refuses before any input,
/// `display_map_unresolved` (`translation_unsupported`) at `display_map_build`; the run's geometry
/// record names the game's rule (by width, declared). The instance's rule alone completes the same
/// run (the first test).
#[test]
fn da2b_b_a_game_layout_decides_over_the_instances_rule() {
    let temp = TempDir::new().expect("tempdir");
    let root = game_root(&temp, "width");
    let (host, state, _) = device_host(&temp, (1560, 720), Some(&root), Some(by_height()));
    let run = run(&host, &temp, "game-decides", &package());
    host.close().expect("close runtime host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    let outcome = run.receipt.outcome();
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem").and_then(Value::as_str),
        Some("translation_unsupported")
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "no input");
    let map = run
        .geometry
        .first()
        .and_then(|observation| observation.display_map)
        .expect("the record names the game's map");
    assert_eq!((map.scale_by, map.declared), (DisplayScaleBy::Width, true));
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
