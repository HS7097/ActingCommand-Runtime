// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8; the owner's ruling of
// 2026-12-03): the kernel's frame gate takes a translated frame. Under a declaration that scales by
// height on the screen, a frame wider than the base's ratio is resampled once to its scale frame
// and recognised there, every region of the pack placed by the frame's map: a template's search
// region corner by corner, a colour probe across a third line whole with the zone of its centre.
// The evidence names the device frame's pixels. The identity and a pure scale read the same pack as
// before. Workflow #392 DA-2b-B (it replaces DA-2b-A's refusal of the input): the run draws its
// input on such a frame in base pixels as on the base, and a click that follows a found icon is
// drawn in the base box the frame's map places there; the host maps both.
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
//
// Fix round 1 (the independent review of `8203a105`): a reading mark's frame goes to its
// recognition thread with its map, so the mark is read at its placed region (a 60x30 number at
// (1100, 500), in the last third, which an OCR provider reads as 42 where the number's colour is
// and as no text elsewhere); a translation whose anchor area is smaller than the base along either
// axis is refused at the gate as before DA-2b-A, with no recognition and no input; a linear step's
// click on a translated frame was refused before it was drawn (DA-2b-B: it is drawn in base
// pixels); a still-frames region is cut where its centre's zone moves it.

use super::observation_window::StillScreen;
use super::readings::ReadingRelay;
use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::unique_tests::encode_png;
use super::*;
use actingcommand_contract::page_projection::Rect as DeviceRect;
use actingcommand_contract::{
    CaptureExtent, CaptureGeometry, CaptureGeometryObservation, CaptureGeometrySource,
    CaptureInsets, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    CaptureWmSizeKind, DisplayMapKind, TaskTimingBudgetOrigin,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    AssetResolver, NnProviderRequest, NnProviderResult, OcrExecutionProviderKind,
    OcrProviderObservation, OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock,
    PlacedEvaluator, RecognitionPackResult, RememberedOcrObservations, VisionProviderError,
    VisionProviderErrorCode, load_pack_from_json_str,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::Mutex;
use zip::{ZipWriter, write::FileOptions};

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
    task_with(
        consensus,
        json!({"id": "open", "from": "home", "to": "terminal",
               "click": {"kind": "point", "x": 430, "y": 110},
               "guard": {"page_id": "home", "target_id": "probe/cross",
                         "expected_rect": {"x": PROBE_X, "y": PROBE_Y,
                                           "width": PROBE_SIDE, "height": PROBE_SIDE},
                         "color_probe": "probe/cross"}}),
    )
}

/// The navigable route from `home` to `terminal` whose one operation is `operation`.
fn task_with(consensus: bool, operation: serde_json::Value) -> PreparedContainedTask {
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
        "operations": [operation]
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
    declaration_by("height", "screen")
}

/// A declaration of the game that scales by `scale_by` on the screen, its anchors on
/// `anchor_area`.
fn declaration_by(scale_by: &str, anchor_area: &str) -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": scale_by, "area": "screen"},
        "anchor_area": anchor_area,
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

/// Workflow #392 DA-2b-B (it replaces DA-2b-A's refusal of the tap): a run on a translated frame of
/// the home page, 1560x720 or 1334x750, recognises its page and passes its guard (the probe) on the
/// scale frame, then draws its tap in base pixels as on the base, (430, 110), records its effect
/// intent and hands the tap to the runtime, whose host maps it; the run arrives. The identity and
/// the pure scale 2560x1440 send the same tap, as before, and the run arrives.
#[test]
fn da2b_b_a_run_on_a_translated_frame_draws_its_tap_in_base_pixels() {
    let task = task(false);
    for size in [WIDE, NEAR] {
        let mut runtime = ScriptedRuntime::new(vec![
            vec![scripted(size, HOME)],
            vec![scripted(size, TERMINAL)],
        ])
        .with_display_layout(declaration());
        task.run(&mut runtime)
            .unwrap_or_else(|error| panic!("the run on {size:?} arrives: {error:?}"));
        assert_eq!(
            runtime.inputs(),
            [InputAction::Tap { x: 430, y: 110 }],
            "{size:?}"
        );
        assert!(
            runtime.traces().iter().any(|trace| matches!(
                trace,
                ContainedTaskTrace::EffectIntent {
                    action: InputAction::Tap { x: 430, y: 110 },
                    ..
                }
            )),
            "{size:?}: the effect intent in base pixels"
        );
    }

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

/// Fix round 1: the reading mark's number, its colour and its 60x30 box at (1100, 500), in the
/// last third.
const NUMBER: [u8; 3] = [0, 128, 255];
const NUMBER_X: u32 = 1100;
const NUMBER_Y: u32 = 500;
const NUMBER_SIZE: (u32, u32) = (60, 30);
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// An OCR provider that reads 42 where the request's frame shows the number's colour at the
/// centre of the request's region and no text elsewhere, at confidence 0.99 and with execution
/// evidence, as a reading asks; it keeps each request's region and frame size.
#[derive(Debug, Default)]
struct NumberOcr {
    requests: Mutex<Vec<(PackRect, u32, u32)>>,
}

impl VisionProvider for NumberOcr {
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
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "readings request execution evidence",
        ))
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let frame = request.frame;
        self.requests.lock().expect("OCR requests").push((
            request.region,
            frame.width,
            frame.height,
        ));
        let index = |value: i32| usize::try_from(value).expect("a pixel of the frame");
        let x = index(request.region.x + request.region.width / 2);
        let y = index(request.region.y + request.region.height / 2);
        let width = usize::try_from(frame.width).expect("the frame's width");
        let start = (y * width + x) * 3;
        let text = if frame.rgb8_pixels[start..start + 3] == NUMBER {
            "42".to_owned()
        } else {
            String::new()
        };
        Ok(OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.clone(),
                blocks: vec![OcrProviderTextBlock {
                    text,
                    rect: request.region,
                    confidence: Some(0.99),
                }],
                confidence: Some(0.99),
                detection: None,
            },
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "number-ocr".to_owned(),
                session_id: "number-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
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

/// The reading's recognition pack: the home page's colour and the number's plain text area.
fn reading_pack() -> actingcommand_recognition_pack::RecognitionPack {
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": HOME},
            {"type": "ocr", "id": "count/number",
             "region": {"x": NUMBER_X, "y": NUMBER_Y,
                        "width": NUMBER_SIZE.0, "height": NUMBER_SIZE.1},
             "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
             "expected": ["42"], "case_sensitive": false, "minimum_confidence": 0.9,
             "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}
        ]
    });
    load_pack_from_json_str(&pack.to_string()).expect("recognition pack")
}

/// The task of this file read by the reading pack, `provider` its OCR.
fn reading_task(provider: Arc<NumberOcr>) -> PreparedContainedTask {
    PreparedContainedTask {
        evaluator: RecognitionEvaluator::with_vision_provider(
            reading_pack(),
            Arc::new(IconAsset(Vec::new())),
            provider,
        )
        .expect("recognition evaluator"),
        ..task(false)
    }
}

/// The reading mark of the home page: the number, an integer of 0 to 99.
fn number_mark() -> actingcommand_contract::ResourceReadingDeclaration {
    serde_json::from_value(json!({
        "id": "number", "fact_key": "resource.neutral_number", "page_id": "home",
        "target_id": "count/number", "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 99},
        "minimum_confidence_milli": 900, "valid_for_ms": 60_000
    }))
    .expect("reading mark")
}

/// The pixel `(x, y)` of a scale frame `width` wide of the home page that shows the number where
/// the nine-grid puts it on that width: in the last third, moved by the whole room.
fn number_pixel(width: u32, x: u32, y: u32) -> [u8; 3] {
    let left = NUMBER_X + (width - BASE.0);
    if x < 8 && y < 8 {
        HOME
    } else if (left..left + NUMBER_SIZE.0).contains(&x)
        && (NUMBER_Y..NUMBER_Y + NUMBER_SIZE.1).contains(&y)
    {
        NUMBER
    } else {
        [0, 0, 0]
    }
}

/// A device frame of `device` showing the number's scale frame `scale` by nearest neighbour.
fn number_frame((device, scale): ((u32, u32), (u32, u32))) -> Frame {
    let pixels = (0..device.1)
        .flat_map(|y| {
            (0..device.0).flat_map(move |x| {
                let across = u64::from(x) * u64::from(scale.0) / u64::from(device.0);
                let down = u64::from(y) * u64::from(scale.1) / u64::from(device.1);
                number_pixel(scale.0, across as u32, down as u32)
            })
        })
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        device.0,
        device.1,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame")
}

/// Asserts that `error` is `display_map_unresolved` (`translation_unsupported`) at `stage` with
/// the sizes of a `frame` frame and of the base.
fn assert_translation_unsupported(error: &ContainedTaskError, stage: &str, frame: (u32, u32)) {
    assert_eq!(error.code().as_str(), "display_map_unresolved", "{frame:?}");
    let outcome = error.outcome();
    let values = outcome.values();
    for (key, expected) in [
        ("display_problem", json!("translation_unsupported")),
        ("stage", json!(stage)),
        ("frame_width", json!(frame.0)),
        ("frame_height", json!(frame.1)),
        ("base_width", json!(BASE.0)),
        ("base_height", json!(BASE.1)),
    ] {
        assert_eq!(values.get(key), Some(&expected), "{frame:?} {key}");
    }
}

/// Fix round 1, the review's first finding: a reading's frame goes to its recognition thread with
/// its map, so the thread reads the mark at its placed region. Under the declaration the home
/// page's mark is read at (1380, 500, 60, 30) of the 1560x720 scale frame (moved by the room 280)
/// and at (1101, 500, 60, 30) of the 1281x720 scale frame of 1334x750 (moved by 1), as at its
/// declared (1100, 500, 60, 30) on 1280x720: 42 each time, and no miss. (A thread that rebuilt the
/// scene from its pixels without its map read it with the package's own regions and was refused,
/// `provider_failed`.)
#[test]
fn da2b_a_a_reading_mark_on_a_translated_frame_reads_its_placed_region() {
    let marks = [number_mark()];
    for (size, (x, y)) in [
        (WIDE, (1380, 500)),
        (NEAR, (1101, 500)),
        ((BASE, BASE), (1100, 500)),
    ] {
        let provider = Arc::new(NumberOcr::default());
        let task = reading_task(Arc::clone(&provider));
        let frame = number_frame(size);
        let scale = task
            .control
            .resolution
            .validate_frame(&frame, Some(&declaration()))
            .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
        let scene = scale.scene().expect("the scale frame's scene");
        let mut collector = PostAdmissionOcrCollector {
            reading_relay: Some(ReadingRelay::new(&marks, &[], None)),
            ..PostAdmissionOcrCollector::default()
        };
        let mut runtime = ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(1, 1, &[[0, 0, 0]])]]);
        task.hand_off_reading_frame(
            &mut runtime,
            &mut collector,
            HOME_PAGE,
            &scene,
            SystemTime::UNIX_EPOCH,
            RememberedOcrObservations::default(),
            PaceClock::UNPACED,
        )
        .unwrap_or_else(|error| panic!("the hand-off on {size:?}: {error:?}"));
        let relay = collector
            .reading_relay
            .take()
            .expect("the run's reading relay");
        task.join_resource_readings(&mut runtime, relay, PaceClock::UNPACED)
            .unwrap_or_else(|error| panic!("the join on {size:?}: {error:?}"));
        let joined = runtime
            .traces()
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::ResourceReadings {
                    readings,
                    unresolved,
                    ..
                } => Some((
                    readings
                        .iter()
                        .map(|reading| (reading.fact_key.clone(), reading.value))
                        .collect::<Vec<_>>(),
                    unresolved
                        .iter()
                        .map(|miss| miss.problem)
                        .collect::<Vec<_>>(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            joined,
            vec![(vec![("resource.neutral_number".to_owned(), 42)], Vec::new())],
            "{size:?}"
        );
        assert_eq!(
            *provider.requests.lock().expect("OCR requests"),
            vec![(
                PackRect {
                    x,
                    y,
                    width: 60,
                    height: 30
                },
                size.1.0,
                size.1.1
            )],
            "{size:?}"
        );
    }
}

/// A frame of `width` x `height` all of the home page's colour.
fn home_frame(width: u32, height: u32) -> Frame {
    Frame::from_pixels(
        width,
        height,
        HOME.repeat((width * height) as usize),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame")
}

/// The geometry a producer records with a `width` x `height` frame of its own display at rotation
/// 0 whose top `top` rows lie outside its declared safe area (a neutral fake serial).
fn inset_geometry(width: u32, height: u32, top: u32) -> CaptureGeometryObservation {
    let display = CaptureExtent::new(width, height).expect("display extent");
    CaptureGeometryObservation::Observed(CaptureGeometry {
        backend: CaptureBackendName::Scrcpy,
        source: CaptureGeometrySource::AdbDefaultDisplay {
            serial: "TESTSERIAL0001".to_owned(),
            wm_extent: display,
            wm_size_kind: CaptureWmSizeKind::Physical,
        },
        logical_display_extent: display,
        rotation: CaptureRotationObservation::Observed {
            rotation: CaptureRotation::R0,
            source: CaptureRotationSource::DumpsysDisplayOrientation,
        },
        sampled_at: SystemTime::UNIX_EPOCH,
        frame_transform: None,
        safe_insets: Some(CaptureInsets {
            left: 0,
            top,
            right: 0,
            bottom: 0,
        }),
    })
}

/// Fix round 1, the review's second finding: a translation whose anchor area is smaller than the
/// base along either axis has a negative room there, where a box can collapse, so the gate refuses
/// it as before DA-2b-A: `display_map_unresolved` (`translation_unsupported`) at
/// `display_map_build` with the frame's and the base's sizes. Under the declaration by height a 4:3
/// frame (1440x1080, its scale frame 960x720) and a 16:10 one (1920x1200, 1152x720); under one by
/// width a frame wider than the base's ratio (2520x1080, 1280x549); and a 1280x720 frame whose top
/// 40 rows lie outside the safe area under a declaration by width with the anchors on the safe area
/// (the anchor area 1280x680, the scale frame the base's size). A run on the 4:3 and the 16:10
/// frames ends there: no recognition, no effect intent and no input.
#[test]
fn da2b_a_a_translation_whose_anchor_area_is_smaller_than_the_base_is_refused_at_the_gate() {
    let task = task(false);
    let mut inset = home_frame(1280, 720);
    inset.geometry = inset_geometry(1280, 720, 40);
    for (frame, layout) in [
        (home_frame(1440, 1080), declaration()),
        (home_frame(1920, 1200), declaration()),
        (home_frame(2520, 1080), declaration_by("width", "screen")),
        (inset, declaration_by("width", "safe_area")),
    ] {
        let size = (frame.width, frame.height);
        match task
            .control
            .resolution
            .validate_frame(&frame, Some(&layout))
        {
            Err(error) => assert_translation_unsupported(&error, "display_map_build", size),
            Ok(scale) => panic!("{size:?} is refused, not mapped as {:?}", scale.map()),
        }
    }
    for size in [(1440, 1080), (1920, 1200)] {
        let mut runtime = ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(
            size.0,
            size.1,
            &vec![HOME; (size.0 * size.1) as usize],
        )]])
        .with_display_layout(declaration());
        let error = run_failure(task.run(&mut runtime));
        assert_translation_unsupported(&error, "display_map_build", size);
        assert!(runtime.inputs().is_empty(), "{size:?}: no input");
        assert!(
            !runtime.traces().iter().any(|trace| matches!(
                trace,
                ContainedTaskTrace::RecognitionCompleted { .. }
                    | ContainedTaskTrace::EffectIntent { .. }
            )),
            "{size:?}: no recognition and no effect intent"
        );
    }
}

/// A package of one `linear_steps` task of the 1280x720 base: `open`, a trusted tap at (430, 110)
/// from home to terminal, expected within a second; its pages told by the colour of (0, 0, 4, 4).
fn linear_package() -> Vec<u8> {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": expected})
    };
    let page = |id: &str| {
        json!({"id": format!("neutral/{id}"), "required": [format!("page/{id}")],
               "optional": [], "forbidden": []})
    };
    let entries = [
        (
            "control.json",
            json!({
                "schema_version": "Lab-1y.control.v2",
                "package_id": "neutral.translated.linear",
                "execution_mode": "linear_steps",
                "game": "neutral",
                "server": "test",
                "resolution": space,
                "entry_task_id": "task",
                "capture_interval_ms": 50,
                "step_timeout_ms": 5_000,
                "timeout_ms": 60_000,
                "max_steps": 1
            }),
        ),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        (
            "resources/operations/task/task.json",
            json!({
                "schema_version": "0.9",
                "task_id": "task",
                "game": "neutral",
                "server_scope": ["test"],
                "coordinate_space": space,
                "entry_page": "home",
                "target_page": "terminal",
                "max_steps": 1,
                "operations": [{
                    "id": "open", "from": "home", "to": "terminal",
                    "click": {"kind": "point", "x": 430, "y": 110},
                    "unguarded_trusted_coordinate": true,
                    "expect_after": {"page_id": "terminal", "timeout_ms": 1_000}
                }]
            }),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": space,
                "defaults": {"color_max_distance": 0.0},
                "targets": [colour("page/home", HOME), colour("page/terminal", TERMINAL)]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version": "0.3", "pages": [page("home"), page("terminal")]}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("JSON bytes"))
            .expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// Workflow #392 DA-2b-B (it replaces the review's refusal on a step plan): a `linear_steps` run on
/// the 1560x720 and the 1334x750 frames recognises its home page, draws its step `open`'s tap in
/// base pixels, (430, 110), and arrives, as on 1280x720 and 2560x1440.
#[test]
fn da2b_b_a_linear_step_on_a_translated_frame_taps_in_base_pixels() {
    let task = PreparedContainedTask::load("neutral.instance", &linear_package())
        .unwrap_or_else(|error| panic!("the linear package is admitted: {error}"));
    for size in [WIDE, NEAR, (BASE, BASE), ((2560, 1440), BASE)] {
        let mut runtime = ScriptedRuntime::new(vec![
            vec![scripted(size, HOME)],
            vec![scripted(size, TERMINAL)],
        ])
        .with_display_layout(declaration());
        task.run(&mut runtime)
            .unwrap_or_else(|error| panic!("the linear run on {size:?} arrives: {error:?}"));
        assert_eq!(
            runtime.inputs(),
            [InputAction::Tap { x: 430, y: 110 }],
            "{size:?}"
        );
    }
}

/// Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 10, "Found boxes"): a click that
/// follows an icon the guard found on a translated frame is drawn in the base box the map places
/// there. The right icon is found at (1430, 288) of the 1560x720 scale frame and at (1151, 288) of
/// the 1281x720 one of 1334x750, the base box (1150, 288, 48, 48) both times: a `target_center`
/// click taps (1174, 312), its centre, as on 1280x720 and 2560x1440. The centre icon, found at
/// (760, 288) of the 1560x720 scale frame, gives a `target` click the base box (620, 288, 48, 48):
/// without an action seed the tap is that box's centre, (644, 312), and the effect intent records
/// it (fix round 1: no seed, no sampling evidence; this test expected one before).
#[test]
fn da2b_b_a_click_that_follows_a_found_icon_is_drawn_in_its_base_box() {
    let follow = |kind: &str, icon: &str| {
        task_with(
            false,
            json!({"id": "open", "from": "home", "to": "terminal",
                   "click": {"kind": kind, "target_id": icon},
                   "guard": {"page_id": "home", "target_id": icon,
                             "expected_rect": {"x": 0, "y": 0, "width": BASE.0, "height": BASE.1},
                             "verify_template": icon}}),
        )
    };
    let run = |task: &PreparedContainedTask, size: ((u32, u32), (u32, u32))| {
        let mut runtime = ScriptedRuntime::new(vec![
            vec![scripted(size, HOME)],
            vec![scripted(size, TERMINAL)],
        ])
        .with_display_layout(declaration());
        task.run(&mut runtime)
            .unwrap_or_else(|error| panic!("the run on {size:?} arrives: {error:?}"));
        runtime
    };
    let centre_of_right = follow("target_center", "icon/right");
    for size in [WIDE, NEAR, (BASE, BASE), ((2560, 1440), BASE)] {
        assert_eq!(
            run(&centre_of_right, size).inputs(),
            [InputAction::Tap { x: 1174, y: 312 }],
            "{size:?}"
        );
    }
    // Fix round 1 (CI's first round on the slice): the scripted runtime gives no action seed, so
    // the kernel draws the box's centre with no sampling evidence (`drawn_press`); the base box is
    // what that centre is of, (644, 312), where the found box's own centre was (784, 312). The
    // seeded draw and its sampling region are `da2b_b_fix1_*`'s.
    let in_the_centre = follow("target", "icon/centre");
    let runtime = run(&in_the_centre, WIDE);
    assert_eq!(runtime.inputs(), [InputAction::Tap { x: 644, y: 312 }]);
    let intents = runtime
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                action, sampling, ..
            } => Some((action.clone(), sampling.is_some())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(intents, [(InputAction::Tap { x: 644, y: 312 }, false)]);
}

/// The review's added check on a still sample: a `still_frames` recheck's region is a positional
/// box, its digest cut where its centre's zone moves it. The probe's box (420, 100, 20, 20), across
/// the first third line with its centre in the middle third, is cut at (560, 100, 20, 20) of the
/// 1560x720 scale frame, where the probe is drawn, and not at its base place, where the ring is; on
/// 1280x720 at its base place.
#[test]
fn da2b_a_a_still_frames_region_is_cut_where_its_centre_puts_it() {
    let task = task(false);
    let region = |x: i32| actingcommand_recognition::Rect {
        x,
        y: 100,
        width: 20,
        height: 20,
    };
    let still = StillScreen::region_for_test(region(420));
    let digest_of = |size: ((u32, u32), (u32, u32))| {
        let frame = frame_with(size, false);
        let scale = task
            .control
            .resolution
            .validate_frame(&frame, Some(&declaration()))
            .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
        let scene = scale.scene().expect("the scale frame's scene");
        let cut = |x: i32| {
            frame_change_digest(&scene, Some(region(x))).expect("a region's frame-change digest")
        };
        (
            still.digest(&scene).expect("the still-frames digest"),
            cut(560),
            cut(420),
        )
    };
    let (wide, placed, base) = digest_of(WIDE);
    assert_eq!(wide, placed, "cut at its placed box");
    assert_ne!(wide, base, "not at its base place");
    let (identity, _, base) = digest_of((BASE, BASE));
    assert_eq!(identity, base, "cut at its declared box on the base");
}

// ---- Workflow #392 DA-2b-B fix round 1 (the coordinator's rulings and the independent review's
// items 2 and 4): a found box with no base box of its own size, a click's offset across a third
// line, a candidate's click placed from its anchor's match, and a found box wholly in the room
// between two zones' stretches. Every expected value is worked out by hand from
// `contracts/display-adapter.md` sections 3, 5 and 10.

/// A template evaluation of `id` that passed with its match at `(x, y, width, height)` of the scale
/// frame.
fn found_at(id: &str, (x, y, width, height): (i32, i32, i32, i32)) -> TargetEvaluation {
    TargetEvaluation {
        id: id.to_owned(),
        kind: TargetKind::Template,
        passed: true,
        template: Some(actingcommand_recognition_pack::TemplateEvaluation {
            x,
            y,
            width,
            height,
            raw_score: 1.0,
            score: 1.0,
            threshold: 0.9,
            scale_milli: None,
            luma: None,
            allowance: None,
            smoothed: None,
        }),
        color: None,
        ocr: None,
        nn: None,
        color_digest: None,
        composite: None,
        sample_evaluations: Vec::new(),
        sampling: None,
        message: "matched".to_owned(),
        failure: None,
        value_test: None,
        uniqueness: None,
    }
}

/// The frame gate's map and scene of a home frame of `size` under the declaration.
fn gate_of(size: ((u32, u32), (u32, u32))) -> (actingcommand_display_adapter::DisplayMap, Scene) {
    let task = task(false);
    let frame = frame_with(size, false);
    let scale = task
        .control
        .resolution
        .validate_frame(&frame, Some(&declaration()))
        .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
    (
        *scale.map(),
        scale.scene().expect("the scale frame's scene"),
    )
}

/// A base input as drawn, and the box its sampling evidence names.
type Drawn = (InputAction, Option<(i32, i32, i32, i32)>);

/// The base input `click` draws for `target` on a frame under `map`, with the seed `seed` (none:
/// the box's centre).
fn drawn_on(
    click: serde_json::Value,
    map: &actingcommand_display_adapter::DisplayMap,
    target: &TargetEvaluation,
    seed: Option<u64>,
) -> Result<Drawn, ContainedTaskError> {
    let click: TaskClick = serde_json::from_value(click).expect("a click");
    click
        .draw_input_on::<std::convert::Infallible>(
            &Resolution {
                width: BASE.0,
                height: BASE.1,
            },
            Some(map),
            Some(target),
            PointDraw::uniform(seed),
            &mut no_touch_choice,
        )
        .map_err(uniform_draw_error)
        .map(|(action, sampling)| (action, sampling.map(|sampling| sampled_box(&sampling))))
}

fn sampled_box(sampling: &InputSamplingEvidence) -> (i32, i32, i32, i32) {
    let region = sampling.source_regions()[0];
    (region.x(), region.y(), region.width(), region.height())
}

/// The device input the host sends for the base `action` drawn in `boxes` under `map`, on a frame
/// of `frame`: the run's one exit.
fn sent_under(
    map: &actingcommand_display_adapter::DisplayMap,
    action: &InputAction,
    boxes: &[(i32, i32, i32, i32)],
    frame: (u32, u32),
) -> InputAction {
    let boxes = boxes
        .iter()
        .map(|&(x, y, width, height)| {
            actingcommand_display_adapter::Rect::new(
                i64::from(x),
                i64::from(y),
                i64::from(width),
                i64::from(height),
            )
        })
        .collect::<Vec<_>>();
    map.send_input(
        action,
        &boxes,
        Some(CaptureExtent::new(frame.0, frame.1).expect("a frame")),
    )
    .unwrap_or_else(|error| panic!("{action:?} is sent: {error:?}"))
}

fn assert_between_zones(error: &ContainedTaskError, frame: (u32, u32)) {
    assert_eq!(error.code().as_str(), "display_map_unresolved");
    let values = error.outcome().values().clone();
    for (key, expected) in [
        ("display_problem", json!("between_zones")),
        ("stage", json!("display_input_map")),
        ("frame_width", json!(frame.0)),
        ("frame_height", json!(frame.1)),
        ("base_width", json!(BASE.0)),
        ("base_height", json!(BASE.1)),
    ] {
        assert_eq!(values.get(key), Some(&expected), "{key}");
    }
}

/// Review item 2 (fix round 1): a click with an `offset` lands at the position found plus the
/// offset. On 1560x720 (s = 1, room 280) the icon found at (380, 300, 48, 48), in the start's
/// stretch, with the offset (200, 0, 20, 20): the box found plus the offset, (580, 300, 20, 20),
/// centre 590, lies in the middle's stretch and goes back to the base box (440, 300, 20, 20)
/// (moved by 140); an `offset` click and a `target` click with that offset draw their unseeded tap
/// at its centre, (450, 310), and a `target_center` click with it taps (450, 310), the base point
/// at the placed box's centre (590). Each leaves at (590, 310): 380 + 200 + 10. Before this round
/// the offset was added to the base box (380 + 200 = 580, centre 590 in the base's middle third),
/// which the host moved by 140 more, to (730, 310). Seeded, the sampling region is the base box.
#[test]
fn da2b_b_fix1_an_offset_click_lands_at_the_found_position_plus_its_offset() {
    let (map, _) = gate_of(WIDE);
    let target = found_at("icon/centre", (380, 300, 48, 48));
    let offset = json!({"x": 200, "y": 0, "width": 20, "height": 20});
    for (kind, boxes) in [
        ("offset", vec![(440, 300, 20, 20)]),
        ("target", vec![(440, 300, 20, 20)]),
        ("target_center", Vec::new()),
    ] {
        let click = json!({"kind": kind, "target_id": "icon/centre", "offset": offset});
        let (action, sampled) =
            drawn_on(click.clone(), &map, &target, None).expect("an unseeded click");
        assert_eq!(action, InputAction::Tap { x: 450, y: 310 }, "{kind}");
        assert_eq!(sampled, None, "{kind}");
        assert_eq!(
            sent_under(&map, &action, &boxes, WIDE.0),
            InputAction::Tap { x: 590, y: 310 },
            "{kind}"
        );
        let (_, sampled) = drawn_on(click, &map, &target, Some(7)).expect("a seeded click");
        assert_eq!(sampled, boxes.first().copied(), "{kind}");
    }
}

/// Section 2 (fix round 1, the coordinator's ruling): on 1334x750 (the scale frame 1281x720,
/// room 1) a target found with its centre at 853.5 (849, 300, 9, 20) or 854.0
/// (849, 300, 10, 20) has no base box of its size and is no longer refused: a `target` click
/// takes the base box of the longest part that has one, (849, 300, 8, 20) (cut from the end, the
/// middle's) or (849, 300, 9, 20) (cut from the start, the end's, moved by 1), the seeded sampling
/// region; its unseeded tap (853, 310) leaves at (889, 323) or (890, 323), inside the found box's
/// device range (884.38 .. 894.79 across). A `target_center` click on (851, 300, 7, 20), whose
/// placed centre 854 has no base point, taps (853, 310), the nearest that has one, and leaves at
/// (889, 323). On 1560x720 a target found wholly in the room between two zones' stretches,
/// (480, 100, 20, 20), is `between_zones` before anything is drawn.
#[test]
fn da2b_b_fix1_a_found_box_between_the_stretches_is_clicked_in_its_longest_part() {
    let (near, _) = gate_of(NEAR);
    let target = json!({"kind": "target", "target_id": "icon/centre"});
    for (found, base, device) in [
        ((849, 300, 9, 20), (849, 300, 8, 20), (889, 323)),
        ((849, 300, 10, 20), (849, 300, 9, 20), (890, 323)),
    ] {
        let evaluation = found_at("icon/centre", found);
        let (action, _) =
            drawn_on(target.clone(), &near, &evaluation, None).expect("an unseeded click");
        assert_eq!(action, InputAction::Tap { x: 853, y: 310 }, "{found:?}");
        assert_eq!(
            sent_under(&near, &action, &[base], NEAR.0),
            InputAction::Tap {
                x: device.0,
                y: device.1
            },
            "{found:?}"
        );
        let (_, sampled) =
            drawn_on(target.clone(), &near, &evaluation, Some(7)).expect("a seeded click");
        assert_eq!(sampled, Some(base), "{found:?}");
    }
    let centre = json!({"kind": "target_center", "target_id": "icon/centre"});
    let (action, sampled) = drawn_on(
        centre,
        &near,
        &found_at("icon/centre", (851, 300, 7, 20)),
        None,
    )
    .expect("a centre tap");
    assert_eq!(
        (action.clone(), sampled),
        (InputAction::Tap { x: 853, y: 310 }, None)
    );
    assert_eq!(
        sent_under(&near, &action, &[], NEAR.0),
        InputAction::Tap { x: 889, y: 323 }
    );
    let (wide, _) = gate_of(WIDE);
    let refused = drawn_on(
        target,
        &wide,
        &found_at("icon/centre", (480, 100, 20, 20)),
        None,
    )
    .expect_err("wholly between the stretches");
    assert_between_zones(&refused, WIDE.0);
}

/// Review item 4 (fix round 1): a select step's candidate of a `repeated_anchor` layout, whose
/// click rectangle the layout places from its anchor's match on the scale frame, goes back to its
/// base box before the tap is drawn (`SelectedCandidate::draw_input`, the `found` branch): on
/// 1560x720 the rectangle (760, 288, 48, 48) is the base box (620, 288, 48, 48), the unseeded tap
/// its centre (644, 312) and the seeded sampling region that box. A fixed slot's declared click is
/// in base pixels already and drawn where it is declared: (620, 288, 48, 48) taps (644, 312). A
/// placed rectangle wholly in the room between two zones' stretches, (480, 100, 20, 20), is
/// `between_zones`.
#[test]
fn da2b_b_fix1_a_repeated_anchor_candidates_click_goes_back_to_its_base_box() {
    use super::selection::SelectedCandidate;
    use actingcommand_contract::CandidateLayoutKind;
    let started =
        ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(1, 1, &[[0, 0, 0]])]]).monotonic_now();
    let observation = || {
        let (map, scene) = gate_of(WIDE);
        PageObservation {
            page_label: HOME_PAGE.to_owned(),
            scene,
            stability_sample: None,
            input_context: None,
            captured_at: SystemTime::UNIX_EPOCH,
            frame_started: started,
            sample_scenes: Vec::new(),
            sampling: None,
            display_map: map,
        }
    };
    let resolution = Resolution {
        width: BASE.0,
        height: BASE.1,
    };
    let draw = |click: ClickRect, kind: CandidateLayoutKind, seed: Option<u64>| {
        SelectedCandidate::for_test(click, observation(), kind)
            .draw_input::<std::convert::Infallible>(
                &resolution,
                PointDraw::uniform(seed),
                &mut no_touch_choice,
            )
            .map_err(uniform_draw_error)
            .map(|(action, sampling)| (action, sampling.map(|sampling| sampled_box(&sampling))))
    };
    let rect = |x: i32, y: i32, width: i32, height: i32| ClickRect {
        x,
        y,
        width,
        height,
    };
    assert_eq!(
        draw(
            rect(760, 288, 48, 48),
            CandidateLayoutKind::RepeatedAnchor,
            None
        ),
        Ok((InputAction::Tap { x: 644, y: 312 }, None))
    );
    let (_, sampled) = draw(
        rect(760, 288, 48, 48),
        CandidateLayoutKind::RepeatedAnchor,
        Some(7),
    )
    .expect("a seeded tap");
    assert_eq!(sampled, Some((620, 288, 48, 48)));
    assert_eq!(
        draw(
            rect(620, 288, 48, 48),
            CandidateLayoutKind::FixedSlots,
            None
        ),
        Ok((InputAction::Tap { x: 644, y: 312 }, None))
    );
    let refused = draw(
        rect(480, 100, 20, 20),
        CandidateLayoutKind::RepeatedAnchor,
        None,
    )
    .expect_err("wholly between the stretches");
    assert_between_zones(&refused, WIDE.0);
}

/// Review item 4 (fix round 1): a run whose click follows a found box wholly in the room between
/// two zones' stretches ends there. On 1560x720 the guard finds the centre icon at
/// (760, 288, 48, 48); the `offset` click (-280, 0, 20, 20) puts the box at (480, 288, 20, 20),
/// every centre of every part of it between 426 2/3 and 566 2/3: the run ends
/// `display_map_unresolved` (`between_zones`) at `display_input_map` with the frame's and the
/// base's sizes, before any effect intent, and no input is sent.
#[test]
fn da2b_b_fix1_a_run_whose_click_lies_wholly_between_the_stretches_ends_between_zones() {
    let task = task_with(
        false,
        json!({"id": "open", "from": "home", "to": "terminal",
               "click": {"kind": "offset", "target_id": "icon/centre",
                         "offset": {"x": -280, "y": 0, "width": 20, "height": 20}},
               "guard": {"page_id": "home", "target_id": "icon/centre",
                         "expected_rect": {"x": 0, "y": 0, "width": BASE.0, "height": BASE.1},
                         "verify_template": "icon/centre"}}),
    );
    let mut runtime = ScriptedRuntime::new(vec![
        vec![scripted(WIDE, HOME)],
        vec![scripted(WIDE, TERMINAL)],
    ])
    .with_display_layout(declaration());
    let error = run_failure(task.run(&mut runtime));
    assert_between_zones(&error, WIDE.0);
    assert!(runtime.inputs().is_empty(), "no input");
    assert!(
        !runtime
            .traces()
            .iter()
            .any(|trace| matches!(trace, ContainedTaskTrace::EffectIntent { .. })),
        "no effect intent"
    );
}
