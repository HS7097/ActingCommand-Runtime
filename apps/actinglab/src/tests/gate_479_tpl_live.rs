// SPDX-License-Identifier: AGPL-3.0-only

// #479 TPL-LIVE (0.12.121; coordinator work order rd-1123/brief-479-tpl-live.md;
// `contracts/runtime-config.md`, "Template allowance", "Live"; `contracts/actinglab-capabilities.md`;
// `contracts/lab-operations.json`, the rows `do`, `ensure`, `wait` and `recover`): the Lab's forms
// that take their frames through the Runtime and judge templates on them themselves, `do --capture
// --dry-run`, `ensure --capture` with and without `--dry-run`, `wait --capture` and `recover
// --capture`, judge under the instance's template allowance in effect, read from the Runtime's
// configuration (the instance's `config.parameters.instance.<instance id>` since Workflow #515
// INSTANCE-FACTS) by the configuration's own reading, as the
// instance's runs judge; the answer names it (`template_allowance_milli`) when it is above 0.
// - `tpl_live_t1_each_live_form_fails_without_and_passes_on_an_instance_of_thirty`: one frame and
//   one badge template whose threshold is 0.024 above its score there. On an instance whose
//   configuration names no allowance each form fails as before: the badge is not visible, the
//   page is the one that forbids the badge, so no route leads on and the wait for the page that
//   requires it ends; on an instance whose configuration names 30 each form passes, its answer
//   naming 30, the badge's evaluation `reached` `allowance`, and the route is pressed.
// - `tpl_live_t2_an_instance_of_zero_answers_as_one_without`: on an instance whose configuration
//   names 0, every form fails as on one without, with the same code and text; two forms that pass
//   answer the members they answer without, none named `template_allowance_milli`, and no
//   `allowance` anywhere.
// - `tpl_live_t3_an_allowance_that_cannot_be_read_refuses_the_form`: the reading takes a fact
//   without the instance's row as none and the row's value as the allowance, and refuses, never
//   reading it as none, a fact of the instance that is no record list, a row that does not
//   read back, a value of another type and one past the key's range; every form for an alias the
//   Runtime has not registered is refused `instance_not_found` before anything is captured.
// - `tpl_live_t4_a_capture_form_refuses_an_explicit_allowance`: beside `--capture`,
//   `--template-allowance-milli` is refused `conflicting` before anything is captured, as before:
//   a live form takes only the instance's own.
// - `tpl_live_t5_the_forms_follow_the_instruction_in_effect`: on an instance whose file names 0,
//   an instruction that sets 30 makes `wait --capture` arrive and `do --capture --dry-run` plan,
//   each naming 30; once it is cleared the file's 0 is in effect and the wait ends unarrived.
// A Runtime host runs in the test over one fake instance whose 64 x 16 frames show the entry
// page's marker (page A's once it was tapped), a button and the patterned badge of TPL-OFFLINE's
// gate with its right half dimmed, and the capture's number in the last pixel. The package, its
// loose files for `recover` and the frames are synthetic and neutral. No device, no OCR model;
// the forms are given no wait, so nothing sleeps.

use super::*;
use crate::readonly_cli::{TEMPLATE_ALLOWANCE_FLAG, TEMPLATE_ALLOWANCE_MEMBER};
use actingcommand_contract::{
    ApplicationLifecycleAction, BackendOpenEntry, ConfigParameter, ConfigParameterSource,
    ConfigSettingChange, FactScalar, FactValue, FencedWrite, OriginModule, RuntimeConfigManifest,
    RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot, config_instance_parameters_fact_key,
};
use actingcommand_device::{
    CaptureBackendName, DeviceCloseAuthority, DeviceResourceCloseOutcome, Frame, OpenedBackend,
    PixelFormat,
};
use actingcommand_runtime_host::ForegroundApplicationObservation;
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{ZipWriter, write::FileOptions};

const ALIAS: &str = "node.a";
/// An alias the Runtime has not registered.
const UNREGISTERED: &str = "node.b";
const WIDTH: u32 = 64;
const HEIGHT: u32 = 16;
const BADGE_WIDTH: u32 = 8;
const BADGE_HEIGHT: u32 = 6;
/// The badge's top left corner on the frame.
const BADGE_AT: (u32, u32) = (20, 2);
/// The first pixel of the frame tells its page, the second shows the button.
const ENTRY: [u8; 3] = [40, 90, 160];
const PAGE_A: [u8; 3] = [200, 60, 60];
const BUTTON: [u8; 3] = [60, 200, 60];

const BADGE: &str = "icon/badge";
const BADGE_ASSET: &str = "operations/task/assets/badge.png";
/// The page that requires the badge beside the entry marker.
const ENTRY_PAGE: &str = "neutral/entry_page";
/// The page that has the entry marker and forbids the badge.
const PLAIN_PAGE: &str = "neutral/plain_page";
const PAGE_A_PAGE: &str = "neutral/page_a";
/// A threshold the dimmed badge reaches with no allowance, above the template's flat-field floor
/// (about 0.57) and below its score on the frame (about 0.88).
const LOW_THRESHOLD: f64 = 0.75;
/// How far above the badge's score the tight package's threshold lies: past an allowance of 20,
/// within one of 30.
const SHORTFALL: f64 = 0.024;

/// The five forms of the three Lab2 verbs that judge the Runtime's frames on the Lab's side, each by
/// its words before `--capture`: `do --capture --dry-run` of the badge, `ensure --capture` to page
/// A with and without `--dry-run`, and `wait --capture` for the entry page and for a stable badge,
/// none of them given a wait.
const FORMS: [&[&str]; 5] = [
    &["do", BADGE, "--dry-run"],
    &["ensure", "--to", PAGE_A_PAGE, "--dry-run"],
    &[
        "ensure",
        "--to",
        PAGE_A_PAGE,
        "--step-timeout-ms",
        "10000",
        "--poll-ms",
        "0",
    ],
    &["wait", "--page", ENTRY_PAGE, "--timeout-ms", "0"],
    &["wait", "--stable", BADGE, "--timeout-ms", "0"],
];

/// What each of [`FORMS`] is refused with when the badge falls short of its threshold: the badge
/// not visible; the page that forbids the badge, from which no route leads to page A (planned and
/// pressed); no arrival at the entry page; no stable badge.
const REFUSED: [&str; 5] = [
    "target_not_visible",
    "validation_failed",
    "validation_failed",
    "wait_timeout",
    "stable_target_not_visible",
];

/// Two forms that pass when the badge falls short of its threshold: `do` of the button, planned on
/// the page that forbids the badge, and `wait` for that page.
const PASSING: [&[&str]; 2] = [
    &["do", "ui/button", "--dry-run"],
    &["wait", "--page", PLAIN_PAGE, "--timeout-ms", "0"],
];

/// The badge's pixels, TPL-OFFLINE's: one bright pixel in four on a nearly black ground, a sparse
/// pattern whose flat-field score (about 0.52) admits a `ccorr_normed` threshold from about 0.57
/// up. `dimmed` takes its right half to three tenths of its brightness.
fn badge(dimmed: bool) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..BADGE_HEIGHT {
        for x in 0..BADGE_WIDTH {
            let pixel = if (x + 3 * y) % 4 == 0 {
                [
                    (200 + (x * 7 + y * 5) % 50) as u8,
                    (180 + (x * 3 + y * 11) % 60) as u8,
                    (160 + (x * 13 + y * 2) % 80) as u8,
                ]
            } else {
                [3, 3, 3]
            };
            if dimmed && x >= BADGE_WIDTH / 2 {
                pixels.extend(pixel.map(|value| (u16::from(value) * 3 / 10) as u8));
            } else {
                pixels.extend_from_slice(&pixel);
            }
        }
    }
    pixels
}

/// `pixels` (RGB, row by row) as a PNG of `width` x `height`.
fn png(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

/// A frame's pixels: black, `page`'s marker at (0, 0), the button at (1, 0), the dimmed badge at
/// [`BADGE_AT`] and the capture's `number` in the last pixel, far from every target.
fn frame_pixels(page: [u8; 3], number: usize) -> Vec<u8> {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    let mut put = |x: u32, y: u32, rgb: &[u8]| {
        let start = ((y * WIDTH + x) * 3) as usize;
        pixels[start..start + 3].copy_from_slice(rgb);
    };
    put(0, 0, &page);
    put(1, 0, &BUTTON);
    let icon = badge(true);
    for y in 0..BADGE_HEIGHT {
        for x in 0..BADGE_WIDTH {
            let start = ((y * BADGE_WIDTH + x) * 3) as usize;
            put(BADGE_AT.0 + x, BADGE_AT.1 + y, &icon[start..start + 3]);
        }
    }
    put(WIDTH - 1, HEIGHT - 1, &[(number % 256) as u8; 3]);
    pixels
}

/// The recognition pack, the page set and the navigation: the pages told apart by the frame's
/// first pixel and the badge (`entry_page` requires the badge, `plain_page` forbids it, `page_a`
/// has its own marker); the button `ui/button` on the second pixel; the badge template, undimmed,
/// at `threshold`, searched around the badge, its click the badge's box; one route, from the entry
/// page to page A, which taps the button.
fn declarations(threshold: f64) -> (Value, Value, Value) {
    let colour = |id: &str, x: i32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let mut button = colour("ui/button", 1, BUTTON);
    button["click"] = json!({"x": 1, "y": 0, "width": 1, "height": 1});
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/entry_page", 0, ENTRY),
            colour("page/page_a", 0, PAGE_A),
            button,
            {"type": "template", "id": BADGE, "template_path": BADGE_ASSET,
             "region": {"x": 16, "y": 0, "width": 16, "height": 12}, "threshold": threshold,
             "click": {"x": 16, "y": 0, "width": 8, "height": 6}}
        ]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": ENTRY_PAGE, "required": ["page/entry_page", BADGE]},
        {"id": PLAIN_PAGE, "required": ["page/entry_page"], "forbidden": [BADGE]},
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
            "click": {"kind": "rect", "x": 1, "y": 0, "width": 1, "height": 1}
        }],
        "destructive_actions": []
    });
    (pack, pages, navigation)
}

/// The package of [`declarations`] at `threshold`, as a `.zip`'s bytes.
fn package_bytes(threshold: f64) -> Vec<u8> {
    let (pack, pages, navigation) = declarations(threshold);
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "goal": "neutral fixture",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "entry_page",
        "target_page": "page_a",
        "operations": [{
            "id": "press_button",
            "purpose": "neutral fixture",
            "from": "entry_page",
            "to": "page_a",
            "click": {"kind": "point", "x": 1, "y": 0},
            "guard": {
                "page_id": "entry_page",
                "target_id": "ui/button",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "ui/button"
            }
        }]
    });
    let encoded = |value: &Value| serde_json::to_vec(value).expect("JSON");
    let entries = [
        (
            "control.json".to_owned(),
            encoded(&json!({"game": "neutral", "server": "test", "entry_task_id": "task"})),
        ),
        (
            "resources/manifest.json".to_owned(),
            encoded(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            encoded(&task),
        ),
        (
            format!("resources/{BADGE_ASSET}"),
            png(BADGE_WIDTH, BADGE_HEIGHT, badge(false)),
        ),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            encoded(&pack),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            encoded(&pages),
        ),
        (
            "resources/navigation/neutral.test.navigation.json".to_owned(),
            encoded(&navigation),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(path.as_str(), options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// What the fake instance was asked to do: its captures, numbered from 1, and its taps. Before a
/// tap it shows the entry page, after one page A.
#[derive(Default)]
struct FakeScreen {
    captures: AtomicUsize,
    taps: AtomicUsize,
}

impl FakeScreen {
    /// The entry page again, both counts from zero.
    fn reset(&self) {
        self.captures.store(0, Ordering::SeqCst);
        self.taps.store(0, Ordering::SeqCst);
    }

    fn captures(&self) -> usize {
        self.captures.load(Ordering::SeqCst)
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
        let page = if self.screen.taps() > 0 {
            PAGE_A
        } else {
            ENTRY
        };
        Frame::from_pixels(
            WIDTH,
            HEIGHT,
            frame_pixels(page, number),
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
        Err(DeviceError::fatal("the TPL-LIVE fake instance only taps"))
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
        Err(DeviceError::fatal("the TPL-LIVE fake instance only taps"))
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the TPL-LIVE fake instance only taps"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the TPL-LIVE fake instance only taps"))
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
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<tpl-live-test>"))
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
            "the TPL-LIVE fake instance controls no application",
        ))
    }
}

/// The instance's configuration key of its template allowance,
/// `instance.<instance id>.execution.template_allowance_milli`.
fn allowance_key(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => format!("instance.{text}.execution.template_allowance_milli"),
        other => panic!("an instance id is a string: {other}"),
    }
}

/// A Runtime host over the fake instance, its state root the Lab's, no recording session, a Lab
/// configuration that names an adb file (`recover` reads the instance's device, and so no adb is
/// looked for), and a directory for the packages. The fields drop in order: the host first, the
/// environment lock last.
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
    /// With `file`, the host's configuration names that template allowance for the instance, as
    /// its entry's `execution.template_allowance_milli` does; without it the host has no
    /// configuration, and the instance no allowance.
    fn new(file: Option<i64>) -> Self {
        let guard = env_lock();
        let app_env = set_isolated_app_env();
        set_missing_config_env();
        unsafe {
            env::remove_var(SESSION_STATE_ENV);
        }
        let runtime = TempDir::new().expect("Runtime state root");
        let runtime_env = use_runtime_state_root(runtime.path());
        let files = TempDir::new().expect("test files");
        let adb = files
            .path()
            .join(if cfg!(windows) { "adb.exe" } else { "adb" });
        fs::write(&adb, b"test adb placeholder").expect("the adb placeholder");
        set_config_env(files.path().join("config.json"));
        write_user_config(&UserConfig {
            adb_path: Some(adb.display().to_string()),
            ..Default::default()
        })
        .expect("the Lab configuration");
        let screen = Arc::new(FakeScreen::default());
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let mut config = RuntimeHostConfig::new(runtime.path(), b"actinglab-tpl-live-test");
        if let Some(milli) = file {
            config = config.with_config_manifest(RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters: vec![ConfigParameter {
                    key: allowance_key(instance_id),
                    value: FactScalar::Integer(milli),
                    source: ConfigParameterSource::Explicit,
                    settable: true,
                }],
            });
        }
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

    /// A Lab client of the Runtime.
    fn client(&self) -> RuntimeClient {
        RuntimeClient::connect(lab_client_config(self.runtime.path())).expect("Runtime client")
    }

    /// An instruction that sets the instance's template allowance to `milli`, or clears it.
    fn instruct(&self, milli: Option<i64>) {
        let change = ConfigSettingChange {
            key: allowance_key(self.instance_id),
            value: milli.map(|milli| json!(milli)),
        };
        if let Err(error) = self.client().configure_settings(vec![change], None) {
            panic!("the instruction {milli:?} was refused: {error}");
        }
    }

    /// The package of the badge at `threshold`, written as `<name>.zip`: its path.
    fn package(&self, name: &str, threshold: f64) -> String {
        let path = self.files.path().join(format!("{name}.zip"));
        fs::write(&path, package_bytes(threshold)).expect("write the package");
        path.display().to_string()
    }

    /// The badge's score on the fake's frame, as offline `recognize` reads it on a saved copy of
    /// the frame from a package whose threshold it reaches.
    #[track_caller]
    fn badge_score(&self) -> f64 {
        let scene = self.files.path().join("scene.png");
        fs::write(&scene, png(WIDTH, HEIGHT, frame_pixels(ENTRY, 0))).expect("the saved frame");
        let scene = scene.display().to_string();
        let low = self.package("low", LOW_THRESHOLD);
        let line = [
            "--json",
            "recognize",
            "--target",
            BADGE,
            "--scene",
            scene.as_str(),
            "--zip",
            low.as_str(),
        ];
        let answer = data(&run_cli(line, true), "recognize");
        assert_eq!(answer["passed"], json!(true), "{answer}");
        let score = answer["template"]["score"].as_f64().expect("a score");
        assert!(
            score > LOW_THRESHOLD && score < 0.95,
            "the dimmed badge scores {score}"
        );
        score
    }

    /// `words` with `--capture` for the instance, run against the Runtime with `--json`, the whole
    /// answer (`--pretty`) and `package`, on the entry page.
    fn run(&self, words: &[&str], package: &str) -> CliResult {
        self.run_as(ALIAS, words, package)
    }

    /// [`Live::run`] for the instance `alias`.
    fn run_as(&self, alias: &str, words: &[&str], package: &str) -> CliResult {
        self.screen.reset();
        let mut line = vec!["--json", "--instance", alias];
        line.extend_from_slice(words);
        line.extend(["--capture", "--pretty", "--zip", package]);
        run_cli(line, true)
    }

    /// `recover --capture`, planned (`--dry-run`), to page A for the instance `alias`, its pack,
    /// pages and navigation [`declarations`] at `threshold` written as loose files, on the entry
    /// page.
    fn recover(&self, alias: &str, threshold: f64) -> CliResult {
        let root = self.files.path().join("legacy");
        let asset = root.join(BADGE_ASSET);
        fs::create_dir_all(asset.parent().expect("the asset's folder")).expect("the folders");
        fs::write(asset, png(BADGE_WIDTH, BADGE_HEIGHT, badge(false))).expect("the badge");
        let (pack, pages, navigation) = declarations(threshold);
        let write = |name: &str, value: &Value| {
            let path = root.join(name);
            fs::write(&path, serde_json::to_vec(value).expect("JSON")).expect("a loose file");
            path.display().to_string()
        };
        let pack = write("pack.json", &pack);
        let pages = write("pages.json", &pages);
        let navigation = write("navigation.json", &navigation);
        let root = root.display().to_string();
        self.screen.reset();
        let line = [
            "--json",
            "--dry-run",
            "--instance",
            alias,
            "session",
            "recover",
            "--capture",
            "--pack",
            pack.as_str(),
            "--pack-root",
            root.as_str(),
            "--pages",
            pages.as_str(),
            "--navigation",
            navigation.as_str(),
            "--to",
            PAGE_A_PAGE,
        ];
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

/// The answer is a refusal with no data; its code, its text and its details.
#[track_caller]
fn refused(result: &CliResult, what: &str) -> (String, String, Value) {
    let shown = result.envelope_json();
    assert_ne!(result.exit_code(), 0, "{what}: {shown}");
    assert!(result.envelope.data.is_none(), "{what}: {shown}");
    let error = result
        .envelope
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("{what} was not refused: {shown}"));
    (
        error.code.clone(),
        error.message.clone(),
        error.details.clone().unwrap_or(Value::Null),
    )
}

/// The members of a JSON object, in order.
fn members(value: &Value) -> Vec<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("not a JSON object: {value}"))
        .keys()
        .cloned()
        .collect()
}

/// On `live`'s instance every one of [`FORMS`] with the tight package `tight`, and `recover` over
/// its loose files at `threshold`, is refused as without an allowance: [`REFUSED`] in order, the
/// routes and `recover` from the page that forbids the badge (`recovery_route_missing`), nothing
/// pressed and no allowance named. Their codes and texts, `recover`'s last.
#[track_caller]
fn fails_as_without(live: &Live, tight: &str, threshold: f64) -> Vec<(String, String)> {
    let mut refusals = Vec::new();
    for (words, expected) in FORMS.into_iter().zip(REFUSED) {
        let result = live.run(words, tight);
        let shown = result.envelope_json();
        let (code, message, _) = refused(&result, &format!("{words:?}"));
        assert_eq!(code, expected, "{words:?}: {shown}");
        assert_eq!(live.screen.taps(), 0, "{words:?}: nothing pressed: {shown}");
        assert!(!shown.contains("allowance"), "{words:?}: {shown}");
        refusals.push((code, message));
    }
    for (code, message) in &refusals[1..3] {
        assert!(message.contains(PLAIN_PAGE), "{code}: {message}");
    }
    let result = live.recover(ALIAS, threshold);
    let shown = result.envelope_json();
    let (code, message, _) = refused(&result, "recover --capture");
    assert_eq!(code, "recovery_route_missing", "{shown}");
    assert!(message.contains(PLAIN_PAGE), "{shown}");
    assert!(!shown.contains("allowance"), "{shown}");
    refusals.push((code, message));
    refusals
}

/// The answers of [`PASSING`] on `live`'s instance with `tight`, each on the page that forbids the
/// badge.
#[track_caller]
fn passing_answers(live: &Live, tight: &str) -> Vec<Value> {
    PASSING
        .into_iter()
        .map(|words| {
            let answer = data(&live.run(words, tight), &format!("{words:?}"));
            assert_eq!(answer["page"], PLAIN_PAGE, "{words:?}: {answer}");
            answer
        })
        .collect()
}

#[test]
fn tpl_live_t1_each_live_form_fails_without_and_passes_on_an_instance_of_thirty() {
    // An instance whose configuration names no allowance: every form fails as before.
    let live = Live::new(None);
    let threshold = live.badge_score() + SHORTFALL;
    let tight = live.package("tight", threshold);
    fails_as_without(&live, &tight, threshold);
    live.close();

    // The same frame and template on an instance whose configuration names 30: every form passes,
    // by the allowance alone, and names it.
    let live = Live::new(Some(30));
    let tight = live.package("tight", threshold);
    let reached = json!({"allowance_milli": 30, "reached": "allowance"});

    let planned = data(&live.run(FORMS[0], &tight), "do --capture --dry-run");
    assert_eq!(planned["state"], "planned", "{planned}");
    assert_eq!(planned["page"], ENTRY_PAGE, "{planned}");
    assert_eq!(planned["guard_result"]["passed"], true, "{planned}");
    let template = &planned["guard_result"]["evaluation"]["template"];
    assert_eq!(template["allowance"], reached, "{planned}");
    let score = template["score"].as_f64().expect("a score");
    let declared = template["threshold"].as_f64().expect("a threshold");
    assert!(
        score < declared,
        "the declared threshold is kept: {planned}"
    );
    assert_eq!(planned[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{planned}");
    assert_eq!(live.screen.taps(), 0, "{planned}");

    let route = data(&live.run(FORMS[1], &tight), "ensure --capture --dry-run");
    assert_eq!(route["state"], "planned", "{route}");
    assert_eq!(route["page"], ENTRY_PAGE, "{route}");
    assert_eq!(route["route"][0]["id"], "open_page_a", "{route}");
    assert_eq!(route[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{route}");
    assert_eq!(live.screen.taps(), 0, "{route}");

    let arrived = data(&live.run(FORMS[2], &tight), "ensure --capture");
    assert_eq!(arrived["state"], "arrived", "{arrived}");
    assert_eq!(arrived["from"], ENTRY_PAGE, "{arrived}");
    assert_eq!(arrived["page"], PAGE_A_PAGE, "{arrived}");
    assert_eq!(arrived[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{arrived}");
    assert_eq!(live.screen.taps(), 1, "the route's one tap: {arrived}");

    let waited = data(&live.run(FORMS[3], &tight), "wait --capture --page");
    assert_eq!(waited["state"], "arrived", "{waited}");
    assert_eq!(waited["page"], ENTRY_PAGE, "{waited}");
    assert_eq!(waited[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{waited}");

    let stable = data(&live.run(FORMS[4], &tight), "wait --capture --stable");
    assert_eq!(stable["state"], "stable", "{stable}");
    assert_eq!(
        stable["evaluation"]["template"]["allowance"], reached,
        "{stable}"
    );
    assert_eq!(stable[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{stable}");

    let recovered = data(&live.recover(ALIAS, threshold), "recover --capture");
    assert_eq!(recovered["status"], "planned", "{recovered}");
    assert_eq!(recovered["from"], ENTRY_PAGE, "{recovered}");
    assert_eq!(recovered["route"][0]["id"], "open_page_a", "{recovered}");
    assert_eq!(
        recovered[TEMPLATE_ALLOWANCE_MEMBER],
        json!(30),
        "{recovered}"
    );
    assert_eq!(live.screen.taps(), 0, "{recovered}");
    live.close();
}

#[test]
fn tpl_live_t2_an_instance_of_zero_answers_as_one_without() {
    // Without an allowance: the refusals, and the answers of two forms that pass.
    let live = Live::new(None);
    let threshold = live.badge_score() + SHORTFALL;
    let tight = live.package("tight", threshold);
    let without = fails_as_without(&live, &tight, threshold);
    let passed_without = passing_answers(&live, &tight);
    live.close();

    // An instance whose configuration names 0: the same refusals and the same members, and no
    // answer names an allowance.
    let live = Live::new(Some(0));
    let tight = live.package("tight", threshold);
    assert_eq!(fails_as_without(&live, &tight, threshold), without);
    let passed = passing_answers(&live, &tight);
    for ((words, before), after) in PASSING.into_iter().zip(&passed_without).zip(&passed) {
        assert_eq!(members(after), members(before), "{words:?}: {after}");
        assert_eq!(after["state"], before["state"], "{words:?}: {after}");
        assert!(
            after.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
            "{words:?}: {after}"
        );
        let text = serde_json::to_string(after).expect("JSON");
        assert!(!text.contains("allowance"), "{words:?}: {text}");
    }
    live.close();
}

/// A snapshot of the Runtime's facts holding `records`.
fn snapshot(records: Vec<RuntimeFactRecord>) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        schema_version: "neutral".to_owned(),
        ledger_position: 1,
        taken_at_unix_ms: 1,
        snapshot_id: 1,
        part: 1,
        parts: 1,
        records,
    }
}

/// The Runtime's fact of the instance whose registry id is `id`,
/// `config.parameters.instance.<instance id>` (Workflow #515 INSTANCE-FACTS), holding `rows`.
fn instance_section(id: &str, rows: Vec<BTreeMap<String, FactScalar>>) -> RuntimeFactRecord {
    RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: config_instance_parameters_fact_key(id),
        value: FactValue::RecordList(rows),
        observed_at_unix_ms: 1,
        source: OriginModule::Runtime,
        ttl_ms: None,
    }
}

/// One row of an instance's `config.parameters.instance.<instance id>`: `key` explicit and
/// settable at `value`.
fn parameter_row(key: &str, value: FactScalar) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        ("key".to_owned(), FactScalar::String(key.to_owned())),
        ("value".to_owned(), value),
        (
            "source".to_owned(),
            FactScalar::String(ConfigParameterSource::Explicit.as_str().to_owned()),
        ),
        ("settable".to_owned(), FactScalar::Boolean(true)),
    ])
}

/// The registry id of the instance the reading is asked for, and another's.
const INSTANCE: &str = "instance_0123456789abcdef0123456789abcdef";
const OTHER_INSTANCE: &str = "instance_fedcba9876543210fedcba9876543210";

/// The reading of the allowance of [`INSTANCE`] from a snapshot holding `records`, in thousandths.
fn read(records: Vec<RuntimeFactRecord>) -> Result<u32, actingcommand_contract::outcome::Outcome> {
    actingcommand_lab::instance_template_allowance(&snapshot(records), INSTANCE)
        .map(|allowance| allowance.milli())
}

#[test]
fn tpl_live_t3_an_allowance_that_cannot_be_read_refuses_the_form() {
    let key = format!("instance.{INSTANCE}.execution.template_allowance_milli");
    let other = format!("instance.{OTHER_INSTANCE}.execution.template_allowance_milli");

    // No fact, or no row of the instance (another instance's fact only, Workflow #515
    // INSTANCE-FACTS: each instance's rows are its own fact): none, as the Runtime has none then.
    assert_eq!(read(Vec::new()).ok(), Some(0));
    let others = instance_section(
        OTHER_INSTANCE,
        vec![parameter_row(&other, FactScalar::Integer(30))],
    );
    assert_eq!(read(vec![others]).ok(), Some(0));
    // The instance's row in its own fact, beside another instance's: its value.
    let records = vec![
        instance_section(
            OTHER_INSTANCE,
            vec![parameter_row(&other, FactScalar::Integer(20))],
        ),
        instance_section(INSTANCE, vec![parameter_row(&key, FactScalar::Integer(30))]),
    ];
    assert_eq!(read(records).ok(), Some(30));

    // A fact that is no record list, and a row that does not read back as a parameter row.
    let mut no_list = instance_section(INSTANCE, Vec::new());
    no_list.value = FactValue::Integer(30);
    let mut no_source = parameter_row(&key, FactScalar::Integer(30));
    assert!(no_source.remove("source").is_some());
    for (case, records) in [
        ("no record list", vec![no_list]),
        (
            "a row without its source",
            vec![instance_section(INSTANCE, vec![no_source])],
        ),
    ] {
        let refusal = read(records).expect_err(case);
        assert_eq!(
            refusal.code().as_str(),
            "invalid_fact_snapshot_record",
            "{case}"
        );
    }

    // A value of another type, and one past the key's range: the configuration's own refusal.
    let word = instance_section(
        INSTANCE,
        vec![parameter_row(&key, FactScalar::String("thirty".to_owned()))],
    );
    let refusal = read(vec![word]).expect_err("a word");
    assert_eq!(refusal.code().as_str(), "config_value_invalid");
    assert_eq!(refusal.value("config_key"), Some(&json!(key)));
    assert_eq!(
        refusal.value("config_value_problem"),
        Some(&json!("wrong_type"))
    );
    let past = instance_section(INSTANCE, vec![parameter_row(&key, FactScalar::Integer(81))]);
    let refusal = read(vec![past]).expect_err("81");
    assert_eq!(refusal.code().as_str(), "config_value_invalid");
    assert_eq!(refusal.value("config_key"), Some(&json!(key)));
    assert_eq!(
        refusal.value("config_value_problem"),
        Some(&json!("out_of_range"))
    );
    assert_eq!(refusal.value("range_min"), Some(&json!(0)));
    assert_eq!(refusal.value("range_max"), Some(&json!(80)));

    // An alias the Runtime has not registered has no allowance to read: every form is refused
    // before anything is captured.
    let live = Live::new(Some(30));
    let threshold = live.badge_score() + SHORTFALL;
    let tight = live.package("tight", threshold);
    for words in FORMS {
        let result = live.run_as(UNREGISTERED, words, &tight);
        let (code, _, _) = refused(&result, &format!("{words:?}"));
        assert_eq!(
            code,
            "instance_not_found",
            "{words:?}: {}",
            result.envelope_json()
        );
        assert_eq!(live.screen.captures(), 0, "{words:?}: nothing captured");
    }
    let result = live.recover(UNREGISTERED, threshold);
    let (code, _, _) = refused(&result, "recover --capture");
    assert_eq!(code, "instance_not_found", "{}", result.envelope_json());
    assert_eq!(live.screen.captures(), 0, "recover: nothing captured");
    live.close();
}

#[test]
fn tpl_live_t4_a_capture_form_refuses_an_explicit_allowance() {
    let live = Live::new(Some(30));
    let package = live.package("low", LOW_THRESHOLD);
    for words in FORMS {
        let mut given = words.to_vec();
        given.extend([TEMPLATE_ALLOWANCE_FLAG, "30"]);
        let result = live.run(&given, &package);
        let shown = result.envelope_json();
        let (code, _, details) = refused(&result, &format!("{words:?}"));
        assert_eq!(code, "validation_failed", "{words:?}: {shown}");
        assert_eq!(
            (&details["argument"], &details["argument_problem"]),
            (&json!(TEMPLATE_ALLOWANCE_FLAG), &json!("conflicting")),
            "{words:?}: {shown}"
        );
        assert_eq!(live.screen.captures(), 0, "{words:?}: nothing captured");
    }
    live.close();
}

#[test]
fn tpl_live_t5_the_forms_follow_the_instruction_in_effect() {
    let live = Live::new(Some(0));
    let threshold = live.badge_score() + SHORTFALL;
    let tight = live.package("tight", threshold);
    let wait = FORMS[3];

    // The file's 0: the entry page is not seen.
    let (code, _, _) = refused(&live.run(wait, &tight), "wait under the file's 0");
    assert_eq!(code, "wait_timeout");

    // An instruction of 30: the wait arrives and the plan is made, each naming 30.
    live.instruct(Some(30));
    let waited = data(&live.run(wait, &tight), "wait under the instruction");
    assert_eq!(waited["state"], "arrived", "{waited}");
    assert_eq!(waited[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{waited}");
    let planned = data(&live.run(FORMS[0], &tight), "do under the instruction");
    assert_eq!(planned["state"], "planned", "{planned}");
    assert_eq!(planned[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{planned}");

    // Cleared: the file's 0 again.
    live.instruct(None);
    let result = live.run(wait, &tight);
    let shown = result.envelope_json();
    let (code, _, _) = refused(&result, "wait once the instruction is cleared");
    assert_eq!(code, "wait_timeout", "{shown}");
    assert!(!shown.contains(TEMPLATE_ALLOWANCE_MEMBER), "{shown}");
    live.close();
}
