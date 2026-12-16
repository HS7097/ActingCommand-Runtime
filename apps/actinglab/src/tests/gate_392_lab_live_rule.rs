// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 (0.12.139; the coordinator's rulings of 12-05, items 5 and 6, and of 12-06;
// `contracts/display-adapter.md` section 11, "The rule in effect"): the client forms that evaluate
// the Runtime's frames themselves, `do --capture --dry-run`, `ensure --capture` (pressed) and `wait
// --capture --page`, judge each frame set by the Runtime's own answer (`DisplayRuleView`) when the
// Runtime manifest of the installation actinglab runs from declares `runtime-client` 22 or later,
// and by the instance's own rule as before when it declares less or there is none.
// - `lab_live_r1_the_identity_is_evaluated_as_before`: 1280x720 frames, no rule anywhere: the
//   answer is the identity, and each form plans or arrives on the device's own frame.
// - `lab_live_r2_a_pure_scale_of_the_game_roots_layout_is_evaluated_on_the_base`: 1920x1080
//   frames, the game root declaring by height: the answer is a pure scale, and each form plans or
//   arrives on the base, reduced from 1920x1080.
// - `lab_live_r3_a_translation_of_the_game_roots_layout_is_refused`: 1334x750 frames, the game
//   root declaring by height and the instance no rule (the gap this slice closes): the answer is a
//   translation, and each form is refused `display_map_unresolved` (`translation_unsupported`) at
//   `display_map_build` with the frame's and the base's sizes, its text naming the game root's
//   layout and the forms the Runtime evaluates under it; nothing is pressed.
// - `lab_live_r4_a_frame_the_gate_refuses_is_refused_with_the_answers_outcome`: 1560x720 frames,
//   no rule anywhere: the answer is the gate's refusal (`layout_undeclared`), and each form is
//   refused with that outcome, its code and values unchanged, its text naming the Runtime's frame
//   gate; nothing is pressed.
// - `lab_live_r5_a_runtime_of_21_is_not_asked_and_answers_as_now`: r3's instance and game root,
//   from an installation whose Runtime declares `runtime-client` 21 and from no installation: the
//   Runtime is not asked, the game root's layout is not seen, and each form evaluates the frame as
//   a pure scale to the base, as before this slice.
// - `lab_live_r6_the_revision_is_read_from_the_runtime_manifest_by_the_parse_rules`: the highest
//   `runtime-client` revision a manifest's declaration names, and every manifest that breaks the
//   parse rules (or is not there) unreadable, never a revision.
// A Runtime host runs in the test over one fake instance whose frames of the test's size are one
// colour, the entry page's until a tap and page A's after it, with the capture's number in the last
// pixel, far from every target; the game root, when there is one, is a standard-pack root of the
// game `neutral` whose `display-layout.json` scales by height on the screen. The installation is
// made up as the CLI module's tests make theirs: a single-location root in a temporary folder, its
// `runtime\BUILD-MANIFEST.json` declaring the revision, the program read as its
// `runtime\actinglab.exe` (`cli_module::authoring::test_place`). The package and the frames are
// synthetic and neutral. No device, no clock, no OCR model; the forms are given no wait, so nothing
// sleeps.

use super::*;
use crate::cli_module::authoring;
use crate::runtime_revision::{Declared, declared};
use actingcommand_contract::{
    ApplicationLifecycleAction, BackendOpenEntry, ConfigParameter, ConfigParameterSource,
    FactScalar, FencedWrite, RuntimeConfigManifest,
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
const GAME: &str = "neutral";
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
const FORMS: [&[&str]; 3] = [DO, ENSURE, WAIT];

/// The package: a 1280x720 base; the pages told apart by the colour at (10, 10), the button on
/// the entry page's colour at [`BUTTON_AT`], its click its box; one route, from the entry page to
/// page A, which taps the button. Its control names the game [`GAME`].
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
        "game": GAME,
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
        "game": GAME,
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
        "game": GAME,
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
            encoded(&json!({"game": GAME, "server": "test", "entry_task_id": "task"})),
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

/// The standard-pack root `<base>/packs/` with the game root `neutral/`: a `bundle.json` listing
/// one package no form here uses, and `display-layout.json` scaling by height on the screen.
fn game_root(base: &Path) -> PathBuf {
    let root = base.join("packs");
    let game = root.join(GAME);
    fs::create_dir_all(&game).expect("the game root");
    let bundle = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [{
            "package_id": "neutral.test.listed",
            "server": "test",
            "entry_task_id": "task",
            "path": "packs/neutral.test.listed",
            "file_count": 3,
            "byte_count": 64
        }]
    });
    let layout = json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": GAME,
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 16}
    });
    fs::write(game.join("bundle.json"), bundle.to_string()).expect("write bundle.json");
    fs::write(game.join("display-layout.json"), layout.to_string())
        .expect("write display-layout.json");
    root
}

/// A Runtime declaration (`contracts/component-interfaces.md`) whose `runtime-client` range is
/// `[12, client]`, beside the other five v1 interfaces.
fn declaration(client: u64) -> Value {
    json!({
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": {
            "actingd-config": [5, 47],
            "install-selection": [1, 1],
            "install-control": [0, 0],
            "ledger": [12, 12],
            "runtime-client": [12, client],
            "package": [41, 41]
        }
    })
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
        Err(DeviceError::fatal("the rule fake instance only taps"))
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
        Err(DeviceError::fatal("the rule fake instance only taps"))
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the rule fake instance only taps"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the rule fake instance only taps"))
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
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<lab-live-rule-test>"))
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
            "the rule fake instance controls no application",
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
/// recording session, the standard-pack root of [`game_root`] when asked for, and a directory for
/// the package and the made-up installation. Its configuration names the instance (its template
/// allowance, 0, which judges as none) and no display layout rule. The fields drop in order: the
/// host first, the environment lock last.
struct Live {
    host: Option<RuntimeHost>,
    screen: Arc<FakeScreen>,
    files: TempDir,
    _runtime_env: RuntimeStateEnvGuard,
    runtime: TempDir,
    _app_env: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Live {
    /// The instance's frames are `size` (width, height); with `with_game_root` the game root
    /// declares its layout, by height on the screen.
    fn new(size: (u32, u32), with_game_root: bool) -> Self {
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
        let config = RuntimeHostConfig::new(runtime.path(), b"actinglab-lab-live-rule-test")
            .with_config_manifest(RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters: vec![ConfigParameter {
                    key: instance_key(instance_id, "execution.template_allowance_milli"),
                    value: FactScalar::Integer(0),
                    source: ConfigParameterSource::Explicit,
                    settable: true,
                }],
            })
            .with_standard_packs_root(with_game_root.then(|| game_root(files.path())));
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
            files,
            _runtime_env: runtime_env,
            runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// The made-up installation the program runs from until the guard drops: a single-location
    /// root whose Runtime manifest declares `runtime-client` up to `client`, and whose
    /// configuration names the host's state root.
    fn installation(&self, client: u64) -> authoring::test_place::Guard {
        let root = self.files.path().join(format!("install-root-{client}"));
        let runtime = root.join("runtime");
        fs::create_dir_all(&runtime).expect("the Runtime's folder");
        let manifest = json!({"interfaces": declaration(client)});
        fs::write(runtime.join("BUILD-MANIFEST.json"), manifest.to_string())
            .expect("write the Runtime manifest");
        let state_root = self.runtime.path().to_str().expect("a UTF-8 state root");
        fs::write(
            root.join("actingd.config.json"),
            json!({"state_root": state_root}).to_string(),
        )
        .expect("write the configuration");
        authoring::test_place::set(runtime.join("actinglab.exe"))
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

/// `frame_coordinates` of a frame of `device` size reduced to the 1280x720 base.
fn base_statement(device: (u32, u32)) -> Value {
    json!({
        "space": "base",
        "base_pixels": [BASE.0, BASE.1],
        "reduced_from": [device.0, device.1],
        "orientation": "landscape",
        "applies_to": ["tap", "tap_rect", "swipe"],
    })
}

/// On `live`'s instance of frames of `device` size each of the three forms evaluates its frames on
/// the Lab's side: `do` plans on the entry page, `ensure` presses its route once and arrives at
/// page A, `wait` arrives at the entry page. On a frame of another size than the base, `do`'s and
/// `wait`'s frames are reduced to the base ([`base_statement`]); on one of the base's size they
/// name no reduction.
#[track_caller]
fn evaluated(live: &Live, package: &str, device: (u32, u32)) {
    let planned = data(&live.run(DO, package), "do --capture --dry-run");
    assert_eq!(planned["state"], "planned", "{planned}");
    assert_eq!(planned["page"], ENTRY_PAGE, "{planned}");
    assert_eq!(planned["guard_result"]["passed"], true, "{planned}");
    assert_eq!(live.screen.taps(), 0, "{planned}");

    let arrived = data(&live.run(ENSURE, package), "ensure --capture");
    assert_eq!(arrived["state"], "arrived", "{arrived}");
    assert_eq!(arrived["from"], ENTRY_PAGE, "{arrived}");
    assert_eq!(arrived["page"], PAGE_A_PAGE, "{arrived}");
    assert_eq!(live.screen.taps(), 1, "the route's one tap: {arrived}");

    let waited = data(&live.run(WAIT, package), "wait --capture --page");
    assert_eq!(waited["state"], "arrived", "{waited}");
    assert_eq!(waited["page"], ENTRY_PAGE, "{waited}");
    assert_eq!(live.screen.taps(), 0, "{waited}");

    if device == BASE {
        assert!(
            planned["frame_coordinates"].get("reduced_from").is_none(),
            "{planned}"
        );
        assert!(waited.get("frame_coordinates").is_none(), "{waited}");
    } else {
        assert_eq!(
            planned["frame_coordinates"],
            base_statement(device),
            "{planned}"
        );
        assert_eq!(
            waited["frame_coordinates"],
            base_statement(device),
            "{waited}"
        );
    }
}

/// On `live`'s instance of frames of `device` size each of the three forms is refused
/// `display_map_unresolved` with `problem` at `display_map_build`, the frame's and the base's
/// sizes in its details and `text` in its message, and nothing is pressed.
#[track_caller]
fn refused_by_the_answer(
    live: &Live,
    package: &str,
    device: (u32, u32),
    problem: &str,
    text: &[&str],
) {
    for words in FORMS {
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
                &json!(device.0),
                &json!(device.1),
                &json!(BASE.0),
                &json!(BASE.1),
            ),
            "{words:?}: {shown}"
        );
        for said in text {
            assert!(error.message.contains(said), "{words:?}, {said}: {shown}");
        }
        assert_eq!(live.screen.taps(), 0, "{words:?}: nothing pressed: {shown}");
    }
}

#[test]
fn lab_live_r1_the_identity_is_evaluated_as_before() {
    let live = Live::new(BASE, false);
    let package = live.package();
    let _place = live.installation(22);
    evaluated(&live, &package, BASE);
    live.close();
}

#[test]
fn lab_live_r2_a_pure_scale_of_the_game_roots_layout_is_evaluated_on_the_base() {
    let live = Live::new((1920, 1080), true);
    let package = live.package();
    let _place = live.installation(22);
    evaluated(&live, &package, (1920, 1080));
    live.close();
}

#[test]
fn lab_live_r3_a_translation_of_the_game_roots_layout_is_refused() {
    let live = Live::new((1334, 750), true);
    let package = live.package();
    let _place = live.installation(22);
    refused_by_the_answer(
        &live,
        &package,
        (1334, 750),
        "translation_unsupported",
        &[
            "the game root's display layout",
            "observe --capture",
            "do --capture with an element id",
        ],
    );
    live.close();
}

#[test]
fn lab_live_r4_a_frame_the_gate_refuses_is_refused_with_the_answers_outcome() {
    let live = Live::new((1560, 720), false);
    let package = live.package();
    let _place = live.installation(22);
    refused_by_the_answer(
        &live,
        &package,
        (1560, 720),
        "layout_undeclared",
        &["the Runtime's frame gate", "no display layout rule"],
    );
    live.close();
}

#[test]
fn lab_live_r5_a_runtime_of_21_is_not_asked_and_answers_as_now() {
    let live = Live::new((1334, 750), true);
    let package = live.package();
    {
        let _place = live.installation(21);
        evaluated(&live, &package, (1334, 750));
    }
    // From no installation: the same.
    evaluated(&live, &package, (1334, 750));
    live.close();
}

#[test]
fn lab_live_r6_the_revision_is_read_from_the_runtime_manifest_by_the_parse_rules() {
    let temp = TempDir::new().expect("tempdir");
    let manifest = |name: &str, document: &Value| {
        let path = temp.path().join(name);
        fs::write(&path, document.to_string()).expect("write a manifest");
        path
    };
    for client in [21, 22, 23] {
        let path = manifest(
            &format!("declares-{client}.json"),
            &json!({"interfaces": declaration(client)}),
        );
        assert_eq!(declared(&path), Declared::Revision(client), "{client}");
    }

    let mut no_ledger = declaration(22);
    assert!(
        no_ledger["speaks"]
            .as_object_mut()
            .expect("speaks")
            .remove("ledger")
            .is_some()
    );
    let mut inverted = declaration(22);
    inverted["speaks"]["runtime-client"] = json!([23, 22]);
    let mut other_schema = declaration(22);
    other_schema["schema_version"] = json!("actingcommand.component-interfaces.v2");
    let mut not_a_pair = declaration(22);
    not_a_pair["speaks"]["package"] = json!([41]);
    for (name, document) in [
        ("empty", json!({})),
        ("no-ledger", json!({"interfaces": no_ledger})),
        ("inverted", json!({"interfaces": inverted})),
        ("other-schema", json!({"interfaces": other_schema})),
        ("not-a-pair", json!({"interfaces": not_a_pair})),
    ] {
        let path = manifest(&format!("{name}.json"), &document);
        assert!(
            matches!(declared(&path), Declared::Unreadable(_)),
            "{name}: {:?}",
            declared(&path)
        );
    }
    let missing = temp.path().join("missing.json");
    assert!(matches!(declared(&missing), Declared::Unreadable(_)));
    let not_json = temp.path().join("not-json.json");
    fs::write(&not_json, b"not json").expect("write a manifest");
    assert!(matches!(declared(&not_json), Declared::Unreadable(_)));
}
