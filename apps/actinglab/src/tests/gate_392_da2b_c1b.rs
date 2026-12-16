// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-2b-C1b (0.12.126; the coordinator's work order and ruling;
// `contracts/display-adapter.md` section 11, "On a translation" and "The answers"): on a display
// whose map is a translation, actinglab's side says what the Runtime does.
// - `da2b_c1b_observe_hands_out_its_frame_at_the_size_of_its_projection`: `observe --capture
//   --with-frame` under the instance's rule by height on the screen writes the frame of the
//   projection's size, the scale frame, and answers its `frame_coordinates` in the scale frame's
//   form: on 1560x720 the device frame itself, 1560x720; on 1334x750 the frame resampled to
//   1281x720. Once the rule is cleared the same instance's 1334x750 frame is a pure scale as
//   before: the frame written is brought to the base, 1280x720, and the statement is the base's.
// - `da2b_c1b_do_dry_run_on_a_translation_is_refused_and_plans_once_the_rule_is_cleared`,
//   `da2b_c1b_ensure_on_a_translation_is_refused_before_any_input_and_arrives_once_the_rule_is_cleared`
//   and `da2b_c1b_wait_on_a_translation_is_refused_and_arrives_once_the_rule_is_cleared`: each
//   client form that evaluates the Runtime's frames itself, on 1334x750 under the instance's rule
//   by height (a translation to 1281x720), is refused `display_map_unresolved`
//   (`translation_unsupported`) at `display_map_build` with the frame's and the base's sizes, its
//   text naming `observe --capture` and `do --capture` with an element id, and nothing is pressed;
//   `do --capture --dry-run` under a rule measured on the safe area is refused the same way
//   (`safe_area_unavailable`). Once the instruction is cleared the same instance answers as before:
//   the plan is made, the route is pressed once and arrives, the wait arrives, each on the base.
// - #517 BRIEF (its own gate row):
//   `brief_517_a_real_observation_releases_as_many_lab_pins_as_it_took` runs a real `observe
//   --capture --brief` on the same fixture and counts the Lab pins the ledger recorded and released.
// A Runtime host runs in the test over one fake instance whose frames of the test's size are one
// colour, the entry page's until a tap and page A's after it, with the capture's number in the
// last pixel, far from every target. The instance's rule is set and cleared by an instruction, as
// a person sets it. The package and the frames are synthetic and neutral. No device, no clock, no
// OCR model; the forms are given no wait, so nothing sleeps.

use super::*;
use actingcommand_contract::{
    ApplicationLifecycleAction, BackendOpenEntry, ConfigParameter, ConfigParameterSource,
    ConfigSettingChange, FactScalar, FencedWrite, RuntimeConfigManifest,
};
use actingcommand_device::{
    CaptureBackendName, DeviceCloseAuthority, DeviceResourceCloseOutcome, Frame, OpenedBackend,
    PixelFormat,
};
use actingcommand_runtime_host::ForegroundApplicationObservation;
use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{ZipWriter, write::FileOptions};

const ALIAS: &str = "node.a";
/// The package's base.
const BASE: (u32, u32) = (1280, 720);
/// The colour of every pixel of a frame of the entry page, and of page A.
const ENTRY: [u8; 3] = [40, 90, 160];
const PAGE_A: [u8; 3] = [200, 60, 60];
const ENTRY_PAGE: &str = "neutral/entry_page";
const PAGE_A_PAGE: &str = "neutral/page_a";
/// The button of the entry page, and its box in the base.
const BUTTON: &str = "ui/button";
const BUTTON_AT: (u32, u32) = (600, 300);
/// The instance's rule as its three keys write it: by height on the screen, and by height measured
/// on the safe area.
const BY_HEIGHT: [&str; 3] = ["height", "screen", "screen"];
const ON_THE_SAFE_AREA: [&str; 3] = ["height", "safe_area", "screen"];

/// The three client forms, each by its words before `--capture`: `do --capture --dry-run` of the
/// button, `ensure --capture` to page A (pressed) and `wait --capture` for the entry page, none of
/// them given a wait.
const DO: &[&str] = &["do", BUTTON, "--dry-run"];
const ENSURE: &[&str] = &[
    "ensure",
    "--to",
    PAGE_A_PAGE,
    "--step-timeout-ms",
    "10000",
    "--poll-ms",
    "0",
];
const WAIT: &[&str] = &["wait", "--page", ENTRY_PAGE, "--timeout-ms", "0"];

/// The package: a 1280x720 base; the pages told apart by the colour at (10, 10), the button on
/// the entry page's colour at [`BUTTON_AT`], its click its box; one route, from the entry page to
/// page A, which taps the button.
fn package_bytes() -> Vec<u8> {
    let (x, y) = BUTTON_AT;
    let colour = |id: &str, (x, y): (u32, u32), expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": y, "width": 8, "height": 8}, "expected": expected})
    };
    let mut button = colour(BUTTON, BUTTON_AT, ENTRY);
    button["click"] = json!({"x": x, "y": y, "width": 8, "height": 8});
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/entry_page", (10, 10), ENTRY),
            colour("page/page_a", (10, 10), PAGE_A),
            button
        ]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": ENTRY_PAGE, "required": ["page/entry_page"]},
        {"id": PAGE_A_PAGE, "required": ["page/page_a"]}
    ]});
    let navigation = json!({
        "schema_version": "0.3",
        "game": "neutral",
        "server": "test",
        "navigation": [{
            "id": "open_page_a",
            "from_page": ENTRY_PAGE,
            "to_page": PAGE_A_PAGE,
            "click": {"kind": "rect", "x": x, "y": y, "width": 8, "height": 8}
        }],
        "destructive_actions": []
    });
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "goal": "neutral fixture",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "entry_page": "entry_page",
        "target_page": "page_a",
        "operations": [{
            "id": "press_button",
            "purpose": "neutral fixture",
            "from": "entry_page",
            "to": "page_a",
            "click": {"kind": "point", "x": x + 4, "y": y + 4},
            "guard": {
                "page_id": "entry_page",
                "target_id": BUTTON,
                "expected_rect": {"x": x, "y": y, "width": 8, "height": 8},
                "color_probe": BUTTON
            }
        }]
    });
    let encoded = |value: &Value| serde_json::to_vec(value).expect("JSON");
    let entries = [
        (
            "control.json",
            encoded(&json!({"game": "neutral", "server": "test", "entry_task_id": "task"})),
        ),
        (
            "resources/manifest.json",
            encoded(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", encoded(&task)),
        (
            "resources/recognition/neutral.test.pack.json",
            encoded(&pack),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            encoded(&pages),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            encoded(&navigation),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// The fake instance's screen: the size of its frames, its captures, numbered from 1, and its
/// taps. Before a tap it shows the entry page, after one page A.
#[derive(Default)]
struct FakeScreen {
    size: (u32, u32),
    captures: AtomicUsize,
    taps: AtomicUsize,
}

impl FakeScreen {
    /// The entry page again, both counts from zero.
    fn reset(&self) {
        self.captures.store(0, Ordering::SeqCst);
        self.taps.store(0, Ordering::SeqCst);
    }

    fn taps(&self) -> usize {
        self.taps.load(Ordering::SeqCst)
    }
}

struct FakeCapture {
    screen: Arc<FakeScreen>,
}

impl CaptureBackend for FakeCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        let number = self.screen.captures.fetch_add(1, Ordering::SeqCst) + 1;
        let colour = if self.screen.taps() > 0 {
            PAGE_A
        } else {
            ENTRY
        };
        let (width, height) = self.screen.size;
        let mut pixels = colour.repeat(width as usize * height as usize);
        let last = pixels.len() - 3;
        pixels[last..].copy_from_slice(&[(number % 256) as u8; 3]);
        Frame::from_pixels(
            width,
            height,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

struct FakeInput {
    screen: Arc<FakeScreen>,
}

impl InputBackend for FakeInput {
    fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        self.screen.taps.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("the DA-2b-C1b fake instance only taps"))
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("the DA-2b-C1b fake instance only taps"))
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the DA-2b-C1b fake instance only taps"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the DA-2b-C1b fake instance only taps"))
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        Ok(())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The instance `node.a`: a physical one to the Runtime, served by the fake screen.
struct FakeInstance {
    instance_id: InstanceId,
    screen: Arc<FakeScreen>,
}

impl ExecutionBackendProvider for FakeInstance {
    fn instance_aliases(&self) -> Vec<String> {
        vec![ALIAS.to_string()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == ALIAS)
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<da2b-c1b-test>"))
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        let backend: Box<dyn InputBackend> = Box::new(FakeInput {
            screen: Arc::clone(&self.screen),
        });
        Ok(OpenedBackend::unobserved(backend, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        let backend: Box<dyn CaptureBackend> = Box::new(FakeCapture {
            screen: Arc::clone(&self.screen),
        });
        Ok(OpenedBackend::unobserved(
            backend,
            BackendOpenEntry::Capture,
        ))
    }

    // The assigned application is always in the foreground, so the Runtime's foreground gate
    // passes before an input.
    fn observe_foreground_application(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<ForegroundApplicationObservation> {
        Ok(ForegroundApplicationObservation {
            foreground: Some("neutral.application".to_owned()),
            foreground_user: None,
            assigned: "neutral.application".to_owned(),
            assigned_user: None,
        })
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal(
            "the DA-2b-C1b fake instance controls no application",
        ))
    }
}

/// The instance's configuration key `instance.<instance id>.<member>`.
fn instance_key(instance: InstanceId, member: &str) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => format!("instance.{text}.{member}"),
        other => panic!("an instance id is a string: {other}"),
    }
}

/// A Runtime host over the fake instance of frames of one size, its state root the Lab's, no
/// recording session, and a directory for the package and the frame files. Its configuration
/// names the instance (its template allowance, 0, which judges as none), so an instruction may set
/// the instance's display layout keys, whose default is none. The fields drop in order: the host
/// first, the environment lock last.
struct Live {
    host: Option<RuntimeHost>,
    screen: Arc<FakeScreen>,
    instance_id: InstanceId,
    files: TempDir,
    _runtime_env: RuntimeStateEnvGuard,
    runtime: TempDir,
    _app_env: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Live {
    /// The instance's frames are `size` (width, height); it declares no display layout rule.
    fn new(size: (u32, u32)) -> Self {
        let guard = env_lock();
        let app_env = set_isolated_app_env();
        set_missing_config_env();
        unsafe {
            env::remove_var(SESSION_STATE_ENV);
        }
        let runtime = TempDir::new().expect("Runtime state root");
        let runtime_env = use_runtime_state_root(runtime.path());
        let files = TempDir::new().expect("test files");
        let screen = Arc::new(FakeScreen {
            size,
            ..FakeScreen::default()
        });
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let config = RuntimeHostConfig::new(runtime.path(), b"actinglab-da2b-c1b-test")
            .with_config_manifest(RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters: vec![ConfigParameter {
                    key: instance_key(instance_id, "execution.template_allowance_milli"),
                    value: FactScalar::Integer(0),
                    source: ConfigParameterSource::Explicit,
                    settable: true,
                }],
            });
        let host = RuntimeHost::start(
            config,
            Arc::new(FakeInstance {
                instance_id,
                screen: Arc::clone(&screen),
            }),
        )
        .expect("Runtime host");
        Self {
            host: Some(host),
            screen,
            instance_id,
            files,
            _runtime_env: runtime_env,
            runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// An instruction that sets the instance's display layout rule to `words` (`scale.by`,
    /// `scale.area`, `anchor_area`), or clears its three keys.
    fn rule(&self, words: Option<[&str; 3]>) {
        let changes = ["scale.by", "scale.area", "anchor_area"]
            .into_iter()
            .enumerate()
            .map(|(at, member)| ConfigSettingChange {
                key: instance_key(self.instance_id, &format!("display_layout.{member}")),
                value: words.map(|words| json!(words[at])),
            })
            .collect();
        let client =
            RuntimeClient::connect(lab_client_config(self.runtime.path())).expect("Runtime client");
        if let Err(error) = client.configure_settings(changes, None) {
            panic!("the instruction {words:?} was refused: {error}");
        }
    }

    /// The package, written as `package.zip`: its path.
    fn package(&self) -> String {
        let path = self.files.path().join("package.zip");
        fs::write(&path, package_bytes()).expect("write the package");
        path.display().to_string()
    }

    /// `words` with `--capture` for the instance, run against the Runtime with `--json`, the whole
    /// answer (`--pretty`) and `package`, on the entry page.
    fn run(&self, words: &[&str], package: &str) -> CliResult {
        self.screen.reset();
        let mut line = vec!["--json", "--instance", ALIAS];
        line.extend_from_slice(words);
        line.extend(["--capture", "--pretty", "--zip", package]);
        run_cli(line, true)
    }

    /// `observe --capture --with-frame <name>.png` of `package`: its answer and the size of the
    /// frame it wrote.
    #[track_caller]
    fn observe(&self, package: &str, name: &str) -> (Value, (u32, u32)) {
        self.screen.reset();
        let path = self.files.path().join(format!("{name}.png"));
        let written = path.display().to_string();
        let line = [
            "--json",
            "--instance",
            ALIAS,
            "observe",
            "--capture",
            "--with-frame",
            written.as_str(),
            "--zip",
            package,
        ];
        let answer = data(&run_cli(line, true), "observe --capture");
        let scene = actingcommand_recognition::Scene::from_png(
            &fs::read(&path).expect("the frame file written"),
        )
        .expect("the frame file is a PNG");
        (answer, (scene.width(), scene.height()))
    }

    /// Stops the Runtime host, which must close cleanly.
    fn close(mut self) {
        self.host
            .take()
            .expect("the Runtime host")
            .close()
            .expect("close the Runtime host");
    }
}

/// The answer is a success; its data.
#[track_caller]
fn data(result: &CliResult, what: &str) -> Value {
    let shown = result.envelope_json();
    assert_eq!(result.exit_code(), 0, "{what}: {shown}");
    result
        .envelope
        .data
        .clone()
        .unwrap_or_else(|| panic!("{what}: no data: {shown}"))
}

/// `frame_coordinates` of a projection on the scale frame `scale_frame` of a device frame of
/// `device` size for the 1280x720 base.
fn scale_frame_statement(scale_frame: (u32, u32), device: (u32, u32)) -> Value {
    json!({
        "space": "scale_frame",
        "scale_frame_pixels": [scale_frame.0, scale_frame.1],
        "base_pixels": [BASE.0, BASE.1],
        "reduced_from": [device.0, device.1],
        "orientation": "landscape",
        "applies_to": ["target", "operation"],
    })
}

/// `frame_coordinates` of a 1334x750 frame reduced to the 1280x720 base, as before.
fn base_statement() -> Value {
    json!({
        "space": "base",
        "base_pixels": [BASE.0, BASE.1],
        "reduced_from": [1334, 750],
        "orientation": "landscape",
        "applies_to": ["tap", "tap_rect", "swipe"],
    })
}

/// On `live`'s 1334x750 instance the client form `words` of `package` is refused
/// `display_map_unresolved` with `problem` at `display_map_build`, the frame's and the base's
/// sizes in its details and the forms the Runtime evaluates under the rule in its text, and
/// nothing is pressed.
#[track_caller]
fn refused_under_the_rule(live: &Live, words: &[&str], package: &str, problem: &str) {
    let result = live.run(words, package);
    let shown = result.envelope_json();
    assert_ne!(result.exit_code(), 0, "{words:?}: {shown}");
    assert!(result.envelope.data.is_none(), "{words:?}: {shown}");
    let error = result
        .envelope
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("{words:?} was not refused: {shown}"));
    assert_eq!(error.code, "display_map_unresolved", "{words:?}: {shown}");
    let details = error.details.clone().unwrap_or(Value::Null);
    assert_eq!(
        (
            &details["display_problem"],
            &details["stage"],
            &details["frame_width"],
            &details["frame_height"],
            &details["base_width"],
            &details["base_height"],
        ),
        (
            &json!(problem),
            &json!("display_map_build"),
            &json!(1334),
            &json!(750),
            &json!(BASE.0),
            &json!(BASE.1),
        ),
        "{words:?}: {shown}"
    );
    assert!(
        error.message.contains("observe --capture")
            && error.message.contains("do --capture with an element id"),
        "{words:?}: {shown}"
    );
    assert_eq!(live.screen.taps(), 0, "{words:?}: nothing pressed: {shown}");
}

#[test]
fn da2b_c1b_observe_hands_out_its_frame_at_the_size_of_its_projection() {
    // 1560x720 under the instance's rule by height on the screen: `s` is 1 and the scale frame is
    // the device frame, whose PNG is handed out as it is.
    let live = Live::new((1560, 720));
    let package = live.package();
    live.rule(Some(BY_HEIGHT));
    let (answer, written) = live.observe(&package, "wide");
    assert_eq!(written, (1560, 720), "{answer}");
    assert_eq!(
        answer["frame_coordinates"],
        scale_frame_statement((1560, 720), (1560, 720)),
        "{answer}"
    );
    live.close();

    // 1334x750 under the same rule: the scale frame is 1281x720, and the device frame is resampled
    // to it.
    let live = Live::new((1334, 750));
    let package = live.package();
    live.rule(Some(BY_HEIGHT));
    let (answer, written) = live.observe(&package, "ruled");
    assert_eq!(written, (1281, 720), "{answer}");
    assert_eq!(
        answer["frame_coordinates"],
        scale_frame_statement((1281, 720), (1334, 750)),
        "{answer}"
    );

    // The same instance once the instruction is cleared: no rule, a pure scale as before; the
    // frame is brought to the base and the statement is the base's.
    live.rule(None);
    let (answer, written) = live.observe(&package, "unruled");
    assert_eq!(written, BASE, "{answer}");
    assert_eq!(answer["frame_coordinates"], base_statement(), "{answer}");
    live.close();
}

#[test]
fn da2b_c1b_do_dry_run_on_a_translation_is_refused_and_plans_once_the_rule_is_cleared() {
    let live = Live::new((1334, 750));
    let package = live.package();
    live.rule(Some(BY_HEIGHT));
    refused_under_the_rule(&live, DO, &package, "translation_unsupported");
    // A rule measured on the safe area, whose insets the client cannot read.
    live.rule(Some(ON_THE_SAFE_AREA));
    refused_under_the_rule(&live, DO, &package, "safe_area_unavailable");

    live.rule(None);
    let planned = data(&live.run(DO, &package), "do --capture --dry-run");
    assert_eq!(planned["state"], "planned", "{planned}");
    assert_eq!(planned["page"], ENTRY_PAGE, "{planned}");
    assert_eq!(planned["guard_result"]["passed"], true, "{planned}");
    assert_eq!(planned["frame_coordinates"], base_statement(), "{planned}");
    assert_eq!(live.screen.taps(), 0, "{planned}");
    live.close();
}

#[test]
fn da2b_c1b_ensure_on_a_translation_is_refused_before_any_input_and_arrives_once_the_rule_is_cleared()
 {
    let live = Live::new((1334, 750));
    let package = live.package();
    live.rule(Some(BY_HEIGHT));
    refused_under_the_rule(&live, ENSURE, &package, "translation_unsupported");

    live.rule(None);
    let arrived = data(&live.run(ENSURE, &package), "ensure --capture");
    assert_eq!(arrived["state"], "arrived", "{arrived}");
    assert_eq!(arrived["from"], ENTRY_PAGE, "{arrived}");
    assert_eq!(arrived["page"], PAGE_A_PAGE, "{arrived}");
    assert_eq!(live.screen.taps(), 1, "the route's one tap: {arrived}");
    live.close();
}

#[test]
fn da2b_c1b_wait_on_a_translation_is_refused_and_arrives_once_the_rule_is_cleared() {
    let live = Live::new((1334, 750));
    let package = live.package();
    live.rule(Some(BY_HEIGHT));
    refused_under_the_rule(&live, WAIT, &package, "translation_unsupported");

    live.rule(None);
    let waited = data(&live.run(WAIT, &package), "wait --capture --page");
    assert_eq!(waited["state"], "arrived", "{waited}");
    assert_eq!(waited["page"], ENTRY_PAGE, "{waited}");
    assert_eq!(waited["frame_coordinates"], base_statement(), "{waited}");
    assert_eq!(live.screen.taps(), 0, "{waited}");
    live.close();
}

/// #517 BRIEF (the coordinator's ruling of 12-16, point 2; `contracts/contained-page-observation.md`,
/// "The brief"): a real `observe --capture --brief` (`ObserveContainedPage` through the Runtime
/// host over this file's fake instance, 1334x750 with no rule, a pure scale to the base) answers
/// the short line of the entry page with no warning, and every Lab pin its debug session recorded
/// in the ledger is released: as many `artifact.pin_released` as `artifact.pin_recorded`, every
/// pin of the one session. Nothing is pressed.
#[test]
fn brief_517_a_real_observation_releases_as_many_lab_pins_as_it_took() {
    use actingcommand_contract::{EventQuery, EventType, ProjectionProfile};

    let live = Live::new((1334, 750));
    let package = live.package();
    live.screen.reset();
    let line = [
        "--json",
        "--instance",
        ALIAS,
        "observe",
        "--capture",
        "--brief",
        "--zip",
        package.as_str(),
    ];
    let answer = data(&run_cli(line, true), "observe --capture --brief");
    assert_eq!(answer["page"], ENTRY_PAGE, "{answer}");
    assert_eq!(answer["matched"], true, "{answer}");
    assert_eq!(answer["frame"], json!([1334, 750]), "{answer}");
    assert_eq!(answer["truncated"], false, "{answer}");
    assert_eq!(answer["warnings"], json!([]), "each pin released: {answer}");
    assert!(answer["tap"].is_array(), "{answer}");
    assert_eq!(live.screen.taps(), 0, "{answer}");

    let reader =
        RuntimeClient::connect(lab_client_config(live.runtime.path())).expect("a ledger reader");
    let records = |event_type: EventType| {
        reader
            .query_events(
                EventQuery {
                    event_type: Some(event_type),
                    ..EventQuery::default()
                },
                ProjectionProfile::Forensic,
            )
            .expect("ledger records")
    };
    let pinned = records(EventType::ArtifactPinRecorded);
    let released = records(EventType::ArtifactPinReleased);
    assert!(!pinned.is_empty(), "the observation's frames were pinned");
    let session = pinned[0].links.correlation_id();
    assert!(
        pinned
            .iter()
            .all(|pin| pin.links.correlation_id() == session),
        "the pins of the one observation: {pinned:?}"
    );
    assert_eq!(
        released.len(),
        pinned.len(),
        "as many pins released as recorded: {pinned:?} {released:?}"
    );
    drop(reader);
    live.close();
}
