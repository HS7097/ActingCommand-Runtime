// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

use crate::{
    CaptureBackendFactory, ConfigSource, InputBackendAttemptReport, InputBackendFactory,
    InputBackendReport, InputBackendRequest, LabInputPort, SemanticInputExecutor,
    SemanticRequestContext,
};
use actingcommand_contract::InputAction;
use actingcommand_recognition::{Scene, ScenePixelFormat};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::FileOptions;

#[test]
fn tap_target_dry_run_returns_typed_plan() {
    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut ledger = ledger("tap-target");
    let response = lab
        .tap_target(fixture.tap_request(red_scene(), true), &mut ledger)
        .expect("tap plan");

    assert_eq!(response.status, "planned");
    assert!(!response.executed);
    assert_eq!(response.point.x, 12);
    assert_eq!(response.point.y, 23);
}

#[test]
fn tap_target_failed_recognition_is_visible_error() {
    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut ledger = ledger("tap-target");
    let error = lab
        .tap_target(fixture.tap_request(blue_scene(), true), &mut ledger)
        .expect_err("invisible target must be blocked");

    assert_eq!(error.code, "target_not_visible");
    assert_eq!(
        error
            .details
            .as_ref()
            .and_then(|details| details.pointer("/evaluation/passed"))
            .and_then(Value::as_bool),
        Some(false)
    );
}

#[test]
fn navigate_dry_run_uses_typed_route() {
    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut ledger = ledger("navigate");
    let response = lab
        .navigate(fixture.navigate_request(), &mut ledger)
        .expect("navigate plan");

    assert_eq!(response.status, "planned");
    let route = response.route.expect("route");
    assert_eq!(route.len(), 1);
    assert_eq!(route[0].id, "home_to_target");
    assert!(route[0].action_id.is_some());
}

#[test]
fn tap_target_real_execution_uses_input_port() {
    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut ledger = ledger("tap-target");
    let response = lab
        .tap_target(fixture.tap_request(red_scene(), false), &mut ledger)
        .expect("real tap");

    assert_eq!(response.status, "sent");
    assert!(response.executed);
    assert_eq!(
        fixture.actions.lock().expect("actions").as_slice(),
        ["tap:12:23"]
    );
    assert_eq!(
        response.device.expect("device").report.backend,
        "test_input"
    );
}

/// Workflow #434 LW-1 (register §1.435; the coordinator's correction of item 1 of its work order):
/// `tap-target` and `navigate` without a dry run and without the capture actinglab refuses are
/// refused before anything is read or pressed, `validation_failed`, and the refusal says that the
/// command only plans on a saved scene and names what presses a package's target on an instance
/// (`do --capture` with the target, an element, or a point) or routes one (`ensure --capture`).
#[test]
fn lw1_tap_target_and_navigate_without_a_dry_run_name_what_presses() {
    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut request = fixture.tap_request(red_scene(), false);
    request.capture_requested = false;
    let mut tap_ledger = ledger("tap-target");
    let error = lab
        .tap_target(request, &mut tap_ledger)
        .expect_err("tap-target only plans");
    assert_eq!(error.code, "validation_failed", "{}", error.message);
    for named in [
        "saved scene",
        "presses nothing",
        "do --capture",
        "--tap x,y",
    ] {
        assert!(error.message.contains(named), "{named}: {}", error.message);
    }

    let mut request = fixture.navigate_request();
    request.dry_run = false;
    let mut navigate_ledger = ledger("navigate");
    let error = lab
        .navigate(request, &mut navigate_ledger)
        .expect_err("navigate only plans");
    assert_eq!(error.code, "validation_failed", "{}", error.message);
    for named in ["saved scene", "presses nothing", "ensure --capture"] {
        assert!(error.message.contains(named), "{named}: {}", error.message);
    }
    assert!(
        fixture.actions.lock().expect("actions").is_empty(),
        "nothing pressed"
    );
}

#[test]
fn absolute_coordinate_derivation_preserves_existing_translation() {
    let derived = derive_absolute_coordinate_rect_from_match(
        "fixture",
        PackRect {
            x: 100,
            y: 200,
            width: 10,
            height: 20,
        },
        PackRect {
            x: 5,
            y: 7,
            width: 1,
            height: 1,
        },
        PackRect {
            x: 8,
            y: 11,
            width: 1,
            height: 1,
        },
    )
    .expect("translated rect");

    assert_eq!(derived.x, 103);
    assert_eq!(derived.y, 204);
    assert_eq!(derived.width, 10);
    assert_eq!(derived.height, 20);
}

struct Fixture {
    temp: TempDir,
    resources: Arc<crate::ExternallyVerifiedBundle>,
    actions: Arc<Mutex<Vec<String>>>,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().expect("tempdir");
        let zip_path = temp.path().join("fixture.zip");
        let files = [
            (
                "control.json",
                br#"{"game":"fixture","server":"test","entry_task_id":"task"}"#.as_slice(),
            ),
            (
                "resources/manifest.json",
                br#"{"schema_version":"0.3","entry_task_id":"task"}"#.as_slice(),
            ),
            ("resources/operations/task/task.json", br#"{}"#.as_slice()),
            (
                "resources/recognition/fixture.test.pack.json",
            r#"{
                "schema_version":"0.3",
                "coordinate_space":{"width":1,"height":1},
                "targets":[
                    {"type":"color","id":"home_anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]},
                    {"type":"color","id":"target_anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]},
                    {"type":"color","id":"home_button","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0],"click":{"x":10,"y":20,"width":4,"height":6}}
                ]
            }"#
                .as_bytes(),
            ),
            (
                "resources/recognition/fixture.test.pages.json",
            r#"{
                "schema_version":"0.3",
                "pages":[
                    {"id":"fixture/home","required":["home_anchor"]},
                    {"id":"fixture/target","required":["target_anchor"]}
                ]
            }"#
                .as_bytes(),
            ),
            (
                "resources/navigation/fixture.test.navigation.json",
            r#"{
                "schema_version":"0.3",
                "game":"fixture",
                "navigation":[{
                    "id":"home_to_target",
                    "from_page":"fixture/home",
                    "to_page":"fixture/target",
                    "click":{"kind":"rect","x":10,"y":20,"width":4,"height":6}
                }],
                "destructive_actions":[]
            }"#
                .as_bytes(),
            ),
        ];
        write_zip(&zip_path, &files);
        let bytes = std::fs::read(&zip_path).expect("bundle bytes");
        let resources = crate::ExternallyVerifiedBundle::load("drive_fixture", &bytes)
            .map(Arc::new)
            .expect("verified bundle");
        Self {
            temp,
            resources,
            actions: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn lab(&self) -> Lab<TestPorts> {
        Lab::new(
            TestPorts {
                input: DisabledInputFactory,
                semantic_input: RecordingSemanticInput {
                    actions: self.actions.clone(),
                },
                capture: DisabledCaptureFactory,
                clock: FixedClock,
                config: DisabledConfig,
            },
            crate::LabState::open(self.temp.path()).expect("state"),
        )
        .expect("lab")
    }

    fn tap_request(&self, scene: Scene, dry_run: bool) -> crate::TapTargetRequest {
        crate::TapTargetRequest {
            input: self.input(scene, false),
            target: "home_button".to_string(),
            allow_destructive: false,
            dry_run,
            capture_requested: !dry_run,
            draw: None,
        }
    }

    fn navigate_request(&self) -> crate::NavigateRequest {
        crate::NavigateRequest {
            input: self.input(red_scene(), true),
            to: "target".to_string(),
            allow_destructive: false,
            dry_run: true,
            capture_requested: false,
            step_timeout: None,
            poll: None,
            draw: None,
        }
    }

    fn input(&self, scene: Scene, _pages: bool) -> crate::ReadonlyRecognitionInput {
        crate::ReadonlyRecognitionInput {
            resources: Arc::clone(&self.resources),
            scene: Some(scene),
            scene_path: None,
            sample_scenes: Vec::new(),
            capture_config: None,
            require_fresh: false,
            fresh_delay: Duration::from_millis(160),
            template_allowance: actingcommand_recognition_pack::TemplateAllowance::NONE,
            display_rule: None,
            smoothed_retry: false,
        }
    }
}

fn write_zip(path: &std::path::Path, files: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create bundle");
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        zip.start_file(*name, options).expect("start bundle entry");
        zip.write_all(bytes).expect("write bundle entry");
    }
    zip.finish().expect("finish bundle");
}

struct DisabledInputFactory;

impl InputBackendFactory for DisabledInputFactory {
    fn open(&self, _request: InputBackendRequest) -> LabResult<Box<dyn LabInputPort>> {
        Err(LabError::device(
            "drive must use the semantic Runtime command port",
        ))
    }
}

struct RecordingSemanticInput {
    actions: Arc<Mutex<Vec<String>>>,
}

impl SemanticInputExecutor for RecordingSemanticInput {
    fn execute(&self, action: InputAction) -> LabResult<InputBackendReport> {
        let action = match action {
            InputAction::Tap { x, y } => format!("tap:{x}:{y}"),
            InputAction::LongTap { x, y, duration_ms } => {
                format!("long_tap:{x}:{y}:{duration_ms}")
            }
            InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            } => format!("swipe:{x1}:{y1}:{x2}:{y2}:{duration_ms}"),
            InputAction::SingleTouchDragWithVerticalBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
                horizontal_duration_ms,
                corner_hold_ms,
                brake_distance_px,
                brake_duration_ms,
                slope_in,
                slope_out,
            } => format!(
                "single_touch_drag_with_vertical_brake_v1:{x1}:{y1}:{x2}:{y2}:{x3}:{y3}:{horizontal_duration_ms}:{corner_hold_ms}:{brake_distance_px}:{brake_duration_ms}:{slope_in}:{slope_out}"
            ),
            // Workflow #406: reserved before T-3; the recording fake names it only.
            InputAction::SingleTouchPathDragV1 { .. } => "single_touch_path_drag_v1".to_string(),
            // Workflow #308 SEL-L3b: no Lab path drives it; the recording fake names it only.
            InputAction::SingleTouchDragWithPauseAndBrakeV1 { .. } => {
                "single_touch_drag_with_pause_and_brake_v1".to_string()
            }
            InputAction::Key { key } => format!("key:{key}"),
            InputAction::Text { text } => format!("text:{text}"),
            InputAction::Reset => "reset".to_string(),
        };
        self.actions
            .lock()
            .map_err(|_| LabError::device("recording semantic input lock poisoned"))?
            .push(action);
        Ok(InputBackendReport {
            backend: "test_input".to_string(),
            requested_backend: "runtime_owned".to_string(),
            adb_source: "runtime_owned".to_string(),
            adb_warning: None,
            attempts: Vec::<InputBackendAttemptReport>::new(),
            warnings: Vec::new(),
            serial: "<runtime-owned>".to_string(),
            device_state: "runtime_owned".to_string(),
            screen_size: "<runtime-owned>".to_string(),
            handshake: None,
        })
    }
}

struct DisabledCaptureFactory;

impl CaptureBackendFactory for DisabledCaptureFactory {
    fn open(
        &self,
        _request: crate::CaptureBackendRequest,
    ) -> LabResult<Box<dyn actingcommand_device::CaptureBackend>> {
        Err(LabError::device("capture must not open in drive tests"))
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_unix_ms(&self) -> LabResult<u64> {
        Ok(1_750_000_000_000)
    }

    fn sleep(&self, _duration: Duration) {}
}

struct DisabledConfig;

impl ConfigSource for DisabledConfig {
    fn load(&self) -> LabResult<crate::UserConfig> {
        Err(LabError::device("config must not load in drive tests"))
    }

    fn state_root(&self) -> LabResult<PathBuf> {
        Err(LabError::device("config must not load in drive tests"))
    }
}

struct TestPorts {
    input: DisabledInputFactory,
    semantic_input: RecordingSemanticInput,
    capture: DisabledCaptureFactory,
    clock: FixedClock,
    config: DisabledConfig,
}

impl LabPorts for TestPorts {
    type InputFactory = DisabledInputFactory;
    type SemanticInput = RecordingSemanticInput;
    type CaptureFactory = DisabledCaptureFactory;
    type Time = FixedClock;
    type Config = DisabledConfig;

    fn input_factory(&self) -> &Self::InputFactory {
        &self.input
    }

    fn semantic_input(&self) -> &Self::SemanticInput {
        &self.semantic_input
    }

    fn capture_factory(&self) -> &Self::CaptureFactory {
        &self.capture
    }

    fn clock(&self) -> &Self::Time {
        &self.clock
    }

    fn config(&self) -> &Self::Config {
        &self.config
    }
}

fn ledger(command: &str) -> SemanticLedgerContext {
    SemanticLedgerContext::new(SemanticRequestContext {
        command: command.to_string(),
        instance: "fixture".to_string(),
        arguments: Vec::new(),
        dry_run: true,
    })
}

fn red_scene() -> Scene {
    scene([255, 0, 0])
}

fn blue_scene() -> Scene {
    scene([0, 0, 255])
}

fn scene(pixel: [u8; 3]) -> Scene {
    Scene::from_pixels(1, 1, &pixel, ScenePixelFormat::Rgb8).expect("scene")
}

// Workflow #406 T4 (exec key 112; register §1.138; plan Q20; brief-T4 Requirement 2): given a seed,
// the Lab presses a box at the hotspot point drawn from it, not at the centre. Online, through
// the Runtime input proxy's port (the recording fake): `tap-target` with the seed 41 and the
// touch keys (spread 250, redraws 8) presses its target's click box (10, 20, 4, 6) at the point
// the reference draws for the command's first press labelled with the target (12, 22; the
// centre is 12, 23), as a plain tap, and answers how it drew it.
#[test]
fn t4_the_lab_presses_a_box_at_its_seeded_hotspot_point() {
    use crate::gate_406_t4::reference;
    use actingcommand_contract::{InputSamplingEvidence, InputSamplingRegion};

    let fixture = Fixture::new();
    let mut lab = fixture.lab();
    let mut ledger = ledger("tap-target");
    let mut request = fixture.tap_request(red_scene(), false);
    request.draw = Some(crate::DriveDraw {
        seed: 41,
        touch: Some(crate::TouchSampling {
            sigma_ratio_milli: 250,
            max_redraws: 8,
            candidate_count: 4,
        }),
    });

    let response = lab
        .tap_target(request, &mut ledger)
        .expect("the seeded tap");

    let action_seed = reference::action_seed(41, 0, "home_button");
    let (x, y) = reference::box_point((10, 20, 4, 6), action_seed, Some((250, 8)));
    assert_ne!((x, y), (12, 23), "the reference point is not the centre");
    assert_eq!(
        fixture.actions.lock().expect("actions").as_slice(),
        [format!("tap:{x}:{y}")]
    );
    assert_eq!((response.point.x, response.point.y), (x, y));
    assert_eq!(
        response.sampling,
        Some(
            InputSamplingEvidence::center_hotspot(
                action_seed,
                vec![InputSamplingRegion::new(10, 20, 4, 6).expect("region")],
                250,
                8,
            )
            .expect("evidence")
        )
    );
}
