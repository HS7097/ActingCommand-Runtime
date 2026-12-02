// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8; the owner's ruling of
// 2026-12-03): the kernel's frame gate takes a translated frame. Under a declaration that scales by
// height on the screen, a frame wider than the base's ratio is resampled once to its scale frame
// and recognised there, every region of the pack placed by the frame's map: a template's search
// region corner by corner, a colour probe across a third line whole with the zone of its centre.
// The evidence names the device frame's pixels. The input the run would draw on such a frame is
// refused before it is drawn, with the input side's token; the identity and a pure scale read the
// same pack as before.
//
// The scenes are synthetic and neutral. A 1280x720 package declares a page colour at (0, 0, 4, 4),
// two 48x48 icons (four flat quadrants), one in the middle third at (620, 288) searched in
// (600, 268, 88, 88), one in the last third at (1150, 288) searched in (1130, 268, 88, 88), and a
// 20x20 colour probe at (420, 100) across the first third line (426 2/3), its centre (430) in the
// middle third. A scale frame `Wc` wide has the room `R = Wc - 1280`: what the base puts in the
// middle third it shows moved by `R / 2` rounded down, in the last by `R`; every element is drawn
// there, the probe 2 pixels wider on each side than it reads. A device frame shows the scale frame
// by nearest neighbour (its pixel (X, Y) the scale frame's (X · Wc / W, Y · Hc / H), rounded down).
// On 1560x720 (s = 1, Wc = 1560, R = 280) that is the scale frame itself. On 1334x750 (s = 25/24,
// the scale frame 1281x720, R = 1) the icons' rows start on multiples of 24 and their columns where
// the one resample mixes less than half of the column before into the first, so that each match
// lies where it was drawn. Every expected device box is worked out by hand: a scale-frame box times
// `s`, its left and top edges rounded down and its right and bottom edges up.

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::unique_tests::encode_png;
use super::*;
use actingcommand_contract::page_projection::Rect as DeviceRect;
use actingcommand_contract::{DisplayMapKind, TaskTimingBudgetOrigin};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    AssetResolver, PlacedEvaluator, RecognitionPackResult, load_pack_from_json_str,
};
use serde_json::json;
use std::collections::BTreeMap;

const BASE: (u32, u32) = (1280, 720);
const HOME_PAGE: &str = "neutral/home";
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 0, 255];
const PROBE: [u8; 3] = [0, 255, 0];
const RING: [u8; 3] = [255, 255, 0];
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];
const ICON: u32 = 48;
const ICON_Y: u32 = 288;
const CENTRE_X: u32 = 620;
const RIGHT_X: u32 = 1150;
const PROBE_X: u32 = 420;
const PROBE_Y: u32 = 100;
const PROBE_SIDE: u32 = 20;

/// The two translated frames of the brief and their scale frames.
const WIDE: ((u32, u32), (u32, u32)) = ((1560, 720), (1560, 720));
const NEAR: ((u32, u32), (u32, u32)) = ((1334, 750), (1281, 720));

/// The icon: four flat 24x24 quadrants, dark at the top left and the bottom right.
fn icon_pixel(x: u32, y: u32) -> [u8; 3] {
    if (x < ICON / 2) == (y < ICON / 2) {
        DARK
    } else {
        BRIGHT
    }
}

#[derive(Debug)]
struct IconAsset(Vec<u8>);

impl AssetResolver for IconAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == "icon.png" {
            Ok(self.0.clone())
        } else {
            Err(actingcommand_recognition_pack::RecognitionPackError::fatal(
                "no such fixture asset",
            ))
        }
    }
}

/// The pixel `(x, y)` of a scale frame `width` wide showing the page colour `page`: every element
/// where the base's nine-grid puts it on that width. With `decoy` the probe is drawn at its base
/// place and the ring where it belongs; without, the ring stands at the base place (when the two
/// differ).
fn scale_pixel(width: u32, page: [u8; 3], decoy: bool, x: u32, y: u32) -> [u8; 3] {
    let room = width - BASE.0;
    let half = room / 2;
    let within = |left: u32, top: u32, across: u32, down: u32| {
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    };
    if within(0, 0, 8, 8) {
        return page;
    }
    for left in [CENTRE_X + half, RIGHT_X + room] {
        if within(left, ICON_Y, ICON, ICON) {
            return icon_pixel(x - left, y - ICON_Y);
        }
    }
    let (placed, base) = (PROBE_X + half - 2, PROBE_X - 2);
    let (shown, other) = if decoy {
        (base, placed)
    } else {
        (placed, base)
    };
    if within(shown, PROBE_Y - 2, PROBE_SIDE + 4, PROBE_SIDE + 4) {
        return PROBE;
    }
    if within(other, PROBE_Y - 2, PROBE_SIDE + 4, PROBE_SIDE + 4) {
        return RING;
    }
    [0, 0, 0]
}

/// A device frame of `device` showing the scale frame `scale` by nearest neighbour.
fn device_pixels(
    (device, scale): ((u32, u32), (u32, u32)),
    page: [u8; 3],
    decoy: bool,
) -> Vec<[u8; 3]> {
    (0..device.1)
        .flat_map(|y| {
            (0..device.0).map(move |x| {
                let across = u64::from(x) * u64::from(scale.0) / u64::from(device.0);
                let down = u64::from(y) * u64::from(scale.1) / u64::from(device.1);
                scale_pixel(scale.0, page, decoy, across as u32, down as u32)
            })
        })
        .collect()
}

fn scripted(size: ((u32, u32), (u32, u32)), page: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(size.0.0, size.0.1, &device_pixels(size, page, false))
}

fn frame_with(size: ((u32, u32), (u32, u32)), decoy: bool) -> Frame {
    Frame::from_pixels(
        size.0.0,
        size.0.1,
        device_pixels(size, HOME, decoy).concat(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame")
}

/// The recognition pack: the pages' colours, the two icons and the probe; with `consensus`, the
/// home page's colour needs two frames 1 ms apart.
fn pack(consensus: bool) -> actingcommand_recognition_pack::RecognitionPack {
    let mut pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": HOME},
            {"type": "color", "id": "page/terminal",
             "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": TERMINAL},
            {"type": "template", "id": "icon/centre", "template_path": "icon.png",
             "region": {"x": 600, "y": 268, "width": 88, "height": 88}, "threshold": 0.9},
            {"type": "template", "id": "icon/right", "template_path": "icon.png",
             "region": {"x": 1130, "y": 268, "width": 88, "height": 88}, "threshold": 0.9},
            {"type": "color", "id": "probe/cross",
             "region": {"x": PROBE_X, "y": PROBE_Y, "width": PROBE_SIDE, "height": PROBE_SIDE},
             "expected": PROBE}
        ]
    });
    if consensus {
        pack["target_consensus"] = json!({
            "page/home": {"samples": [{"frame": 0}, {"frame": 1}], "k": 2,
                          "sample_interval_ms": 1}
        });
    }
    load_pack_from_json_str(&pack.to_string()).expect("recognition pack")
}

/// A navigable route from `home` to `terminal`: `open`, a tap at (430, 110) guarded by the probe.
fn task(consensus: bool) -> PreparedContainedTask {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let control: TaskControl = serde_json::from_value(json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": "neutral.translated.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 10_000,
        "timeout_ms": 60_000
    }))
    .expect("task control");
    let program: TaskProgram = serde_json::from_value(json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "target_page": "terminal",
        "operations": [
            {"id": "open", "from": "home", "to": "terminal",
             "click": {"kind": "point", "x": 430, "y": 110},
             "guard": {"page_id": "home", "target_id": "probe/cross",
                       "expected_rect": {"x": PROBE_X, "y": PROBE_Y,
                                         "width": PROBE_SIDE, "height": PROBE_SIDE},
                       "color_probe": "probe/cross"}}
        ]
    }))
    .expect("task program");
    program.operations[0]
        .validate(&control, TaskOperationDefaults::default(), "0.9")
        .expect("valid operation");
    let evaluator = RecognitionEvaluator::with_asset_resolver(
        pack(consensus),
        Arc::new(IconAsset(encode_png(ICON, ICON, icon_pixel))),
    )
    .expect("recognition evaluator");
    let detector = PageDetector::new(
        serde_json::from_value(json!({
            "schema_version": "0.3",
            "pages": [
                {"id": HOME_PAGE,
                 "required": ["page/home", "icon/centre", "icon/right", "probe/cross"]},
                {"id": "neutral/terminal", "required": ["page/terminal"]}
            ]
        }))
        .expect("page set"),
    )
    .expect("page detector");
    detector
        .validate(&evaluator)
        .expect("page detector targets");
    PreparedContainedTask {
        control,
        program,
        evaluator,
        detector,
        entry_page: None,
        scheduling_outcome: None,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    }
}

/// The game's declaration: by height, on the screen.
fn declaration() -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 16}
    }))
    .expect("display declaration")
}

/// A reading mark of the home page whose agreement reads two frames 1 ms apart.
fn agreement_mark() -> actingcommand_contract::ResourceReadingDeclaration {
    serde_json::from_value(json!({
        "id": "count", "fact_key": "resource.neutral_count", "page_id": "home",
        "target_id": "page/home", "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 9},
        "minimum_confidence_milli": 900, "valid_for_ms": 60_000,
        "agreement": {"frames": 2, "interval_ms": 1}
    }))
    .expect("reading mark")
}

fn timing_of(runtime: &mut ScriptedRuntime) -> ContainedTaskTimingContext {
    let started = runtime.monotonic_now();
    ContainedTaskTimingContext::new(
        started,
        started + Duration::from_secs(60),
        TaskTimingBudgetOrigin::Task,
    )
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> DeviceRect {
    DeviceRect {
        x,
        y,
        width,
        height,
    }
}

/// The regions a home recognition names, in device pixels.
type Regions = BTreeMap<String, Option<DeviceRect>>;

fn regions(page: DeviceRect, centre: DeviceRect, right: DeviceRect, probe: DeviceRect) -> Regions {
    BTreeMap::from([
        ("page/home".to_owned(), Some(page)),
        ("icon/centre".to_owned(), Some(centre)),
        ("icon/right".to_owned(), Some(right)),
        ("probe/cross".to_owned(), Some(probe)),
    ])
}

/// What one capture entry gave: the pages it matched, the sizes it captured and each
/// recognition's size with its targets' regions.
#[derive(Debug, PartialEq)]
struct Seen {
    matched: Vec<String>,
    captures: Vec<(u32, u32)>,
    recognitions: Vec<((u32, u32), Regions)>,
}

fn seen(matched: Vec<String>, runtime: &ScriptedRuntime) -> Seen {
    let mut captures = Vec::new();
    let mut recognitions = Vec::new();
    for trace in runtime.traces() {
        match trace {
            ContainedTaskTrace::CaptureCompleted { width, height } => {
                captures.push((*width, *height));
            }
            ContainedTaskTrace::RecognitionCompleted {
                width,
                height,
                targets,
                ..
            } => recognitions.push((
                (*width, *height),
                targets
                    .iter()
                    .map(|target| (target.target_id.clone(), target.region))
                    .collect(),
            )),
            _ => {}
        }
    }
    Seen {
        matched,
        captures,
        recognitions,
    }
}

/// The entry page, a sampled page frame, a navigation locate and a reading's agreement frames on
/// device frames of `size`, under the declaration when `declared`, each with its own runtime.
fn at_entries(size: ((u32, u32), (u32, u32)), declared: bool) -> [Seen; 4] {
    let runtime = || {
        let runtime = ScriptedRuntime::new(vec![vec![scripted(size, HOME)]]);
        if declared {
            runtime.with_display_layout(declaration())
        } else {
            runtime
        }
    };
    let task = task(false);
    let mut page = runtime();
    let timing = timing_of(&mut page);
    let matched = match task.recognize_entry_frame(&mut page, HOME_PAGE, timing) {
        Ok(EntryFrame::Matched(page)) => vec![page],
        Ok(EntryFrame::Unmatched(_)) => Vec::new(),
        Err(error) => panic!("the entry page on {size:?}: {error:?}"),
    };
    let page = seen(matched, &page);

    let sampled_task = self::task(true);
    let mut sampled = runtime();
    let timing = timing_of(&mut sampled);
    let matched =
        match sampled_task.capture_frame_scene(&mut sampled, None, None, timing, None, None) {
            Ok(Ok(observation)) => vec![observation.page_label],
            Ok(Err(_)) => Vec::new(),
            Err(error) => panic!("a sampled page frame on {size:?}: {error:?}"),
        };
    let sampled = seen(matched, &sampled);

    let mut locate = runtime();
    let started = locate.monotonic_now();
    let scene = task
        .capture_scene(
            &mut locate,
            started,
            Duration::from_secs(60),
            TaskTimingBudgetOrigin::Task,
        )
        .unwrap_or_else(|error| panic!("a locate's frame on {size:?}: {error:?}"));
    let matched = task
        .matching_pages_on_scene(&scene, &[HOME_PAGE])
        .expect("the locate's pages");
    let locate = seen(matched, &locate);

    let mut agreement = runtime();
    let frames = task
        .capture_agreement_frames(&mut agreement, &[agreement_mark()], PaceClock::UNPACED)
        .unwrap_or_else(|error| panic!("an agreement frame on {size:?}: {error:?}"));
    let matched = frames
        .iter()
        .flat_map(|(_, scene)| {
            task.matching_pages_on_scene(scene, &[HOME_PAGE])
                .expect("the agreement frame's pages")
        })
        .collect();
    let agreement = seen(matched, &agreement);
    [page, sampled, locate, agreement]
}

/// What the four entries give on a device frame of `device` whose home page names `regions`.
fn expected_entries(device: (u32, u32), regions: &Regions) -> [Seen; 4] {
    let home = || vec![HOME_PAGE.to_owned()];
    [
        Seen {
            matched: home(),
            captures: vec![device],
            recognitions: vec![(device, regions.clone())],
        },
        Seen {
            matched: home(),
            captures: vec![device, device],
            recognitions: vec![(device, regions.clone())],
        },
        Seen {
            matched: home(),
            captures: vec![device],
            recognitions: Vec::new(),
        },
        // The agreement's one further frame (DA-2a's entry, `da2a_t12`).
        Seen {
            matched: home(),
            captures: vec![device],
            recognitions: Vec::new(),
        },
    ]
}

fn run_failure(
    result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("expected a task failure, got {other:?}"),
        Ok(outcome) => panic!(
            "expected a task failure, the run ended {:?}",
            outcome.outcome
        ),
    }
}

/// The brief's first test: under the declaration, 1560x720 (280 wider than the base's ratio at
/// its height) and 1334x750 (its scale frame 1281x720, one wider) pass the gate as translations,
/// resampled once to their scale frames, whose scenes carry the map. At the entry page, a sampled
/// page frame (two frames under one map), a navigation locate and a reading's agreement frames the
/// home page is recognised with every region placed: the icons searched where the nine-grid moved
/// them, the probe read where its centre's zone moved it. Each recognition names the device frame's
/// size and each region as the device box that covers it: on 1560x720 the scale frame's own boxes
/// (s = 1), the centre icon at (760, 288) and the right one at (1430, 288), the probe at
/// (560, 100); on 1334x750 the boxes of (620, 288), (1151, 288) and (420, 100) times 25/24.
#[test]
fn da2b_a_translated_frames_show_the_page_at_its_placed_regions_in_device_pixels() {
    for (size, expected) in [
        (
            WIDE,
            regions(
                rect(0, 0, 4, 4),
                rect(760, 288, 48, 48),
                rect(1430, 288, 48, 48),
                rect(560, 100, 20, 20),
            ),
        ),
        (
            NEAR,
            regions(
                rect(0, 0, 5, 5),
                rect(645, 300, 51, 50),
                rect(1198, 300, 51, 50),
                rect(437, 104, 22, 21),
            ),
        ),
    ] {
        let task = task(false);
        let frame = frame_with(size, false);
        let scale = task
            .control
            .resolution
            .validate_frame(&frame, Some(&declaration()))
            .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
        assert_eq!(scale.map().kind(), DisplayMapKind::Translate, "{size:?}");
        let extent = scale.map().scale_frame_extent();
        assert_eq!((extent.width(), extent.height()), size.1);
        let scene = scale.scene().expect("the scale frame's scene");
        assert_eq!((scene.width(), scene.height()), size.1);
        assert!(scene.layout().is_some(), "{size:?} carries its map");
        assert!(matches!(
            task.evaluator.on_scene(&scene),
            Ok(PlacedEvaluator::Placed(_))
        ));
        assert_eq!(
            at_entries(size, true),
            expected_entries(size.0, &expected),
            "{size:?}"
        );
    }
}

/// The probe at (420, 100, 20, 20) crosses the first third line, its centre (430) in the middle
/// third; DA-2b-A reads it whole at (560, 100) on 1560x720, where it was refused
/// `straddles_zones` before. It passes where it is drawn there and fails on a frame that draws it
/// at its base place instead (the ring at (560, 100)); the stability region of the same box is cut
/// there too, its 20x20 pixels the probe's, or the ring's on that frame. On the base's 1280x720 the
/// same region is cut where it is declared.
#[test]
fn da2b_a_a_probe_across_a_third_line_is_read_where_its_centre_puts_it() {
    let task = task(false);
    let declaration_of_stability: StabilityTerminationDeclaration = serde_json::from_value(json!({
        "region": {"x": PROBE_X, "y": PROBE_Y, "width": PROBE_SIDE, "height": PROBE_SIDE},
        "comparison": {"mode": "exact_pixels_v1", "parameters": {}},
        "consecutive_unchanged_threshold": 2,
        "max_steps": 4
    }))
    .expect("stability declaration");
    for (decoy, passed, colour) in [(false, true, PROBE), (true, false, RING)] {
        let frame = frame_with(WIDE, decoy);
        let scale = task
            .control
            .resolution
            .validate_frame(&frame, Some(&declaration()))
            .expect("a translation");
        let scene = scale.scene().expect("the scale frame's scene");
        let probe = task
            .evaluator
            .evaluate_target(&scene, "probe/cross")
            .expect("the probe's evaluation");
        assert_eq!(probe.passed, passed, "decoy {decoy}");
        assert_eq!(
            probe.color.map(|color| color.mean),
            Some(colour),
            "decoy {decoy}"
        );
        let sample = placed_stability_sample(&scale, &declaration_of_stability)
            .expect("the stability sample");
        assert_eq!((sample.width, sample.height), (PROBE_SIDE, PROBE_SIDE));
        assert_eq!(sample.pixels, colour.repeat(400), "decoy {decoy}");
    }
    let base = frame_with((BASE, BASE), false);
    let scale = task
        .control
        .resolution
        .validate_frame(&base, Some(&declaration()))
        .expect("the identity");
    assert_eq!(
        placed_stability_sample(&scale, &declaration_of_stability).expect("the base sample"),
        stability_sample(&base, &declaration_of_stability).expect("the declared sample")
    );
}

/// A run on a translated frame of the home page: its page is recognised and its guard (the probe)
/// passes on the scale frame, and its tap is refused before it is drawn, with the input side's
/// own token: `display_map_unresolved` (`translation_unsupported`) at `display_input_map`, the
/// frame's and the base's sizes. No effect intent is recorded and no input is sent. The identity
/// and the pure scale 2560x1440 send the same tap, as before, and the run arrives.
#[test]
fn da2b_a_a_run_on_a_translated_frame_refuses_its_input_before_it_is_drawn() {
    let task = task(false);
    let mut runtime =
        ScriptedRuntime::new(vec![vec![scripted(WIDE, HOME)]]).with_display_layout(declaration());
    let error = run_failure(task.run(&mut runtime));
    assert_eq!(error.code().as_str(), "display_map_unresolved");
    let values = error.outcome().values().clone();
    for (key, expected) in [
        ("display_problem", json!("translation_unsupported")),
        ("stage", json!("display_input_map")),
        ("frame_width", json!(1560)),
        ("frame_height", json!(720)),
        ("base_width", json!(1280)),
        ("base_height", json!(720)),
    ] {
        assert_eq!(values.get(key), Some(&expected), "{key}");
    }
    assert!(runtime.inputs().is_empty(), "no input");
    assert!(
        !runtime
            .traces()
            .iter()
            .any(|trace| matches!(trace, ContainedTaskTrace::EffectIntent { .. })),
        "no effect intent"
    );
    assert!(runtime.traces().iter().any(|trace| matches!(
        trace,
        ContainedTaskTrace::RecognitionCompleted { page_label: Some(page), .. } if page == HOME_PAGE
    )));

    for size in [(BASE, BASE), ((2560, 1440), BASE)] {
        let mut runtime = ScriptedRuntime::new(vec![
            vec![scripted(size, HOME)],
            vec![scripted(size, TERMINAL)],
        ])
        .with_display_layout(declaration());
        task.run(&mut runtime)
            .unwrap_or_else(|error| panic!("the run on {size:?} arrives: {error:?}"));
        assert_eq!(runtime.inputs().len(), 1, "{size:?}");
        assert!(
            matches!(runtime.inputs()[0], InputAction::Tap { .. }),
            "{size:?}"
        );
    }
}

/// The brief's last test: the same pack on 1280x720 and 2560x1440, with or without the
/// declaration, is read by the package's own evaluator on a scene that carries no map, and every
/// entry gives what it gave before this slice: the declared regions on 1280x720 and the same
/// regions doubled on 2560x1440.
#[test]
fn da2b_a_the_identity_and_a_2560x1440_scale_read_the_pack_as_before() {
    for (size, expected) in [
        (
            (BASE, BASE),
            regions(
                rect(0, 0, 4, 4),
                rect(620, 288, 48, 48),
                rect(1150, 288, 48, 48),
                rect(420, 100, 20, 20),
            ),
        ),
        (
            ((2560, 1440), BASE),
            regions(
                rect(0, 0, 8, 8),
                rect(1240, 576, 96, 96),
                rect(2300, 576, 96, 96),
                rect(840, 200, 40, 40),
            ),
        ),
    ] {
        for declared in [false, true] {
            let task = task(false);
            let frame = frame_with(size, false);
            let layout = declared.then(declaration);
            let scale = task
                .control
                .resolution
                .validate_frame(&frame, layout.as_ref())
                .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
            assert_ne!(scale.map().kind(), DisplayMapKind::Translate);
            let scene = scale.scene().expect("the scale frame's scene");
            assert!(scene.layout().is_none(), "{size:?} declared {declared}");
            assert!(matches!(
                task.evaluator.on_scene(&scene),
                Ok(PlacedEvaluator::Base(evaluator)) if std::ptr::eq(evaluator, &task.evaluator)
            ));
            assert_eq!(
                at_entries(size, declared),
                expected_entries(size.0, &expected),
                "{size:?} declared {declared}"
            );
        }
    }
}
