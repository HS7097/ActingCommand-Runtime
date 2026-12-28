// SPDX-License-Identifier: AGPL-3.0-only

//! The offline trial of a game root's `unknown_screen` (since 0.12.186; the coordinator's rulings of
//! 12-25 on the unknown screen, items 15, 16, 19, 20 and 21, and of 12-26, items 22, 23, 38, 45, 47 and
//! 49;
//! `contracts/contained-page-observation.md`, "The offline trial"): `unknown-screen probe` (MCP
//! `ac_unknown_screen_probe`). Given one saved frame, a game root and one of its servers, it says what
//! a run on its way to the home page would make of that frame: which boxes of text it reads there,
//! what each is by the declaration, which of the declared icons it finds, what it would press and
//! where, and why. It is of a screen that stands still: what a run does by two looks at one that does
//! not is not tried, since one frame does not tell it.
//!
//! - **What it reads.** The root's registry, its page list, its `interrupts.json` and its
//!   `display-layout.json`, the feature package of the server, admitted for its part as a run admits it
//!   (`actingcommand_resource_tooling::read_unknown_screen_root`), and the saved frame. No capture,
//!   no input, no Runtime; nothing is written.
//! - **The judgement is the run's own.** The frame is brought to its scale frame by the kernel's
//!   frame gate (`lab_scene_under`), the feature package's pages are looked for on it
//!   (`matching_pages_on_scene`) and, where none matches, its whole text is read once by
//!   `text_target` (`read_unknown_screen`); [`unknown_screen_verdict`], the pure function the
//!   Runtime calls, judges it. A box's [`TextClass`] is that function's verdict on the box alone, so
//!   no second rule of what a button is stands here. A frame of one colour alone is told before
//!   anything is looked for on it (`blank_screen`), and the icons are looked for by the run's own
//!   evaluation (`read_unknown_screen_icons`), where a run may come to press them. Only the feature
//!   package's pages are looked for: a run also knows the pages and loading pages of the package it
//!   runs, so a frame pressed here may be a page to a run. A text target the tools refuse for what it
//!   leaves out or merges is
//!   no refusal of the trial: its read answers that nothing was read, as it does in a run.
//! - **What the frame is mapped by**, as a run maps its frames (since 0.12.188): the root's own
//!   `display-layout.json` where it has one, whose safe area's insets the caller gives and beside
//!   which no rule may be given; else the rule given; else none.
//! - **Where a press lands.** A box seen on the frame goes where it was seen, a declared position is
//!   placed as an input's box is, with its anchor, both by the display adapter's own functions, as
//!   the host's press takes them.
//! - **What the read took.** The provider is asked through [`Watched`], which hands every request on
//!   as it is and remembers what the last read answered: the detector's count, and the boxes of a
//!   read the evaluation refused because boxes were dropped.
//!
//! The answer holds the whole text of the screen, a player's name among it perhaps. It is material of
//! this machine: it goes into the answer alone, never into a ledger, a record or a log.

use crate::display_base::{
    OfflineDisplayRule, scene_refused, scene_refused_by_root, scene_refused_under,
};
use crate::layout_boxes::probe_rect;
use crate::layout_probe::{ProbeRect, ProbeSize};
use crate::ocr::LabOcr;
use actingcommand_contract::outcome::{Detail, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    CaptureInsets, DisplayAnchor, DisplayArea, DisplayScaleBy, InputAction, LabError,
    LabErrorClass, LabResult, StandardPackDisplayLayout, StandardPackUnknownScreen,
    UnknownScreenPosition, VisionModelMemoryStatus, VisionModelTimingStatus, ocr_confidence_milli,
};
use actingcommand_display_adapter::{Anchor, DisplayMap, Point, Rect};
use actingcommand_execution_kernel::{
    LabBaseScene, PreparedContainedTask, UnknownScreenReading, UnknownScreenSight,
    UnknownScreenUnread, UnknownScreenVerdict, blank_screen, canonical_page_anchor,
    lab_display_map, lab_scene_under, unknown_screen_verdict,
};
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderDetection, OcrProviderLines,
    OcrProviderLinesResult, OcrProviderObservation, OcrProviderRequest, OcrProviderResult,
    OcrTextEvidence, PackRect, TemplateAllowance, VisionProvider, VisionProviderError,
    VisionProviderErrorCode, normalize_name,
};
use actingcommand_resource_tooling::{UnknownScreenFeatures, read_unknown_screen_root};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// The readings of the verdicts on a frame no page is recognised on.
const PRESS_READING: &str = "the text of one box is a close word, and no other box is a declared word or several in a row: a run presses the middle of it, and tries the icons found on the screen, then the positions, only if the screen stays the same";
const POSITIONS_READING: &str = "the text of no box is a declared word or several in a row: a run presses the icons found on the screen in this order, then tries the positions in theirs, and passes over one with no device point";
/// What follows either where the declaration lets the back key be pressed.
const BACK_KEY_READING: &str =
    "; last of all it presses the back key, where the instance's input sends it";
const CHOICE_READING: &str = "more than one box with a declared word, or one box that is several declared words in a row, as buttons side by side may be read: the screen asks something, and a run presses nothing and ends";
const LONE_CHOICE_READING: &str = "one choice word and no other declared word, as a download shows beside its progress: a run presses nothing, leaves the screen (lone_choice) and waits on as without unknown_screen";
const UNREAD_READING: &str = "the text does not tell the screen's buttons (unread says why: it was not read, or not whole, or by a text_target that does not read the whole frame block by block, or a box that may be a button was read below its minimum_confidence): a run presses nothing and goes on as without unknown_screen";

/// What `unknown-screen probe` is given: the saved frame, a PNG; the game root, a directory named as
/// its game; the server whose feature package reads the frame; and what the frame's instance has of
/// its own: its display rule (none: the map a frame without one takes, or the game root's own
/// declaration's), what was given of one without its factor, its template allowance and its template
/// variants; and, since 0.12.199, whether a template short of its bar (an icon, a mark of a page) is
/// compared a second time, as a run does where `execution.smoothed_retry.enabled` is on (`false`:
/// once, as the Runtime ships).
#[derive(Debug, Clone)]
pub struct UnknownScreenProbeRequest {
    pub scene: PathBuf,
    pub root: PathBuf,
    pub server: String,
    pub rule: Option<OfflineDisplayRule>,
    pub rule_parts: Option<DisplayRuleParts>,
    pub template_allowance: TemplateAllowance,
    pub template_variants: Vec<String>,
    pub smoothed_retry: bool,
}

/// What was given of a display rule without its factor (since 0.12.188): it is no rule. Beside a game
/// root's own `display-layout.json` that measures on the safe area the insets are that area's.
#[derive(Debug, Clone)]
pub struct DisplayRuleParts {
    /// Whether the anchor area was given, which the root's declaration says itself.
    pub anchor_area: bool,
    /// The safe area's insets in the frame's pixels, 0 where not given.
    pub insets: CaptureInsets,
    /// The refusal of them where the root declares no display layout, or cannot be read.
    pub refused: LabError,
}

const BLANK_READING: &str = "the frame is of one colour alone, as a game shows while it starts or between two screens: it is no screen, a run looks for no page on it, reads and presses nothing, and waits on; nothing is looked for or read here";

/// What a run makes of the frame ([`UnknownScreenVerdict`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenVerdict {
    /// It is of one colour alone and shows no screen: a run does nothing about it (since 0.12.188).
    Blank,
    /// A page is on it: it is no unknown screen.
    Recognised,
    /// It presses the one close word.
    Press,
    /// It shows none of the declared words: it presses the icons found and tries the declared
    /// positions.
    Positions,
    /// It asks something: nothing is pressed and the run ends, but where it shows one choice word alone,
    /// on which the run goes on (since 0.12.188).
    Choice,
    /// Its text says nothing of its buttons: nothing is pressed.
    Unread,
}

/// What one box of text is by the declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextClass {
    /// Its whole text is a close word.
    CloseWord,
    /// It asks something: its whole text is a choice word, or two or more declared words of either
    /// list in a row, several buttons read as one box.
    ChoiceWord,
    /// Its whole text is a declared word, or two or more in a row, read below the target's
    /// `minimum_confidence`.
    LowConfidence,
    /// Neither, whatever its confidence.
    Plain,
}

/// Why the text says nothing of the screen's buttons ([`UnknownScreenUnread`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnreadWhy {
    /// The read failed, or `text_target` is not fit to read the screen: it does not read the whole
    /// frame block by block, or merges the boxes of a line too far apart.
    Failed,
    /// The read may have left boxes out.
    Incomplete,
    /// A box below the target's `minimum_confidence` equals a declared word, or is two or more in a
    /// row.
    Uncertain,
}

/// A point: in scale-frame pixels, or in the device's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScreenPoint {
    pub x: i64,
    pub y: i64,
}

/// The one button a run presses: the close word as declared, its box and the box's middle on the
/// scale frame, and the device pixel pressed (`None`: the display's map sends nothing there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenPress {
    pub word: String,
    pub rect: ProbeRect,
    pub centre: ScreenPoint,
    pub device: Option<ScreenPoint>,
}

/// One declared icon found on the frame, in the declaration's order (since 0.12.188): its target, its
/// box and the box's middle on the scale frame, and the device pixel pressed (`None`: the display's map
/// sends nothing there, and a run passes it over).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenIcon {
    pub target: String,
    pub rect: ProbeRect,
    pub centre: ScreenPoint,
    pub device: Option<ScreenPoint>,
}

/// One declared position, in the declaration's order: its box in the base, its anchor and the device
/// pixel pressed (`None`: the box does not lie on this display, and a run passes it over).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenPosition {
    pub id: String,
    pub base: ProbeRect,
    pub display_anchor: Option<DisplayAnchor>,
    pub device: Option<ScreenPoint>,
}

/// What a screen that asks something shows: how many close words and how many choice words its boxes
/// are, a box of several in a row counted once for each of them, and each such box as read,
/// normalized, in the order on the screen (a box of several is one of `words`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenChoice {
    pub close_words: u32,
    pub choice_words: u32,
    pub words: Vec<String>,
}

/// Why nothing is known of the buttons: the read's outcome where it failed, was refused for its
/// target or left boxes out, the provider's own word for its failure and the error's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenUnread {
    pub why: UnreadWhy,
    pub cause: Option<OutcomeEnvelope>,
    pub provider: Option<&'static str>,
    pub message: Option<String>,
}

/// The one read of the frame's whole text: the target it was read by, with its
/// `minimum_confidence` and its own time limit; how many boxes the detector found, how many of them
/// its model reads and whether some were dropped (`None` where the provider keeps no count, or was
/// not asked since the target is not fit to read the screen); how
/// long the read took, the loading of a model not loaded before it included, and the inference alone
/// (`None` where the provider keeps no account).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenRead {
    pub text_target: String,
    pub minimum_confidence_milli: Option<u16>,
    pub timeout_ms: Option<u64>,
    pub detected: Option<u32>,
    pub limit: Option<u32>,
    pub truncated: Option<bool>,
    pub took_ms: u64,
    pub inference_ms: Option<u64>,
}

/// One box of text: as read, normalized as the declared words are (`None`: it normalizes to nothing),
/// its box on the scale frame, its confidence and what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenText {
    pub text: String,
    pub normalized: Option<String>,
    pub rect: ProbeRect,
    pub confidence_milli: Option<u16>,
    pub class: TextClass,
}

/// The game root's own display declaration a frame was mapped by (its `display-layout.json`), with the
/// insets given for the safe area it measures on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RootDisplay {
    pub scale_by: DisplayScaleBy,
    pub scale_area: DisplayArea,
    pub anchor_area: DisplayArea,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub insets: Option<CaptureInsets>,
}

/// The answer of `unknown-screen probe`. Of `press`, `positions`, `choice` and `unread` it has the
/// one its verdict names; `icons` with the first two; `read` and the texts only where the frame is a
/// screen and no page is recognised, since a run starts nothing on a page. (After a press of its own a
/// run reads a page only the feature package knows and presses its one close word, or without a word
/// the first icon on it; the trial does not follow a run past its first look.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownScreenProbeResponse {
    pub game: String,
    pub server: String,
    /// The feature package of the server that recognised and read the frame.
    pub package_id: String,
    pub frame: ProbeSize,
    pub base: ProbeSize,
    pub scale_frame: ProbeSize,
    /// The rule given; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<OfflineDisplayRule>,
    /// The game root's own declaration the frame was mapped by; absent where the root has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_display: Option<RootDisplay>,
    /// The pages of the page list recognised on the frame, the first the one a run names.
    pub pages: Vec<String>,
    pub verdict: ScreenVerdict,
    /// The verdict in a sentence: what a run does.
    pub reading: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub press: Option<ScreenPress>,
    /// The declared icons found on the frame, tried after the word and before the positions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icons: Option<Vec<ScreenIcon>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub positions: Option<Vec<ScreenPosition>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<ScreenChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<ScreenUnread>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<ScreenRead>,
    /// How many boxes were read, whatever `texts` lists of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texts_total: Option<usize>,
    /// Whether a front end cut `texts` from its end; this function never does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texts_truncated: Option<bool>,
    /// Every box read, from the top of the screen down and from left to right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texts: Option<Vec<ScreenText>>,
}

/// The trial of the frame `request` names (see the module header), its text read by `ocr`, the
/// offline tools' provider. Without a usable OCR model it is refused `lab_ocr_unavailable` before
/// the feature package is admitted or the frame read; what the root or the package lacks is refused
/// by `read_unknown_screen_root` and `UnknownScreenRoot::admit`, but a text target that is not fit to
/// read the screen is answered `unread`; a frame the gate does not take is
/// `lab_scene_size_unsupported`; pages or an icon that could not be judged are refused with the
/// evaluation's own code.
pub fn probe_unknown_screen(
    request: &UnknownScreenProbeRequest,
    ocr: &LabOcr,
) -> LabResult<UnknownScreenProbeResponse> {
    let root =
        read_unknown_screen_root(&request.root, &request.server).map_err(|error| match &request
            .rule_parts
        {
            Some(parts) => parts.refused.clone(),
            None => error,
        })?;
    let display = mapped_by(request, root.display_layout.as_ref())?;
    let declared = &root.declared;
    let Some(provider) = ocr.ocr_provider() else {
        return Err(ocr
            .unavailable_error(Some(declared.text_target.as_str()))
            .unwrap_or_else(|| LabError::device("the offline tools have no OCR provider")));
    };
    let watched = Arc::new(Watched::over(provider));
    let UnknownScreenFeatures {
        package,
        minimum_confidence,
    } = root.admit(watched.clone())?;
    let package = package
        .with_template_allowance(request.template_allowance)
        .with_template_variants(&request.template_variants)
        .with_smoothed_retry(request.smoothed_retry);
    let saved = saved_scene(&request.scene)?;
    let frame = (saved.width(), saved.height());
    let base = package.resolution();
    let (map, scene) = on_scale_frame(base, saved, request.rule.as_ref(), &display)?;
    let blank = blank_screen(&scene);
    let pages = if blank {
        Vec::new()
    } else {
        package
            .matching_pages_on_scene(&scene, &package.page_ids())
            .map_err(|error| {
                relayed(
                    &error.outcome(),
                    format!("the pages were not judged: {error}"),
                )
            })?
            .iter()
            .map(|page| canonical_page_anchor(package.game(), page))
            .collect::<Vec<_>>()
    };
    let read = (!blank && pages.is_empty())
        .then(|| watched.whole_text(&package, &scene, &declared.text_target));
    let sight = match (&read, pages.first()) {
        (Some(read), _) => read.reading.sight(),
        (None, page) => UnknownScreenSight::Page(page.cloned().unwrap_or_default()),
    };
    let verdict = unknown_screen_verdict(declared, &sight);
    let icons = match &verdict {
        UnknownScreenVerdict::Press(_) | UnknownScreenVerdict::NoWord => {
            Some(icons_on(&map, &package, &scene, declared)?)
        }
        _ => None,
    };
    let texts = read
        .as_ref()
        .map(|read| texts_of(declared, &read.blocks(), minimum_confidence));

    let scale_frame = map.scale_frame_extent();
    let mut answer = UnknownScreenProbeResponse {
        game: root.game.clone(),
        server: root.server.clone(),
        package_id: root.package_id.clone(),
        frame: size(frame),
        base: size(base),
        scale_frame: size((scale_frame.width(), scale_frame.height())),
        rule: request.rule,
        root_display: display.root,
        verdict: ScreenVerdict::Recognised,
        reading: format!(
            "the page {} is recognised: a run that meets it does nothing by unknown_screen, and its text is not read here",
            pages.first().map_or("", String::as_str)
        ),
        pages,
        press: None,
        icons,
        positions: None,
        choice: None,
        unread: None,
        read: read
            .as_ref()
            .map(|read| read.answer(&package, &declared.text_target, minimum_confidence)),
        texts_total: texts.as_ref().map(Vec::len),
        texts_truncated: texts.as_ref().map(|_| false),
        texts,
    };
    let with_the_key = |reading: &str| {
        let last = if declared.back_key {
            BACK_KEY_READING
        } else {
            ""
        };
        format!("{reading}{last}")
    };
    match verdict {
        UnknownScreenVerdict::Recognised if blank => {
            answer.verdict = ScreenVerdict::Blank;
            answer.reading = BLANK_READING.to_owned();
        }
        UnknownScreenVerdict::Recognised => {}
        UnknownScreenVerdict::Press(button) => {
            let seen = adapter_rect(button.rect);
            answer.verdict = ScreenVerdict::Press;
            answer.reading = with_the_key(PRESS_READING);
            answer.press = Some(ScreenPress {
                word: button.word,
                rect: probe_rect(seen),
                centre: middle(seen),
                device: seen_tap(&map, seen),
            });
        }
        UnknownScreenVerdict::NoWord => {
            answer.verdict = ScreenVerdict::Positions;
            answer.reading = with_the_key(POSITIONS_READING);
            answer.positions = Some(
                declared
                    .positions
                    .iter()
                    .map(|position| placed_position(&map, position))
                    .collect(),
            );
        }
        UnknownScreenVerdict::Choice {
            close_words,
            choice_words,
        } => {
            answer.verdict = ScreenVerdict::Choice;
            answer.reading = if close_words.saturating_add(choice_words) > 1 {
                CHOICE_READING
            } else {
                LONE_CHOICE_READING
            }
            .to_owned();
            answer.choice = Some(ScreenChoice {
                close_words,
                choice_words,
                words: answer
                    .texts
                    .iter()
                    .flatten()
                    .filter(|text| {
                        matches!(text.class, TextClass::CloseWord | TextClass::ChoiceWord)
                    })
                    .filter_map(|text| text.normalized.clone())
                    .collect(),
            });
        }
        UnknownScreenVerdict::Unread(why) => {
            answer.verdict = ScreenVerdict::Unread;
            answer.reading = UNREAD_READING.to_owned();
            answer.unread = Some(unread(why, read.as_ref()));
        }
    }
    Ok(answer)
}

/// The saved frame at `path`, a PNG.
pub(crate) fn saved_scene(path: &Path) -> LabResult<Scene> {
    let png = fs::read(path)
        .map_err(|error| LabError::device(format!("failed to read {}: {error}", path.display())))?;
    Scene::from_png(&png).map_err(|error| LabError::device(format!("{}: {error}", path.display())))
}

/// What a frame is mapped by: the declaration, the insets of the safe area it measures on and, where
/// it is the game root's own, what the answer says of it.
struct Mapped {
    layout: Option<StandardPackDisplayLayout>,
    insets: Option<CaptureInsets>,
    root: Option<RootDisplay>,
}

/// What the frame of `request` is mapped by, as a run of its instance maps its frames (the
/// coordinator's rulings of 12-26 on the unknown screen, item 45): `declared`, the game root's own
/// `display-layout.json`, where it has one, with the insets given where it measures on the safe area;
/// else the rule given, or none. Beside the root's own declaration a rule, an anchor area, or insets it
/// does not measure on are refused (`validation_failed`, `conflicting`), never left unread; without
/// it the parts of a rule are.
fn mapped_by(
    request: &UnknownScreenProbeRequest,
    declared: Option<&StandardPackDisplayLayout>,
) -> LabResult<Mapped> {
    let parts = request.rule_parts.as_ref();
    let Some(layout) = declared else {
        return match parts {
            Some(parts) => Err(parts.refused.clone()),
            None => Ok(Mapped {
                layout: request.rule.as_ref().map(OfflineDisplayRule::layout),
                insets: request
                    .rule
                    .as_ref()
                    .and_then(OfflineDisplayRule::safe_insets),
                root: None,
            }),
        };
    };
    let decided = |argument: &str| {
        LabError::usage(format!(
            "{argument}: the game root's own display-layout.json says how a run maps this game's \
             frames, and no other rule is read beside it"
        ))
        .with_details(json!({"argument": argument, "argument_problem": "conflicting"}))
    };
    if request.rule.is_some() {
        return Err(decided("--factor-milli"));
    }
    if parts.is_some_and(|parts| parts.anchor_area) {
        return Err(decided("--anchor-area"));
    }
    let safe = [layout.scale.area, layout.anchor_area].contains(&DisplayArea::SafeArea);
    let insets = match (parts, safe) {
        (Some(parts), false) => {
            return Err(LabError {
                message: "the game root's own display-layout.json measures nothing on the safe \
                          area, so no inset is read beside it"
                    .to_owned(),
                ..parts.refused.clone()
            });
        }
        (None, false) => None,
        (parts, true) => Some(parts.map_or(
            CaptureInsets {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            |parts| parts.insets,
        )),
    };
    Ok(Mapped {
        layout: Some(layout.clone()),
        insets,
        root: Some(RootDisplay {
            scale_by: layout.scale.by,
            scale_area: layout.scale.area,
            anchor_area: layout.anchor_area,
            insets,
        }),
    })
}

/// `scene` brought to the scale frame of the base `base` by the kernel's frame gate, as `display`
/// says (by the game root's own declaration, by `rule` or as a frame without one), with the gate's map;
/// a size it refuses is `lab_scene_size_unsupported`.
fn on_scale_frame(
    base: (u32, u32),
    scene: Scene,
    rule: Option<&OfflineDisplayRule>,
    display: &Mapped,
) -> LabResult<(DisplayMap, Scene)> {
    let given = (scene.width(), scene.height());
    let layout = display.layout.as_ref();
    let mapped = lab_scene_under(base, &scene, layout, display.insets).and_then(|mapped| {
        Ok(match mapped {
            Some(LabBaseScene { map, scene }) => (map, scene),
            // A frame of the base's size without a rule is its own scale frame.
            None => (lab_display_map(base, given)?, scene),
        })
    });
    mapped.map_err(|refusal| match rule {
        _ if display.root.is_some() => scene_refused_by_root(&refusal, given, base),
        Some(rule) => scene_refused_under(&refusal, given, base, rule),
        None => scene_refused(&refusal, given, base),
    })
}

/// The declaration's icons found on `scene`, in their order, each with where a run presses it.
fn icons_on(
    map: &DisplayMap,
    package: &PreparedContainedTask,
    scene: &Scene,
    declared: &StandardPackUnknownScreen,
) -> LabResult<Vec<ScreenIcon>> {
    let mut icons = Vec::new();
    for icon in package.read_unknown_screen_icons(scene, &declared.icon_targets) {
        if let Err(error) = &icon.evaluation {
            let outcome = error
                .outcome()
                .cloned()
                .unwrap_or_else(|| Outcome::new(error.code().code()));
            return Err(relayed(
                &outcome,
                format!(
                    "the icon '{}' was not judged: {}",
                    icon.target,
                    error.message()
                ),
            ));
        }
        if let Some(rect) = icon.found() {
            let seen = adapter_rect(rect);
            icons.push(ScreenIcon {
                target: icon.target,
                rect: probe_rect(seen),
                centre: middle(seen),
                device: seen_tap(map, seen),
            });
        }
    }
    Ok(icons)
}

/// The error of an evaluation that ended with `outcome`, its code this one's.
fn relayed(outcome: &Outcome, message: String) -> LabError {
    LabError::new(
        LabErrorClass::UsageValidation,
        outcome.code().as_str(),
        message,
        &[],
    )
    .with_details(json!({"outcome": outcome.envelope(Detail::Full)}))
}

/// The boxes `blocks`, each with what it is: the verdict on a screen that shows it alone.
fn texts_of(
    declared: &StandardPackUnknownScreen,
    blocks: &[OcrTextEvidence],
    minimum_confidence: f32,
) -> Vec<ScreenText> {
    let confusions = BTreeMap::new();
    blocks
        .iter()
        .map(|block| {
            let alone = UnknownScreenSight::Text {
                blocks: vec![block.clone()],
                minimum_confidence,
            };
            ScreenText {
                text: block.text.clone(),
                normalized: normalize_name(&block.text, &confusions),
                rect: probe_rect(adapter_rect(block.rect)),
                confidence_milli: ocr_confidence_milli(block.confidence),
                class: match unknown_screen_verdict(declared, &alone) {
                    UnknownScreenVerdict::Press(_) => TextClass::CloseWord,
                    UnknownScreenVerdict::Choice { .. } => TextClass::ChoiceWord,
                    UnknownScreenVerdict::Unread(_) => TextClass::LowConfidence,
                    UnknownScreenVerdict::NoWord | UnknownScreenVerdict::Recognised => {
                        TextClass::Plain
                    }
                },
            }
        })
        .collect()
}

/// Why the read `read` says nothing of the buttons.
fn unread(why: UnknownScreenUnread, read: Option<&FrameRead>) -> ScreenUnread {
    ScreenUnread {
        why: match why {
            UnknownScreenUnread::Failed => UnreadWhy::Failed,
            UnknownScreenUnread::Incomplete => UnreadWhy::Incomplete,
            UnknownScreenUnread::Uncertain => UnreadWhy::Uncertain,
        },
        cause: read
            .and_then(|read| read.reading.cause())
            .map(|outcome| outcome.envelope(Detail::Full)),
        provider: read
            .and_then(|read| read.seen.refused)
            .map(VisionProviderErrorCode::as_str),
        message: read
            .and_then(|read| read.reading.evaluation.as_ref().err())
            .map(|error| error.message().to_owned()),
    }
}

/// Where a run's press in the middle of `seen`, a box of the scale frame, lands on the device: where
/// it was seen, whatever the map moves declared boxes by.
fn seen_tap(map: &DisplayMap, seen: Rect) -> Option<ScreenPoint> {
    let ScreenPoint { x, y } = middle(seen);
    let on_device = map.device_point(Point::new(x, y));
    let tap = InputAction::Tap {
        x: i32::try_from(on_device.x).ok()?,
        y: i32::try_from(on_device.y).ok()?,
    };
    map.admit_input(&tap).ok()?;
    tapped(&tap)
}

/// `position` with the device pixel a run presses for it: the middle of its box, placed as an
/// input's box is, with its anchor.
fn placed_position(map: &DisplayMap, position: &UnknownScreenPosition) -> ScreenPosition {
    let base = Rect::new(
        i64::from(position.x),
        i64::from(position.y),
        i64::from(position.width),
        i64::from(position.height),
    );
    let tap = InputAction::Tap {
        x: position.x + position.width / 2,
        y: position.y + position.height / 2,
    };
    let anchor = position.display_anchor.map(Anchor::from);
    ScreenPosition {
        id: position.id.clone(),
        base: probe_rect(base),
        display_anchor: position.display_anchor,
        device: map
            .send_input_anchored(&tap, &[base], &[anchor], Some(map.frame()))
            .ok()
            .as_ref()
            .and_then(tapped),
    }
}

/// The point of the tap `action`.
fn tapped(action: &InputAction) -> Option<ScreenPoint> {
    match action {
        InputAction::Tap { x, y } => Some(ScreenPoint {
            x: i64::from(*x),
            y: i64::from(*y),
        }),
        _ => None,
    }
}

/// The middle of `rect`, as a press takes it.
fn middle(rect: Rect) -> ScreenPoint {
    ScreenPoint {
        x: rect.x + rect.width / 2,
        y: rect.y + rect.height / 2,
    }
}

fn size((width, height): (u32, u32)) -> ProbeSize {
    ProbeSize { width, height }
}

fn adapter_rect(rect: PackRect) -> Rect {
    Rect::new(
        i64::from(rect.x),
        i64::from(rect.y),
        i64::from(rect.width),
        i64::from(rect.height),
    )
}

/// One read of the frame's whole text: the kernel's reading, what the provider answered it and how
/// long it took.
struct FrameRead {
    reading: UnknownScreenReading,
    seen: Seen,
    took_ms: u64,
    inference_ms: Option<u64>,
}

impl FrameRead {
    /// The boxes read, in the order on the screen: those the evaluation holds, or, where it refused
    /// a read that dropped boxes, those the provider read.
    fn blocks(&self) -> Vec<OcrTextEvidence> {
        if let Ok(evaluation) = &self.reading.evaluation {
            return evaluation
                .ocr
                .as_ref()
                .map(|ocr| ocr.blocks.clone())
                .unwrap_or_default();
        }
        let mut blocks = self
            .seen
            .answered
            .iter()
            .flat_map(|result| &result.blocks)
            .map(|block| OcrTextEvidence {
                text: block.text.clone(),
                rect: block.rect,
                confidence: block.confidence,
                strips: Vec::new(),
            })
            .collect::<Vec<_>>();
        blocks.sort_by_key(|block| (block.rect.y, block.rect.x));
        blocks
    }

    fn answer(
        &self,
        package: &PreparedContainedTask,
        text_target: &str,
        minimum_confidence: f32,
    ) -> ScreenRead {
        let detection = self
            .seen
            .answered
            .as_ref()
            .and_then(|result| result.detection);
        ScreenRead {
            text_target: text_target.to_owned(),
            minimum_confidence_milli: ocr_confidence_milli(Some(minimum_confidence)),
            timeout_ms: package.text_target_timeout_ms(text_target),
            detected: detection.map(|detection| detection.detected),
            limit: detection.map(|detection| detection.limit),
            truncated: detection.map(OcrProviderDetection::truncated),
            took_ms: self.took_ms,
            inference_ms: self.inference_ms,
        }
    }
}

/// What the provider answered since it was last forgotten.
#[derive(Debug, Default)]
struct Seen {
    /// The last read it answered.
    answered: Option<OcrProviderResult>,
    /// The last request it refused.
    refused: Option<VisionProviderErrorCode>,
}

/// The offline tools' provider as the trial reads by it: every request reaches it as it is and its
/// answer goes back as it is; what it answered is remembered ([`Seen`]).
#[derive(Debug)]
struct Watched {
    inner: Arc<dyn VisionProvider>,
    seen: Mutex<Seen>,
}

impl Watched {
    fn over(inner: Arc<dyn VisionProvider>) -> Self {
        Self {
            inner,
            seen: Mutex::new(Seen::default()),
        }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The whole text of `scene` by `package`'s `text_target`, one read, with what the provider
    /// answered it and how long it took.
    fn whole_text(
        &self,
        package: &PreparedContainedTask,
        scene: &Scene,
        text_target: &str,
    ) -> FrameRead {
        *self.seen() = Seen::default();
        let inference_before = self.inference_us();
        let started = Instant::now();
        let reading = package.read_unknown_screen(scene, text_target);
        let took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        FrameRead {
            reading,
            seen: std::mem::take(&mut *self.seen()),
            took_ms,
            inference_ms: self
                .inference_us()
                .map(|after| after.saturating_sub(inference_before.unwrap_or(0)) / 1_000),
        }
    }

    /// The time every model of the provider spent in inference so far, in microseconds; `None` where
    /// it keeps no account.
    fn inference_us(&self) -> Option<u64> {
        let timings = self.inner.model_timings();
        (!timings.is_empty()).then(|| {
            timings
                .iter()
                .map(|timing| timing.inference_total_us)
                .fold(0, u64::saturating_add)
        })
    }

    /// `answer`, its refusal remembered.
    fn noted<T>(&self, answer: Result<T, VisionProviderError>) -> Result<T, VisionProviderError> {
        if let Err(error) = &answer {
            self.seen().refused = Some(error.code());
        }
        answer
    }
}

impl VisionProvider for Watched {
    fn require_ocr_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        self.noted(self.inner.require_ocr_model(model_ref, model_sha256))
    }

    fn require_nn_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        self.inner.require_nn_model(model_ref, model_sha256)
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let answer = self.noted(self.inner.read_text(request));
        if let Ok(result) = &answer {
            self.seen().answered = Some(result.clone());
        }
        answer
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        self.inner.read_text_with_execution_evidence(request)
    }

    fn read_text_lines(
        &self,
        request: OcrProviderRequest<'_>,
        lines: OcrProviderLines,
    ) -> Result<OcrProviderLinesResult, VisionProviderError> {
        self.inner.read_text_lines(request, lines)
    }

    fn classify(
        &self,
        request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        self.inner.classify(request)
    }

    fn loaded_models(&self) -> Vec<VisionModelMemoryStatus> {
        self.inner.loaded_models()
    }

    fn model_timings(&self) -> Vec<VisionModelTimingStatus> {
        self.inner.model_timings()
    }

    fn execution_warnings(&self) -> Vec<Outcome> {
        self.inner.execution_warnings()
    }
}
