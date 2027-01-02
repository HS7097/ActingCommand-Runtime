// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-25 and the coordinator's rulings of 12-25 on the unknown screen, of
//! 12-26 on the review of its loop, and of 12-26 on the unknown screen, items 22 to 25
//! (contracts/contained-page-observation.md, "A screen no page is recognised on"): what a run on its
//! way to the home page does by itself on such a screen, by its game root's `unknown_screen`.
//!
//! A synthetic `neutral` game on the manual Runtime clock, which every wait of a run moves on at
//! once: no clock is read here and nothing sleeps. A screen is one colour, or its first pixel and
//! one colour ([`rest_of`]), but for its last pixel ([`SPOT`]); its first pixel tells the page, or the
//! texts the fake OCR provider reads. After `n` effects (inputs and application commands) the device
//! shows the `n`-th screens a test names ([`Bench::show`]), or it is a game that shows its title after
//! each start of its application and a popup after its title is pressed ([`game`]).
//! The words are made up. The page list holds `home`, `listed`, `shelf`, `asking` and `faint`; the
//! startup package knows `title`, `home` and `other`, and presses `title` once.
//!
//! The gates of items 27 to 32, 40 and 42 to 44 are `gate_unknown_screen_s3a`'s, those of items 33 to
//! 37 and 46 to 52 `gate_unknown_screen_s3b`'s, over the same fixture.

use super::gate_398_rd1b::resolved_handset;
use super::gate_479_f3a::bound_ios;
use super::gate_live_view_s2::{connection, manual_clock, normalised_ledger, request_of};
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_finished, ladder_setup_with_packages, phases,
    rung_outcomes, wait_for_ladder_end,
};
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ActionId, EmulatorCapabilityProfile, FrameId, InputIntentProvenance, RecoveryLadderOutcome,
    RecoveryRung, RecoveryRungOutcome, RuntimeLifecyclePhase, TaskEntryRecoveryRole,
};
use actingcommand_device::{
    IosFrameOrientation, IosFront, IosFrontMismatch, IosFrontProblem, IosFrontUnknown,
    IosOrientation,
};
use actingcommand_recognition_pack::{
    OcrProviderBlocks, OcrProviderDetection, OcrProviderTextBlock, PackRect,
};
use serde_json::{Value, json};

#[path = "gate_unknown_screen_s3a.rs"]
mod gate_unknown_screen_s3a;
#[path = "gate_unknown_screen_s3b.rs"]
mod gate_unknown_screen_s3b;
// Workflow #526 standby: a run of the standby package presses nothing on such a screen.
#[path = "gate_526_standby_screen.rs"]
mod gate_526_standby_screen;

const ALIAS: &str = "neutral.instance";
const GAME: &str = "neutral";
const STARTUP: &str = "neutral.test.startup";
const RETURN_HOME: &str = "neutral.test.return_home";
const MAIN: &str = "neutral.test.main";
const LEAD: &str = "neutral.test.lead";
const WAKE: &str = "neutral.test.wake";
const HOP: &str = "neutral.test.hop";
const FEATURES: &str = "neutral.test.features";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CHOICE_CODE: &str = "contained_task_unknown_screen_choice";

type Colour = [u8; 3];

// The screens of pages.
const TITLE: Colour = [255, 0, 0];
const HOME: Colour = [0, 0, 255];
/// A page of the startup package no step of it waits for.
const OTHER: Colour = [0, 255, 0];
/// The feature package's alone: `listed` shows one close word, `shelf` none, `asking` a choice word,
/// and the read of `faint` drops boxes.
const LISTED: Colour = [255, 255, 255];
const SHELF: Colour = [255, 0, 255];
const ASKING: Colour = [255, 160, 0];
const FAINT: Colour = [0, 160, 255];
/// The entry of a main package whose page has another look than the feature package's of its id.
const ENTRY: Colour = [160, 255, 0];
const SLEEP: Colour = [0, 255, 255];
const DONE: Colour = [255, 255, 0];

// The screens no page is recognised on, by what is written on them.
/// `close-a` at its box, and a sentence that quotes it.
const POPUP: Colour = [200, 120, 40];
/// `close-b` at its box.
const SECOND: Colour = [40, 200, 120];
/// The sentence alone.
const PLAIN: Colour = [120, 40, 200];
const PLAIN_TOO: Colour = [80, 160, 80];
/// In the place of `PLAIN`, one step of 8 from it as the screens below: `close-b` at its box.
const PLAIN_NEXT: Colour = [120, 48, 200];
const TWO_BUTTONS: Colour = [200, 200, 40];
const CHOICE: Colour = [40, 40, 120];
const SAME_TWICE: Colour = [120, 200, 200];
/// Two buttons read as one box: `close-a` and `choice-a`, and `close-a` and `close-b`.
const ONE_BOX_ASKS: Colour = [120, 120, 200];
const ONE_BOX_CLOSES: Colour = [200, 160, 120];
/// `close-a` below the target's floor.
const UNSURE: Colour = [200, 80, 160];
/// The read's time runs out.
const LATE: Colour = [80, 80, 80];
/// The detector drops boxes: with `close-a` among those it read, and with no word among them.
const DROPPED: Colour = [160, 80, 40];
const DROPPED_PLAIN: Colour = [40, 120, 80];

// The screens the frame-change measure calls the same as another one: each of its cells is one step
// of 8 apart, 1000 milli in all, below the 1500 of a change and above the 500 a press asks for.
/// `POPUP` with the same texts in another shade.
const POPUP_SHADE: Colour = [200, 120, 48];
/// In the place of `POPUP`: `close-a` at its box and `choice-a` beside it.
const POPUP_ASKS: Colour = [208, 120, 40];
/// In the place of `POPUP`: `close-b` at its box.
const POPUP_NEXT: Colour = [200, 128, 40];
/// In the place of `POPUP`: a read of it drops boxes.
const POPUP_DROPPED: Colour = [192, 120, 40];
/// No word, and numbers that run: each read of it finds the next of [`COUNTS`].
const COUNTING: Colour = [80, 40, 160];
/// In the place of `COUNTING`: the numbers run on beside `close-a` and `choice-a`.
const COUNTING_ASKS: Colour = [88, 40, 160];
/// What the first reads find of a number alone and of a text with one.
const COUNTS: [(&str, &str); 3] = [
    ("12/26 0:10", "ends in 0:10"),
    ("12/26 0:09", "ends in 0:09"),
    ("12/26 0:08", "ends in 0:08"),
];
/// On the wide base, `close-a` in a box each read finds 2 pixels farther on.
const DRIFTING: Colour = [160, 40, 80];
/// On the wide base, `close-a` in a box each read finds 9 pixels farther on.
const MOVING: Colour = [80, 160, 40];
/// No page and no word, one pixel away from `HOME`: 6 milli.
const NEARLY_HOME: Colour = [0, 0, 247];

/// The last pixel of every screen: one of one colour alone would be no screen (item 47 of the rulings
/// of 12-26).
const SPOT: Colour = [0, 0, 0];

/// The colour of a screen beside its first pixel, which is `colour`, and its last.
fn rest_of(colour: Colour) -> Colour {
    if colour == NEARLY_HOME { HOME } else { colour }
}

const SENTENCE: &str = "a neutral sentence with close-a in it";

/// The base of the packages, and the one of the wide display's test.
const BASE: (u32, u32) = (16, 9);
const WIDE_BASE: (u32, u32) = (160, 90);

// The middles of the buttons' boxes and of the declared positions, on the base.
const CLOSE_A: InputAction = InputAction::Tap { x: 7, y: 3 };
const CLOSE_B: InputAction = InputAction::Tap { x: 4, y: 6 };
const BLANK: InputAction = InputAction::Tap { x: 1, y: 7 };
const MIDDLE: InputAction = InputAction::Tap { x: 8, y: 5 };
const BACK: InputAction = InputAction::Tap { x: 14, y: 1 };
/// The point every step of a package presses.
const STEP: InputAction = InputAction::Tap { x: 1, y: 0 };

// ---- What the OCR provider reads.

type Text = (&'static str, PackRect, f32);

/// What a test writes on a screen of its own, by the screen's colour and how many whole screens were
/// read before; none for every other screen, which reads as [`reading`] says.
type OwnTexts = Box<dyn Fn(Colour, usize) -> Option<Vec<Text>> + Send>;
/// What a test does inside a read of a page's own text, by how many whole screens were read before.
type PageHook = Box<dyn FnMut(usize) + Send>;

/// What a page's own text says ([`Game::page_text`]).
const PAGE_WORD: &str = "page-word";

enum Reading {
    Texts(Vec<Text>),
    /// These, and more boxes than the model reads.
    Dropped(Vec<Text>),
    TimedOut,
}

const fn rect(x: i32, y: i32, width: i32, height: i32) -> PackRect {
    PackRect {
        x,
        y,
        width,
        height,
    }
}

/// What is written on the screen `colour`, read on a frame `width` wide after `earlier` reads.
fn reading(colour: Colour, width: u32, earlier: usize) -> Reading {
    let first = if width == BASE.0 {
        rect(4, 2, 6, 3)
    } else {
        rect(150, 40, 20, 10)
    };
    let second = rect(2, 5, 4, 2);
    let sentence = (SENTENCE, rect(0, 0, 3, 1), 0.9);
    let (close_a, close_b) = (("close-a", first, 0.9), ("close-b", second, 0.9));
    let (number, ends) = COUNTS[earlier % COUNTS.len()];
    let counting = [
        (number, rect(10, 0, 5, 1), 0.9),
        (ends, rect(0, 8, 8, 1), 0.9),
    ];
    let moved = |step: i32| {
        let steps = i32::try_from(earlier).expect("a few reads");
        ("close-a", rect(20 + step * steps, 40, 20, 10), 0.9)
    };
    match colour {
        POPUP | POPUP_SHADE => Reading::Texts(vec![sentence, close_a]),
        SECOND | LISTED | POPUP_NEXT | PLAIN_NEXT => Reading::Texts(vec![close_b]),
        TWO_BUTTONS => Reading::Texts(vec![close_a, close_b]),
        CHOICE | ASKING => Reading::Texts(vec![("choice-a", first, 0.9)]),
        POPUP_ASKS => Reading::Texts(vec![close_a, ("choice-a", second, 0.9)]),
        DRIFTING => Reading::Texts(vec![moved(2)]),
        MOVING => Reading::Texts(vec![moved(9)]),
        COUNTING => Reading::Texts(counting.to_vec()),
        COUNTING_ASKS => {
            let buttons = [close_a, ("choice-a", second, 0.9)];
            Reading::Texts(counting.into_iter().chain(buttons).collect())
        }
        SAME_TWICE => Reading::Texts(vec![close_a, ("close-a", second, 0.9)]),
        ONE_BOX_ASKS => Reading::Texts(vec![sentence, ("close-a choice-a", first, 0.9)]),
        ONE_BOX_CLOSES => Reading::Texts(vec![sentence, ("close-aclose-b", first, 0.9)]),
        UNSURE => Reading::Texts(vec![("close-a", first, 0.3)]),
        LATE => Reading::TimedOut,
        DROPPED | POPUP_DROPPED => Reading::Dropped(vec![close_a]),
        DROPPED_PLAIN | FAINT => Reading::Dropped(vec![sentence]),
        _ => Reading::Texts(vec![sentence]),
    }
}

/// The fake OCR provider: it reads a whole frame by its first pixel and counts its reads, and it
/// counts the reads of a page's own text apart, each [`PAGE_WORD`]. Workflow #522: shared with
/// `gate_522_self_recover` (`pub(super)`), as [`member`] is.
#[derive(Default)]
pub(super) struct Reader {
    reads: AtomicUsize,
    page_reads: AtomicUsize,
    own: std::sync::Mutex<Option<OwnTexts>>,
    /// Runs inside each read of a page's own text.
    on_page: std::sync::Mutex<Option<PageHook>>,
    /// How many of the next reads run out of their time, whatever the screen.
    late: AtomicUsize,
    /// Runs inside the next read, taken once.
    on_read: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Reader")
    }
}

impl Reader {
    pub(super) fn reads(&self) -> usize {
        self.reads.load(Ordering::Acquire)
    }

    /// How often a page was looked for by its own text.
    fn page_reads(&self) -> usize {
        self.page_reads.load(Ordering::Acquire)
    }
}

impl VisionProvider for Reader {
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
        Err(no_nn_model())
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        if matches!(request.blocks, OcrProviderBlocks::Implicit) {
            self.page_reads.fetch_add(1, Ordering::AcqRel);
            if let Some(hook) = self.on_page.lock().expect("page hook").as_mut() {
                hook(self.reads());
            }
            return Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: PAGE_WORD.to_owned(),
                blocks: vec![OcrProviderTextBlock {
                    text: PAGE_WORD.to_owned(),
                    rect: request.region,
                    confidence: Some(0.9),
                }],
                confidence: Some(0.9),
                detection: None,
            });
        }
        let earlier = self.reads.fetch_add(1, Ordering::AcqRel);
        if let Some(hook) = self.on_read.lock().expect("read hook").take() {
            hook();
        }
        let first = request.frame.rgb8_pixels.get(..3).expect("a first pixel");
        let colour = [first[0], first[1], first[2]];
        let late = self
            .late
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        let own = self.own.lock().expect("own texts");
        let own = own.as_ref().and_then(|texts| texts(colour, earlier));
        let read = match own {
            _ if late => Reading::TimedOut,
            Some(texts) => Reading::Texts(texts),
            None => reading(colour, request.frame.width, earlier),
        };
        let (texts, detection) = match read {
            Reading::Texts(texts) => (texts, None),
            Reading::Dropped(texts) => (
                texts,
                Some(OcrProviderDetection {
                    detected: 40,
                    limit: 32,
                    served: None,
                }),
            ),
            Reading::TimedOut => {
                return Err(VisionProviderError::new(
                    VisionProviderErrorCode::Timeout,
                    "the fixture's read takes too long",
                ));
            }
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: texts
                .iter()
                .map(|(text, _, _)| *text)
                .collect::<Vec<_>>()
                .join("\n"),
            blocks: texts
                .into_iter()
                .map(|(text, rect, confidence)| OcrProviderTextBlock {
                    text: text.to_owned(),
                    rect,
                    confidence: Some(confidence),
                })
                .collect(),
            confidence: Some(0.9),
            detection,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(no_nn_model())
    }
}

fn no_nn_model() -> VisionProviderError {
    VisionProviderError::new(
        VisionProviderErrorCode::Unavailable,
        "no NN model in this fixture",
    )
}

// ---- Packages, each a source package of the game's server `test`.

fn colour(page: &str) -> Colour {
    match page {
        "title" => TITLE,
        "home" => HOME,
        "other" => OTHER,
        "listed" => LISTED,
        "shelf" => SHELF,
        "asking" => ASKING,
        "faint" => FAINT,
        "sleep" => SLEEP,
        "done" => DONE,
        page => panic!("no screen {page}"),
    }
}

/// A package of one task (schema `0.9`, control `Lab-1y.control.v2`) with the task members
/// `members` over `pages`, each told by the first pixel.
#[derive(Clone)]
struct Package {
    id: &'static str,
    mode: &'static str,
    pages: Vec<&'static str>,
    members: Value,
    prerequisite: Option<&'static str>,
    base: (u32, u32),
    step_timeout_ms: u64,
    timeout_ms: u64,
    /// The pages this package tells by another colour than [`colour`].
    recoloured: Vec<(&'static str, Colour)>,
    /// The pictures of its templates, each by its path.
    pictures: Vec<(&'static str, Vec<u8>)>,
}

impl Package {
    fn new(id: &'static str, mode: &'static str, pages: Vec<&'static str>, members: Value) -> Self {
        Self {
            id,
            mode,
            pages,
            members,
            prerequisite: None,
            base: BASE,
            step_timeout_ms: 1_000,
            timeout_ms: 50_000,
            recoloured: Vec::new(),
            pictures: Vec::new(),
        }
    }

    /// The same package, a step of which waits longer than a handling takes that leaves its screen:
    /// the time of such a handling is the wait's own.
    fn patient(self) -> Self {
        Self {
            step_timeout_ms: 30_000,
            ..self
        }
    }

    /// The colour of the first pixel by which this package tells `page`.
    fn colour_of(&self, page: &str) -> Colour {
        self.recoloured
            .iter()
            .find(|(own, _)| *own == page)
            .map_or_else(|| colour(page), |(_, colour)| *colour)
    }

    fn files(&self) -> Vec<(&'static str, Value)> {
        let space = json!({"width": self.base.0, "height": self.base.1});
        let linear = self.mode == "linear_steps";
        let steps = if linear {
            self.members["operations"].as_array().map_or(0, Vec::len)
        } else {
            4
        };
        let mut control = json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": self.id,
            "execution_mode": self.mode,
            "game": GAME,
            "server": "test",
            "resolution": space.clone(),
            "entry_task_id": "task",
            "capture_interval_ms": 200,
            "step_timeout_ms": self.step_timeout_ms,
            "timeout_ms": self.timeout_ms,
            "max_steps": steps
        });
        if let Some(prerequisite) = self.prerequisite {
            control["prerequisite_package_id"] = json!(prerequisite);
        }
        let mut task = json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": ["test"],
            "locale": "en-US",
            "goal": "unknown screen fixture",
            "coordinate_space": space,
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": self
                .pages
                .iter()
                .map(|page| json!({
                    "id": format!("first_{page}"),
                    "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
                    "expected": self.colour_of(page)
                }))
                .collect::<Vec<_>>(),
            "page_rules": self
                .pages
                .iter()
                .map(|page| {
                    ((*page).to_owned(), json!({"required": [format!("first_{page}")]}))
                })
                .collect::<serde_json::Map<_, _>>()
        });
        if linear {
            task["max_steps"] = json!(steps);
        }
        for (member, value) in self.members.as_object().expect("task members") {
            task[member.as_str()] = value.clone();
        }
        vec![
            ("control.json", control),
            (
                "resources/operations/resources.json",
                json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
            ),
            ("resources/operations/task/task.json", task),
        ]
    }

    /// Writes the package as the source package directory `directory`.
    fn write(&self, directory: &Path) {
        for (path, value) in self.files() {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().expect("package file parent")).expect("package dir");
            write_json(&path, &value);
        }
        for (path, picture) in &self.pictures {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().expect("package file parent")).expect("package dir");
            fs::write(path, picture).expect("write a template");
        }
    }

    /// The package's files in one ZIP container.
    fn zip(&self) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (path, value) in self.files() {
            zip.start_file(path, options).expect("zip entry");
            zip.write_all(&serde_json::to_vec_pretty(&value).expect("package JSON"))
                .expect("zip content");
        }
        zip.finish().expect("finish zip").into_inner()
    }
}

fn write_json(path: &Path, value: &Value) {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).expect("fixture JSON"),
    )
    .expect("write a fixture file");
}

/// One press from `from` to `to`.
fn press(from: &str, to: &str) -> Value {
    json!({
        "id": "press",
        "from": from,
        "to": to,
        "click": {"kind": "point", "x": 1, "y": 0},
        "unguarded_trusted_coordinate": true,
        "retryable": false
    })
}

/// A page graph that presses once, from `from` to `to`.
fn route(id: &'static str, from: &'static str, to: &'static str) -> Package {
    Package::new(
        id,
        "navigable_route",
        vec![from, to],
        json!({"entry_page": from, "target_page": to, "operations": [press(from, to)]}),
    )
}

/// The startup package: it presses `title`, and knows the page `other` besides.
fn startup() -> Package {
    let mut package = route(STARTUP, "title", "home");
    package.pages.push("other");
    package.members["operations"] = json!([
        press("title", "home"),
        {
            "id": "leave_other",
            "from": "other",
            "to": "title",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }
    ]);
    package
}

/// The production shape of a startup package: it starts the application from any screen, then
/// presses its title; a page graph, or `linear_steps`.
fn two_steps(linear: bool) -> Package {
    let launch = json!({"id": "launch", "from": "any", "to": "title",
                        "application": {"action": "restart"}});
    let mut enter = press("title", "home");
    if linear {
        let members = enter.as_object_mut().expect("an operation");
        members.remove("retryable");
        members.insert(
            "expect_after".to_owned(),
            json!({"page_id": "home", "timeout_ms": 1000}),
        );
    }
    Package::new(
        STARTUP,
        if linear {
            "linear_steps"
        } else {
            "navigable_route"
        },
        vec!["title", "home"],
        json!({"entry_page": "any", "target_page": "home", "operations": [launch, enter]}),
    )
}

/// The feature package: the pages of `pages.json`, the target that reads the whole screen, and one
/// that reads it merging boxes of a line farther apart than the tools take, `unknown/wide`. With
/// `page_text` its page `shelf` is told by a text of its own as well, which every look for the
/// package's pages reads once. With `icons` it has the templates of `gate_unknown_screen_s3b`'s icons.
fn features(base: (u32, u32), page_text: bool, icons: bool) -> Package {
    let see = |page: &str| {
        let mut operation = press(page, "home");
        operation["id"] = json!(format!("see_{page}"));
        operation
    };
    let text = |id: &str, gap_factor: u32| {
        json!({
            "id": id, "region": {"mode": "full_frame"}, "languages": ["en"],
            "timeout_ms": 1000, "match_mode": "exact", "expected": ["close-a"],
            "case_sensitive": false, "minimum_confidence": 0.5,
            "model_ref": "neutral-ocr-model", "model_sha256": MODEL_SHA256,
            "locate": {"normalize": "identity_v1", "blocks": "detect",
                       "line_merge": {"gap_factor": gap_factor}}
        })
    };
    let mut package = Package::new(
        FEATURES,
        "recognize_only",
        vec!["home", "listed", "shelf", "asking", "faint"],
        json!({
            "entry_page": "home",
            "target_page": "home",
            "operations": [see("listed"), see("shelf"), see("asking"), see("faint")],
            "ocr_targets": [text("unknown/text", 1), text("unknown/wide", 3)]
        }),
    );
    package.base = base;
    if page_text {
        let mut rules = package
            .pages
            .iter()
            .map(|page| {
                (
                    (*page).to_owned(),
                    json!({"required": [format!("first_{page}")]}),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        rules.insert(
            "shelf".to_owned(),
            json!({"required": ["first_shelf", "page/word"]}),
        );
        package.members["page_rules"] = Value::Object(rules);
        package.members["ocr_targets"]
            .as_array_mut()
            .expect("the text targets")
            .push(json!({
                "id": "page/word",
                "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 2, "height": 2}},
                "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
                "expected": [PAGE_WORD], "case_sensitive": false, "minimum_confidence": 0.5,
                "model_ref": "neutral-ocr-model", "model_sha256": MODEL_SHA256
            }));
    }
    if icons {
        gate_unknown_screen_s3b::add_icons(&mut package);
    }
    package
}

// ---- The game root.

/// The member `unknown_screen`: three positions, and limits no test meets but those that set them.
pub(super) fn member() -> Value {
    json!({
        "text_target": "unknown/text",
        "close_words": ["close-a", "close-b"],
        "choice_words": ["choice-a"],
        "icon_targets": [],
        "positions": [
            {"id": "blank", "x": 0, "y": 6, "width": 2, "height": 2},
            {"id": "middle", "x": 6, "y": 4, "width": 4, "height": 2},
            {"id": "back", "x": 12, "y": 0, "width": 4, "height": 2}
        ],
        "back_key": false,
        "settle_ms": 3000,
        "after_press_ms": 500,
        "max_presses": 8,
        "max_ms": 60_000
    })
}

/// [`member`] with `values` in place of its own.
fn member_with(values: &[(&str, Value)]) -> Value {
    let mut member = member();
    for (name, value) in values {
        member[*name] = value.clone();
    }
    member
}

/// What the game root holds beside its feature package and its page list.
struct Game {
    /// `interrupts.json`: none, without the member, or with it.
    interrupts: Option<Option<Value>>,
    packs: Vec<Package>,
    /// The packages of `maintenance`, each with its use.
    uses: Vec<(&'static str, &'static str)>,
    /// The recovery chain of `navigation.json`; no such file without one.
    chain: Vec<&'static str>,
    /// The edges beside it, each from a page to a page by a package.
    edges: Vec<(&'static str, &'static str, &'static str)>,
    /// Whether the game's frames are brought to its base by their height.
    by_height: bool,
    /// Whether the feature package's page `shelf` has a text of its own ([`features`]).
    page_text: bool,
    /// Whether the feature package has the templates of the icons ([`features`]).
    icons: bool,
}

impl Game {
    /// The startup package, registered as one, with `interrupts.json` as `interrupts`.
    fn of(interrupts: Option<Option<Value>>) -> Self {
        Self {
            interrupts,
            packs: vec![startup()],
            uses: vec![(STARTUP, "startup")],
            chain: Vec::new(),
            edges: Vec::new(),
            by_height: false,
            page_text: false,
            icons: false,
        }
    }

    fn declaring(member: Value) -> Self {
        Self::of(Some(Some(member)))
    }

    /// Writes the game root below `<base>/packages` and answers that directory.
    fn write(&self, base: &Path) -> PathBuf {
        let root = base.join("packages");
        let game = root.join(GAME);
        fs::create_dir_all(&game).expect("game root");
        let size = self.packs.first().map_or(BASE, |pack| pack.base);
        let packs = std::iter::once(features(size, self.page_text, self.icons))
            .chain(self.packs.iter().cloned())
            .collect::<Vec<_>>();
        for pack in &packs {
            pack.write(&game.join(pack.id));
        }
        write_json(
            &game.join("bundle.json"),
            &json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": GAME,
                "packs": packs
                    .iter()
                    .map(|pack| json!({
                        "package_id": pack.id,
                        "server": "test",
                        "entry_task_id": "task",
                        "path": format!("packs/{}", pack.id),
                        "file_count": 3,
                        "byte_count": 64
                    }))
                    .collect::<Vec<_>>(),
                "maintenance": self
                    .uses
                    .iter()
                    .map(|(id, purpose)| json!({
                        "package_id": id, "server": "test", "uses": [purpose]
                    }))
                    .collect::<Vec<_>>()
            }),
        );
        write_json(
            &game.join("pages.json"),
            &json!({
                "schema_version": "actingcommand.pages.v1",
                "game": GAME,
                "features": [FEATURES],
                "pages": [
                    {"id": "home", "kind": "page"},
                    {"id": "listed", "kind": "page"},
                    {"id": "shelf", "kind": "page"},
                    {"id": "asking", "kind": "page"},
                    {"id": "faint", "kind": "page"}
                ]
            }),
        );
        if let Some(member) = &self.interrupts {
            let mut file = json!({
                "schema_version": "actingcommand.interrupts.v1",
                "game": GAME,
                "interrupts": []
            });
            if let Some(member) = member {
                file["unknown_screen"] = member.clone();
            }
            write_json(&game.join("interrupts.json"), &file);
        }
        if !self.chain.is_empty() {
            write_json(
                &game.join("navigation.json"),
                &json!({
                    "schema_version": "actingcommand.navigation.v1",
                    "game": GAME,
                    "edges": self
                        .edges
                        .iter()
                        .map(|(from, to, package_id)| json!({
                            "from": from, "to": to, "package_id": package_id
                        }))
                        .collect::<Vec<_>>(),
                    "recovery_chain": self.chain
                }),
            );
        }
        if self.by_height {
            write_json(
                &game.join("display-layout.json"),
                &json!({
                    "schema_version": "actingcommand.display-layout.v1",
                    "game": GAME,
                    "scale": {"by": "height", "area": "screen"},
                    "anchor_area": "screen",
                    "correction": {"radius_px": 16}
                }),
            );
        }
        root
    }
}

// ---- The host and its device.

struct Bench {
    temp: TempDir,
    packages: PathBuf,
    state: Arc<FakeState>,
    reader: Arc<Reader>,
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
}

/// What the device of [`ALIAS`] is.
enum Device {
    /// An emulator whose provider declares no capability table.
    Emulator,
    /// An emulator whose provider declares this one.
    Declaring(EmulatorCapabilityProfile),
    /// The same, configured with the emulator's own input and capture (`nemu_ipc`), so that the host
    /// holds its inputs to what that input asks.
    Nemu(EmulatorCapabilityProfile),
    /// A bound iOS handset, with the table of its system.
    Handset,
}

/// A host of [`ALIAS`], an emulator, over `game`, its frames `size`.
fn bench_of(game: &Game, size: (u32, u32)) -> Bench {
    bench_on(game, size, Device::Emulator)
}

/// A host of [`ALIAS`], a bound iOS handset alone on its device as `gate_switch_alert`'s is, over
/// `game`. The fake provider has no `acib`: every read of what is in front of it before a press
/// fails.
fn handset_bench(game: &Game) -> Bench {
    bench_on(game, BASE, Device::Handset)
}

/// [`handset_bench`] whose interface is turned as its frames are, so that every tap asked for is sent;
/// `front` is what each read of what is in front of it before a press answers, none and it fails.
fn turned_handset_bench(game: &Game, front: Option<IosFront>) -> Bench {
    let bench = handset_bench(game);
    let orientation = IosFrameOrientation::Fits(IosOrientation::LandscapeRight);
    *bench.state.ios_orientation.lock().expect("iOS orientation") = Some(orientation);
    *bench.state.ios_front.lock().expect("iOS front") = front;
    bench
}

fn bench_on(game: &Game, size: (u32, u32), device: Device) -> Bench {
    let temp = TempDir::new().expect("tempdir");
    let packages = game.write(temp.path());
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state.physical_task_extent.lock().expect("frame size") = Some(size);
    let reader = Arc::new(Reader::default());
    let instance = instance_id();
    let mut provider =
        FakeProvider::one(ALIAS, instance, Arc::clone(&state)).with_vision_provider(reader.clone());
    let clock = manual_clock();
    let mut host_config = config(&temp)
        .with_runtime_clock(clock.clone())
        .with_standard_packs_root(Some(packages.clone()));
    match device {
        Device::Emulator => {}
        Device::Declaring(table) => {
            let resolved = provider
                .resolve(ALIAS)
                .expect("the instance")
                .with_capabilities(table);
            provider = provider.with_resolved_for(ALIAS, resolved);
        }
        Device::Nemu(table) => {
            let resolved = provider
                .resolve(ALIAS)
                .expect("the instance")
                .with_configuration(fake_device_configuration("nemu_ipc", "nemu_ipc"))
                .with_capabilities(table);
            provider = provider.with_resolved_for(ALIAS, resolved);
        }
        Device::Handset => {
            state.observed_open.store(true, Ordering::Release);
            provider =
                provider.with_resolved_for(ALIAS, resolved_handset(ALIAS, instance, bound_ios()));
            host_config = host_config
                .with_device_keys(BTreeMap::from([(instance, instance)]))
                .with_device_group_names(BTreeMap::from([(
                    ALIAS.to_owned(),
                    "device.handset".to_owned(),
                )]));
        }
    }
    let host = RuntimeHost::start(host_config, Arc::new(provider)).expect("runtime host");
    Bench {
        temp,
        packages,
        state,
        reader,
        clock,
        host,
    }
}

fn bench(game: &Game) -> Bench {
    bench_of(game, BASE)
}

/// The frame of `state`'s device by the colour `screen` answers from the inputs so far: its first
/// pixel, [`SPOT`] its last, and [`rest_of`] it the others.
fn paint(state: &Arc<FakeState>, screen: impl Fn(usize) -> Colour + Send + Sync + 'static) {
    draw(state, move |inputs, _| (screen(inputs), Vec::new()));
}

/// Pixels of a frame by their index, each with its colour.
type Pixels = Vec<(usize, Colour)>;

/// [`paint`], with the pixels `screen` answers beside the colour drawn over it; it is told how many
/// pixels the frame has.
fn draw(
    state: &Arc<FakeState>,
    screen: impl Fn(usize, usize) -> (Colour, Pixels) + Send + Sync + 'static,
) {
    let device = Arc::downgrade(state);
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let (width, height) = device
                .upgrade()
                .map_or(BASE, |state| state.physical_task_extent());
            let pixels = width as usize * height as usize;
            let (colour, over) = screen(inputs, pixels);
            let rest = rest_of(colour);
            (0..pixels)
                .map(|pixel| match pixel {
                    0 => (pixel, colour),
                    _ if pixel + 1 == pixels => (pixel, SPOT),
                    _ => (pixel, rest),
                })
                .chain(over)
                .collect()
        }));
}

/// `before` until the first effect. After each start of the application its title; after an input
/// on the title, or on `before`, `popup`, until `close-a` is pressed on it: then home.
fn game(state: &Arc<FakeState>, before: Colour, popup: Colour) {
    let device = Arc::downgrade(state);
    // The starts seen so far and the inputs before the last one.
    let started = std::sync::Mutex::new((0_usize, 0_usize));
    paint(state, move |inputs| {
        let Some(state) = device.upgrade() else {
            return before;
        };
        let starts = state.application_count.load(Ordering::Acquire);
        let mut started = started.lock().expect("the last start");
        if started.0 != starts {
            *started = (starts, inputs);
        }
        let closed = state.input_actions.lock().expect("fake inputs").last() == Some(&CLOSE_A);
        match (starts, inputs - started.1) {
            (0, 0) => before,
            (_, 0) => TITLE,
            _ if closed => HOME,
            _ => popup,
        }
    });
}

impl Bench {
    /// After `n` effects the device shows `segments[n]`, the last one after that, one screen per
    /// capture and the last of them on.
    fn show(&self, segments: Vec<Vec<Colour>>) {
        let device = Arc::downgrade(&self.state);
        let shown = std::sync::Mutex::new((usize::MAX, 0_usize));
        paint(&self.state, move |inputs| {
            let starts = device
                .upgrade()
                .map_or(0, |state| state.application_count.load(Ordering::Acquire));
            let effects = inputs + starts;
            let screens = &segments[effects.min(segments.len() - 1)];
            let mut shown = shown.lock().expect("the shown screens");
            if shown.0 != effects {
                *shown = (effects, 0);
            }
            let screen = screens[shown.1.min(screens.len() - 1)];
            shown.1 += 1;
            screen
        });
    }

    /// `title` until the first input, then `before` until the screen's text was read, `after` until
    /// the next input, then home.
    fn show_until_read(&self, before: Colour, after: Colour) {
        self.show_until_reads(1, before, after);
    }

    /// `title` until the first input, then `before` until texts were read `reads` times, `after` from
    /// then on; home after as many inputs more.
    fn show_until_reads(&self, reads: usize, before: Colour, after: Colour) {
        let reader = Arc::clone(&self.reader);
        paint(&self.state, move |inputs| {
            if inputs == 0 {
                TITLE
            } else if inputs > reads {
                HOME
            } else if reader.reads() < reads {
                before
            } else {
                after
            }
        });
    }

    /// Runs `hook` inside the next read of a screen's text.
    fn on_read(&self, hook: impl FnOnce(&FakeState) + Send + 'static) {
        let device = Arc::clone(&self.state);
        *self.reader.on_read.lock().expect("read hook") = Some(Box::new(move || hook(&device)));
    }

    /// From the input `inputs` on, `package` is what the device says is in front.
    fn front_from(&self, inputs: usize, package: Option<&'static str>) {
        *self
            .state
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |sent: usize, _: usize| {
            if sent < inputs {
                Some("neutral.application".to_owned())
            } else {
                package.map(str::to_owned)
            }
        }));
    }

    fn run_request(&self, request: ContainedTaskRequest) -> Run {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let request = request_of(
            &ids,
            RuntimeOperation::run_contained_task(
                ALIAS,
                ids.mint_holder_id().expect("holder"),
                request,
            ),
        );
        let receipt = self
            .host
            .process_request_for_test(&request, connection(4_301))
            .expect("the run is answered");
        let events = self
            .host
            .query_persisted_events_for_test(EventQuery {
                correlation_id: Some(request.correlation_id()),
                ..EventQuery::default()
            })
            .expect("the run's records");
        Run { receipt, events }
    }

    /// A client's run of the package `id` of the game root.
    fn run(&self, id: &str) -> Run {
        self.run_request(request_at(&self.packages.join(GAME).join(id)))
    }

    /// A client's run of `package`, which the game root does not list.
    fn run_unlisted(&self, package: &Package) -> Run {
        let path = self.temp.path().join(package.id);
        package.write(&path);
        self.run_request(request_at(&path))
    }

    /// Every input the device took.
    fn inputs(&self) -> Vec<InputAction> {
        inputs_of(&self.state)
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

fn inputs_of(state: &FakeState) -> Vec<InputAction> {
    state.input_actions.lock().expect("fake inputs").clone()
}

fn request_at(path: &Path) -> ContainedTaskRequest {
    ContainedTaskRequest::new(path.display().to_string()).expect("task request")
}

// ---- What a run recorded.

struct Run {
    receipt: RuntimeReceipt,
    events: Vec<PersistedEvent>,
}

fn facts(events: &[PersistedEvent]) -> impl Iterator<Item = (&PersistedEvent, &TaskSemanticFact)> {
    events.iter().filter_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => Some((event, payload.fact())),
        _ => None,
    })
}

/// The runs' records of screens no page is recognised on, in order, each with the action it names:
/// `pressed <count>/<limit> <went by> <name>`, with whether the press before it changed the screen,
/// `cleared <page> after <presses>` and `left <why> after <presses>`.
fn notes(events: &[PersistedEvent]) -> Vec<(String, Option<ActionId>)> {
    facts(events)
        .filter_map(|(event, fact)| match fact {
            TaskSemanticFact::NavigationWarning { outcome } => {
                note(outcome).map(|note| (note, event.links().action_id().copied()))
            }
            _ => None,
        })
        .collect()
}

fn note(outcome: &Outcome) -> Option<String> {
    let text = |key: &str| {
        outcome
            .value(key)
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{key} in {outcome}"))
    };
    let number = |key: &str| {
        outcome
            .value(key)
            .and_then(Value::as_u64)
            .unwrap_or_else(|| panic!("{key} in {outcome}"))
    };
    match outcome.code().as_str() {
        "contained_task_unknown_screen_pressed" => Some(format!(
            "pressed {}/{} {} {}{}",
            number("count"),
            number("limit_count"),
            text("unknown_screen_gesture"),
            text("label"),
            match outcome.value("last_press_changed").and_then(Value::as_bool) {
                Some(true) => " changed",
                Some(false) => " unchanged",
                None => "",
            }
        )),
        "contained_task_unknown_screen_cleared" => Some(format!(
            "cleared {} after {}",
            text("page_id"),
            number("presses")
        )),
        "contained_task_unknown_screen_left" => Some(format!(
            "left {} after {}",
            text("unknown_screen_stop"),
            number("presses")
        )),
        _ => None,
    }
}

/// [`notes`] without the actions.
fn said(events: &[PersistedEvent]) -> Vec<String> {
    notes(events).into_iter().map(|(note, _)| note).collect()
}

/// The outcome of the run's record of a screen no page is recognised on whose code ends in `word`.
fn noted(events: &[PersistedEvent], word: &str) -> Outcome {
    let code = format!("contained_task_unknown_screen_{word}");
    facts(events)
        .find_map(|(_, fact)| match fact {
            TaskSemanticFact::NavigationWarning { outcome } if outcome.code().as_str() == code => {
                Some(outcome.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {code}: {:?}", said(events)))
}

/// Every input intent, with its links' action and run.
fn intents(events: &[PersistedEvent]) -> Vec<(&PersistedEvent, &InputIntentProvenance)> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Input(InputPayload::Intent(intent)) => {
                Some((event, intent.provenance().expect("the intent's input")))
            }
            _ => None,
        })
        .collect()
}

/// The page each step of the runs ended on.
fn step_ends(events: &[PersistedEvent]) -> Vec<(String, String)> {
    facts(events)
        .filter_map(|(_, fact)| match fact {
            TaskSemanticFact::StepFinished {
                operation_label,
                page_label,
                ..
            } => Some((operation_label.clone(), page_label.clone())),
            _ => None,
        })
        .collect()
}

impl Run {
    fn succeeded(&self) -> bool {
        matches!(
            self.receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        )
    }

    /// The run's terminal failure.
    fn failure(&self) -> Outcome {
        facts(&self.events)
            .find_map(|(_, fact)| match fact {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a failed terminal: {:?}", self.receipt))
    }

    fn said(&self) -> Vec<String> {
        said(&self.events)
    }
}

/// The code a run of the startup package fails with on `screens` over a root without the member.
fn failure_without_the_member(screens: &[Vec<Colour>]) -> String {
    let bench = bench(&Game::of(Some(None)));
    bench.show(screens.to_vec());
    let run = bench.run(STARTUP);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.reader.reads(), 0, "nothing is read");
    let code = run.failure().code().as_str().to_owned();
    bench.close();
    code
}

// ---- On its way home, one run.

/// Gates 1 and 15: the startup package's press meets a screen with one close word. It is pressed
/// once, in the middle of its box, the run goes on to `home` and succeeds, though the step's own
/// limit (1000 ms) is shorter than the screen's `settle_ms`; the other text of the screen is in no
/// record. Each input's intent names the frame taken right before it, which the run's capture
/// summary holds pinned as one before an input.
#[test]
fn us2_one_close_word_is_pressed_once_and_the_run_reaches_home() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![vec![TITLE], vec![POPUP], vec![HOME]]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 1);
    let ledger = serde_json::to_string(&all_events(&bench.host)).expect("the ledger encodes");
    assert!(
        !ledger.contains(SENTENCE),
        "the screen's text is in no record"
    );

    let mut frames: Vec<FrameId> = Vec::new();
    let mut before = Vec::new();
    for event in &run.events {
        match event.payload() {
            EventPayload::Capture(CapturePayload::Completed(_)) => {
                frames.push(*event.links().frame_id().expect("a captured frame's id"));
            }
            EventPayload::Input(InputPayload::Intent(_)) => {
                before.push(*frames.last().expect("a frame before the input"));
            }
            _ => {}
        }
    }
    assert_eq!(
        intents(&run.events)
            .iter()
            .map(|(_, intent)| intent.before_frame_id)
            .collect::<Vec<_>>(),
        before.iter().copied().map(Some).collect::<Vec<_>>(),
        "the frame right before each input"
    );
    let pinned = run
        .events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::SummaryCommitted(summary)) => Some(
                summary
                    .summary()
                    .pinned()
                    .iter()
                    .filter(|pin| pin.reason() == PinnedFrameReason::PreInput)
                    .map(|pin| {
                        let index = pin.frame_index().expect("a pinned frame");
                        frames[usize::try_from(index).expect("a frame's index")]
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .expect("the run's capture summary");
    assert_eq!(pinned, before);
    bench.close();
}

/// Gate 2: two such screens one after the other, each with its word, are two presses, each word at
/// its own box.
#[test]
fn us2_two_screens_in_a_row_are_closed_by_their_own_words() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![vec![TITLE], vec![POPUP], vec![SECOND], vec![HOME]]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 close_word close-b changed",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A, CLOSE_B]);
    assert_eq!(bench.reader.reads(), 2, "each screen is read once");
    bench.close();
}

/// Gate 3: screens without a word are tried at the declared positions in their order, a press that
/// changed nothing going on to the next one and a changed screen from the first again.
#[test]
fn us2_screens_without_a_word_are_tried_at_the_positions_in_their_order() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![
        vec![TITLE],
        vec![PLAIN],
        vec![PLAIN],
        vec![PLAIN_TOO],
        vec![PLAIN_TOO],
        vec![PLAIN_TOO],
        vec![HOME],
    ]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 position blank",
            "pressed 2/8 position middle unchanged",
            "pressed 3/8 position blank changed",
            "pressed 4/8 position middle unchanged",
            "pressed 5/8 position back unchanged",
            "cleared home after 5"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, BLANK, MIDDLE, BLANK, MIDDLE, BACK]);
    bench.close();
}

/// Gate 4: two close words, a close word beside a choice word, and one close word in two places each ask
/// something: nothing of the screen is pressed, no position either, and the run ends with its own
/// code, which counts what was shown. (A choice word alone, which did so too, leaves the screen since
/// item 49 of the rulings of 12-26: `gate_unknown_screen_s3b`'s.)
#[test]
fn us2_a_screen_that_asks_something_ends_the_run_with_nothing_pressed() {
    assert_asking(&[(TWO_BUTTONS, 2, 0), (POPUP_ASKS, 1, 1), (SAME_TWICE, 2, 0)]);
}

/// Item 23 of the rulings of 12-26: two buttons side by side that a read gives as one box, whose text
/// is a declared word right after another. It is no screen without a word: no position is pressed,
/// and the run ends as on two boxes, both words counted.
#[test]
fn us2_two_buttons_read_as_one_box_end_the_run_with_nothing_pressed() {
    assert_asking(&[(ONE_BOX_ASKS, 1, 1), (ONE_BOX_CLOSES, 2, 0)]);
}

/// Each of `screens`, met after the startup package's press, ends the run as one that asks something,
/// with the close words and the choice words it shows, and nothing is pressed on it.
#[track_caller]
fn assert_asking(screens: &[(Colour, u32, u32)]) {
    for &(screen, close_words, choice_words) in screens {
        let bench = bench(&Game::declaring(member()));
        bench.show(vec![vec![TITLE], vec![screen]]);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{:?}", run.receipt);
        let failure = run.failure();
        assert_eq!(failure.code().as_str(), CHOICE_CODE);
        for (key, shown) in [
            ("close_words_shown", close_words),
            ("choice_words_shown", choice_words),
            ("presses", 0),
        ] {
            assert_eq!(failure.value(key), Some(&json!(shown)), "{key}: {failure}");
        }
        assert!(run.said().is_empty(), "{:?}", run.said());
        assert_eq!(bench.inputs(), [STEP]);
        bench.close();
    }
}

/// Gate 5: a screen nothing moves is left once every position was tried, once in the run, its text
/// read again after each press that changed nothing, and the run fails with the code it fails with
/// over a root without the member.
#[test]
fn us2_a_screen_nothing_moves_is_left_and_the_run_fails_as_without_the_member() {
    let screens = [vec![TITLE], vec![PLAIN]];
    let bench = bench(&Game::declaring(member()));
    bench.show(screens.to_vec());
    let run = bench.run(STARTUP);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 position blank",
            "pressed 2/8 position middle unchanged",
            "pressed 3/8 position back unchanged",
            "left no_gesture_left after 3"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, BLANK, MIDDLE, BACK]);
    assert_eq!(bench.reader.reads(), 4);
    assert_eq!(
        run.failure().code().as_str(),
        failure_without_the_member(&screens)
    );
    bench.close();
}

/// Gate 6: a screen that changes on every frame while the step waits, for less than `settle_ms` (its own
/// limit is 1000 ms), and one that gives way to `home` before it stayed unchanged for `settle_ms`, are
/// neither read nor pressed, and nothing is recorded of them. (One that goes on changing for `settle_ms`
/// is read since item 37 of the rulings of 12-26: `gate_unknown_screen_s3b`'s.)
#[test]
fn us2_a_screen_that_moves_or_passes_is_neither_read_nor_pressed() {
    let bench = bench(&Game::declaring(member()));
    let turns = AtomicUsize::new(0);
    paint(&bench.state, move |inputs| {
        if inputs == 0 {
            TITLE
        } else if turns.fetch_add(1, Ordering::AcqRel).is_multiple_of(2) {
            POPUP
        } else {
            PLAIN
        }
    });
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.reader.reads(), 0);
    assert_eq!(bench.inputs(), [STEP]);
    bench.close();

    let bench = bench_of(&Game::declaring(member()), BASE);
    bench.show(vec![vec![TITLE], vec![POPUP, POPUP, POPUP, HOME]]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.reader.reads(), 0);
    assert_eq!(bench.inputs(), [STEP]);
    bench.close();
}

/// Gates 7 and 9: a main package's step and a declared prerequisite package's step meet the same
/// screen and nothing is done, since neither is on the way home; nor does the startup package do
/// anything on a page of its own it does not wait for, or on one the page list holds.
#[test]
fn us2_nothing_is_done_off_the_way_home_or_on_a_page() {
    let lead = route(LEAD, "other", "title");
    let mut main = route(MAIN, "title", "home");
    main.members["entry_page"] = json!(["title"]);
    main.prerequisite = Some(LEAD);
    let mut game = Game::declaring(member());
    game.packs.push(lead);
    for (case, package, screens) in [
        (
            "a main package",
            Some(&main),
            vec![vec![TITLE], vec![POPUP]],
        ),
        (
            "a prerequisite",
            Some(&main),
            vec![vec![OTHER], vec![POPUP]],
        ),
        ("a page of its own", None, vec![vec![TITLE], vec![OTHER]]),
        ("a listed page", None, vec![vec![TITLE], vec![LISTED]]),
    ] {
        let bench = bench(&game);
        bench.show(screens);
        let run = match package {
            Some(main) => bench.run_unlisted(main),
            None => bench.run(STARTUP),
        };
        assert!(!run.succeeded(), "{case}: {:?}", run.receipt);
        assert!(run.said().is_empty(), "{case}: {:?}", run.said());
        assert_ne!(run.failure().code().as_str(), CHOICE_CODE, "{case}");
        assert_eq!(bench.reader.reads(), 0, "{case}");
        assert!(
            bench.inputs().iter().all(|input| *input == STEP),
            "{case}: {:?}",
            bench.inputs()
        );
        bench.close();
    }
}

// ---- On its way home, every layer.

/// The layers the run admitted.
fn layers(run: &Run) -> Vec<(String, Option<TaskEntryRecoveryRole>)> {
    facts(&run.events)
        .filter_map(|(_, fact)| match fact {
            TaskSemanticFact::EntryRecoveryPackageAdmitted {
                package_label,
                role,
                ..
            } => Some((package_label.clone(), *role)),
            _ => None,
        })
        .collect()
}

/// Gate 8, the layers of a main package's run whose screen is not its entry `home`: the registry's
/// return-home package, the request's own recovery package (which the bundle registers as nothing)
/// and a step of the recovery chain each leave `sleep`, meet the screen, close it and reach `home`,
/// where the main package starts and succeeds.
#[test]
fn us2_the_layers_that_lead_home_act() {
    let main = || {
        let mut main = route(MAIN, "home", "done");
        main.members["entry_page"] = json!(["home"]);
        main
    };
    let scenes = || vec![vec![SLEEP], vec![POPUP], vec![HOME], vec![DONE]];
    let assert_led = |run: &Run, bench: &Bench, id: &str, role: Option<TaskEntryRecoveryRole>| {
        assert!(run.succeeded(), "{id}: {:?}", run.receipt);
        assert_eq!(layers(run), [(id.to_owned(), role)]);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{id}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, STEP], "{id}");
    };

    let mut game = Game::declaring(member());
    game.packs.push(route(RETURN_HOME, "sleep", "home"));
    game.uses.push((RETURN_HOME, "return_home"));
    let returning = bench(&game);
    returning.show(scenes());
    let run = returning.run_unlisted(&main());
    assert_led(
        &run,
        &returning,
        RETURN_HOME,
        Some(TaskEntryRecoveryRole::ReturnHome),
    );
    returning.close();

    let bound = bench(&Game::declaring(member()));
    bound.show(scenes());
    let recovery = bound.temp.path().join("recovery.zip");
    fs::write(&recovery, route(RETURN_HOME, "sleep", "home").zip()).expect("write the package");
    let directory = bound.temp.path().join(MAIN);
    main().write(&directory);
    let request = request_at(&directory)
        .with_recovery(
            ContainedTaskRecoveryBinding::new(recovery.display().to_string())
                .expect("a recovery package"),
        )
        .expect("a request with its recovery package");
    let run = bound.run_request(request);
    assert!(run.succeeded(), "a bound package: {:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(bound.inputs(), [STEP, CLOSE_A, STEP]);
    bound.close();

    let mut game = Game::declaring(member());
    game.packs.push(route(WAKE, "sleep", "home"));
    game.chain = vec![WAKE];
    let chained = bench(&game);
    chained.show(scenes());
    let run = chained.run_unlisted(&main());
    assert_led(
        &run,
        &chained,
        WAKE,
        Some(TaskEntryRecoveryRole::RecoveryChain),
    );
    chained.close();
}

// ---- What it does not press.

/// Gate 10: a read whose time ran out, one that dropped boxes (with a declared word among those it
/// read, and with none) and a word below the target's floor leave the screen with nothing pressed,
/// the first three with their cause; the run is not ended: its step's wait goes on in what is left of
/// its own time, and the run succeeds once `home` shows.
#[test]
fn us2_a_text_not_read_whole_leaves_the_screen_and_the_run_goes_on() {
    let truncated = Some("text_read_blocks_truncated");
    for (screen, stop, cause) in [
        (
            LATE,
            "text_unread",
            Some("recognition_pack_provider_failed"),
        ),
        (DROPPED, "text_unread", truncated),
        (DROPPED_PLAIN, "text_unread", truncated),
        (UNSURE, "word_uncertain", None),
    ] {
        let mut game = Game::declaring(member());
        game.packs = vec![startup().patient()];
        let bench = bench(&game);
        bench.show_until_read(screen, HOME);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{stop} {cause:?}: {:?}", run.receipt);
        assert_eq!(run.said(), [format!("left {stop} after 0")]);
        let left = noted(&run.events, "left");
        assert_eq!(
            left.causes()
                .iter()
                .map(|link| link.outcome().code().as_str())
                .collect::<Vec<_>>(),
            Vec::from_iter(cause),
            "{stop}"
        );
        assert_eq!(bench.inputs(), [STEP]);
        assert_eq!(bench.reader.reads(), 1);
        bench.close();
    }
}

/// Gate 11: the screen changes after its text was read. What was read of it is not pressed; the
/// screen that came is judged anew, and its own word closes it.
#[test]
fn us2_a_screen_that_changed_since_its_read_is_judged_again() {
    let bench = bench(&Game::declaring(member()));
    bench.show_until_read(POPUP, SECOND);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-b", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_B]);
    assert_eq!(bench.reader.reads(), 2);
    bench.close();
}

/// Gate 12: the presses, the time on such screens and the run's own time each end the handling
/// before a step they have no room for: a read and a press take up to 1000 ms, the 2000 ms after the
/// press and the 3000 ms a press keeps on an emulator, which 10000 ms hold once after the 3000 ms the
/// screen settles.
#[test]
fn us2_each_limit_leaves_the_screen() {
    let short = Package {
        timeout_ms: 6_000,
        ..startup()
    };
    for (member, package, notes, inputs) in [
        (
            member_with(&[("max_presses", json!(1))]),
            startup(),
            vec!["pressed 1/1 position blank", "left presses_used after 1"],
            vec![STEP, BLANK],
        ),
        (
            member_with(&[("max_ms", json!(10_000)), ("after_press_ms", json!(2_000))]),
            startup(),
            vec!["pressed 1/8 position blank", "left time_used after 1"],
            vec![STEP, BLANK],
        ),
        (
            member(),
            short,
            vec!["left run_time_short after 0"],
            vec![STEP],
        ),
    ] {
        let mut game = Game::declaring(member);
        game.packs = vec![package];
        let bench = bench(&game);
        bench.show(vec![vec![TITLE], vec![PLAIN]]);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{:?}", run.receipt);
        assert_eq!(run.said(), notes);
        assert_eq!(bench.inputs(), inputs);
        bench.close();
    }
}

/// Gate 13: two hosts, record by record over the whole ledger. The startup package on the screen
/// records over a root whose `interrupts.json` has no member what it records over a root without
/// the file; and a main package, on no way home, records over a root with the member what it
/// records over the root without the file.
#[test]
fn us2_without_the_member_and_off_the_way_home_the_ledger_is_the_same() {
    let trace = |interrupts: Option<Option<Value>>, package: &Package| {
        let bench = bench(&Game::of(interrupts));
        bench.show(vec![vec![TITLE], vec![POPUP]]);
        bench.run_unlisted(package);
        let records = normalised_ledger(&bench.host, &bench.temp);
        let inputs = bench.inputs();
        let captures = bench.state.capture_count.load(Ordering::Acquire);
        bench.close();
        (records, inputs, captures)
    };
    for (case, interrupts, package) in [
        ("no member", Some(None), startup()),
        (
            "off the way home",
            Some(Some(member())),
            route(MAIN, "title", "home"),
        ),
    ] {
        let (without, inputs, captures) = trace(None, &package);
        let (with, same_inputs, same_captures) = trace(interrupts, &package);
        for (index, (with, without)) in with.iter().zip(&without).enumerate() {
            assert_eq!(with, without, "{case}: record {index}");
        }
        assert_eq!(with.len(), without.len(), "{case}");
        assert_eq!((inputs, captures), (same_inputs, same_captures), "{case}");
    }
}

/// Gate 14: on a display twice as high and wider than the base allows, the word's box is pressed
/// where it was seen, by the scale alone, and a position is moved by its anchor and then scaled.
#[test]
fn us2_on_a_translated_display_a_word_stays_where_it_was_seen_and_a_position_moves() {
    let mut package = startup();
    package.base = WIDE_BASE;
    let mut game = Game::declaring(member_with(&[(
        "positions",
        json!([{"id": "corner", "x": 140, "y": 80, "width": 10, "height": 6,
                "display_anchor": "bottom_right"}]),
    )]));
    game.packs = vec![package];
    game.by_height = true;
    // By its height the frame is twice the base, 195x90 there: 35 more across.
    let bench = bench_of(&game, (390, 180));
    bench.show(vec![vec![TITLE], vec![POPUP], vec![POPUP], vec![HOME]]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 position corner unchanged",
            "cleared home after 2"
        ]
    );
    assert_eq!(
        bench.inputs()[1..],
        [
            InputAction::Tap { x: 320, y: 90 },
            InputAction::Tap { x: 360, y: 166 }
        ]
    );
    bench.close();
}

/// Gate 18: the inputs of one run and a client's are told apart. The screen comes while the step
/// that starts the application, which sends no input, waits for `title`: the press on it names the
/// run and no step, and the record of the press names the press's action; the next step's press
/// names that step; a client's own input names neither a run nor a step.
#[test]
fn us2_the_press_is_no_steps_input() {
    let mut game = Game::declaring(member());
    game.packs = vec![two_steps(false)];
    let bench = bench(&game);
    bench.show(vec![vec![PLAIN], vec![POPUP], vec![TITLE], vec![HOME]]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(bench.inputs(), [CLOSE_A, STEP]);
    let step = facts(&run.events)
        .find_map(|(event, fact)| match fact {
            TaskSemanticFact::EffectIntent {
                operation_label, ..
            } if operation_label == "press" => event.links().action_id().copied(),
            _ => None,
        })
        .expect("the step's action");
    let inputs = intents(&run.events);
    let [(closing, close), (pressing, press)] = inputs.as_slice() else {
        panic!("two inputs: {}", inputs.len());
    };
    assert_eq!(close.source_step_action_id, None);
    assert!(closing.links().run_id().is_some());
    assert_eq!(press.source_step_action_id, Some(step));
    assert!(pressing.links().run_id().is_some());
    assert_eq!(
        notes(&run.events),
        [
            (
                "pressed 1/8 close_word close-a".to_owned(),
                closing.links().action_id().copied()
            ),
            ("cleared title after 1".to_owned(), None)
        ]
    );

    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let (_, token) = client.acquire(ALIAS);
    let tap = client.request(RuntimeOperation::Input {
        frame: None,
        token,
        action: MIDDLE,
    });
    assert_eq!(client.send(&tap).state(), RuntimeReceiptState::Completed);
    drop(client);
    let asked = bench
        .host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(tap.request_id()),
            ..EventQuery::default()
        })
        .expect("the client's records");
    let inputs = intents(&asked);
    let [(tapping, tapped)] = inputs.as_slice() else {
        panic!("one input: {}", inputs.len());
    };
    assert_eq!(tapped.source_step_action_id, None);
    assert!(tapping.links().run_id().is_none());
    bench.close();
}

/// Gate 19: a press leads to a page only the page list holds. With one close word on it, it is
/// pressed on; without a word it is handed back, no position tried, and the run fails as it does
/// on such a page today.
#[test]
fn us2_a_listed_page_after_a_press_is_pressed_by_its_word_alone() {
    let worded = bench(&Game::declaring(member()));
    worded.show(vec![vec![TITLE], vec![POPUP], vec![LISTED], vec![HOME]]);
    let run = worded.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 close_word close-b changed",
            "cleared home after 2"
        ]
    );
    assert_eq!(worded.inputs(), [STEP, CLOSE_A, CLOSE_B]);
    worded.close();

    let wordless = bench(&Game::declaring(member()));
    wordless.show(vec![vec![TITLE], vec![POPUP], vec![SHELF]]);
    let run = wordless.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared shelf after 1"]
    );
    assert_eq!(wordless.inputs(), [STEP, CLOSE_A]);
    assert_eq!(wordless.reader.reads(), 2);
    assert_eq!(
        run.failure().code().as_str(),
        failure_without_the_member(&[vec![TITLE], vec![SHELF]])
    );
    wordless.close();
}

/// Gate 20: with another application in front nothing is pressed and the screen is left; where the
/// read of what is in front fails, the press is made, and its record carries that read's outcome.
#[test]
fn us2_what_is_in_front_is_read_before_a_press() {
    let covered = bench(&Game::declaring(member()));
    covered.show(vec![vec![TITLE], vec![POPUP]]);
    *covered
        .state
        .foreground_script
        .lock()
        .expect("foreground script") = Some(Arc::new(|inputs: usize, _: usize| {
        Some(
            if inputs == 0 {
                "neutral.application"
            } else {
                "neutral.other"
            }
            .to_owned(),
        )
    }));
    let run = covered.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left other_application after 0"]);
    assert_eq!(covered.inputs(), [STEP]);
    covered.close();

    let unread = bench(&Game::declaring(member()));
    unread.show(vec![vec![TITLE], vec![POPUP], vec![HOME]]);
    let device = Arc::clone(&unread.state);
    // The next foreground query after the screen's read is the one before the press.
    *unread.reader.on_read.lock().expect("read hook") = Some(Box::new(move || {
        *device
            .foreground_error_once
            .lock()
            .expect("foreground error") = Some(DeviceError::transient("no answer in time"));
    }));
    let run = unread.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(unread.inputs(), [STEP, CLOSE_A]);
    assert_eq!(
        noted(&run.events, "pressed")
            .causes()
            .iter()
            .map(|link| link.outcome().code().as_str())
            .collect::<Vec<_>>(),
        ["application_foreground_unknown"]
    );
    unread.close();
}

// ---- The coordinator's rulings of 12-26 on the review of the loop.

/// The outcome codes of `outcome`'s causes.
fn causes(outcome: &Outcome) -> Vec<&str> {
    outcome
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str())
        .collect()
}

/// The first that blocks: a page that came while the text was read is not pressed on, though the
/// frame hardly changed. `home` shows one pixel away from the screen that was read: before any press
/// the run goes on with nothing done; after a press that changed nothing it is the page that came.
#[test]
fn us2_a_page_that_came_since_the_read_is_not_pressed_on() {
    for (reads, notes, inputs) in [
        (1, vec![], vec![STEP]),
        (
            2,
            vec!["pressed 1/8 position blank", "cleared home after 1"],
            vec![STEP, BLANK],
        ),
    ] {
        let bench = bench(&Game::declaring(member()));
        bench.show_until_reads(reads, NEARLY_HOME, HOME);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{reads}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{reads}");
        assert_eq!(bench.inputs(), inputs, "{reads}");
        assert_eq!(bench.reader.reads(), reads);
        bench.close();
    }
}

/// The first that blocks, the tighter bound: a frame that changed too little for a change, but more
/// than a press allows, has its text read once more. A dialog with a word came in the place of one
/// without: its word is pressed, no position. A screen that shimmers between two shades of one dialog
/// reads the same and is pressed after that one read.
#[test]
fn us2_a_screen_a_little_changed_since_its_read_is_read_once_more() {
    let replaced = bench(&Game::declaring(member()));
    replaced.show_until_read(PLAIN, PLAIN_NEXT);
    let run = replaced.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-b", "cleared home after 1"]
    );
    assert_eq!(replaced.inputs(), [STEP, CLOSE_B]);
    assert_eq!(replaced.reader.reads(), 2);
    replaced.close();

    let shimmering = bench(&Game::declaring(member()));
    let turns = AtomicUsize::new(0);
    paint(&shimmering.state, move |inputs| match inputs {
        0 => TITLE,
        1 if turns.fetch_add(1, Ordering::AcqRel).is_multiple_of(2) => POPUP,
        1 => POPUP_SHADE,
        _ => HOME,
    });
    let run = shimmering.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(shimmering.inputs(), [STEP, CLOSE_A]);
    assert_eq!(shimmering.reader.reads(), 2);
    shimmering.close();
}

/// The second that blocks: a press brings another dialog in the place of the first, too like it for
/// the frame to tell. Its text is read before anything else is pressed: one that asks something ends
/// the run, one with a word of its own is pressed by it as a new screen, one not read whole is left;
/// no position is tried on any.
#[test]
fn us2_a_dialog_in_the_place_of_another_is_read_before_the_next_press() {
    let asking = bench(&Game::declaring(member()));
    asking.show(vec![vec![TITLE], vec![POPUP], vec![POPUP_ASKS]]);
    let run = asking.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    let failure = run.failure();
    assert_eq!(failure.code().as_str(), CHOICE_CODE);
    for key in ["close_words_shown", "choice_words_shown", "presses"] {
        assert_eq!(failure.value(key), Some(&json!(1)), "{key}: {failure}");
    }
    assert_eq!(run.said(), ["pressed 1/8 close_word close-a"]);
    assert_eq!(asking.inputs(), [STEP, CLOSE_A]);
    asking.close();

    let next = bench(&Game::declaring(member()));
    next.show(vec![vec![TITLE], vec![POPUP], vec![POPUP_NEXT], vec![HOME]]);
    let run = next.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 close_word close-b changed",
            "cleared home after 2"
        ]
    );
    assert_eq!(next.inputs(), [STEP, CLOSE_A, CLOSE_B]);
    next.close();

    let unread = bench(&Game::declaring(member()));
    unread.show(vec![vec![TITLE], vec![POPUP], vec![POPUP_DROPPED]]);
    let run = unread.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "left text_unread after 1"]
    );
    assert_eq!(unread.inputs(), [STEP, CLOSE_A]);
    unread.close();
}

/// The second that blocks, its supplement: a screen without a word whose numbers run reads otherwise
/// each time and is no new screen for that. The first position did nothing, and the second is tried.
#[test]
fn us2_a_screen_with_a_countdown_is_tried_at_the_next_position() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![
        vec![TITLE],
        vec![COUNTING],
        vec![COUNTING],
        vec![HOME],
    ]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 position blank",
            "pressed 2/8 position middle unchanged",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, BLANK, MIDDLE]);
    assert_eq!(bench.reader.reads(), 2);
    bench.close();
}

/// The same supplement: the numbers run on, and beside them two buttons came in a frame that hardly
/// changed. That is a screen that asks something: the run ends with nothing of it pressed, no
/// position either.
#[test]
fn us2_a_screen_with_a_countdown_that_comes_to_ask_ends_the_run() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![vec![TITLE], vec![COUNTING], vec![COUNTING_ASKS]]);
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    let failure = run.failure();
    assert_eq!(failure.code().as_str(), CHOICE_CODE);
    for key in ["close_words_shown", "choice_words_shown", "presses"] {
        assert_eq!(failure.value(key), Some(&json!(1)), "{key}: {failure}");
    }
    assert_eq!(run.said(), ["pressed 1/8 position blank"]);
    assert_eq!(bench.inputs(), [STEP, BLANK]);
    assert_eq!(bench.reader.reads(), 2);
    bench.close();
}

/// The second supplement: a button's box a detector draws 2 pixels apart is the same button. Its press
/// did nothing, and the first position is tried. 9 pixels, one more than a box may move by, are
/// another place: a new screen, whose button is pressed where it stands now.
#[test]
fn us2_a_button_a_few_pixels_on_is_the_same_one() {
    let tap = |x: i32| InputAction::Tap { x, y: 45 };
    for (screen, notes, inputs) in [
        (
            DRIFTING,
            [
                "pressed 1/8 close_word close-a",
                "pressed 2/8 position blank unchanged",
                "cleared home after 2",
            ],
            [STEP, tap(30), BLANK],
        ),
        (
            MOVING,
            [
                "pressed 1/8 close_word close-a",
                "pressed 2/8 close_word close-a changed",
                "cleared home after 2",
            ],
            [STEP, tap(30), tap(39)],
        ),
    ] {
        let mut package = startup();
        package.base = WIDE_BASE;
        let mut game = Game::declaring(member());
        game.packs = vec![package];
        let bench = bench_of(&game, WIDE_BASE);
        bench.show(vec![vec![TITLE], vec![screen], vec![screen], vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{:?}", run.receipt);
        assert_eq!(run.said(), notes);
        assert_eq!(bench.inputs(), inputs);
        assert_eq!(bench.reader.reads(), 2);
        bench.close();
    }
}

/// The third that blocks, and gate 8's recheck of an entry. A main package starts on `shelf`, which
/// it tells by another colour than the page list's. An edge's package leads there from `home`, and
/// the screen comes while the main package's entry is looked at again. The run that only went by the
/// edge does nothing about it and ends unconfirmed; the same way after a recovery chain step, which
/// returned home, is on the way there: the screen is closed and the main package runs. So is the
/// recheck of a prerequisite's entry after the return-home package.
#[test]
fn us2_an_entry_looked_at_again_is_on_the_way_home_only_after_a_return_home() {
    let entered = |id: &'static str, page: &'static str, to: &'static str| {
        let mut package = route(id, page, to);
        package.members["entry_page"] = json!([page]);
        package
    };
    // A page of the page list, then the screen. No input comes between the end of the layer that leads
    // there and the look at the entry after it, so frames tell them apart: the layer ends on the first
    // (a hop on the second, its own check), and the entry is looked at every 200 ms for 1000, on up to
    // six frames, the screen on the fourth of them at the latest.
    let covered = |page: Colour| vec![page, page, page, page, POPUP];
    let mut game = Game::declaring(member());
    game.packs.push(route(WAKE, "sleep", "home"));
    game.packs.push(route(HOP, "home", "shelf"));
    game.chain = vec![WAKE];
    game.edges = vec![("home", "shelf", HOP)];
    let main = Package {
        recoloured: vec![("shelf", ENTRY)],
        ..entered(MAIN, "shelf", "done")
    };

    let hopped = bench(&game);
    hopped.show(vec![vec![HOME], covered(SHELF)]);
    let run = hopped.run_unlisted(&main);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        layers(&run),
        [(HOP.to_owned(), Some(TaskEntryRecoveryRole::NavigationHop))]
    );
    assert_eq!(
        run.failure().code().as_str(),
        "contained_task_navigation_entry_unconfirmed"
    );
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(hopped.reader.reads(), 0);
    assert_eq!(hopped.inputs(), [STEP]);
    hopped.close();

    let returned = bench(&game);
    returned.show(vec![
        vec![SLEEP],
        vec![HOME],
        covered(SHELF),
        vec![ENTRY],
        vec![DONE],
    ]);
    let run = returned.run_unlisted(&main);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared shelf after 1"]
    );
    assert_eq!(returned.inputs(), [STEP, STEP, CLOSE_A, STEP]);
    returned.close();

    // The prerequisite writes its entry as a set: one that is a page's name alone is not looked at by
    // the gate, and no return-home package stands before it.
    let mut game = Game::declaring(member());
    game.packs.push(route(RETURN_HOME, "sleep", "home"));
    game.uses.push((RETURN_HOME, "return_home"));
    game.packs.push(Package {
        recoloured: vec![("home", ENTRY)],
        ..entered(LEAD, "home", "title")
    });
    let main = Package {
        prerequisite: Some(LEAD),
        ..entered(MAIN, "title", "done")
    };
    let gated = bench(&game);
    gated.show(vec![
        vec![SLEEP],
        covered(HOME),
        vec![ENTRY],
        vec![TITLE],
        vec![DONE],
    ]);
    let run = gated.run_unlisted(&main);
    assert_eq!(
        layers(&run),
        [
            (LEAD.to_owned(), Some(TaskEntryRecoveryRole::Prerequisite)),
            (
                RETURN_HOME.to_owned(),
                Some(TaskEntryRecoveryRole::ReturnHome)
            ),
        ]
    );
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    // The screen was closed after the return-home package's end, not in a wait of its own.
    let place = |wanted: &dyn Fn(&TaskSemanticFact) -> bool| {
        facts(&run.events)
            .position(|(_, fact)| wanted(fact))
            .expect("the record")
    };
    let returned_home = place(&|fact| {
        matches!(
            fact,
            TaskSemanticFact::EntryRecoveryCompleted { package_label, .. }
                if package_label == RETURN_HOME
        )
    });
    let pressed = place(&|fact| matches!(fact, TaskSemanticFact::NavigationWarning { .. }));
    assert!(returned_home < pressed, "{returned_home} {pressed}");
    assert_eq!(gated.inputs(), [STEP, CLOSE_A, STEP, STEP]);
    gated.close();
}

/// Item 24 of the rulings of 12-26: a press brings frames of the other orientation. Whatever is in
/// front then (another application, the instance's own, or no answer), the screen is left and the run
/// ends as on a page its package does not know, the refused frame its cause; what is in front tells
/// only why the screen was left, and a read of it that said nothing stands beside the refusal.
#[test]
fn us2_a_frame_of_no_use_after_a_press_ends_the_run_as_an_unknown_page() {
    const TURNED: &str = "display_map_unresolved";
    for (front, stop, why) in [
        (Some("neutral.other"), "other_application", vec![]),
        (Some("neutral.application"), "frame_unusable", vec![TURNED]),
        (None, "frame_unusable", vec![TURNED]),
    ] {
        let bench = bench(&Game::declaring(member()));
        bench.show(vec![vec![TITLE], vec![POPUP]]);
        bench.front_from(2, front);
        // The input after the read is the press.
        let device = Arc::clone(&bench.state);
        bench.on_read(move |state| {
            *state.input_hook.lock().expect("input hook") = Some(Box::new(move || {
                *device.physical_task_extent.lock().expect("frame size") = Some((BASE.1, BASE.0));
            }));
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "pressed 1/8 close_word close-a".to_owned(),
                format!("left {stop} after 1")
            ]
        );
        let left = noted(&run.events, "left");
        assert_eq!(causes(&left), why, "{front:?}");
        assert_eq!(
            left.codes()
                .iter()
                .any(|code| code.as_str() == "application_foreground_unknown"),
            front.is_none(),
            "{front:?}"
        );
        let failure = run.failure();
        assert_eq!(
            failure.code().as_str(),
            "contained_task_page_unknown",
            "{front:?}: {failure}"
        );
        assert_eq!(causes(&failure), [TURNED], "{front:?}: {failure}");
        assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
        bench.close();
    }
}

/// The first that does not block, before a press: the screen turns while its text is read. Nothing
/// is done and nothing recorded, and the wait of the step that started the application goes on over
/// the turned frames, as it does without the member, to the `title` that follows them.
#[test]
fn us2_a_turned_frame_before_a_press_is_left_to_the_wait() {
    let mut game = Game::declaring(member());
    game.packs = vec![two_steps(false).patient()];
    let bench = bench(&game);
    let (device, reader) = (Arc::downgrade(&bench.state), Arc::clone(&bench.reader));
    paint(&bench.state, move |inputs| {
        let started = device
            .upgrade()
            .is_some_and(|state| state.application_count.load(Ordering::Acquire) > 0);
        match (started, inputs, reader.reads()) {
            (false, ..) => PLAIN,
            (true, 0, 0) => POPUP,
            (true, 0, _) => TITLE,
            _ => HOME,
        }
    });
    // The two captures after the read.
    bench.on_read(|state| {
        state.captures_at_application.store(
            state.capture_count.load(Ordering::Acquire),
            Ordering::Release,
        );
        state.turn_after_application(2);
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(bench.reader.reads(), 1);
    bench.close();
}

/// The second that does not block, on an iOS handset: the one device whose coordinate input has a
/// read before it is sent, since 0.12.196 of the interface's orientation alone. The screen comes while
/// the step that starts the application waits for `title`. The application is in front, or only the
/// frame is of its other orientation, so the press is asked for, and its own read, which gets no answer
/// or finds the interface turned, refuses it. Nothing was sent; the screen is left with the refusal as
/// its cause, and the run fails with the code it fails with over a root without the member, not with the
/// refusal's.
#[test]
fn us2_a_press_the_gate_refuses_leaves_the_screen() {
    let in_front = IosFront::InFront(IosOrientation::LandscapeRight);
    let turned = IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers);
    let run_over = |member: Option<Value>, front: IosFront, read: Option<IosFrameOrientation>| {
        let mut game = Game::of(Some(member));
        game.packs = vec![two_steps(false)];
        let bench = turned_handset_bench(&game, Some(front));
        *bench.state.ios_orientation.lock().expect("iOS orientation") = read;
        bench.show(vec![vec![PLAIN], vec![POPUP]]);
        let run = bench.run(STARTUP);
        assert!(bench.inputs().is_empty(), "{:?}", bench.inputs());
        let asked = bench.state.ios_orientation_reads.load(Ordering::Acquire);
        bench.close();
        (run, asked)
    };
    let (without, _) = run_over(None, in_front, None);
    assert!(without.said().is_empty(), "{:?}", without.said());
    for (front, read, refusal) in [
        (in_front, None, "input_ios_failed"),
        (
            turned,
            Some(IosFrameOrientation::Differs),
            "capture_frame_stale",
        ),
    ] {
        let (run, asked) = run_over(Some(member()), front, read);
        assert_eq!(run.said(), ["left press_refused after 0"], "{refusal}");
        assert_eq!(causes(&noted(&run.events, "left")), [refusal]);
        assert_eq!(asked, 1, "{refusal}: the press was asked for");
        assert_eq!(
            run.failure().code().as_str(),
            without.failure().code().as_str(),
            "{refusal}"
        );
    }
}

/// The coordinator's ruling of 12-27 (since 0.12.196): an iOS handset that does not say what is in
/// front is not pressed by the run, since no input asks it any more. The query fails, its answer is
/// that it cannot tell, or an earlier press is not known to have ended and nothing is asked. On a
/// screen with a close word and on one without, whose positions are blind, the screen is left with why;
/// the tap is not asked for, though the interface is turned as the frame and it would be sent: no read
/// of the orientation, no refused input, no intent. The run fails with the code it fails with over a
/// root without the member. With the application in front the same dialog is pressed.
#[test]
fn us2_an_ios_handset_that_does_not_say_what_is_in_front_is_not_pressed() {
    const UNKNOWN: &str = "application_foreground_unknown";
    let bench_over = |member: Option<Value>, front: Option<IosFront>| {
        let mut game = Game::of(Some(member));
        game.packs = vec![two_steps(false)];
        turned_handset_bench(&game, front)
    };
    let without = bench_over(None, None);
    without.show(vec![vec![PLAIN], vec![POPUP]]);
    let failure = without.run(STARTUP).failure();
    without.close();

    let unheard = IosFrontUnknown::of(IosFrontProblem::IosStateUnheard);
    for (front, cause, why) in [
        (None, UNKNOWN, None),
        (
            Some(IosFront::Unknown(unheard)),
            UNKNOWN,
            Some("ios_state_unheard"),
        ),
        (
            Some(IosFront::PressUnsettled),
            "input_ios_press_unsettled",
            None,
        ),
    ] {
        for screen in [POPUP, PLAIN_TOO] {
            let case = format!("{front:?} on {screen:?}");
            let bench = bench_over(Some(member()), front);
            bench.show(vec![vec![PLAIN], vec![screen]]);
            let run = bench.run(STARTUP);
            assert_eq!(run.said(), ["left press_refused after 0"], "{case}");
            let left = noted(&run.events, "left");
            assert_eq!(causes(&left), [cause], "{case}");
            assert_eq!(
                left.causes()[0]
                    .outcome()
                    .value("ios_front_problem")
                    .cloned(),
                why.map(Value::from),
                "{case}"
            );
            assert!(bench.inputs().is_empty(), "{case}: {:?}", bench.inputs());
            assert_eq!(
                bench.state.ios_orientation_reads.load(Ordering::Acquire),
                0,
                "{case}: no tap was asked for"
            );
            assert!(
                !run.events.iter().any(|event| matches!(
                    event.event_type(),
                    EventType::CommandRejected | EventType::InputIntent
                )),
                "{case}"
            );
            assert_eq!(
                run.failure().code().as_str(),
                failure.code().as_str(),
                "{case}"
            );
            bench.close();
        }
    }

    let in_front = IosFront::InFront(IosOrientation::LandscapeRight);
    let told = bench_over(Some(member()), Some(in_front));
    told.show(vec![vec![PLAIN], vec![POPUP], vec![TITLE], vec![HOME]]);
    let run = told.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared title after 1"]
    );
    assert_eq!(told.inputs(), [CLOSE_A, STEP]);
    assert_eq!(told.state.ios_orientation_reads.load(Ordering::Acquire), 2);
    told.close();
}

/// The third that does not block: a question while another application is in front is not the game's.
/// The screen is left, and the run does not end with the code of one that asks.
#[test]
fn us2_a_question_of_another_application_is_left() {
    let screens = [vec![TITLE], vec![TWO_BUTTONS]];
    let bench = bench(&Game::declaring(member()));
    bench.show(screens.to_vec());
    bench.front_from(1, Some("neutral.other"));
    let run = bench.run(STARTUP);
    assert_eq!(run.said(), ["left other_application after 0"]);
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(
        run.failure().code().as_str(),
        failure_without_the_member(&screens)
    );
    bench.close();
}

/// The fourth that does not block: a read that only ran out of its time leaves the screen to a later
/// frame of the same wait, which reads and closes it; a read that dropped boxes says of the screen
/// that it cannot be read, and the run does not try it again.
#[test]
fn us2_a_read_out_of_time_is_made_again_on_a_later_frame() {
    let mut game = Game::declaring(member());
    game.packs = vec![startup().patient()];
    let late = bench(&game);
    late.show(vec![vec![TITLE], vec![POPUP], vec![HOME]]);
    late.reader.late.store(1, Ordering::Release);
    let run = late.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "left text_unread after 0",
            "pressed 1/8 close_word close-a",
            "cleared home after 1"
        ]
    );
    assert_eq!(late.reader.reads(), 2);
    assert_eq!(late.inputs(), [STEP, CLOSE_A]);
    late.close();

    let dropped = bench(&game);
    dropped.show(vec![vec![TITLE], vec![DROPPED]]);
    let run = dropped.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left text_unread after 0"]);
    assert_eq!(dropped.reader.reads(), 1);
    assert_eq!(dropped.inputs(), [STEP]);
    dropped.close();
}

/// Of the eighth, and item 22 of the rulings of 12-26: a `text_target` that is no read of the whole
/// frame block by block, and one that merges boxes of a line within a gap factor of 3, both of which
/// the tools refuse, read nothing here and press nothing, no position either.
#[test]
fn us2_a_text_target_the_tools_refuse_reads_nothing() {
    for target in ["first_home", "unknown/wide"] {
        let bench = bench(&Game::declaring(member_with(&[(
            "text_target",
            json!(target),
        )])));
        bench.show(vec![vec![TITLE], vec![PLAIN]]);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{target}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left text_unread after 0"], "{target}");
        assert_eq!(
            causes(&noted(&run.events, "left")),
            ["recognition_pack_target_unsupported"],
            "{target}"
        );
        assert_eq!(bench.reader.reads(), 0, "{target}");
        assert_eq!(bench.inputs(), [STEP], "{target}");
        bench.close();
    }
}

/// Of the eighth: a press leads to a page only the page list holds, which asks something or cannot be
/// read whole. Nothing of it is pressed and the run is not ended by it, and the record says why it
/// was left, not that the way was cleared.
#[test]
fn us2_a_listed_page_that_asks_or_is_unread_is_left_and_says_why() {
    for (page, left) in [
        (ASKING, "left choice_shown after 1"),
        (FAINT, "left text_unread after 1"),
    ] {
        let screens = [vec![TITLE], vec![page]];
        let bench = bench(&Game::declaring(member()));
        bench.show(vec![vec![TITLE], vec![POPUP], vec![page]]);
        let run = bench.run(STARTUP);
        assert_eq!(run.said(), ["pressed 1/8 close_word close-a", left]);
        assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
        assert_eq!(
            run.failure().code().as_str(),
            failure_without_the_member(&screens)
        );
        bench.close();
    }
}

/// Item 25 of the rulings of 12-26: a press leads to a page only the page list holds, whose one word
/// does not take it away. Its button is pressed once and did nothing, or the presses or the time of
/// the declaration are used up before: each time the record says why the page was left, not that the
/// way was cleared, no position is tried, and the run fails as it does on such a page without the
/// member.
#[test]
fn us2_a_listed_page_its_word_does_not_close_is_left_and_says_why() {
    for (member, notes, inputs) in [
        (
            member(),
            vec![
                "pressed 1/8 close_word close-a",
                "pressed 2/8 close_word close-b changed",
                "left no_gesture_left after 2",
            ],
            vec![STEP, CLOSE_A, CLOSE_B],
        ),
        (
            member_with(&[("max_presses", json!(1))]),
            vec![
                "pressed 1/1 close_word close-a",
                "left presses_used after 1",
            ],
            vec![STEP, CLOSE_A],
        ),
        (
            member_with(&[("max_ms", json!(10_000)), ("after_press_ms", json!(2_000))]),
            vec!["pressed 1/8 close_word close-a", "left time_used after 1"],
            vec![STEP, CLOSE_A],
        ),
    ] {
        let bench = bench(&Game::declaring(member));
        bench.show(vec![vec![TITLE], vec![POPUP], vec![LISTED]]);
        let run = bench.run(STARTUP);
        assert_eq!(run.said(), notes);
        assert_eq!(bench.inputs(), inputs);
        assert_eq!(
            run.failure().code().as_str(),
            failure_without_the_member(&[vec![TITLE], vec![LISTED]])
        );
        bench.close();
    }
}

// ---- Scheduled runs and the recovery ladder.

/// A scheduled run on the scheduler's fixture instance: its host, its device and its request.
struct Scheduled {
    root: TempDir,
    state: Arc<FakeState>,
    host: RuntimeHost,
    context: Box<PolicyRunContext>,
    request: ContainedTaskRequest,
}

/// The run of `package`, its request bound to the return-home package `return_home` and its
/// instance's startup package `startup`, over the root `game`, admitted on a host whose device
/// shows [`game`]'s screens: `before` and `popup`.
fn scheduled(
    root: &Game,
    (package, return_home, startup): (&Package, &Package, &Package),
    (before, popup): (Colour, Colour),
) -> Scheduled {
    let temp = TempDir::new().expect("tempdir");
    let (config, request) =
        ladder_setup_with_packages(temp.path(), &package.zip(), &return_home.zip());
    let startup_path = temp.path().join("startup-package.zip");
    fs::write(&startup_path, startup.zip()).expect("write the startup package");
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    game(&state, before, popup);
    let host = RuntimeHost::start(
        config
            .with_startup_packages(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                request_at(&startup_path),
            )]))
            .with_runtime_clock(manual_clock())
            .with_standard_packs_root(Some(root.write(temp.path()))),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(Reader::default())),
        ),
    )
    .expect("runtime host");
    let context = admit_ladder_run(&host, &request);
    Scheduled {
        root: temp,
        state,
        host,
        context,
        request,
    }
}

/// What came of a scheduled run that failed: its code, the ladders it started (each its trigger's
/// rule and code), the rungs' ends, the climb's, and whether the instance was blocked after it.
#[derive(Debug, PartialEq)]
struct Climb {
    failed: String,
    triggers: Vec<(Option<String>, String)>,
    rungs: Vec<(RecoveryRung, RecoveryRungOutcome, Option<String>)>,
    ended: Option<RecoveryLadderOutcome>,
    blocked: bool,
}

impl Scheduled {
    fn blocked(&self) -> bool {
        self.host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_some()
    }

    fn triggers(&self) -> Vec<(Option<String>, String)> {
        phases(&all_events(&self.host))
            .into_iter()
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => {
                    Some((trigger.rule, trigger.failure_code.as_str().to_owned()))
                }
                _ => None,
            })
            .collect()
    }

    /// The run fails and its ladder climbs to its end.
    fn climb(&self) -> Climb {
        let error = self
            .host
            .run_scheduled_contained_task(&self.context, &self.request)
            .expect_err("the scheduled run fails");
        assert!(!error.is_fatal(), "{}", error.code());
        wait_for_ladder_end(&self.host, POLICY_INSTANCE_ALIAS);
        let events = all_events(&self.host);
        Climb {
            failed: error.code().to_owned(),
            triggers: self.triggers(),
            rungs: rung_outcomes(&events),
            ended: ladder_finished(&events).map(|(_, ended, _)| ended),
            blocked: self.blocked(),
        }
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
        drop(self.root);
    }
}

/// Gates 16 and 8 (a scheduled startup package): the startup package of two steps, scheduled, as a
/// page graph and as `linear_steps`: it starts the application and presses its title, and the
/// screen comes while that press waits for `home`. The press on it lets the step be confirmed on
/// `home`; the run succeeds, no ladder starts and nothing is blocked.
#[test]
fn us2_a_scheduled_startup_package_passes_the_screen_after_its_press() {
    for linear in [false, true] {
        let package = two_steps(linear);
        let mut root = Game::declaring(member());
        root.packs = vec![package.clone()];
        let run = scheduled(
            &root,
            (&package, &route(RETURN_HOME, "sleep", "home"), &package),
            (PLAIN, POPUP),
        );
        run.host
            .run_scheduled_contained_task(&run.context, &run.request)
            .unwrap_or_else(|error| panic!("linear {linear}: {error}"));
        let events = all_events(&run.host);
        assert_eq!(
            said(&events),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "linear {linear}"
        );
        assert_eq!(
            step_ends(&events).last(),
            Some(&("press".to_owned(), "neutral/home".to_owned())),
            "linear {linear}"
        );
        assert_eq!(inputs_of(&run.state), [STEP, CLOSE_A], "linear {linear}");
        assert!(run.triggers().is_empty(), "linear {linear}");
        assert!(!run.blocked(), "linear {linear}");
        run.close();
    }
}

/// Gate 17: the screen comes back after every start of the application. Over a root without the
/// member the run fails, its ladder climbs and is spent and the instance's block is as over a root
/// without `interrupts.json`: the same codes, triggers, rungs and end. With the member the first
/// run passes and there is nothing to recover.
#[test]
fn us2_a_screen_that_returns_after_every_restart_is_passed_by_the_first_run() {
    let package = two_steps(false);
    let of = |interrupts: Option<Option<Value>>| {
        let mut root = Game::of(interrupts);
        root.packs = vec![package.clone()];
        scheduled(
            &root,
            (&package, &route(RETURN_HOME, "sleep", "home"), &package),
            (PLAIN, POPUP),
        )
    };
    let climbs = [None, Some(None)].map(|interrupts| {
        let run = of(interrupts);
        let climb = run.climb();
        assert!(said(&all_events(&run.host)).is_empty());
        run.close();
        climb
    });
    assert_eq!(climbs[0], climbs[1]);
    assert!(!climbs[0].triggers.is_empty(), "{climbs:?}");
    assert_eq!(climbs[0].ended, Some(RecoveryLadderOutcome::Exhausted));

    let run = of(Some(Some(member())));
    run.host
        .run_scheduled_contained_task(&run.context, &run.request)
        .unwrap_or_else(|error| panic!("the first run passes: {error}"));
    assert!(run.triggers().is_empty());
    assert!(!run.blocked());
    run.close();
}

/// Gate 4, a scheduled run: the code of a screen that asks something starts the ladder as a page
/// the package does not know does, by its class. The startup package meets the screen again after
/// the restart, so no input but the presses of the title is ever sent.
#[test]
fn us2_a_screen_that_asks_something_starts_the_ladder_by_its_class() {
    let package = two_steps(false);
    let mut root = Game::declaring(member());
    root.packs = vec![package.clone()];
    let run = scheduled(
        &root,
        (&package, &route(RETURN_HOME, "sleep", "home"), &package),
        (PLAIN, TWO_BUTTONS),
    );
    let climb = run.climb();
    assert_eq!(climb.failed, CHOICE_CODE);
    assert_eq!(
        climb.triggers,
        [(Some("pack_logic".to_owned()), CHOICE_CODE.to_owned())]
    );
    assert_eq!(climb.ended, Some(RecoveryLadderOutcome::Exhausted));
    assert!(
        inputs_of(&run.state).iter().all(|input| *input == STEP),
        "{:?}",
        inputs_of(&run.state)
    );
    run.close();
}

/// Gate 8, the two rungs of a ladder, each a run the host starts itself: a scheduled main package
/// fails on `sleep`, which it does not know. Its return-home package, which the bundle registers as
/// nothing, leaves `sleep`, closes the screen and recovers at the first rung. On `shelf`, a page of
/// the page list, where nothing is done about an unknown screen, a return-home package that does not
/// know it fails there, and at the second rung the startup package starts the application, closes the
/// screen and recovers.
#[test]
fn us2_both_rungs_of_a_ladder_act() {
    let startup = two_steps(false);
    let mut root = Game::declaring(member());
    root.packs = vec![startup.clone()];
    for (from, before, rung) in [
        ("sleep", SLEEP, RecoveryRung::ReturnHome),
        ("other", SHELF, RecoveryRung::ApplicationRestart),
    ] {
        let run = scheduled(
            &root,
            (
                &route(MAIN, "title", "done"),
                &route(RETURN_HOME, from, "home"),
                &startup,
            ),
            (before, POPUP),
        );
        let climb = run.climb();
        assert_eq!(
            climb.ended,
            Some(RecoveryLadderOutcome::Recovered),
            "{climb:?}"
        );
        assert_eq!(
            climb.rungs.last().map(|(rung, ended, _)| (*rung, *ended)),
            Some((rung, RecoveryRungOutcome::Recovered)),
            "{climb:?}"
        );
        assert_eq!(
            said(&all_events(&run.host)),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{rung:?}"
        );
        assert_eq!(inputs_of(&run.state), [STEP, CLOSE_A], "{rung:?}");
        run.close();
    }
}
