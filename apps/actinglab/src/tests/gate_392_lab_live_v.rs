// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 (0.12.139; the coordinator's rulings of 12-06, item 9; `contracts/runtime-config.md`,
// "Template variants", "Live"; `contracts/lab-operations.json`, the rows `do`, `ensure`, `wait` and
// `recover`): the Lab's forms that take their frames through the Runtime and judge templates on
// them themselves, `do --capture --dry-run`, `ensure --capture` with and without `--dry-run`, `wait
// --capture` and `recover --capture`, read each template for the instance's template variants in
// effect, read from the Runtime's configuration with its template allowance, as its runs read them.
// - `lab_live_v1_each_form_reads_the_instances_variant_and_follows_the_instruction`: one frame
//   whose badge the package's template does not find (its threshold above the template's score
//   there, as offline `recognize` reads it) and its variant `phone` does (the frame's own badge).
//   On an instance that names no variant each form fails: the badge is not visible, the page is the
//   one that forbids the badge, so no route leads on and the wait for the page that requires it
//   ends; once an instruction names `phone` each form passes, by the variant alone: the plan is
//   made, the route is planned and pressed once, the waits arrive and `recover` plans; once the
//   instruction is cleared each fails as before, with the same codes and texts.
// - `lab_live_v2_an_instance_without_variants_answers_as_before`: on an instance that names none,
//   the package that carries the variant answers as the same package without it: every refusal
//   with the same code and text, and two forms that pass with the same members, state and page.
// - `lab_live_v3_the_variants_are_read_as_the_runtime_holds_them`: the reading takes a fact without
//   the instance's row (as a Runtime that does not know the key, before `actingd-config` 47, holds
//   none) as none, and the row's names in order; it refuses, never reading them as none, a
//   fact of the instance (`config.parameters.instance.<instance id>`, Workflow #515
//   INSTANCE-FACTS) that is no record list, a row that does not read back, a value
//   that is no list, an empty list, a name that breaks the rule and a name written twice.
// A Runtime host runs in the test over one fake instance whose 64 x 16 frames show the entry page's
// marker (page A's once it was tapped), a button and the patterned badge of TPL-LIVE's gate with
// its right half dimmed, and the capture's number in the last pixel. The package, its loose files
// for `recover` and the frames are synthetic and neutral. No device, no OCR model; the forms are
// given no wait, so nothing sleeps.

use super::*;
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
/// The variant that holds the frame's own badge.
const VARIANT: &str = "phone";
/// The page that requires the badge beside the entry marker.
const ENTRY_PAGE: &str = "neutral/entry_page";
/// The page that has the entry marker and forbids the badge.
const PLAIN_PAGE: &str = "neutral/plain_page";
const PAGE_A_PAGE: &str = "neutral/page_a";
/// The badge's threshold: above the template's score on the frame (TPL-LIVE's gate reads it below
/// 0.95), below the variant's, which is the frame's badge itself.
const TIGHT: f64 = 0.95;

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

/// What each of [`FORMS`] is refused with when the badge is not found: the badge not visible; the
/// page that forbids the badge, from which no route leads to page A (planned and pressed); no
/// arrival at the entry page; no stable badge.
const REFUSED: [&str; 5] = [
    "target_not_visible",
    "validation_failed",
    "validation_failed",
    "wait_timeout",
    "stable_target_not_visible",
];

/// Two forms that pass when the badge is not found: `do` of the button, planned on the page that
/// forbids the badge, and `wait` for that page.
const PASSING: [&[&str]; 2] = [
    &["do", "ui/button", "--dry-run"],
    &["wait", "--page", PLAIN_PAGE, "--timeout-ms", "0"],
];

/// The badge's pixels, TPL-LIVE's: one bright pixel in four on a nearly black ground. `dimmed` takes
/// its right half to three tenths of its brightness, as the frames show it.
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
/// at [`TIGHT`], searched around the badge, its click the badge's box; one route, from the entry
/// page to page A, which taps the button.
fn declarations() -> (Value, Value, Value) {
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
             "region": {"x": 16, "y": 0, "width": 16, "height": 12}, "threshold": TIGHT,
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

/// The package of [`declarations`] as a `.zip`'s bytes; with `variant`, it also carries the badge
/// as the frames show it under the variant [`VARIANT`]
/// (`resources/template_variants/phone/<template_path>`).
fn package_bytes(variant: bool) -> Vec<u8> {
    let (pack, pages, navigation) = declarations();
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
    let mut entries = vec![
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
    if variant {
        entries.push((
            format!("resources/template_variants/{VARIANT}/{BADGE_ASSET}"),
            png(BADGE_WIDTH, BADGE_HEIGHT, badge(true)),
        ));
    }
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
        Err(DeviceError::fatal("the variant fake instance only taps"))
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
        Err(DeviceError::fatal("the variant fake instance only taps"))
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the variant fake instance only taps"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the variant fake instance only taps"))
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
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<lab-live-variant-test>"))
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
            "the variant fake instance controls no application",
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

/// A Runtime host over the fake instance, its state root the Lab's, no recording session, a Lab
/// configuration that names an adb file (`recover` reads the instance's device, and so no adb is
/// looked for), and a directory for the packages. Its configuration names the instance's template
/// allowance, 0 (which judges as none), so that an instruction may set its template variants, of
/// which it names none. The fields drop in order: the host first, the environment lock last.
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
    fn new() -> Self {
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
        let config = RuntimeHostConfig::new(runtime.path(), b"actinglab-lab-live-variant-test")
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

    /// An instruction that sets the instance's template variants to `names`, or clears them.
    fn instruct(&self, names: Option<&[&str]>) {
        let change = ConfigSettingChange {
            key: instance_key(self.instance_id, "execution.template_variants"),
            value: names.map(|names| json!(names)),
        };
        let client =
            RuntimeClient::connect(lab_client_config(self.runtime.path())).expect("Runtime client");
        if let Err(error) = client.configure_settings(vec![change], None) {
            panic!("the instruction {names:?} was refused: {error}");
        }
    }

    /// The package, with the variant or not, written as `<name>.zip`: its path.
    fn package(&self, name: &str, variant: bool) -> String {
        let path = self.files.path().join(format!("{name}.zip"));
        fs::write(&path, package_bytes(variant)).expect("write the package");
        path.display().to_string()
    }

    /// The badge as offline `recognize` reads it on a saved copy of the frame from `package` (no
    /// instance, so the template itself): whether it passed, and its score.
    #[track_caller]
    fn badge_offline(&self, package: &str) -> (bool, f64) {
        let scene = self.files.path().join("scene.png");
        fs::write(&scene, png(WIDTH, HEIGHT, frame_pixels(ENTRY, 0))).expect("the saved frame");
        let scene = scene.display().to_string();
        let line = [
            "--json",
            "recognize",
            "--target",
            BADGE,
            "--scene",
            scene.as_str(),
            "--zip",
            package,
        ];
        let answer = data(&run_cli(line, true), "recognize");
        let passed = answer["passed"].as_bool().expect("a verdict");
        let score = answer["template"]["score"].as_f64().expect("a score");
        (passed, score)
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

    /// `recover --capture`, planned (`--dry-run`), to page A, its pack, pages and navigation
    /// [`declarations`] written as loose files below `<name>/`, with the variant's image there too
    /// when `variant`, on the entry page.
    fn recover(&self, name: &str, variant: bool) -> CliResult {
        let root = self.files.path().join(name);
        let mut images = vec![(root.join(BADGE_ASSET), badge(false))];
        if variant {
            images.push((
                root.join("template_variants")
                    .join(VARIANT)
                    .join(BADGE_ASSET),
                badge(true),
            ));
        }
        for (path, pixels) in images {
            fs::create_dir_all(path.parent().expect("the image's folder")).expect("the folders");
            fs::write(path, png(BADGE_WIDTH, BADGE_HEIGHT, pixels)).expect("the badge");
        }
        let (pack, pages, navigation) = declarations();
        let write = |file: &str, value: &Value| {
            let path = root.join(file);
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
            ALIAS,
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

/// The answer is a refusal with no data; its code and its text.
#[track_caller]
fn refused(result: &CliResult, what: &str) -> (String, String) {
    let shown = result.envelope_json();
    assert_ne!(result.exit_code(), 0, "{what}: {shown}");
    assert!(result.envelope.data.is_none(), "{what}: {shown}");
    let error = result
        .envelope
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("{what} was not refused: {shown}"));
    (error.code.clone(), error.message.clone())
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

/// On `live`'s instance every one of [`FORMS`] with `package`, and `recover` over its loose files
/// below `name` (with the variant's image when `variant`), fails as when the badge is not found:
/// [`REFUSED`] in order, the routes and `recover` from the page that forbids the badge
/// (`recovery_route_missing`), nothing pressed. Their codes and texts, `recover`'s last.
#[track_caller]
fn fails_unfound(live: &Live, package: &str, name: &str, variant: bool) -> Vec<(String, String)> {
    let mut refusals = Vec::new();
    for (words, expected) in FORMS.into_iter().zip(REFUSED) {
        let result = live.run(words, package);
        let shown = result.envelope_json();
        let (code, message) = refused(&result, &format!("{words:?}"));
        assert_eq!(code, expected, "{words:?}: {shown}");
        assert_eq!(live.screen.taps(), 0, "{words:?}: nothing pressed: {shown}");
        refusals.push((code, message));
    }
    for (code, message) in &refusals[1..3] {
        assert!(message.contains(PLAIN_PAGE), "{code}: {message}");
    }
    let result = live.recover(name, variant);
    let shown = result.envelope_json();
    let (code, message) = refused(&result, "recover --capture");
    assert_eq!(code, "recovery_route_missing", "{shown}");
    assert!(message.contains(PLAIN_PAGE), "{shown}");
    refusals.push((code, message));
    refusals
}

#[test]
fn lab_live_v1_each_form_reads_the_instances_variant_and_follows_the_instruction() {
    let live = Live::new();
    let package = live.package("variant", true);
    // The fixture: on a saved copy of the frame the template itself is not found.
    let (passed, score) = live.badge_offline(&package);
    assert!(!passed && score < TIGHT, "the template scores {score}");

    // An instance that names no variant: every form fails, the badge unfound.
    let without = fails_unfound(&live, &package, "loose-without", true);

    // An instruction names the variant: every form finds the badge through it, and passes.
    live.instruct(Some(&[VARIANT][..]));
    let planned = data(&live.run(FORMS[0], &package), "do --capture --dry-run");
    assert_eq!(planned["state"], "planned", "{planned}");
    assert_eq!(planned["page"], ENTRY_PAGE, "{planned}");
    assert_eq!(planned["guard_result"]["passed"], true, "{planned}");
    let found = planned["guard_result"]["evaluation"]["template"]["score"]
        .as_f64()
        .expect("a score");
    assert!(found >= TIGHT, "the variant scores {found}: {planned}");
    assert_eq!(live.screen.taps(), 0, "{planned}");

    let route = data(&live.run(FORMS[1], &package), "ensure --capture --dry-run");
    assert_eq!(route["state"], "planned", "{route}");
    assert_eq!(route["page"], ENTRY_PAGE, "{route}");
    assert_eq!(route["route"][0]["id"], "open_page_a", "{route}");
    assert_eq!(live.screen.taps(), 0, "{route}");

    let arrived = data(&live.run(FORMS[2], &package), "ensure --capture");
    assert_eq!(arrived["state"], "arrived", "{arrived}");
    assert_eq!(arrived["from"], ENTRY_PAGE, "{arrived}");
    assert_eq!(arrived["page"], PAGE_A_PAGE, "{arrived}");
    assert_eq!(live.screen.taps(), 1, "the route's one tap: {arrived}");

    let waited = data(&live.run(FORMS[3], &package), "wait --capture --page");
    assert_eq!(waited["state"], "arrived", "{waited}");
    assert_eq!(waited["page"], ENTRY_PAGE, "{waited}");

    let stable = data(&live.run(FORMS[4], &package), "wait --capture --stable");
    assert_eq!(stable["state"], "stable", "{stable}");

    let recovered = data(&live.recover("loose-with", true), "recover --capture");
    assert_eq!(recovered["status"], "planned", "{recovered}");
    assert_eq!(recovered["from"], ENTRY_PAGE, "{recovered}");
    assert_eq!(recovered["route"][0]["id"], "open_page_a", "{recovered}");
    assert_eq!(live.screen.taps(), 0, "{recovered}");

    // The instruction cleared: every form fails again, as before it.
    live.instruct(None);
    assert_eq!(
        fails_unfound(&live, &package, "loose-cleared", true),
        without
    );
    live.close();
}

#[test]
fn lab_live_v2_an_instance_without_variants_answers_as_before() {
    let live = Live::new();
    let plain = live.package("plain", false);
    let carrying = live.package("carrying", true);

    // Every refusal: the same code and text with the package that carries the variant as with the
    // same package without it.
    assert_eq!(
        fails_unfound(&live, &carrying, "loose-carrying", true),
        fails_unfound(&live, &plain, "loose-plain", false)
    );

    // Two forms that pass: the same members, state and page.
    for words in PASSING {
        let before = data(&live.run(words, &plain), &format!("{words:?} without"));
        let after = data(&live.run(words, &carrying), &format!("{words:?} with"));
        assert_eq!(members(&after), members(&before), "{words:?}: {after}");
        assert_eq!(after["state"], before["state"], "{words:?}: {after}");
        assert_eq!(after["page"], PLAIN_PAGE, "{words:?}: {after}");
        assert_eq!(after["page"], before["page"], "{words:?}: {after}");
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

/// One row of an instance's `config.parameters.instance.<instance id>`: `key` set by an
/// instruction at `value`.
fn parameter_row(key: &str, value: FactScalar) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        ("key".to_owned(), FactScalar::String(key.to_owned())),
        ("value".to_owned(), value),
        (
            "source".to_owned(),
            FactScalar::String(ConfigParameterSource::Instruction.as_str().to_owned()),
        ),
        ("settable".to_owned(), FactScalar::Boolean(true)),
    ])
}

/// The registry id of the instance the reading is asked for, and another's.
const INSTANCE: &str = "instance_0123456789abcdef0123456789abcdef";
const OTHER_INSTANCE: &str = "instance_fedcba9876543210fedcba9876543210";

/// The reading of the variants of [`INSTANCE`] from a snapshot holding `records`.
fn read(
    records: Vec<RuntimeFactRecord>,
) -> Result<Vec<String>, actingcommand_contract::outcome::Outcome> {
    actingcommand_lab::instance_template_variants(&snapshot(records), INSTANCE)
}

/// A row of [`INSTANCE`]'s variants holding the JSON text `text`, as the Runtime records a list.
fn variants_row(text: &str) -> RuntimeFactRecord {
    instance_section(
        INSTANCE,
        vec![parameter_row(
            &format!("instance.{INSTANCE}.execution.template_variants"),
            FactScalar::String(text.to_owned()),
        )],
    )
}

#[test]
fn lab_live_v3_the_variants_are_read_as_the_runtime_holds_them() {
    let key = format!("instance.{INSTANCE}.execution.template_variants");
    let other = format!("instance.{OTHER_INSTANCE}.execution.template_variants");
    let allowance = format!("instance.{INSTANCE}.execution.template_allowance_milli");

    // No fact, and a fact without the instance's row (its allowance's, as a Runtime that does not
    // know the key holds them, or one whose instance names none) beside another instance's fact
    // with its variants (Workflow #515 INSTANCE-FACTS: each instance's rows are its own fact):
    // none.
    assert_eq!(read(Vec::new()).ok(), Some(Vec::new()));
    let own = instance_section(
        INSTANCE,
        vec![parameter_row(&allowance, FactScalar::Integer(30))],
    );
    let others = instance_section(
        OTHER_INSTANCE,
        vec![parameter_row(
            &other,
            FactScalar::String(r#"["phone"]"#.to_owned()),
        )],
    );
    assert_eq!(read(vec![own, others]).ok(), Some(Vec::new()));
    // The instance's row: its names, in order.
    assert_eq!(
        read(vec![variants_row(r#"["tablet","phone"]"#)]).ok(),
        Some(vec!["tablet".to_owned(), "phone".to_owned()])
    );

    // A fact that is no record list, and a row that does not read back as a parameter row.
    let mut no_list = instance_section(INSTANCE, Vec::new());
    no_list.value = FactValue::Integer(30);
    let mut no_source = parameter_row(&key, FactScalar::String(r#"["phone"]"#.to_owned()));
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

    // Values the key does not take: the configuration's own refusal, naming the key.
    for (text, problem) in [
        (r#""phone""#, "wrong_type"),
        ("[]", "out_of_range"),
        (r#"["Phone"]"#, "out_of_range"),
        (r#"["phone","phone"]"#, "duplicate_id"),
    ] {
        let refusal = read(vec![variants_row(text)]).expect_err(text);
        assert_eq!(refusal.code().as_str(), "config_value_invalid", "{text}");
        assert_eq!(refusal.value("config_key"), Some(&json!(key)), "{text}");
        assert_eq!(
            refusal.value("config_value_problem"),
            Some(&json!(problem)),
            "{text}"
        );
    }
}
