// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 3, 15, 19 and 20, and of 12-26,
//! items 22 and 23 (contracts/contained-page-observation.md, "The offline trial"): what
//! `unknown-screen probe` says of one saved frame.
//!
//! A synthetic `neutral` game whose feature package knows the pages `home`, `listed` and `shelf`. A
//! frame is one colour; its first pixel tells the page, or the texts the fake OCR provider reads.
//! The words are made up. No model is loaded, no clock is read here and nothing sleeps.

use crate::{
    LabOcr, OfflineDisplayRule, ScreenPoint, ScreenVerdict, TextClass, UnknownScreenProbeRequest,
    UnknownScreenProbeResponse, UnreadWhy, probe_unknown_screen,
};
use actingcommand_contract::{
    CaptureInsets, DisplayArea, LabError, StandardPackUnknownScreen, TemplateAllowance,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_execution_kernel::{
    UnknownScreenButton, UnknownScreenSight, UnknownScreenUnread, UnknownScreenVerdict,
    unknown_screen_verdict,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderDetection, OcrProviderRequest,
    OcrProviderResult, OcrProviderTextBlock, OcrTextEvidence, PackRect, VisionProvider,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const GAME: &str = "neutral";
const SERVER: &str = "test";
const FEATURES: &str = "neutral.test.features";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The `minimum_confidence` of the text target.
const FLOOR: f32 = 0.5;
/// How many boxes the fake model reads at most.
const LIMIT: u32 = 32;

type Colour = [u8; 3];

// The frames of pages.
const HOME: Colour = [0, 0, 255];
const LISTED: Colour = [255, 255, 255];
const SHELF: Colour = [255, 0, 255];

// The frames no page is recognised on, by what is written on them.
/// `close-a` at its box, and a sentence that quotes it.
const POPUP: Colour = [200, 120, 40];
/// The sentence alone.
const PLAIN: Colour = [120, 40, 200];
const TWO_BUTTONS: Colour = [200, 200, 40];
const CHOICE: Colour = [40, 40, 120];
const SAME_TWICE: Colour = [120, 200, 200];
/// `close-a` and `choice-a` side by side, read as one box, and the sentence.
const IN_A_ROW: Colour = [160, 160, 240];
/// `close-a` below the target's floor.
const UNSURE: Colour = [200, 80, 160];
/// The read's time runs out.
const LATE: Colour = [80, 80, 80];
/// The detector drops boxes: with `close-a` among those it read, and with no word among them.
const DROPPED: Colour = [160, 80, 40];
const DROPPED_PLAIN: Colour = [40, 120, 80];

const SENTENCE: &str = "a neutral sentence with close-a in it";

const BASE: (u32, u32) = (16, 9);
const WIDE_BASE: (u32, u32) = (160, 90);

// ---- What the OCR provider reads.

type Text = (&'static str, PackRect, f32);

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

/// What is written on the frame `colour`, read on a scale frame `width` wide.
fn reading(colour: Colour, width: u32) -> Reading {
    let first = if width == BASE.0 {
        rect(4, 2, 6, 3)
    } else {
        rect(150, 40, 20, 10)
    };
    let second = rect(2, 5, 4, 2);
    let sentence = (SENTENCE, rect(0, 0, 3, 1), 0.9);
    let (close_a, close_b) = (("close-a", first, 0.9), ("Ｃlose-B", second, 0.9));
    match colour {
        POPUP => Reading::Texts(vec![close_a, sentence]),
        TWO_BUTTONS => Reading::Texts(vec![close_a, close_b]),
        CHOICE => Reading::Texts(vec![("choice-a", first, 0.9)]),
        SAME_TWICE => Reading::Texts(vec![close_a, ("close-a", second, 0.9)]),
        IN_A_ROW => Reading::Texts(vec![("close-a choice-a", first, 0.9), sentence]),
        UNSURE => Reading::Texts(vec![("close-a", first, 0.3)]),
        LATE => Reading::TimedOut,
        DROPPED => Reading::Dropped(vec![close_a]),
        DROPPED_PLAIN => Reading::Dropped(vec![sentence]),
        _ => Reading::Texts(vec![sentence]),
    }
}

/// The fake OCR provider: it reads a whole frame by its first pixel and counts its reads.
#[derive(Debug, Default)]
struct Reader {
    reads: AtomicUsize,
    without_model: bool,
}

impl VisionProvider for Reader {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        if self.without_model {
            Err(unavailable())
        } else {
            Ok(())
        }
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(unavailable())
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        let first = request.frame.rgb8_pixels.get(..3).expect("a first pixel");
        let colour = [first[0], first[1], first[2]];
        let (texts, detected) = match reading(colour, request.frame.width) {
            Reading::Texts(texts) => {
                let detected = u32::try_from(texts.len()).expect("a few texts");
                (texts, detected)
            }
            Reading::Dropped(texts) => (texts, LIMIT + 8),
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
            detection: Some(OcrProviderDetection {
                detected,
                limit: LIMIT,
                served: None,
            }),
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(unavailable())
    }
}

fn unavailable() -> VisionProviderError {
    VisionProviderError::new(
        VisionProviderErrorCode::Unavailable,
        "no such model in this fixture",
    )
}

// ---- The game root.

/// The member `unknown_screen` over a base of 16x9.
fn member() -> Value {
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

fn declared() -> StandardPackUnknownScreen {
    serde_json::from_value(member()).expect("the fixture's member")
}

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a file's directory")).expect("fixture directory");
    fs::write(
        path,
        serde_json::to_vec_pretty(value).expect("fixture JSON"),
    )
    .expect("fixture file");
}

/// The target that reads the whole frame block by block.
fn text_target() -> Value {
    json!({
        "id": "unknown/text", "region": {"mode": "full_frame"}, "languages": ["en"],
        "timeout_ms": 1000, "match_mode": "exact", "expected": ["close-a"],
        "case_sensitive": false, "minimum_confidence": FLOOR,
        "model_ref": "neutral-ocr-model", "model_sha256": MODEL_SHA256,
        "locate": {"normalize": "identity_v1", "blocks": "detect",
                   "line_merge": {"gap_factor": 1}}
    })
}

/// Writes the feature package of the server, its pages told by the first pixel, with the OCR target
/// `text_target`, as a source package directory.
fn write_features(directory: &Path, (width, height): (u32, u32), text_target: &Value) {
    let space = json!({"width": width, "height": height});
    let pages = [("home", HOME), ("listed", LISTED), ("shelf", SHELF)];
    let see = |page: &str| {
        json!({
            "id": format!("see_{page}"),
            "from": page,
            "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        })
    };
    write_json(
        &directory.join("control.json"),
        &json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": FEATURES,
            "execution_mode": "recognize_only",
            "game": GAME,
            "server": SERVER,
            "resolution": space.clone(),
            "entry_task_id": "task",
            "capture_interval_ms": 200,
            "step_timeout_ms": 1000,
            "timeout_ms": 50_000,
            "max_steps": 4
        }),
    );
    write_json(
        &directory.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    write_json(
        &directory.join("resources/operations/task/task.json"),
        &json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": [SERVER],
            "locale": "en-US",
            "goal": "unknown screen fixture",
            "coordinate_space": space,
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": pages
                .iter()
                .map(|(page, colour)| json!({
                    "id": format!("first_{page}"),
                    "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
                    "expected": colour
                }))
                .collect::<Vec<_>>(),
            "ocr_targets": [text_target],
            "page_rules": pages
                .iter()
                .map(|(page, _)| {
                    ((*page).to_owned(), json!({"required": [format!("first_{page}")]}))
                })
                .collect::<serde_json::Map<_, _>>(),
            "entry_page": "home",
            "target_page": "home",
            "operations": [see("listed"), see("shelf")]
        }),
    );
}

/// The game root of the game and the provider its frames are read with.
struct Bench {
    temp: TempDir,
    root: PathBuf,
    reader: Arc<Reader>,
    base: (u32, u32),
}

impl Bench {
    /// `interrupts` is the root's `interrupts.json`: none, without the member, or with it.
    fn of(interrupts: Option<Option<Value>>, base: (u32, u32), reader: Reader) -> Self {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path().join("packages").join(GAME);
        write_features(&root.join(FEATURES), base, &text_target());
        write_json(
            &root.join("bundle.json"),
            &json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": GAME,
                "packs": [{
                    "package_id": FEATURES,
                    "server": SERVER,
                    "entry_task_id": "task",
                    "path": format!("packs/{FEATURES}"),
                    "file_count": 3,
                    "byte_count": 64
                }]
            }),
        );
        write_json(
            &root.join("pages.json"),
            &json!({
                "schema_version": "actingcommand.pages.v1",
                "game": GAME,
                "features": [FEATURES],
                "pages": [
                    {"id": "home", "kind": "page"},
                    {"id": "listed", "kind": "page"},
                    {"id": "shelf", "kind": "page"}
                ]
            }),
        );
        if let Some(member) = interrupts {
            let mut file = json!({
                "schema_version": "actingcommand.interrupts.v1",
                "game": GAME,
                "interrupts": []
            });
            if let Some(member) = member {
                file["unknown_screen"] = member;
            }
            write_json(&root.join("interrupts.json"), &file);
        }
        Self {
            temp,
            root,
            reader: Arc::new(reader),
            base,
        }
    }

    fn new() -> Self {
        Self::of(Some(Some(member())), BASE, Reader::default())
    }

    /// [`Self::new`] with `target` in the place of the feature package's text target.
    fn reading_by(target: &Value) -> Self {
        let bench = Self::new();
        write_features(&bench.root.join(FEATURES), BASE, target);
        bench
    }

    fn reads(&self) -> usize {
        self.reader.reads.load(Ordering::Acquire)
    }

    /// The trial of the frame `colour` of `size` for `server` under `rule`, read by `ocr`.
    fn tried(
        &self,
        colour: Colour,
        size: (u32, u32),
        server: &str,
        rule: Option<OfflineDisplayRule>,
        ocr: &LabOcr,
    ) -> Result<UnknownScreenProbeResponse, LabError> {
        let (width, height) = size;
        let pixels = colour.repeat(width as usize * height as usize);
        let png = Frame::from_pixels(
            width,
            height,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("a fixture frame")
        .encode_png_fast()
        .expect("its PNG");
        let scene = self.temp.path().join("frame.png");
        fs::write(&scene, png).expect("the saved frame");
        probe_unknown_screen(
            &UnknownScreenProbeRequest {
                scene,
                root: self.root.clone(),
                server: server.to_owned(),
                rule,
                template_allowance: TemplateAllowance::NONE,
                template_variants: Vec::new(),
            },
            ocr,
        )
    }

    fn ocr(&self) -> LabOcr {
        LabOcr::with_provider(self.reader.clone())
    }

    /// The answer about the frame `colour` of the base's size.
    fn probe(&self, colour: Colour) -> UnknownScreenProbeResponse {
        self.tried(colour, self.base, SERVER, None, &self.ocr())
            .unwrap_or_else(|error| panic!("{colour:?}: {}: {}", error.code, error.message))
    }

    /// The refusal of a trial for `server`: its code and its outcome's values.
    fn refusal(&self, server: &str, ocr: &LabOcr) -> (String, Value) {
        let error = self
            .tried(POPUP, self.base, server, None, ocr)
            .expect_err("nothing can be tried");
        let details = error.details.expect("the refusal's outcome");
        (error.code, details["outcome"]["values"].clone())
    }
}

/// The rule by the factor `factor_milli` with its anchors on the screen.
fn by_factor(factor_milli: u32) -> OfflineDisplayRule {
    OfflineDisplayRule {
        factor_milli,
        anchor_area: DisplayArea::Screen,
        insets: CaptureInsets {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
    }
}

/// Every text of `answer`, as read, with what it is.
fn classes(answer: &UnknownScreenProbeResponse) -> Vec<(&str, TextClass)> {
    answer
        .texts
        .iter()
        .flatten()
        .map(|text| (text.text.as_str(), text.class))
        .collect()
}

const fn point(x: i64, y: i64) -> ScreenPoint {
    ScreenPoint { x, y }
}

/// The verdict `answer` gives, as the pure function gives one.
fn verdict_of(answer: &UnknownScreenProbeResponse) -> UnknownScreenVerdict {
    match answer.verdict {
        ScreenVerdict::Recognised => UnknownScreenVerdict::Recognised,
        ScreenVerdict::Press => {
            let press = answer.press.as_ref().expect("what is pressed");
            let side = |value: i64| i32::try_from(value).expect("a pixel");
            UnknownScreenVerdict::Press(UnknownScreenButton {
                word: press.word.clone(),
                rect: rect(
                    side(press.rect.x),
                    side(press.rect.y),
                    side(press.rect.width),
                    side(press.rect.height),
                ),
            })
        }
        ScreenVerdict::Positions => UnknownScreenVerdict::NoWord,
        ScreenVerdict::Choice => {
            let choice = answer.choice.as_ref().expect("what the screen asks");
            UnknownScreenVerdict::Choice {
                close_words: choice.close_words,
                choice_words: choice.choice_words,
            }
        }
        ScreenVerdict::Unread => {
            let unread = answer.unread.as_ref().expect("why nothing is known");
            UnknownScreenVerdict::Unread(match unread.why {
                UnreadWhy::Failed => UnknownScreenUnread::Failed,
                UnreadWhy::Incomplete => UnknownScreenUnread::Incomplete,
                UnreadWhy::Uncertain => UnknownScreenUnread::Uncertain,
            })
        }
    }
}

/// One close word: it is pressed in the middle of its box. Every text is listed from the top of the
/// screen down with what it is, the sentence that quotes the word being none, and the read says what
/// it was read by and what the detector found.
#[test]
fn us4_one_close_word_is_pressed_in_the_middle_of_its_box_and_every_text_is_listed() {
    let bench = Bench::new();
    let answer = bench.probe(POPUP);
    assert_eq!(answer.verdict, ScreenVerdict::Press);
    let press = answer.press.as_ref().expect("the button");
    assert_eq!(press.word, "close-a");
    assert_eq!((press.rect.x, press.rect.y), (4, 2));
    assert_eq!(
        (press.centre, press.device),
        (point(7, 3), Some(point(7, 3)))
    );
    assert_eq!((&answer.positions, &answer.choice), (&None, &None));
    assert_eq!(answer.unread, None);
    assert!(answer.pages.is_empty(), "{:?}", answer.pages);
    assert_eq!(
        classes(&answer),
        [
            (SENTENCE, TextClass::Plain),
            ("close-a", TextClass::CloseWord)
        ]
    );
    let texts = answer.texts.as_ref().expect("the texts");
    assert_eq!(texts[1].normalized.as_deref(), Some("close-a"));
    assert_eq!(texts[1].confidence_milli, Some(900));
    assert_eq!(
        (answer.texts_total, answer.texts_truncated),
        (Some(2), Some(false))
    );
    let read = answer.read.as_ref().expect("the read");
    assert_eq!(read.text_target, "unknown/text");
    assert_eq!(read.minimum_confidence_milli, Some(500));
    assert_eq!(read.timeout_ms, Some(1000));
    assert_eq!(
        (read.detected, read.limit, read.truncated),
        (Some(2), Some(LIMIT), Some(false))
    );
    assert_eq!(bench.reads(), 1);
}

/// Two close words, a lone choice word and one close word in two places each ask something: the
/// counts and the words, and no place to press.
#[test]
fn us4_a_screen_that_asks_something_gives_no_place_to_press() {
    let bench = Bench::new();
    for (colour, counts, words) in [
        (TWO_BUTTONS, (2, 0), vec!["close-a", "close-b"]),
        (CHOICE, (0, 1), vec!["choice-a"]),
        (SAME_TWICE, (2, 0), vec!["close-a", "close-a"]),
    ] {
        let answer = bench.probe(colour);
        assert_eq!(answer.verdict, ScreenVerdict::Choice, "{colour:?}");
        let choice = answer.choice.as_ref().expect("what it asks");
        assert_eq!((choice.close_words, choice.choice_words), counts);
        assert_eq!(choice.words, words);
        assert_eq!((&answer.press, &answer.positions), (&None, &None));
    }
}

/// Two declared words read as one box, as buttons side by side may be, ask something: each word is
/// counted, the box is of the class of a choice word, and there is no place to press.
#[test]
fn us4_two_declared_words_read_as_one_box_ask_something() {
    let answer = Bench::new().probe(IN_A_ROW);
    assert_eq!(answer.verdict, ScreenVerdict::Choice);
    assert!(answer.reading.contains("in a row"), "{}", answer.reading);
    let choice = answer.choice.as_ref().expect("what it asks");
    assert_eq!((choice.close_words, choice.choice_words), (1, 1));
    assert_eq!(choice.words, ["close-achoice-a"]);
    assert_eq!(
        classes(&answer),
        [
            (SENTENCE, TextClass::Plain),
            ("close-a choice-a", TextClass::ChoiceWord)
        ]
    );
    assert_eq!((&answer.press, &answer.positions), (&None, &None));
}

/// None of the words: the positions in the declaration's order, each with the pixel pressed. On a
/// display that moves declared boxes a position goes with its anchor, one that leaves the display
/// has no pixel, and a word is pressed where it was seen, by the scale alone.
#[test]
fn us4_without_a_word_the_positions_are_given_in_order_where_the_display_places_them() {
    let places = |answer: &UnknownScreenProbeResponse| {
        assert_eq!(answer.verdict, ScreenVerdict::Positions);
        assert_eq!((&answer.press, &answer.choice), (&None, &None));
        answer
            .positions
            .iter()
            .flatten()
            .map(|position| (position.id.clone(), position.device))
            .collect::<Vec<_>>()
    };
    let named = |id: &str, device: Option<ScreenPoint>| (id.to_owned(), device);
    let answer = Bench::new().probe(PLAIN);
    assert_eq!(classes(&answer), [(SENTENCE, TextClass::Plain)]);
    assert_eq!(
        places(&answer),
        [
            named("blank", Some(point(1, 7))),
            named("middle", Some(point(8, 5))),
            named("back", Some(point(14, 1)))
        ]
    );

    let mut wide = member();
    wide["positions"] = json!([
        {"id": "corner", "x": 140, "y": 80, "width": 10, "height": 6,
         "display_anchor": "bottom_right"},
        {"id": "low", "x": 140, "y": 80, "width": 10, "height": 6, "display_anchor": "top_left"}
    ]);
    let bench = Bench::of(Some(Some(wide)), WIDE_BASE, Reader::default());
    // Twice the base's pixels: a scale frame of 195x80, 35 more across and 10 fewer down.
    let on_wide = |colour| {
        bench
            .tried(
                colour,
                (390, 160),
                SERVER,
                Some(by_factor(2_000)),
                &bench.ocr(),
            )
            .unwrap_or_else(|error| panic!("{}: {}", error.code, error.message))
    };
    let answer = on_wide(PLAIN);
    assert_eq!(
        (answer.scale_frame.width, answer.scale_frame.height),
        (195, 80)
    );
    assert_eq!(
        places(&answer),
        [named("corner", Some(point(360, 146))), named("low", None)]
    );
    let answer = on_wide(POPUP);
    let press = answer.press.as_ref().expect("the button");
    assert_eq!(
        (press.centre, press.device),
        (point(160, 45), Some(point(320, 90)))
    );
}

/// A frame that shows a page says which, and that a run does nothing there; its text is not read.
#[test]
fn us4_a_frame_that_shows_a_page_names_it_and_is_not_read() {
    let bench = Bench::new();
    for (colour, page) in [(HOME, "home"), (LISTED, "listed")] {
        let answer = bench.probe(colour);
        assert_eq!(answer.verdict, ScreenVerdict::Recognised);
        assert_eq!(answer.pages, [page]);
        assert!(
            answer.reading.contains(page) && answer.reading.contains("does nothing"),
            "{}",
            answer.reading
        );
        assert_eq!((&answer.press, &answer.positions), (&None, &None));
        assert_eq!((&answer.read, &answer.texts), (&None, &None));
    }
    assert_eq!(bench.reads(), 0);
}

/// A text that says nothing of the buttons is never an answer without a button: each cause is told,
/// and no place to press is given. Dropped boxes are counted, and those that were read are listed.
#[test]
fn us4_a_text_not_read_whole_tells_its_own_cause() {
    const DROPPED_CODE: &str = "text_read_blocks_truncated";
    const PROVIDER_CODE: &str = "recognition_pack_provider_failed";
    let bench = Bench::new();
    let without_model = Bench::of(
        Some(Some(member())),
        BASE,
        Reader {
            without_model: true,
            ..Reader::default()
        },
    );
    for (case, bench, colour, why, code, provider, texts) in [
        (
            "a word below the floor",
            &bench,
            UNSURE,
            UnreadWhy::Uncertain,
            None,
            None,
            vec![("close-a", TextClass::LowConfidence)],
        ),
        (
            "boxes dropped beside a word",
            &bench,
            DROPPED,
            UnreadWhy::Incomplete,
            Some(DROPPED_CODE),
            None,
            vec![("close-a", TextClass::CloseWord)],
        ),
        (
            "boxes dropped and no word",
            &bench,
            DROPPED_PLAIN,
            UnreadWhy::Failed,
            Some(DROPPED_CODE),
            None,
            vec![(SENTENCE, TextClass::Plain)],
        ),
        (
            "the time ran out",
            &bench,
            LATE,
            UnreadWhy::Failed,
            Some(PROVIDER_CODE),
            Some("timeout"),
            Vec::new(),
        ),
        (
            "no such model",
            &without_model,
            POPUP,
            UnreadWhy::Failed,
            Some(PROVIDER_CODE),
            Some("unavailable"),
            Vec::new(),
        ),
    ] {
        let answer = bench.probe(colour);
        assert_eq!(answer.verdict, ScreenVerdict::Unread, "{case}");
        assert_eq!((&answer.press, &answer.positions), (&None, &None), "{case}");
        let unread = answer.unread.as_ref().expect("why");
        assert_eq!((unread.why, unread.provider), (why, provider), "{case}");
        let cause = serde_json::to_value(&unread.cause).expect("the cause");
        assert_eq!(cause["code"].as_str(), code, "{case}: {cause}");
        assert_eq!(classes(&answer), texts, "{case}");
        let read = answer.read.as_ref().expect("the read");
        let dropped = code == Some(DROPPED_CODE);
        assert_eq!(read.truncated.unwrap_or(false), dropped, "{case}");
        if dropped {
            assert_eq!((read.detected, read.limit), (Some(LIMIT + 8), Some(LIMIT)));
        }
    }
}

/// A text target that merges the boxes of a line within a gap factor of 3, one that reads a part of
/// the frame and one that locates no box, each of which the tools refuse, read nothing here as in a
/// run: unread with the cause and no place to press, though a button is on the screen, and the
/// provider is not asked.
#[test]
fn us4_a_text_target_the_tools_refuse_reads_nothing() {
    let (mut wide, mut part, mut whole) = (text_target(), text_target(), text_target());
    wide["locate"]["line_merge"]["gap_factor"] = json!(3);
    part["region"] =
        json!({"mode": "rect", "rect": {"x": 0, "y": 0, "width": 8, "height": BASE.1}});
    whole
        .as_object_mut()
        .expect("the target's members")
        .remove("locate");
    for (case, target) in [
        ("merges too far apart", wide),
        ("reads a part of the frame", part),
        ("locates no box", whole),
    ] {
        let bench = Bench::reading_by(&target);
        let answer = bench.probe(POPUP);
        assert_eq!(answer.verdict, ScreenVerdict::Unread, "{case}");
        assert_eq!((&answer.press, &answer.positions), (&None, &None), "{case}");
        let unread = answer.unread.as_ref().expect("why");
        assert_eq!(
            (unread.why, unread.provider),
            (UnreadWhy::Failed, None),
            "{case}"
        );
        let cause = serde_json::to_value(&unread.cause).expect("the cause");
        assert_eq!(
            cause["code"], "recognition_pack_target_unsupported",
            "{case}: {cause}"
        );
        assert!(classes(&answer).is_empty(), "{case}");
        assert_eq!(bench.reads(), 0, "{case}");
    }
}

/// What the root or this machine lacks is refused by name, nothing read: a root without the member,
/// with or without `interrupts.json`; a server no feature package reads; no OCR model at all.
#[test]
fn us4_what_a_trial_lacks_is_refused_by_name() {
    for interrupts in [None, Some(None)] {
        let bench = Bench::of(interrupts, BASE, Reader::default());
        let (code, values) = bench.refusal(SERVER, &bench.ocr());
        assert_eq!(code, "package_invalid");
        let path = values["path"].as_str().expect("the file");
        assert!(path.ends_with("interrupts.json"), "{path}");
        assert_eq!(bench.reads(), 0);
    }
    let bench = Bench::new();
    let (code, values) = bench.refusal("other", &bench.ocr());
    assert_eq!(code, "package_bundle_navigation_package_invalid");
    assert_eq!(
        values,
        json!({
            "package_id": FEATURES,
            "navigation_role": "features",
            "navigation_problem": "server_missing"
        })
    );
    let absent = LabOcr::from_vision_root(&bench.temp.path().join("no-vision-root"));
    let (code, values) = bench.refusal(SERVER, &absent);
    assert_eq!(code, "lab_ocr_unavailable");
    assert_eq!(values["target_id"], "unknown/text");
    assert_eq!(bench.reads(), 0);
}

/// One judgement: over the same texts and declaration the trial's verdict is the pure function's,
/// the one the Runtime calls.
#[test]
fn us4_the_verdict_is_the_pure_functions_own() {
    let bench = Bench::new();
    for colour in [
        POPUP,
        PLAIN,
        TWO_BUTTONS,
        CHOICE,
        SAME_TWICE,
        IN_A_ROW,
        UNSURE,
    ] {
        let Reading::Texts(texts) = reading(colour, BASE.0) else {
            panic!("{colour:?} is read whole");
        };
        let sight = UnknownScreenSight::Text {
            blocks: texts
                .into_iter()
                .map(|(text, rect, confidence)| OcrTextEvidence {
                    text: text.to_owned(),
                    rect,
                    confidence: Some(confidence),
                    strips: Vec::new(),
                })
                .collect(),
            minimum_confidence: FLOOR,
        };
        assert_eq!(
            verdict_of(&bench.probe(colour)),
            unknown_screen_verdict(&declared(), &sight),
            "{colour:?}"
        );
    }
}
