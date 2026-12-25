// SPDX-License-Identifier: AGPL-3.0-only

// STORE-FG-2 (0.12.29; design `rd-1029/design-store-fg.md` §2, §5 rows T1 to T9; Alice's ruling
// of 2026-10-29 10:1x and her questions 95 to 97, option A; register §1.209): a
// store update package's own run starts only when `store_foreground.allowed_application_ids`
// lists its store. Since 0.12.185 (the owner's decision of 12-24; the coordinator's rulings of
// 12-25 on the foreground gate, item 6) its store step's tap is an input as any other: the page
// and its proof on the frame decide it, and what is in front is never read, nor recorded by a
// direct run of an instance alone.
//
// - T1 to T5, the resource side's five realistic scenarios, end to end through the
//   contained-task port: the right listing; another application's listing; a sign-in page; the
//   update finishing and the game relaunched; no update needed. A completed run has the package's
//   outcome key: `updated` after its store tap (T1, T4), `not_needed` without one (T5).
// - T6: a store the list does not name ends the run `application_store_not_allowed` before any
//   capture or input.
// - T9: on a bound handset under `device_state.in_use_gate`, the declared store in front does
//   not hold a store run (`device_in_use`); it still holds an ordinary run.
// - T7 and T8, the refusals of every other input with the store in front, went with the gate; a
//   store run with something else in front throughout is `gate_fg_gate_removed`'s.
//
// A synthetic `neutral` game, 16 x 9 frames on the manual Runtime clock (every kernel wait moves
// it and returns at once, and so does every scripted capture, by a millisecond; T9 runs on the
// system clock, as RD-5b's handset tests do). Pixel 0 names the page, pixel 1 is the guard's
// ready flag (the fake's green), pixel 2 carries the text a fake OCR provider reads: the
// package's own listing, another listing, or nothing. The device shows segment `n` of a scene
// once `n` effects (inputs and application commands) happened, each segment's frames one per
// capture (the last repeating), and Android reports the segment's package in front. The store is
// a made-up id; the assigned application is the fake's `neutral.application`.

use super::gate_398_rd1b::{bound, resolved_handset};
use super::*;
use crate::codes::DeviceStateHostCode;
use actingcommand_contract::{
    APPLICATION_FOREGROUND_FACT_KEY, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_recognition_pack::OcrProviderTextBlock;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
/// The store the package declares.
pub(super) const STORE: &str = "test.store.alpha";
/// Another store, listed instead of [`STORE`] in T6.
const OTHER_STORE: &str = "test.store.beta";
/// The fake's assigned application.
const GAME: &str = "neutral.application";
const SERIAL: &str = "TESTSERIAL0429";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NOT_ALLOWED: &str = "application_store_not_allowed";
const ERROR_PAGE: &str = "contained_task_error_page_reached";
/// The package's outcome key when its store step tapped (the designated effect completed).
const UPDATED: &str = "updated";
/// The package's outcome key when no store step tapped.
const NOT_NEEDED: &str = "not_needed";

const DIALOG: [u8; 3] = [255, 0, 0];
const LISTING: [u8; 3] = [0, 0, 255];
const UPDATING: [u8; 3] = [255, 255, 0];
const DONE: [u8; 3] = [0, 255, 255];
const HOME: [u8; 3] = [255, 0, 255];
const SIGN_IN: [u8; 3] = [128, 128, 128];
/// Pixel 2 of the package's own listing, read as its title.
const OWN_TITLE: [u8; 3] = [10, 10, 10];
/// Pixel 2 of another application's listing, read as that listing's title.
const OTHER_TITLE: [u8; 3] = [20, 20, 20];
const BLANK: [u8; 3] = [0, 0, 0];
/// The ordinary package's pages (`neutral_contained_task_package`): `home`, then `terminal`.
const ORDINARY_HOME: [u8; 3] = [255, 0, 0];
const ORDINARY_TERMINAL: [u8; 3] = [0, 0, 255];

/// Reads the text pixel 2 shows: the package's own listing title, another listing's, or `blank`.
#[derive(Debug)]
pub(super) struct ListingText;

impl VisionProvider for ListingText {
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
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let width = usize::try_from(request.frame.width).expect("frame width");
        let x = usize::try_from(request.region.x).expect("region x");
        let y = usize::try_from(request.region.y).expect("region y");
        let at = (y * width + x) * 3;
        let text = match request.frame.rgb8_pixels.get(at..at + 3) {
            Some(rgb) if rgb == OWN_TITLE.as_slice() => "Neutral listing",
            Some(rgb) if rgb == OTHER_TITLE.as_slice() => "Another listing",
            _ => "blank",
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks: vec![OcrProviderTextBlock {
                text: text.to_owned(),
                rect: request.region,
                confidence: Some(0.99),
            }],
            confidence: Some(0.99),
            detection: None,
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

/// The pixels a screen shows: its page colour on pixel 0, its text on pixel 2.
pub(super) fn pixels(screen: &str) -> Vec<(usize, [u8; 3])> {
    let (page, text) = match screen {
        "dialog" => (DIALOG, BLANK),
        "listing" => (LISTING, OWN_TITLE),
        "another_listing" => (LISTING, OTHER_TITLE),
        "sign_in" => (SIGN_IN, BLANK),
        "updating" => (UPDATING, BLANK),
        "done" => (DONE, BLANK),
        "home" => (HOME, BLANK),
        other => panic!("unknown fixture screen {other}"),
    };
    vec![(0, page), (2, text)]
}

/// What the device shows once a number of effects happened: these screens, one per capture, the
/// last repeating, with `front` the package Android reports in front.
struct Segment {
    screens: &'static [&'static str],
    front: Option<&'static str>,
}

const fn segment(screens: &'static [&'static str], front: &'static str) -> Segment {
    Segment {
        screens,
        front: Some(front),
    }
}

/// A capture takes time on a device: each scripted one moves the manual Runtime clock (when the
/// host runs on one) by a millisecond, so a fact a run records is observed past one the test
/// recorded before the run.
fn tick(clock: Option<&ManualRuntimeClock>) {
    if let Some(clock) = clock {
        clock.advance(1);
    }
}

/// Scripts the device: segment `n` of `segments` once `n` effects happened (inputs and
/// application commands from now on), the last segment for every later effect.
fn scene(run: &Fixture, segments: Vec<Segment>) {
    let state = &run.state;
    let clock = run.clock.clone();
    let base =
        state.input_count.load(Ordering::Acquire) + state.application_count.load(Ordering::Acquire);
    let segments = Arc::new(segments);
    let device = Arc::downgrade(state);
    let shown = std::sync::Mutex::new((usize::MAX, 0_usize));
    let frames = Arc::clone(&segments);
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_capture: usize, inputs: usize| {
            tick(clock.as_deref());
            let applications = device
                .upgrade()
                .map_or(0, |state| state.application_count.load(Ordering::Acquire));
            let effects = (inputs + applications).saturating_sub(base);
            let segment = &frames[effects.min(frames.len() - 1)];
            let mut shown = shown.lock().expect("shown screens");
            if shown.0 != effects {
                *shown = (effects, 0);
            }
            let screen = segment.screens[shown.1.min(segment.screens.len() - 1)];
            shown.1 += 1;
            pixels(screen)
        }));
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |inputs: usize, applications: usize| {
            let effects = (inputs + applications).saturating_sub(base);
            segments[effects.min(segments.len() - 1)]
                .front
                .map(str::to_owned)
        }));
}

/// Scripts the ordinary package's device: `home` until it takes one more input, then `terminal`,
/// with `front` in front throughout.
fn ordinary_scene(run: &Fixture, front: &'static str) {
    let state = &run.state;
    let clock = run.clock.clone();
    let base = state.input_count.load(Ordering::Acquire);
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_capture: usize, inputs: usize| {
            tick(clock.as_deref());
            vec![(
                0,
                if inputs > base {
                    ORDINARY_TERMINAL
                } else {
                    ORDINARY_HOME
                },
            )]
        }));
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |_inputs: usize, _applications: usize| {
            Some(front.to_owned())
        }));
}

// ---- The store update package (design §6, the resource side's sketch).

fn guard(page: &str) -> Value {
    json!({"page_id": page, "target_id": "flag/ready",
           "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
           "color_probe": "flag/ready"})
}

fn colour(page: &str, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": format!("page/{page}"),
           "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
}

// An OCR target of pixel 2; §8.2: `expected` is a list matched with `contains`.
fn title(id: &str, expected: &str) -> Value {
    json!({"type": "ocr", "id": id, "region": {"x": 2, "y": 0, "width": 1, "height": 1},
           "languages": ["en"], "timeout_ms": 1000, "match_mode": "contains",
           "expected": [expected], "case_sensitive": false, "minimum_confidence": 0.5,
           "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256})
}

fn page(id: &str, required: &[&str]) -> Value {
    json!({"id": format!("neutral/{id}"), "required": required, "optional": [], "forbidden": []})
}

/// `neutral.store.update`: entry the game's dialog (or the listing, for a run that starts with
/// the store in front); `open_store` taps the dialog (an ordinary step), `tap_update` is the
/// store step (a guarded tap on the listing, its proof the listing's title), `wait_download`
/// waits on the updating page with no input, `restart` brings the game back; another listing and
/// a sign-in page are error pages. `tap_update` is the designated operation: a run that ends on
/// `home` after it completed has the outcome key [`UPDATED`], one without it [`NOT_NEEDED`]. The
/// package carries an empty navigation resource, as a package a Lab operation's observation admits
/// (`gate_412_b3_s2`'s carries the same); a run reads no navigation.
/// UPD-1 (`gate_upd1`) binds it as a scheduled store update task's package.
pub(super) fn store_package() -> Vec<u8> {
    let space = json!({"width": 16, "height": 9});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.store.update",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space.clone(),
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 8,
        "store_update": {
            "store_application_id": STORE,
            "store_operations": [{"operation": "tap_update", "proof": ["proof/title"]}]
        }
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space.clone(),
        "entry_page": ["dialog", "listing"],
        "target_page": "home",
        "error_pages": ["another_listing", "sign_in"],
        "scheduling_outcome": {
            "designated_operation": "tap_update",
            "mappings": [
                {"outcome_key": UPDATED, "effect": "designated_effect_completed",
                 "terminal_pages": ["home"]},
                {"outcome_key": NOT_NEEDED, "effect": "no_designated_effect",
                 "terminal_pages": ["home"]}
            ]
        },
        "operations": [
            {"id": "open_store", "from": "dialog", "to": ["listing", "done"],
             "click": {"kind": "point", "x": 1, "y": 0}, "guard": guard("dialog"),
             "retryable": false},
            {"id": "tap_update", "from": "listing", "to": "updating",
             "click": {"kind": "point", "x": 1, "y": 0}, "guard": guard("listing"),
             "retryable": false},
            {"id": "wait_download", "from": "updating", "wait": {"max_ms": 5000},
             "expect_after": {"page_id": "done", "timeout_ms": 2000, "interval_ms": 100}},
            {"id": "restart", "from": "done", "to": "home",
             "application": {"action": "restart"}}
        ]
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("dialog", DIALOG),
            colour("listing", LISTING),
            colour("updating", UPDATING),
            colour("done", DONE),
            colour("home", HOME),
            colour("sign_in", SIGN_IN),
            {"type": "color", "id": "flag/ready",
             "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]},
            title("proof/title", "Neutral listing"),
            title("proof/other", "Another listing")
        ]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        page("dialog", &["page/dialog"]),
        page("listing", &["page/listing", "proof/title"]),
        page("another_listing", &["page/listing", "proof/other"]),
        page("sign_in", &["page/sign_in"]),
        page("updating", &["page/updating"]),
        page("done", &["page/done"]),
        page("home", &["page/home"])
    ]});
    let files: [(&str, Value); 6] = [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({"navigation": []}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

// ---- The host.

/// The configuration manifest of a start whose file names `file`'s sections, as actingd
/// assembles it.
pub(super) fn manifest(file: &Value) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

pub(super) fn allowing(stores: &[&str]) -> Value {
    json!({"store_foreground": {"allowed_application_ids": stores}})
}

struct Fixture {
    _root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    /// The manual Runtime clock, `None` for a host on the system clock (T9).
    clock: Option<Arc<ManualRuntimeClock>>,
    store: PathBuf,
    ordinary: PathBuf,
}

/// A host whose emulator instance [`ALIAS`] reads text with [`ListingText`], on the manual
/// Runtime clock, its store allowlist `stores`.
fn fixture(stores: &[&str]) -> Fixture {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_config_manifest(manifest(&allowing(stores))),
        Arc::new(
            FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(ListingText)),
        ),
    )
    .expect("runtime host");
    packages(root, host, state, Some(clock))
}

fn packages(
    root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Option<Arc<ManualRuntimeClock>>,
) -> Fixture {
    let store = root.path().join("store-update.zip");
    fs::write(&store, store_package()).expect("write the store package");
    let ordinary = root.path().join("ordinary.zip");
    fs::write(&ordinary, neutral_contained_task_package(true)).expect("write the ordinary package");
    Fixture {
        _root: root,
        host,
        state,
        clock,
        store,
        ordinary,
    }
}

impl Fixture {
    fn run_on(&self, alias: &str, package: &Path) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        self.host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::run_contained_task(
                        alias,
                        ids.mint_holder_id().expect("holder"),
                        ContainedTaskRequest::new(package.display().to_string())
                            .expect("task request"),
                    ),
                ),
                ConnectionId::new(1429).expect("connection"),
            )
            .expect("the run's receipt")
    }

    fn run_store(&self) -> RuntimeReceipt {
        self.run_on(ALIAS, &self.store)
    }

    fn run_ordinary(&self) -> RuntimeReceipt {
        self.run_on(ALIAS, &self.ordinary)
    }

    fn inputs(&self) -> usize {
        self.state.input_count.load(Ordering::Acquire)
    }

    fn applications(&self) -> usize {
        self.state.application_count.load(Ordering::Acquire)
    }

    fn captures(&self) -> usize {
        self.state.capture_count.load(Ordering::Acquire)
    }

    /// How many times the application in front was asked for.
    fn foreground_reads(&self) -> usize {
        self.state.foreground_reads.load(Ordering::Acquire)
    }

    /// Every `application.foreground` the Runtime recorded, in order.
    fn foreground_records(&self) -> Vec<String> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeFactRecorded),
                ..EventQuery::default()
            })
            .expect("runtime facts")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::FactRecorded(recorded))
                    if recorded.record().key == APPLICATION_FOREGROUND_FACT_KEY =>
                {
                    match &recorded.record().value {
                        ContractFactValue::String(package) => Some(package.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    }

    /// The outcome key of each run's committed terminal, in order, as `gate_390_out2` reads it
    /// (`None` for a terminal without a scheduling disposition).
    fn outcome_keys(&self) -> Vec<Option<String>> {
        self.host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the runs' records")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::TerminalCommitted {
                        scheduling_disposition,
                        ..
                    } => Some(
                        scheduling_disposition
                            .as_ref()
                            .map(|disposition| disposition.outcome_key().to_owned()),
                    ),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// The page each step of the runs ended on (its `StepFinished`), in order.
    fn step_end_pages(&self) -> Vec<String> {
        self.host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the runs' records")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::StepFinished { page_label, .. } => Some(page_label.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

fn assert_completed_on_home(receipt: &RuntimeReceipt) {
    assert!(
        matches!(receipt.result(), Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success, final_page: Some(page), ..
        }) if page == "neutral/home"),
        "the run completes on home: {receipt:?}"
    );
}

/// The run ended without completing, not fatally, with `code`.
fn assert_refused(receipt: &RuntimeReceipt, code: &str) {
    assert_ne!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
}

/// The run ended `contained_task_error_page_reached` with its last step on the error page
/// `page`. The code carries no page value (its catalog values are `operation`, `runtime_code`,
/// `host_halted`, `receipt_state`, `request_id`); the kernel names the page the step ended on in
/// the step's `StepFinished`.
fn assert_ended_on_error_page(run: &Fixture, receipt: &RuntimeReceipt, page: &str) {
    assert_refused(receipt, ERROR_PAGE);
    let pages = run.step_end_pages();
    assert_eq!(
        pages.last().map(String::as_str),
        Some(format!("neutral/{page}").as_str()),
        "the run ends on {page}: {pages:?}"
    );
}

// T1 (design §5): the store page is the package's own listing. The dialog is tapped, the listing
// page passes with its proof and the store tap is sent; the run waits while the store updates and
// restarts the game. One input each, what is in front never read and no `application.foreground`
// recorded, and the run's outcome key is the package's `updated`: the store tap counts as the
// designated effect.
#[test]
fn store_fg2_t1_the_right_listing_takes_the_store_tap_with_the_store_in_front() {
    let run = fixture(&[STORE]);
    scene(
        &run,
        vec![
            segment(&["dialog"], GAME),
            segment(&["listing"], STORE),
            segment(&["updating", "updating", "done"], STORE),
            segment(&["home"], GAME),
        ],
    );
    let reads = run.foreground_reads();
    assert_completed_on_home(&run.run_store());
    assert_eq!(run.inputs(), 2, "open_store and tap_update");
    assert_eq!(run.applications(), 1, "the way back");
    assert_eq!(run.foreground_reads(), reads, "nothing in front is read");
    assert!(run.foreground_records().is_empty());
    assert_eq!(run.outcome_keys(), [Some(UPDATED.to_owned())]);
    run.close();
}

// T2: the store page is another application's listing: the proof fails, the listing page does
// not match, no store step is dispatched and nothing is tapped after the dialog; the run ends on
// the package's error page.
#[test]
fn store_fg2_t2_another_listing_ends_on_its_error_page_with_no_store_tap() {
    let run = fixture(&[STORE]);
    scene(
        &run,
        vec![
            segment(&["dialog"], GAME),
            segment(&["another_listing"], STORE),
        ],
    );
    assert_ended_on_error_page(&run, &run.run_store(), "another_listing");
    assert_eq!(run.inputs(), 1, "the dialog tap only");
    run.close();
}

// T3b: the store asks to sign in: the frame matches the package's sign-in error page and the run
// ends there with no store tap.
#[test]
fn store_fg2_t3b_a_sign_in_page_ends_the_run_with_no_store_tap() {
    let run = fixture(&[STORE]);
    scene(
        &run,
        vec![segment(&["dialog"], GAME), segment(&["sign_in"], STORE)],
    );
    assert_ended_on_error_page(&run, &run.run_store(), "sign_in");
    assert_eq!(run.inputs(), 1, "the dialog tap only");
    run.close();
}

// T4: the update finishes and the game is relaunched: the run waits on the updating page and
// restarts the game, with the package's `updated`, and the next ordinary run on the game
// completes.
#[test]
fn store_fg2_t4_after_the_update_the_game_is_back_and_an_ordinary_run_completes() {
    let run = fixture(&[STORE]);
    scene(
        &run,
        vec![
            segment(&["dialog"], GAME),
            segment(&["listing"], STORE),
            segment(&["updating", "updating", "updating", "done"], STORE),
            segment(&["home"], GAME),
        ],
    );
    assert_completed_on_home(&run.run_store());
    assert_eq!(run.applications(), 1, "restart");
    assert_eq!(run.inputs(), 2, "no input while the store updates");
    assert_eq!(run.outcome_keys(), [Some(UPDATED.to_owned())]);

    ordinary_scene(&run, GAME);
    let receipt = run.run_ordinary();
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(run.inputs(), 3);
    run.close();
}

// T5: no update is needed: after the dialog the store shows the listing's current state (its
// open label, page `done`); no store tap is made, the game is restarted and the run completes
// with the package's `not_needed`. No `application.foreground` is recorded.
#[test]
fn store_fg2_t5_no_update_needed_makes_no_store_tap() {
    let run = fixture(&[STORE]);
    scene(
        &run,
        vec![
            segment(&["dialog"], GAME),
            segment(&["done"], STORE),
            segment(&["home"], GAME),
        ],
    );
    assert_completed_on_home(&run.run_store());
    assert_eq!(run.inputs(), 1, "the dialog tap only");
    assert_eq!(run.applications(), 1, "restart");
    assert!(run.foreground_records().is_empty());
    assert_eq!(run.outcome_keys(), [Some(NOT_NEEDED.to_owned())]);
    run.close();
}

// T6: the allowlist. Empty (the default) or naming another store, the store run ends
// `application_store_not_allowed` (receipt `denied`, values `alias`, `application_id`) before
// any capture, input or application command. A listed store passes (T1).
#[test]
fn store_fg2_t6_a_store_the_allowlist_does_not_name_ends_the_run_before_any_capture() {
    for stores in [&[][..], &[OTHER_STORE][..]] {
        let run = fixture(stores);
        scene(
            &run,
            vec![segment(&["dialog"], GAME), segment(&["listing"], STORE)],
        );
        let captures = run.captures();
        let receipt = run.run_store();
        assert_refused(&receipt, NOT_ALLOWED);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{stores:?}: {receipt:?}"
        );
        assert_eq!(outcome_str(receipt.outcome(), "alias"), Some(ALIAS));
        assert_eq!(
            outcome_str(receipt.outcome(), "application_id"),
            Some(STORE)
        );
        assert_eq!(run.captures(), captures, "no capture: {stores:?}");
        assert_eq!(run.inputs(), 0, "no input: {stores:?}");
        assert_eq!(run.applications(), 0, "no application command: {stores:?}");
        run.close();
    }
}

// T9 (design §2.6): on a bound handset under `device_state.in_use_gate`, the declared store in
// front does not hold the store run (`device_in_use`), which starts on the listing and completes;
// an ordinary run with the store in front is still held. The host is RD-5b's handset host
// (`gate_398_rd5b::handset_host`), on the system clock as there: a handset's start publishes the
// policy seed and the device's own availability one after the other, and on a frozen manual
// clock the second is not newer than the first, so the host would not start.
#[test]
fn store_fg2_t9_the_declared_store_in_front_does_not_hold_a_store_run_on_a_handset() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    let handset = Arc::new(FakeHandset::default());
    let handset_id = instance_id();
    let mut file = allowing(&[STORE]);
    file["device_state"] = json!({
        "in_use_gate": true,
        "sample_interval_ms": 3_600_000,
        "fact_ttl_ms": 3_600_000
    });
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_config_manifest(manifest(&file)),
        Arc::new(
            FakeProvider::from_entries([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                handset_id,
                Arc::clone(&state),
            )])
            .with_device_endpoints()
            .with_resolved_for(
                POLICY_INSTANCE_ALIAS,
                resolved_handset(
                    POLICY_INSTANCE_ALIAS,
                    handset_id,
                    bound(POLICY_INSTANCE_ALIAS, SERIAL),
                ),
            )
            .with_handset(POLICY_INSTANCE_ALIAS, Arc::clone(&handset))
            .with_vision_provider(Arc::new(ListingText)),
        ),
    )
    .expect("runtime host with a handset");
    let run = packages(root, host, state, None);
    handset.script(|handset| handset.foreground = Some(STORE));

    scene(
        &run,
        vec![
            segment(&["listing"], STORE),
            segment(&["updating", "done"], STORE),
            segment(&["home"], GAME),
        ],
    );
    assert_completed_on_home(&run.run_on(POLICY_INSTANCE_ALIAS, &run.store));
    assert_eq!(run.inputs(), 1, "the store tap");

    ordinary_scene(&run, STORE);
    let receipt = run.run_on(POLICY_INSTANCE_ALIAS, &run.ordinary);
    assert_ne!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        receipt.outcome().is(DeviceStateHostCode::InUse),
        "{receipt:?}"
    );
    assert_eq!(run.inputs(), 1, "the ordinary run did not start");
    run.close();
}

// ---- UPD-1 (design-upd1 §3.3, §6; register §1.215).

/// The sequences of the publications of `health.application.update_required` false for
/// [`ALIAS`], and of the successful terminals (`task.completed`), in ledger order.
fn cleared_and_completed(run: &Fixture) -> (Vec<u64>, Vec<u64>) {
    let events = run
        .host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the runs' records");
    let scope = FactScope::Instance {
        instance_id: ALIAS.to_owned(),
    };
    let cleared = events
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                let record = payload.record();
                record.key == "health.application.update_required"
                    && record.scope == scope
                    && record.content
                        == FactContent::Inline {
                            value: ContractFactValue::Boolean(false),
                        }
            }
            _ => false,
        })
        .map(PersistedEvent::sequence)
        .collect();
    let completed = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskCompleted)
        .map(PersistedEvent::sequence)
        .collect();
    (cleared, completed)
}

// UPD-1 A5: the instance waits for its client update (the fact true, as a run that met the
// dialog leaves it). A store update package's own run that succeeds, after its store tap
// (`updated`, T1's scene) or with no update needed (`not_needed`, T5's scene), records the fact
// false before its terminal, from the run (`application_update:run:<run_id>`). Both are direct
// runs (`ac_run_pack`), the manual way to lift the gate.
#[test]
fn upd1_a5_a_store_update_success_clears_the_fact_before_its_terminal() {
    let cases: [(&str, Vec<Segment>, &str); 2] = [
        (
            "updated",
            vec![
                segment(&["dialog"], GAME),
                segment(&["listing"], STORE),
                segment(&["updating", "updating", "done"], STORE),
                segment(&["home"], GAME),
            ],
            UPDATED,
        ),
        (
            "not needed",
            vec![
                segment(&["dialog"], GAME),
                segment(&["done"], STORE),
                segment(&["home"], GAME),
            ],
            NOT_NEEDED,
        ),
    ];
    for (case, segments, key) in cases {
        let run = fixture(&[STORE]);
        run.host
            .record_application_update_for_test(ALIAS, true)
            .expect("the dialog's fact");
        scene(&run, segments);
        assert_completed_on_home(&run.run_store());
        assert_eq!(run.outcome_keys(), [Some(key.to_owned())], "{case}");
        let (value, source) = run
            .host
            .application_update_for_test(ALIAS)
            .expect("the instance fact")
            .expect("a record");
        assert!(!value, "{case}: cleared");
        assert!(
            source.starts_with("application_update:run:"),
            "{case}: {source}"
        );
        let (cleared, completed) = cleared_and_completed(&run);
        let ([cleared], [completed]) = (cleared.as_slice(), completed.as_slice()) else {
            panic!("{case}: one clear and one terminal: {cleared:?} {completed:?}");
        };
        assert!(cleared < completed, "{case}: the fact before the terminal");
        run.close();
    }
}

// UPD-1 A6: a store update package's run that fails (another application's listing, a sign-in
// page) leaves the fact true: the instance still waits for its client update.
#[test]
fn upd1_a6_a_failed_store_update_keeps_the_fact() {
    let run = fixture(&[STORE]);
    run.host
        .record_application_update_for_test(ALIAS, true)
        .expect("the dialog's fact");
    scene(
        &run,
        vec![
            segment(&["dialog"], GAME),
            segment(&["another_listing"], STORE),
        ],
    );
    assert_ended_on_error_page(&run, &run.run_store(), "another_listing");
    scene(
        &run,
        vec![segment(&["dialog"], GAME), segment(&["sign_in"], STORE)],
    );
    assert_ended_on_error_page(&run, &run.run_store(), "sign_in");
    assert_eq!(
        run.host
            .application_update_for_test(ALIAS)
            .expect("the instance fact"),
        Some((true, "application_update:test".to_owned())),
        "the fact is as the dialog left it"
    );
    assert!(cleared_and_completed(&run).0.is_empty(), "nothing cleared");
    run.close();
}
