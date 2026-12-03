// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-2b-S (0.12.124; contracts/display-adapter.md sections 4, 8 and 10; the owner's
// ruling of 2026-12-03: the special resolutions first, no package's declaration changed): a select
// step that declares a scan and a `read_list` step run on a translated frame. Their session reads
// the frame's scale frame, its tracking area and its layout's readable band placed once, by the
// dispatched frame's map, each corner by the anchor of its own zone; its lengths stay base pixels;
// its moves and the selecting tap leave through the frame's map.
//
// Every expected value comes from that rule and the fixtures below, never from the code. The
// packages are synthetic `neutral` step plans of a 1280x720 base, admitted by the kernel's whole
// admission (`PreparedContainedTask::load_with_vision_provider`) and run under a declaration by
// height on the screen. A page shows its colour in a 24x24 block at the top left; on the list the
// next block is green at the list's start, the one after it blue where its end shows, and the
// fourth white (the guard of the list's steps). Twelve cards stand in one column in the middle
// third, card k at content y 120 + 96 k: a 24x24 anchor of four flat 12x12 quadrants at x 620, a
// 24x24 patch of its own colour (its signature) right of it, and right of that a 24x24 patch from
// which a scripted OCR provider reads the card's name. A screen moves the list on by 288 px, so its
// three screens start at content 0, 288 and 576, and the end shows on the third; cards show from y
// 96 down. The tracking area (580, 96, 200, 624) and the readable band (600, 96, 160, 576) lie in
// the middle third, so a session that kept them at their base place would track no card on
// 1560x720, where the cards stand 140 px to the right, and would find each row 140 px from the
// band's leading edge, beyond the 40 px it allows. A drag moves the list on from the one-pixel box
// (640, 580) to the one-pixel box (640, 220); a card's click is its one-pixel box (36, 12) from its
// anchor. The device gives every step an action seed, so each input names the boxes it was drawn
// in, as a host's does.
//
// A scale frame `Wc` wide has the room `R = Wc - 1280`, and what the base puts in the middle third
// it shows `R / 2` (rounded down) further right: 140 on 1560x720 (s = 1), nothing on 1334x750
// (s = 25/24, its scale frame 1281x720). Each device pixel shows the scale frame's pixel under its
// centre, so the gate's one resample gives the flat blocks back, and every row of a card starts on
// a multiple of 24, which 25/24 sends onto whole device rows. Every device point is worked out by
// hand from contracts/display-adapter.md sections 3, 5 and 10.

use super::scan::{ScanDeclaration, ScanSession};
use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::unique_tests::encode_png;
use super::*;
use actingcommand_contract::{
    CaptureExtent, FactScalar, IdentifierIssuer, InputFrameReference, InstanceFactContext,
    InstanceFactSnapshot, ScanCoverageState, ScanViewportMotion, TaskSelectionConfirmation,
    TaskSelectionProjection, TaskSelectionRecord,
};
use actingcommand_display_adapter::{DisplayMap, DisplayObservation, DisplayRule, Rect as MapRect};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const BASE: (u32, u32) = (1280, 720);

/// A device frame and the scale frame its map gives.
type Size = ((u32, u32), (u32, u32));

const IDENTITY: Size = (BASE, BASE);
const WIDE: Size = ((1560, 720), (1560, 720));
const NEAR: Size = ((1334, 750), (1281, 720));
const DOUBLE: Size = ((2560, 1440), BASE);

const NOT_SELECTED: &str = ExecutionKernelCode::SelectionNotSelected.as_str();
const END_UNCONFIRMED: &str = ExecutionKernelCode::SelectionScanEndUnconfirmed.as_str();

const INSTANCE: &str = "neutral.instance";
const NOW: u64 = 1_000_000;
const SEED: u64 = 77;
const LIST_KEY: &str = "inventory.list.example_kind_a";
const VALID_FOR_MS: u64 = 86_400_000;
const DETAIL_PAGE: &str = "neutral/detail";
const DONE_PAGE: &str = "neutral/done";
const NAMES: [&str; 13] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliett",
    "kilo", "lima", "mike",
];
const MEMBERS: [&str; 13] = [
    "member-a", "member-b", "member-c", "member-d", "member-e", "member-f", "member-g", "member-h",
    "member-i", "member-j", "member-k", "member-l", "member-m",
];
/// The cards the list holds: the first twelve members; no card shows `member-m`.
const CARDS: u32 = 12;
/// The member the scan select wants, card 10, which only the third screen shows.
const WANTED: usize = 10;
/// The member on no card.
const ABSENT: usize = 12;
const ICON: u32 = 24;
const CARD_X: u32 = 620;
const FIRST_ROW: u32 = 120;
const ROW_PITCH: u32 = 96;
const LIST_TOP: u32 = 96;
/// How far one screen moves the list on.
const SCREEN: u32 = 288;

const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 160];
const DONE: [u8; 3] = [160, 0, 160];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];
const BACKGROUND: [u8; 3] = [0, 0, 0];

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;

/// A card's anchor: four flat 12x12 quadrants, dark at the top left and the bottom right.
fn icon_pixel(x: u32, y: u32) -> [u8; 3] {
    if (x < ICON / 2) == (y < ICON / 2) {
        DARK
    } else {
        BRIGHT
    }
}

/// Card k's signature patch: a colour of its own.
fn signature(card: u32) -> [u8; 3] {
    let red = u8::try_from(30 + 18 * card).expect("a signature level");
    [red, 220 - red / 2, 90]
}

/// The red level card k's name is read from.
fn name_level(card: u32) -> u8 {
    u8::try_from(40 + 15 * card).expect("a name level")
}

/// One screen: its page's colour; on the list, whether its start and end show, the content moved
/// up by `offset` and how many cards the list holds.
#[derive(Debug, Clone, Copy)]
struct Screen {
    page: [u8; 3],
    start: bool,
    end: bool,
    offset: u32,
    cards: u32,
}

fn page(colour: [u8; 3]) -> Screen {
    Screen {
        page: colour,
        start: false,
        end: false,
        offset: 0,
        cards: 0,
    }
}

/// The list of `cards` cards at content offset `offset`, its start shown at 0 and its end where
/// `end`.
fn list_at(offset: u32, end: bool, cards: u32) -> Screen {
    Screen {
        page: LIST,
        start: offset == 0,
        end,
        offset,
        cards,
    }
}

/// The list's three screens, the end shown on the third where `ends`.
fn three_screens(ends: bool) -> [Screen; 3] {
    [
        list_at(0, false, CARDS),
        list_at(SCREEN, false, CARDS),
        list_at(2 * SCREEN, ends, CARDS),
    ]
}

/// The pixel (x, y) of `screen` on a scale frame `width` wide: the page's blocks at the top left,
/// and the cards where the base's nine-grid moves the middle third, `(width - 1280) / 2` on.
fn scale_pixel(width: u32, screen: Screen, x: u32, y: u32) -> [u8; 3] {
    if y < ICON && x < 4 * ICON {
        return match x / ICON {
            0 => screen.page,
            1 if screen.start => GREEN,
            2 if screen.end => BLUE,
            3 if screen.page == LIST => WHITE,
            _ => BACKGROUND,
        };
    }
    let left = CARD_X + (width - BASE.0) / 2;
    let content = y + screen.offset;
    if screen.page != LIST
        || y < LIST_TOP
        || content < FIRST_ROW
        || !(left..left + 3 * ICON).contains(&x)
    {
        return BACKGROUND;
    }
    let (card, row) = (
        (content - FIRST_ROW) / ROW_PITCH,
        (content - FIRST_ROW) % ROW_PITCH,
    );
    if card >= screen.cards || row >= ICON {
        return BACKGROUND;
    }
    let across = x - left;
    match across / ICON {
        0 => icon_pixel(across, row),
        1 => signature(card),
        _ => [name_level(card), 40, 200],
    }
}

/// The pixels of a device frame of `size`, each showing the scale frame's pixel under its centre.
fn device_pixels((device, scale): Size, screen: Screen) -> Vec<[u8; 3]> {
    let under = |at: u32, device: u32, scale: u32| {
        u32::try_from((2 * u64::from(at) + 1) * u64::from(scale) / (2 * u64::from(device)))
            .expect("a scale-frame pixel")
    };
    (0..device.1)
        .flat_map(|y| {
            (0..device.0).map(move |x| {
                scale_pixel(
                    scale.0,
                    screen,
                    under(x, device.0, scale.0),
                    under(y, device.1, scale.1),
                )
            })
        })
        .collect()
}

fn scripted(size: Size, screen: Screen) -> ScriptedFrame {
    ScriptedFrame::rgb(size.0.0, size.0.1, &device_pixels(size, screen))
}

/// Reads a card's name from the red level of its name patch, at the centre of the 24x24 region its
/// feature places 48 px right of its anchor.
#[derive(Debug)]
struct CardNames;

impl VisionProvider for CardNames {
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
        let x = usize::try_from(request.region.x + 12).expect("x");
        let y = usize::try_from(request.region.y + 12).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let red = request.frame.rgb8_pixels[(y * width + x) * 3];
        let text = (0..CARDS)
            .position(|card| name_level(card) == red)
            .map_or("", |card| NAMES[card]);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks: Vec::new(),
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

/// The game's declaration: by height, on the screen.
fn declaration() -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 16}
    }))
    .expect("display declaration")
}

/// The map of a frame of `size` under the declaration, as the frame gate and the host build it.
fn map_of((device, _): Size) -> DisplayMap {
    let extent = |(width, height): (u32, u32)| CaptureExtent::new(width, height).expect("extent");
    DisplayMap::build(
        extent(BASE),
        DisplayObservation {
            frame: extent(device),
            display: extent(device),
            rotation: None,
            crop: None,
            insets: None,
        },
        Some(DisplayRule::from(&declaration())),
    )
    .expect("the frame's map")
}

/// The cards as a `repeated_anchor` layout on the list: found by their anchor in the column
/// (610, 96, 40, 624), read in the band (600, 96, 160, 576), each naming its member, its click
/// the one-pixel box (36, 12) from its anchor.
fn card_layout() -> Value {
    let entries = MEMBERS
        .iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 72, "height": 24},
        "click": {"x": 36, "y": 12, "width": 1, "height": 1},
        "readable_band": {"x": 600, "y": 96, "width": 160, "height": 576},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 48, "y": 0},
                      "identity": {
                          "entries": entries,
                          "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                          "minimum_margin": 1,
                                          "minimum_confidence_milli": 800}}}]
    })
}

/// The list's scan: a vertical drag forward from the one-pixel box (640, 580) to (640, 220), of 96
/// to 400 px, no rewind, the tracking area (580, 96, 200, 624), a row at most 120 px from the band's
/// edges and from the next row, and at most 40 px across from the band's leading edge.
fn list_scan() -> Value {
    let point = |x: u32, y: u32| json!({"x": x, "y": y, "width": 1, "height": 1});
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag", "from": point(640, 580), "to": point(640, 220),
                    "duration_ms": 300, "min_content_step_px": 96, "max_content_step_px": 400},
        "reposition": {"kind": "drag", "from": point(640, 640), "to": point(640, 100),
                       "duration_ms": 300, "max_content_step_px": 576},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 580, "y": 96, "width": 200, "height": 624},
                  "edge_margin_px": 12,
                  "signature": {"rect": {"x": 28, "y": 4, "width": 16, "height": 16},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 2,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 120, "columns": 1,
                              "max_trailing_gap_px": 120, "max_cross_lead_px": 40,
                              "max_cross_gap_px": 40}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    })
}

/// The guard of a step from the list: its white block.
fn list_guard() -> Value {
    json!({"page_id": "list", "target_id": "guard/list",
           "expected_rect": {"x": 80, "y": 8, "width": 8, "height": 8},
           "color_probe": "guard/list"})
}

/// The task of the one step `pick`, which selects over the scan the card its policy wants and taps
/// it, from the list (the entry) to the detail page.
fn pick_task() -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "candidate_layouts": [card_layout()],
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
            "guard": list_guard(),
            "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"},
                       "scan": list_scan()}
        }]
    })
}

/// The path `read_members`, the reading of the list over the scan into the list key, and `close`,
/// a tap from the list to done guarded by the list's end.
fn path_task() -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "entry_page": "list",
        "target_page": "done",
        "max_steps": 2,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "listed", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "candidate_layouts": [card_layout()],
        "operations": [
            {"id": "read_members", "from": "list", "to": "list", "guard": list_guard(),
             "read_list": {"layout_id": "layout/cards", "key_feature": "member",
                           "key_column": "id", "columns": [], "fact_key": LIST_KEY,
                           "valid_for_ms": VALID_FOR_MS, "scan": list_scan()}},
            {"id": "close", "from": "list", "to": "done",
             "click": {"kind": "point", "x": 40, "y": 40},
             "guard": {"page_id": "list", "target_id": "guard/end",
                       "expected_rect": {"x": 56, "y": 8, "width": 8, "height": 8},
                       "color_probe": "guard/end"},
             "expect_after": {"page_id": "done", "timeout_ms": 1000}}
        ]
    })
}

/// The policy of `pick`: a card is a member when it shows `MEMBERS[wanted]`, the lowest candidate
/// ID last.
fn pick_policy(wanted: usize) -> Value {
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "cards-wanted",
        "applies_to": {
            "candidate_layout_id": "layout/cards",
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "member",
                    "value_type": {"type": "enum_string", "allowed": MEMBERS}}],
        "facts": [],
        "gates": [{"gate_id": "wanted",
                   "predicate": {"kind": "string_in",
                                 "value": {"source": "field", "field": "member"},
                                 "allowed": [MEMBERS[wanted]]},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

/// The control of a step plan of `max_steps` steps.
fn control(max_steps: usize) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.translated_list",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": BASE.0, "height": BASE.1},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": 32_000,
        "timeout_ms": 300_000,
        "max_steps": max_steps
    })
}

/// The page set: list, detail and done, each told by its colour block.
fn pages() -> Value {
    let declared = ["list", "detail", "done"].map(|name| {
        json!({"id": format!("neutral/{name}"), "required": [format!("page/{name}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": declared})
}

/// The recognition pack: the pages' colours, the list's start and end, the guards, the card anchor
/// and name, and the card layout.
fn pack() -> Value {
    let colour = |id: &str, block: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": ICON * block + 8, "y": 8, "width": 8, "height": 8},
               "expected": expected})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("page/done", 0, DONE),
            colour("check/list_start", 1, GREEN),
            colour("check/list_end", 2, BLUE),
            colour("guard/end", 2, BLUE),
            colour("guard/list", 3, WHITE),
            {"type": "template", "id": "ui/card", "template_path": "assets/card.png",
             "region": {"x": 610, "y": 96, "width": 40, "height": 624}, "threshold": 0.97},
            {"type": "ocr", "id": "card/name",
             "region": {"x": 0, "y": 0, "width": 24, "height": 24},
             "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
             "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.1,
             "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
        ],
        "candidate_layouts": [card_layout()]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

/// The step plan of `task`, with the policy wanting `MEMBERS[wanted]` where it selects.
fn package(task: &Value, wanted: Option<usize>) -> Vec<u8> {
    let steps = task["operations"].as_array().map_or(0, Vec::len);
    let mut entries = vec![
        ("control.json", bytes(&control(steps))),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        (
            "resources/assets/card.png",
            encode_png(ICON, ICON, icon_pixel),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack()),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ];
    if let Some(wanted) = wanted {
        entries.push((
            "resources/operations/task/policies/select.json",
            bytes(&pick_policy(wanted)),
        ));
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn admitted(case: &str, task: &Value, wanted: Option<usize>) -> PreparedContainedTask {
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package(task, wanted),
        Arc::new(CardNames),
    )
    .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

/// The scripted device behind a runtime that answers the game's declaration, an empty fact
/// snapshot at `NOW` and every step's action seed, and commits every frame it gives with a
/// reference of its own (the SEL-K1 gate's device).
struct RunDevice {
    script: ScriptedRuntime,
    ids: IdentifierIssuer,
    captured: Vec<InputFrameReference>,
}

impl ContainedTaskRuntime for RunDevice {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let mut observed = self.script.capture()?;
        let frame_id = *self
            .ids
            .mint_frame_id()
            .map_err(|_| "a frame id")?
            .transport();
        let reference = InputFrameReference {
            frame_id,
            width: observed.frame.width,
            height: observed.frame.height,
        };
        observed.input_reference = Some(reference);
        self.captured.push(reference);
        Ok(observed)
    }

    fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        self.script.display_layout()
    }

    fn committed_input_frame(
        &mut self,
        reference: InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        Ok(self
            .captured
            .contains(&reference)
            .then(|| InputFrameContext::for_test(reference)))
    }

    fn action_seed(
        &mut self,
        _step_index: u32,
        _operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        Ok(Some(SEED))
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        Ok(SelectionState::Snapshot {
            snapshot: InstanceFactSnapshot {
                snapshot_id: "snapshot:translated-list".to_owned(),
                ledger_position: 1,
                context: InstanceFactContext {
                    instance_id: INSTANCE.to_owned(),
                    server_id: request.server,
                    game_id: request.game,
                },
                records: Vec::new(),
            },
            now_unix_ms: NOW,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.script.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.script.record(trace)
    }

    fn sampling_supported(&self) -> bool {
        self.script.sampling_supported()
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.script.step_pacing()
    }

    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        self.script.step_action_gap()
    }

    fn is_bookkeeping_failure(error: &Self::Error) -> bool {
        <ScriptedRuntime as ContainedTaskRuntime>::is_bookkeeping_failure(error)
    }

    fn monotonic_now(&mut self) -> Instant {
        self.script.monotonic_now()
    }

    fn pause(&mut self, duration: Duration) {
        self.script.pause(duration);
    }

    fn run_time_left(&mut self) -> Option<Duration> {
        self.script.run_time_left()
    }
}

/// A run of `task` on a device of `size` that shows `screens[n]` after `n` inputs, the last
/// repeating, under the declaration.
fn run(task: &PreparedContainedTask, size: Size, screens: &[Screen]) -> (RunResult, RunDevice) {
    let mut device = RunDevice {
        script: ScriptedRuntime::new(
            screens
                .iter()
                .map(|screen| vec![scripted(size, *screen)])
                .collect(),
        )
        .with_display_layout(declaration()),
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
    };
    let result = task.run(&mut device);
    (result, device)
}

/// One input of a run as it leaves: the input the kernel drew in base pixels, the boxes its effect
/// intent names (`[x, y, width, height]`) and the device input the frame's map sends for it.
#[derive(Debug, Clone, PartialEq)]
struct Sent {
    drawn: InputAction,
    boxes: Vec<[i32; 4]>,
    device: InputAction,
}

/// Every input of the run on a device of `size`, in order, as its effect intents name them and as
/// the host's one exit sends them under the frame's map (`DisplayMap::send_input`).
fn sent(device: &RunDevice, size: Size) -> Vec<Sent> {
    let map = map_of(size);
    let frame = CaptureExtent::new(size.0.0, size.0.1).expect("the device frame's extent");
    let sent = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                action, sampling, ..
            } => Some((action, sampling)),
            _ => None,
        })
        .map(|(action, sampling)| {
            let boxes = sampling.as_ref().map_or_else(Vec::new, |sampling| {
                sampling
                    .source_regions()
                    .iter()
                    .map(|region| [region.x(), region.y(), region.width(), region.height()])
                    .collect::<Vec<_>>()
            });
            let rects = boxes
                .iter()
                .map(|&[x, y, width, height]| {
                    MapRect::new(
                        i64::from(x),
                        i64::from(y),
                        i64::from(width),
                        i64::from(height),
                    )
                })
                .collect::<Vec<_>>();
            let device = map
                .send_input(action, &rects, Some(frame))
                .unwrap_or_else(|error| panic!("{action:?} leaves {size:?}: {error:?}"));
            Sent {
                drawn: action.clone(),
                boxes,
                device,
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sent.iter()
            .map(|input| input.drawn.clone())
            .collect::<Vec<_>>(),
        device.script.inputs(),
        "{size:?}: each input follows its effect intent"
    );
    sent
}

fn swipe(x1: i32, y1: i32, x2: i32, y2: i32) -> InputAction {
    InputAction::Swipe {
        x1,
        y1,
        x2,
        y2,
        duration_ms: 300,
    }
}

/// The scan select's three inputs: two drags drawn from (640, 580) to (640, 220) in their one-pixel
/// boxes and the tap drawn at (656, 516), each leaving where a frame's map sends a drag's ends,
/// `from` and `to`, and the tap, `at`.
fn opening(from: (i32, i32), to: (i32, i32), at: (i32, i32)) -> [Sent; 3] {
    let drag = Sent {
        drawn: swipe(640, 580, 640, 220),
        boxes: vec![[640, 580, 1, 1], [640, 220, 1, 1]],
        device: swipe(from.0, from.1, to.0, to.1),
    };
    [
        drag.clone(),
        drag,
        Sent {
            drawn: InputAction::Tap { x: 656, y: 516 },
            boxes: vec![[656, 516, 1, 1]],
            device: InputAction::Tap { x: at.0, y: at.1 },
        },
    ]
}

/// A coverage viewport of a scan's record: its motion, its content offset and how many instances
/// it tracked, read and left unknown.
type Viewport = (ScanViewportMotion, i32, u32, u32, u32);

/// What a scan select's record says, its frames' identities left out: the members it selected, its
/// coverage, its coverage viewports and the content offset its confirmation matched at.
#[derive(Debug, PartialEq)]
struct Decided {
    selected: Vec<String>,
    coverage: ScanCoverageState,
    viewports: Vec<Viewport>,
    confirmed_at: Option<i32>,
}

/// The run's one decision record.
fn record(device: &RunDevice) -> TaskSelectionRecord {
    let records = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::SelectionEvaluated { selection, .. } => Some(selection.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    match records.as_slice() {
        [record] => (*record).clone(),
        other => panic!("one decision record, got {}", other.len()),
    }
}

fn decided(record: &TaskSelectionRecord) -> Decided {
    let TaskSelectionProjection::V2(projection) = &record.projection else {
        panic!("a scan's projection, got {:?}", record.projection);
    };
    Decided {
        selected: record.selected.clone(),
        coverage: projection.coverage().state,
        viewports: projection
            .viewports()
            .iter()
            .map(|viewport| {
                (
                    viewport.motion,
                    viewport.content_offset_px,
                    viewport.tracked_instances,
                    viewport.readable_instances,
                    viewport.unknown_instances,
                )
            })
            .collect(),
        confirmed_at: match &record.confirmation {
            TaskSelectionConfirmation::IdentityMatched {
                content_offset_px, ..
            } => Some(*content_offset_px),
            _ => None,
        },
    }
}

/// The scan select's run on `size`: its outcome, its inputs as they leave and its record.
struct Opened {
    outcome: ContainedTaskOutcome,
    sent: Vec<Sent>,
    decided: Decided,
}

/// The scan select wanting card 10 over the list's three screens, the detail page after its tap.
fn opened(task: &PreparedContainedTask, size: Size) -> Opened {
    let [top, middle, foot] = three_screens(true);
    let (result, device) = run(task, size, &[top, middle, foot, page(DETAIL)]);
    let outcome =
        result.unwrap_or_else(|error| panic!("the scan select on {size:?} arrives: {error:?}"));
    Opened {
        outcome,
        sent: sent(&device, size),
        decided: decided(&record(&device)),
    }
}

/// What the scan select's record says on every frame: card 10, `layout/cards#00`, fixed on the
/// third screen, the coverage complete over the three screens at 0, 288 and 576 px (seven cards
/// tracked and six read on the first two, the seventh below the band; six of each on the third),
/// nothing unknown, and the confirmation on the third screen.
fn opened_record() -> Decided {
    Decided {
        selected: vec!["layout/cards#00".to_owned()],
        coverage: ScanCoverageState::Complete,
        viewports: vec![
            (ScanViewportMotion::Start, 0, 7, 6, 0),
            (ScanViewportMotion::Forward, 288, 7, 6, 0),
            (ScanViewportMotion::Forward, 576, 6, 6, 0),
        ],
        confirmed_at: Some(576),
    }
}

/// Test ① (the brief's first test): the scan select wanting card 10, which only the third screen
/// shows, on 1560x720 and 1334x750. The session scrolls twice, reads the three screens at 0, 288
/// and 576 px of content (base pixels: the content offsets are those of 1280x720), confirms card 10
/// on the third and taps it; the run arrives on the detail page as on 1280x720. The kernel draws
/// every input in base pixels, as on 1280x720: each drag from (640, 580) to (640, 220) in its
/// one-pixel boxes, the tap at (656, 516) in the base box (656, 516, 1, 1) its click found at goes
/// back to. They leave by hand: on 1560x720 (s = 1) every point's box, centred in the middle third
/// across and in the last third down (room 0), moves 140 across: (780, 580) to (780, 220), the tap
/// at (796, 516), where the card's click was found; on 1334x750 (s = 25/24, room 1, the middle
/// moved by 0) 640 is 666.67 → 667, 580 is 604.17 → 604, 220 is 229.17 → 229, 656 is 683.33 → 683
/// and 516 is 537.5 → 538 (each one-pixel box keeping the pixel of its centre, 667, 604, 229, 683
/// and 538), so (667, 604) to (667, 229) and the tap at (683, 538); on 1280x720 as drawn.
#[test]
fn da2b_s_a_scan_select_scrolls_twice_and_taps_its_card_at_the_worked_device_points() {
    let task = admitted("the scan select", &pick_task(), Some(WANTED));
    let base = opened(&task, IDENTITY);
    assert_eq!(base.outcome.outcome, TaskOutcome::Success);
    assert_eq!(base.outcome.final_page.as_deref(), Some(DETAIL_PAGE));
    assert_eq!(base.outcome.executed_steps, 1);
    assert_eq!(base.sent, opening((640, 580), (640, 220), (656, 516)));
    assert_eq!(base.decided, opened_record());
    for (size, worked) in [
        (WIDE, opening((780, 580), (780, 220), (796, 516))),
        (NEAR, opening((667, 604), (667, 229), (683, 538))),
    ] {
        let translated = opened(&task, size);
        assert_eq!(translated.outcome, base.outcome, "{size:?}");
        assert_eq!(translated.sent, worked, "{size:?}");
        assert_eq!(translated.decided, base.decided, "{size:?}");
    }
}

/// The list a run of the path recorded, its inputs and its outcome.
type Listed = (
    Vec<Result<ListReadingRows, ListReadingMiss>>,
    Vec<InputAction>,
    ContainedTaskOutcome,
);

/// The path's run on `size`: the reading over the list's three screens, then done after `close`.
fn listed(task: &PreparedContainedTask, size: Size) -> Listed {
    let [top, middle, foot] = three_screens(true);
    let (result, device) = run(task, size, &[top, middle, foot, page(DONE)]);
    let outcome =
        result.unwrap_or_else(|error| panic!("the list reading on {size:?} ends: {error:?}"));
    let lists = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::ListReading { list, .. } => Some(list.clone()),
            _ => None,
        })
        .collect();
    (lists, device.script.inputs().to_vec(), outcome)
}

/// The rows of the twelve cards' members, in ascending byte order of the key, at the names'
/// confidence (990).
fn twelve_rows() -> ListReadingRows {
    ListReadingRows {
        rows: MEMBERS[..12]
            .iter()
            .map(|member| {
                BTreeMap::from([("id".to_owned(), FactScalar::String((*member).to_owned()))])
            })
            .collect(),
        confidence_milli: 990,
    }
}

/// Test ② (the brief's second test): a `read_list` step reads the list across its three screens on
/// 1560x720 and 1334x750 and records the same rows, row by row, as on 1280x720: the twelve members,
/// once, whole. Its inputs are the base's (two drags and `close`'s tap at (40, 40)), and the run
/// ends on done as on 1280x720.
#[test]
fn da2b_s_a_list_reading_across_three_screens_reads_the_rows_of_1280x720() {
    let task = admitted("the list reading", &path_task(), None);
    let base = listed(&task, IDENTITY);
    assert_eq!(base.0, [Ok(twelve_rows())]);
    assert_eq!(
        base.1,
        [
            swipe(640, 580, 640, 220),
            swipe(640, 580, 640, 220),
            InputAction::Tap { x: 40, y: 40 }
        ]
    );
    assert_eq!(base.2.outcome, TaskOutcome::Success);
    assert_eq!(base.2.final_page.as_deref(), Some(DONE_PAGE));
    for size in [WIDE, NEAR] {
        assert_eq!(listed(&task, size), base, "{size:?}");
    }
}

/// How a scan select's run ended in failure: its code, its values, its detail and how many inputs
/// it made.
#[derive(Debug, PartialEq)]
struct Ended {
    code: String,
    values: serde_json::Map<String, Value>,
    detail: Option<String>,
    inputs: usize,
}

fn ended(task: &PreparedContainedTask, size: Size, screens: &[Screen]) -> Ended {
    let (result, device) = run(task, size, screens);
    let error = match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("{size:?}: expected a task failure, got {other:?}"),
    };
    Ended {
        code: error.code().as_str().to_owned(),
        values: error.outcome().values().clone(),
        detail: error.detail().map(str::to_owned),
        inputs: device.script.inputs().len(),
    }
}

/// The three ends of test ③: the list's end never shows (it stops moving at its third screen, after
/// two more drags that do not move it), the list holds no card (its start and end on one screen),
/// and the wanted member is on no card of the whole list.
fn three_ends() -> [(&'static str, usize, Vec<Screen>); 3] {
    [
        ("the end never shows", WANTED, three_screens(false).to_vec()),
        ("an empty list", ABSENT, vec![list_at(0, true, 0)]),
        (
            "no card shows the member",
            ABSENT,
            three_screens(true).to_vec(),
        ),
    ]
}

/// Test ③ (the brief's third test): on 1560x720 and 1334x750 each end of a scan select is the end
/// it is on 1280x720, code, values and detail alike, after as many inputs. A list whose end never
/// shows stops moving: after its third screen two more drags show it again, and the scan fails
/// `selection_scan_end_unconfirmed` at `select_scan_end`, viewport 4, after four drags. An empty
/// list and a list without the wanted member are covered and decided empty, with nothing unknown:
/// `selection_not_selected`, `empty:card_empty`, after no input and after two drags.
#[test]
fn da2b_s_the_end_an_empty_list_and_an_absent_member_end_as_on_1280x720() {
    let wanted = admitted("wanting card 10", &pick_task(), Some(WANTED));
    let absent = admitted("wanting a member on no card", &pick_task(), Some(ABSENT));
    for (case, member, screens) in three_ends() {
        let task = if member == WANTED { &wanted } else { &absent };
        let base = ended(task, IDENTITY, &screens);
        match case {
            "the end never shows" => {
                assert_eq!(base.code, END_UNCONFIRMED, "{case}");
                assert_eq!(base.values.get("stage"), Some(&json!("select_scan_end")));
                assert_eq!(base.values.get("viewport_index"), Some(&json!(4)));
                assert_eq!(base.inputs, 4, "{case}");
            }
            _ => {
                assert_eq!(base.code, NOT_SELECTED, "{case}");
                assert_eq!(base.detail.as_deref(), Some("empty:card_empty"), "{case}");
                let drags = if screens.len() == 1 { 0 } else { 2 };
                assert_eq!(base.inputs, drags, "{case}");
            }
        }
        for size in [WIDE, NEAR] {
            assert_eq!(ended(task, size, &screens), base, "{case} on {size:?}");
        }
    }
}

/// Test ④ (the brief's last test): the same packages on 1280x720 and 2560x1440 run as before this
/// slice, their sessions placed nowhere else: the scan select arrives with the same record and the
/// same inputs in base pixels, which leave doubled on 2560x1440 ((1280, 1160) to (1280, 440), the
/// tap at (1312, 1032)); the list reading records the same twelve rows; and each of the three ends
/// is the same.
#[test]
fn da2b_s_the_identity_and_a_2560x1440_scale_run_the_same_packages_as_before() {
    let pick = admitted("the scan select", &pick_task(), Some(WANTED));
    let identity = opened(&pick, IDENTITY);
    let double = opened(&pick, DOUBLE);
    assert_eq!(double.outcome, identity.outcome);
    assert_eq!(identity.sent, opening((640, 580), (640, 220), (656, 516)));
    assert_eq!(
        double.sent,
        opening((1280, 1160), (1280, 440), (1312, 1032))
    );
    assert_eq!(identity.decided, opened_record());
    assert_eq!(double.decided, opened_record());

    let path = admitted("the list reading", &path_task(), None);
    let identity = listed(&path, IDENTITY);
    assert_eq!(identity.0, [Ok(twelve_rows())]);
    assert_eq!(listed(&path, DOUBLE), identity);

    let absent = admitted("wanting a member on no card", &pick_task(), Some(ABSENT));
    for (case, member, screens) in three_ends() {
        let task = if member == WANTED { &pick } else { &absent };
        assert_eq!(
            ended(task, DOUBLE, &screens),
            ended(task, IDENTITY, &screens),
            "{case}"
        );
    }
}

/// Rule 1 of the slice (contracts/display-adapter.md section 4): a scan's tracking area and its
/// layout's readable band are search hints, placed once by the dispatched frame's map, each corner
/// by the anchor of its own zone. A tracking area (400, 96, 500, 624) across both third lines keeps
/// its left edge (400, in the first third) and moves its right edge (900, in the last third) by the
/// room: (400, 96, 780, 624) on 1560x720 and (400, 96, 501, 624) on 1334x750, where moving it whole
/// with its centre (650, the middle third) would give (540, 96, 500, 624) on 1560x720. The band
/// (600, 96, 160, 576), in the middle third, moves by half the room: (740, 96, 160, 576) and
/// (600, 96, 160, 576). Down there is no room. On 1280x720 and 2560x1440 both stay where they are
/// declared.
#[test]
fn da2b_s_a_scans_track_and_band_are_placed_corner_by_corner() {
    let task = admitted("the scan select", &pick_task(), Some(WANTED));
    let layout = task
        .evaluator
        .candidate_layout("layout/cards")
        .expect("the card layout");
    let mut declared = list_scan();
    declared["track"]["area"] = json!({"x": 400, "y": 96, "width": 500, "height": 624});
    let scan = ScanDeclaration::for_test(declared);
    for (size, area, band) in [
        (IDENTITY, [400, 96, 500, 624], [600, 96, 160, 576]),
        (DOUBLE, [400, 96, 500, 624], [600, 96, 160, 576]),
        (WIDE, [400, 96, 780, 624], [740, 96, 160, 576]),
        (NEAR, [400, 96, 501, 624], [600, 96, 160, 576]),
    ] {
        let mut session =
            ScanSession::for_list(&scan, layout, Vec::new(), size.1, Duration::from_secs(60))
                .expect("a list reading's session");
        session
            .place_on(&map_of(size))
            .unwrap_or_else(|error| panic!("{size:?}: placed: {error}"));
        assert_eq!(session.geometry_for_test(), (area, band), "{size:?}");
    }
}
