// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-S1 (0.12.111; `package` revision 38; contracts/selection-graph.md, "Passing over
// a name out of the dictionary"; the coordinator's rulings of 12-01): a select step may declare
// `others: pass_over`. A cell whose name the identity mapping reads, at or above its floor, further
// than `max_distance + minimum_margin` from every alias (over a scan, on every viewport that read
// it) is passed over. It stays an unknown instance: an empty decision beside it is blocked as
// before, never the `on_empty` key; a decision whose every cell was read ends on the `on_empty`
// key as before. When the step selects, a passed-over cell's upper bound leaves out the chosen key,
// so a step that wants one key selects it, and one that wants two in order is still blocked when
// the cell might be the first. After the record, one diagnostic row `selection_passed_over` says
// how many cells were passed over and which (a slot, or a scan's viewport and position), and which
// of them the decision did not stand by; never their text. A cell read near a name or below its
// floor is unknown as before.
//
// Every expected value comes from those rulings and the package values below, never from the code.
// The packages are synthetic `neutral` step plans admitted by the kernel's whole admission
// (`PreparedContainedTask::load_with_vision_provider`, the declaration gate included): one select
// step `pick` from the list to the detail page, over two fixed slots or over a scanned list, its
// `on_empty` key `card_absent` mapped to the list and `card_found` to the detail page. A frame is
// 64 x 60. Pixel (0, 0) names the page; on the list pixel (1, 0) is green at the list's start,
// pixel (2, 0) blue at its end and pixel (3, 0) green (the step's guard). Cards stand in one column,
// card k at content y 10 + 12 k: a noise marker (the anchor, 8 x 6 px) at x 4, a patch of its own
// colour (its signature) to its right, and right of that a patch from which a scripted OCR provider
// reads the card's name (its red level) and the read's confidence (its green level, in
// hundredths). The two fixed slots are cards 0 and 1 of a list at offset 0. The keys are
// `member_a`, `member_b` and `member_c`, read as `alpha`, `bravo` and `charlie` within 1 at a
// margin of 1 and a floor of 800; `zulu` lies further than 2 from every alias, `alpzz` 2 from
// `alpha`. The policy wants the keys the package's variable `wanted` ranks, the first ranked first
// (the recorder's document for a variable): a wanted key scores minus its rank (-1 for the first,
// -2 for the second), any other is gated out.

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_contract::{
    FactRecord, IdentifierIssuer, InputFrameReference, InstanceFactContext, InstanceFactSnapshot,
    MAX_FACT_TTL_MS, ResourceDeclarationReason, TaskSelectionBlocking, TaskSelectionOutcome,
    TaskSelectionProjection, TaskSelectionRecord, TaskSelectionUpperBound,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const PASSED_OVER: &str = ExecutionKernelCode::SelectionPassedOver.as_str();
const RESULT_BLOCKED: &str = ExecutionKernelCode::SelectionResultBlocked.as_str();
const SELECT_INVALID: &str = ExecutionKernelCode::ContainedTaskSelectInvalid.as_str();

const WIDTH: u32 = 64;
const HEIGHT: u32 = 60;
const INSTANCE: &str = "neutral.instance";
const NOW: u64 = 1_000_000;
const LIST_PAGE: &str = "neutral/list";
const DETAIL_PAGE: &str = "neutral/detail";
// The keys of the step's two ends: the detail page, and its `on_empty` on the list.
const FOUND: &str = "card_found";
const ABSENT: &str = "card_absent";
// The variable the policy ranks the wanted keys by, and the key a run reads it under.
const WANTED: &str = "wanted";
const WANTED_KEY: &str = "session.dispatch.parameter.wanted";
// The names the provider reads, by index; the first three are the keys' aliases.
const NAMES: [&str; 5] = ["alpha", "bravo", "charlie", "zulu", "alpzz"];
const MEMBERS: [&str; 3] = ["member_a", "member_b", "member_c"];
const BRAVO: usize = 1;
const CHARLIE: usize = 2;
const ZULU: usize = 3;
const NEAR_ALPHA: usize = 4;
// The confidences a name is read at, in hundredths: above the floor of 800 and below it.
const SURE: u8 = 99;
const UNSURE: u8 = 50;
// The click box of the second card (slot 1, or the card at content y 22 at offset 0).
const SECOND_CLICK: [i32; 4] = [6, 23, 4, 4];

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 160];
const DONE: [u8; 3] = [255, 255, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];
const BACKGROUND: [u8; 3] = [30, 31, 32];

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;

// Deterministic pixel noise, the SEL-L6b gate's: a shifted copy of it correlates with it near
// zero.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        (state & 0xff) as u8
    };
    [next(), next(), next()]
}

// Card k's signature patch: a colour of its own.
fn signature(slot: u32) -> [u8; 3] {
    let red = u8::try_from(30 + 36 * slot).expect("level");
    [red, 220 - red / 2, 90]
}

// The red level the name `name` (an index of `NAMES`) is read from.
fn name_level(name: usize) -> u8 {
    u8::try_from(40 + 30 * name).expect("name level")
}

// One card: its place in the list, the name its patch reads and the read's confidence.
#[derive(Debug, Clone, Copy)]
struct Card {
    slot: u32,
    name: usize,
    confidence: u8,
}

fn card(slot: u32, name: usize, confidence: u8) -> Card {
    Card {
        slot,
        name,
        confidence,
    }
}

// One screen: its page's colour; on the list, whether its start and end marks show, the content
// moved up by `offset` pixels, and its cards.
#[derive(Debug, Clone)]
struct Screen {
    page: [u8; 3],
    start: bool,
    end: bool,
    offset: u32,
    cards: Vec<Card>,
}

fn page(page: [u8; 3]) -> Screen {
    Screen {
        page,
        start: false,
        end: false,
        offset: 0,
        cards: Vec::new(),
    }
}

// The list at content offset `offset` showing `cards`: its start mark at offset 0, its end mark
// where `end`.
fn list_at(offset: u32, end: bool, cards: &[Card]) -> Screen {
    Screen {
        page: LIST,
        start: offset == 0,
        end,
        offset,
        cards: cards.to_vec(),
    }
}

// The whole list on one screen, both marks shown: the first card's name `first` and the second's
// `second`, each read with confidence.
fn two_cards(first: (usize, u8), second: (usize, u8)) -> Screen {
    list_at(
        0,
        true,
        &[card(0, first.0, first.1), card(1, second.0, second.1)],
    )
}

fn pixel(screen: &Screen, x: u32, y: u32) -> [u8; 3] {
    if y == 0 && x < 4 {
        return match x {
            0 => screen.page,
            1 if screen.start => GREEN,
            2 if screen.end => BLUE,
            3 if screen.page == LIST => GREEN,
            _ => BACKGROUND,
        };
    }
    let content = y + screen.offset;
    for shown in &screen.cards {
        let top = 10 + 12 * shown.slot;
        if (top..top + 6).contains(&content) && (4..12).contains(&x) {
            return noise(x - 4, content - top);
        }
        if (top..top + 4).contains(&content) && (12..16).contains(&x) {
            return signature(shown.slot);
        }
        if (top..top + 4).contains(&content) && (16..20).contains(&x) {
            return [name_level(shown.name), shown.confidence, 90];
        }
    }
    BACKGROUND
}

fn pixels(screen: &Screen) -> Vec<[u8; 3]> {
    (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| pixel(screen, x, y)))
        .collect()
}

fn scripted(screen: &Screen) -> ScriptedFrame {
    ScriptedFrame::rgb(WIDTH, HEIGHT, &pixels(screen))
}

// A textured image of `width` x `height`, `seed` varying it.
fn texture_png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let pixels = (0..width * height)
        .flat_map(|index| {
            let [red, green, blue, _] = index
                .wrapping_mul(2_654_435_761)
                .wrapping_add(seed.wrapping_mul(40_503))
                .to_le_bytes();
            [red, green, blue]
        })
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("texture frame")
    .png_for_artifact()
    .expect("texture PNG")
}

// The anchor template: the noise marker, 8 x 6 px.
fn marker_png() -> Vec<u8> {
    let pixels = (0..6)
        .flat_map(|y| (0..8).flat_map(move |x| noise(x, y)))
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        8,
        6,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("marker frame")
    .png_for_artifact()
    .expect("marker PNG")
}

// Reads a card's name and the read's confidence from its name patch: every name region starts at
// the card's anchor, and the name patch lies 12 px to its right.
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
        let x = usize::try_from(request.region.x + 13).expect("x");
        let y = usize::try_from(request.region.y + 1).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let at = (y * width + x) * 3;
        let red = request.frame.rgb8_pixels[at];
        let hundredths = request.frame.rgb8_pixels[at + 1];
        let text = (0..NAMES.len())
            .position(|name| name_level(name) == red)
            .map_or("", |name| NAMES[name]);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks: Vec::new(),
            confidence: Some(f32::from(hundredths) / 100.0),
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

// The keys' identity, read from a name.
fn text_identity() -> Value {
    let entries = MEMBERS
        .iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({"entries": entries,
           "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                           "minimum_confidence_milli": 800}})
}

// The cards as a `repeated_anchor` layout on the list, read over the whole tracking area.
fn card_layout() -> Value {
    json!({
        "id": "layout/cards", "page_id": LIST_PAGE, "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 0, "y": 0}, "identity": text_identity()}]
    })
}

// The first two cards' places as fixed slots `id`, read as `unknown_identity` says, the member's
// identity `identity`, slot k as `slot(k)` declares it.
fn slots_of(
    id: &str,
    unknown_identity: &str,
    identity: Value,
    slot: impl Fn(u32) -> Value,
) -> Value {
    json!({
        "id": id, "page_id": LIST_PAGE, "kind": "fixed_slots",
        "unknown_identity": unknown_identity,
        "features": [{"name": "member", "value": "identity", "identity": identity}],
        "slots": [slot(0), slot(1)]
    })
}

// A slot's rectangle and click box at card k's place.
fn slot_box(k: u32) -> (Value, Value) {
    let top = 10 + 12 * k;
    (
        json!({"x": 4, "y": top, "width": 16, "height": 8}),
        json!({"x": 6, "y": top + 1, "width": 4, "height": 4}),
    )
}

// The two slots, each its member's name read by `slot/name_<k>`.
fn text_slots(id: &str, unknown_identity: &str) -> Value {
    slots_of(id, unknown_identity, text_identity(), |k| {
        let (rect, click) = slot_box(k);
        json!({"rect": rect, "click": click, "targets": {"member": format!("slot/name_{k}")}})
    })
}

// The two slots, each its member told by its picture (an identity not read as text).
fn icon_slots() -> Value {
    let identity = json!({
        "entries": MEMBERS.map(|id| json!({"id": id})),
        "recognition": {"kind": "icon_templates", "minimum_score_milli": 900,
                        "minimum_margin_milli": 50}
    });
    slots_of("layout/icon_slots", "reject", identity, |k| {
        let (rect, click) = slot_box(k);
        let templates = MEMBERS
            .iter()
            .map(|id| json!({"id": id, "target_id": format!("icon/{id}/{k}")}))
            .collect::<Vec<_>>();
        json!({"rect": rect, "click": click, "targets": {},
               "identity_templates": {"member": templates}})
    })
}

// The layouts of a package whose select reads `layout`: the cards and the two slots, and the
// layout `layout` names where it is another.
fn layouts(layout: &str) -> Value {
    let mut declared = vec![card_layout(), text_slots("layout/slots", "reject")];
    match layout {
        "layout/open_slots" => declared.push(text_slots(layout, "readable_attributes")),
        "layout/icon_slots" => declared.push(icon_slots()),
        _ => {}
    }
    Value::Array(declared)
}

// The layout a select declares.
fn layout_of(select: &Value) -> &str {
    select["layout_id"].as_str().expect("a layout id")
}

// Whether `layouts` hold the picture slots, whose pictures the pack then declares.
fn reads_pictures(layouts: &Value) -> bool {
    layouts
        .as_array()
        .into_iter()
        .flatten()
        .any(|layout| layout["id"] == "layout/icon_slots")
}

// The policy over `layout`: a key is wanted when the variable's list ranks it (`keyed_fact` rank
// at least 1), the first ranked first; with `keyed` false, a document that reads no fact and keeps
// every candidate.
fn policy(layout: &str, keyed: bool) -> Value {
    let rank = json!({"source": "keyed_fact", "fact_key": WANTED_KEY, "key_field": "member",
                      "value_column": "rank", "absent": {"type": "integer", "value": 0}});
    let mut document = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "cards-wanted",
        "applies_to": {
            "candidate_layout_id": layout,
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "member",
                    "value_type": {"type": "enum_string", "allowed": MEMBERS}}],
        "facts": [],
        "gates": [],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    if keyed {
        document["facts"] = json!([{"fact_key": WANTED_KEY, "max_age_ms": MAX_FACT_TTL_MS,
                                    "minimum_confidence_milli": 1000,
                                    "value_type": {"type": "record_list", "key_column": "key",
                                                   "columns": {"rank": {"type": "integer"}}}}]);
        document["gates"] = json!([{"gate_id": "wanted.member",
                                    "predicate": {"kind": "integer_at_least", "value": rank,
                                                  "threshold": 1},
                                    "on_unknown": {"kind": "abort_evaluation"}}]);
        document["scoring"] = json!([{"term_id": "rank.member", "value": rank,
                                      "transform": {"kind": "identity"}, "weight_milli": -1000,
                                      "on_unknown": {"kind": "abort_evaluation"}}]);
    }
    document
}

// The policy file a layout's select names, and its document.
fn policy_file(layout: &str) -> (String, Value) {
    match layout {
        "layout/cards" => ("policies/cards.json".to_owned(), policy(layout, true)),
        "layout/slots" => ("policies/slots.json".to_owned(), policy(layout, true)),
        "layout/open_slots" => ("policies/open_slots.json".to_owned(), policy(layout, false)),
        "layout/icon_slots" => ("policies/icon_slots.json".to_owned(), policy(layout, true)),
        other => panic!("no policy for {other}"),
    }
}

// The scan of the list: a vertical drag forward of 12 to 48 px, no rewind, the tracking area the
// frame below its first row (the LIST-A gate's).
fn scan() -> Value {
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag",
                    "from": {"x": 20, "y": 40, "width": 20, "height": 10},
                    "to": {"x": 20, "y": 14, "width": 20, "height": 10},
                    "duration_ms": 300, "min_content_step_px": 12, "max_content_step_px": 48},
        "reposition": {"kind": "drag",
                       "from": {"x": 20, "y": 50, "width": 20, "height": 10},
                       "to": {"x": 20, "y": 8, "width": 20, "height": 10},
                       "duration_ms": 300, "max_content_step_px": 56},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
                  "edge_margin_px": 2,
                  "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 1,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 20, "columns": 1,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    })
}

// The same list's scan by page flips, seeking the page of the key `wanted` ranks first (the SEEK
// gate's): the first page shows `member_a` and `member_b`, the second `member_c`.
fn seek_scan() -> Value {
    let tap = |x: i32| json!({"x": x, "y": 50, "width": 10, "height": 6});
    let mut seeking = scan();
    seeking["advance"] = json!({"kind": "rect", "rect": tap(44), "back_rect": tap(4),
                                "page_order": {"checks": ["check/page_0", "check/page_1"],
                                               "page_step_px": 56,
                                               "seek": {"variable": WANTED,
                                                        "members": [["member_a", "member_b"],
                                                                    ["member_c"]]}}});
    seeking["reposition"] = json!({"kind": "rect", "rect": tap(44), "back_rect": tap(4),
                                   "max_content_step_px": 56});
    seeking
}

// The `select` of `pick` over `layout`: over the scan `scan` where one is given, with the
// `on_empty` key `card_absent` where `on_empty`, and `others` where it is given.
fn select(layout: &str, scan: Option<Value>, on_empty: bool, others: Option<Value>) -> Value {
    let mut declared = json!({"layout_id": layout, "policy": {"path": policy_file(layout).0}});
    if let Some(scan) = scan {
        declared["scan"] = scan;
    }
    if on_empty {
        declared["on_empty"] = json!({"outcome_key": ABSENT});
    }
    if let Some(others) = others {
        declared["others"] = others;
    }
    declared
}

// The select step `pick`, from the list to the detail page, guarded by the list's mark.
fn pick(select: Value) -> Value {
    json!({
        "id": "pick", "from": "list", "to": "detail",
        "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
        "guard": {"page_id": "list", "target_id": "guard/list",
                  "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                  "color_probe": "guard/list"},
        "select": select
    })
}

// A trusted tap `id` from `from` to `to`.
fn tap(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 1, "y": 1},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": 1000}})
}

// The task of the one step `pick` with `select`, from the list (its entry) to the detail page, its
// end keyed `card_found` on the detail page and, where it declares `on_empty`, `card_absent` on the
// list.
fn pick_task(select: Value) -> Value {
    let mut mappings = vec![
        json!({"outcome_key": FOUND, "effect": "no_designated_effect",
                                   "terminal_pages": ["detail"]}),
    ];
    if select.get("on_empty").is_some() {
        mappings.push(
            json!({"outcome_key": ABSENT, "effect": "no_designated_effect",
                             "terminal_pages": ["list"]}),
        );
    }
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "scheduling_outcome": {"mappings": mappings},
        "candidate_layouts": layouts(layout_of(&select)),
        "operations": [pick(select)]
    })
}

// A task whose `pick` with `select` opens each round of a loop (`pick` to `ok`): `open` from home
// into the list, `pick` into the detail page, `ok` back to the list and `close` to done.
fn loop_task(select: Value) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 4,
        "candidate_layouts": layouts(layout_of(&select)),
        "operations": [tap("open", "home", "list"), pick(select), tap("ok", "detail", "list"),
                       tap("close", "list", "done")],
        "loop": {"first": "pick", "last": "ok", "rounds": {"at_most": 2}, "round_ms": 1000}
    })
}

// The control of the step plan, its variable `wanted` ranking up to `max_count` of the keys,
// `wanted` by default, over `max_steps` steps.
fn control(wanted: &[&str], max_count: u32, max_steps: u32) -> Value {
    let options = MEMBERS
        .iter()
        .map(|id| json!({"value": id, "title": {"en": id}}))
        .collect::<Vec<_>>();
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.pass_over",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": 32_000,
        "timeout_ms": 300_000,
        "max_steps": max_steps,
        "variables": [{"name": WANTED, "type": "ordered", "title": {"en": "Wanted"},
                       "options": options, "min_count": 1, "max_count": max_count,
                       "default": wanted}]
    })
}

// The page set: home, list, detail and done, each told by pixel (0, 0).
fn pages() -> Value {
    let declared = ["home", "list", "detail", "done"].map(|name| {
        json!({"id": format!("neutral/{name}"), "required": [format!("page/{name}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": declared})
}

// The recognition pack: the pages' colours, the list's marks, its two page checks and the step's
// guard, the card anchor and name, each slot's name, the task's `layouts` and, beside the picture
// slots, each slot's pictures.
fn pack(layouts: &Value) -> Value {
    let pictures = reads_pictures(layouts);
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let ocr = |id: String, region: Value| {
        json!({"type": "ocr", "id": id, "region": region,
               "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
               "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.1,
               "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)})
    };
    let mut targets = vec![
        colour("page/home", 0, HOME),
        colour("page/list", 0, LIST),
        colour("page/detail", 0, DETAIL),
        colour("page/done", 0, DONE),
        colour("check/list_start", 1, GREEN),
        colour("check/list_end", 2, BLUE),
        colour("guard/list", 3, GREEN),
        colour("check/page_0", 4, YELLOW),
        colour("check/page_1", 5, YELLOW),
        json!({"type": "template", "id": "ui/card", "template_path": "assets/card.png",
               "region": "full_frame", "threshold": 0.95}),
        ocr(
            "card/name".to_owned(),
            json!({"x": 0, "y": 0, "width": 16, "height": 4}),
        ),
    ];
    for k in 0..2_u32 {
        targets.push(ocr(
            format!("slot/name_{k}"),
            json!({"x": 4, "y": 10 + 12 * k, "width": 16, "height": 4}),
        ));
        if pictures {
            let (rect, _) = slot_box(k);
            for id in MEMBERS {
                targets.push(json!({"type": "template", "id": format!("icon/{id}/{k}"),
                                    "template_path": format!("assets/{id}.png"),
                                    "region": rect.clone(), "threshold": 0.9}));
            }
        }
    }
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": targets,
        "candidate_layouts": layouts
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The step plan of `control` and `task`, with the policy of each layout a select of it names.
fn package(control: &Value, task: &Value) -> Vec<u8> {
    let mut entries = vec![
        ("control.json".to_owned(), bytes(control)),
        (
            "resources/manifest.json".to_owned(),
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            bytes(task),
        ),
        ("resources/assets/card.png".to_owned(), marker_png()),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            bytes(&pack(&task["candidate_layouts"])),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            bytes(&pages()),
        ),
    ];
    if reads_pictures(&task["candidate_layouts"]) {
        for (seed, id) in (1_u32..).zip(MEMBERS) {
            entries.push((
                format!("resources/assets/{id}.png"),
                texture_png(8, 6, seed),
            ));
        }
    }
    for operation in task["operations"].as_array().into_iter().flatten() {
        if let Some(layout) = operation
            .pointer("/select/layout_id")
            .and_then(Value::as_str)
        {
            let (path, document) = policy_file(layout);
            entries.push((
                format!("resources/operations/task/{path}"),
                bytes(&document),
            ));
        }
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// The package as contained task admission prepares it, or its refusal.
fn load(control: &Value, task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package(control, task),
        Arc::new(CardNames),
    )
}

fn admitted(case: &str, control: &Value, task: &Value) -> PreparedContainedTask {
    load(control, task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The package of `pick` over the two fixed slots (`scanned` false) or the scanned list, its
// `on_empty` key `card_absent`, `wanted` the variable's default, with `others: pass_over` where
// `passing_over`.
fn step_plan(scanned: bool, wanted: &[&str], passing_over: bool) -> PreparedContainedTask {
    let declared = if scanned {
        select(
            "layout/cards",
            Some(scan()),
            true,
            passing_over.then(|| json!("pass_over")),
        )
    } else {
        select(
            "layout/slots",
            None,
            true,
            passing_over.then(|| json!("pass_over")),
        )
    };
    admitted(
        &format!("scanned {scanned}, wanted {wanted:?}, passing over {passing_over}"),
        &control(wanted, 2, 1),
        &pick_task(declared),
    )
}

// The instance's fact snapshot: no facts.
fn snapshot() -> InstanceFactSnapshot {
    InstanceFactSnapshot {
        snapshot_id: "snapshot:pass-over".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: INSTANCE.to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        },
        records: Vec::new(),
    }
}

// The scripted device behind a runtime that answers the run's fact snapshot as the host does
// (the package's defaults overlaid on no facts, at `NOW`), commits every frame it gives with a
// reference of its own, and keeps the rows of what a select passed over (the SEEK gate's device).
struct RunDevice {
    script: ScriptedRuntime,
    records: Vec<FactRecord>,
    ids: IdentifierIssuer,
    captured: Vec<InputFrameReference>,
    rows: Vec<Outcome>,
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

    fn committed_input_frame(
        &mut self,
        reference: InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        Ok(self
            .captured
            .contains(&reference)
            .then(|| InputFrameContext::for_test(reference)))
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        Ok(SelectionState::Snapshot {
            snapshot: InstanceFactSnapshot {
                context: InstanceFactContext {
                    instance_id: INSTANCE.to_owned(),
                    server_id: request.server,
                    game_id: request.game,
                },
                records: self.records.clone(),
                ..snapshot()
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

    fn record_select_passed_over(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.rows.push(outcome);
        Ok(())
    }
}

// A run of `task` on a device that shows `screens[n]` after `n` inputs, the last repeating.
fn run(task: &PreparedContainedTask, screens: &[Screen]) -> (RunResult, RunDevice) {
    let mut records = snapshot();
    task.default_run_values().overlay(&mut records, NOW);
    let mut device = RunDevice {
        script: ScriptedRuntime::new(
            screens
                .iter()
                .map(|screen| vec![scripted(screen)])
                .collect(),
        ),
        records: records.records,
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
        rows: Vec::new(),
    };
    let result = task.run(&mut device);
    (result, device)
}

// The run's one decision record.
fn record(case: &str, device: &RunDevice) -> TaskSelectionRecord {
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
        other => panic!("{case}: one decision record, got {}", other.len()),
    }
}

// The run's one row of what its select passed over.
fn row<'d>(case: &str, device: &'d RunDevice) -> &'d Outcome {
    match device.rows.as_slice() {
        [row] => {
            assert_eq!(row.code().as_str(), PASSED_OVER, "{case}");
            row
        }
        other => panic!("{case}: one passed-over row, got {}", other.len()),
    }
}

// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the run's decision
// records, `count` of them, all deciding alike (a single-frame end is recorded on the step's frame
// and again on the frame that confirmed it; a scan's end once); the last of them.
fn records_alike(case: &str, device: &RunDevice, count: usize) -> TaskSelectionRecord {
    let records = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::SelectionEvaluated { selection, .. } => Some(selection.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(records.len(), count, "{case}: decision records");
    let last = records.last().unwrap_or_else(|| panic!("{case}: a record"));
    for record in &records {
        assert_eq!(
            (
                &record.selection_result,
                &record.outcome_key,
                &record.selected,
                &record.unknown_check,
                &record.confirmation
            ),
            (
                &last.selection_result,
                &last.outcome_key,
                &last.selected,
                &last.unknown_check,
                &last.confirmation
            ),
            "{case}: the records decide alike"
        );
    }
    (*last).clone()
}

// A value of `outcome`, `null` when it has none.
fn value(outcome: &Outcome, key: &str) -> Value {
    outcome.value(key).cloned().unwrap_or(Value::Null)
}

// The run failed with a task error.
fn failed(case: &str, result: RunResult) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("{case}: expected a task failure, got {other:?}"),
    }
}

// The run's normal end on `page`, after its one step, with the scheduling outcome `key`.
fn completed(page: &str, key: Option<&str>) -> ContainedTaskOutcome {
    ContainedTaskOutcome {
        outcome: TaskOutcome::Success,
        final_page: Some(page.to_owned()),
        executed_steps: 1,
        selected_scheduling_outcome: key.map(str::to_owned),
        designated_effect_caps: Vec::new(),
    }
}

// The run's taps, each as its point.
fn taps(device: &RunDevice) -> Vec<(i32, i32)> {
    device
        .script
        .inputs()
        .iter()
        .filter_map(|input| match input {
            InputAction::Tap { x, y } => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

// Whether the tap at `point` lies in `[x, y, width, height]`.
fn inside((x, y): (i32, i32), [left, top, width, height]: [i32; 4]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

// The record's unknown check: its unknown instances, blocking and bound.
fn check(
    case: &str,
    record: &TaskSelectionRecord,
) -> (u32, TaskSelectionBlocking, TaskSelectionUpperBound) {
    let check = record
        .unknown_check
        .unwrap_or_else(|| panic!("{case}: the record's unknown_check"));
    (check.unknown_instances, check.blocking, check.upper_bound)
}

// The run failed `selection_result_blocked`, its decision `kind`, blocked as `blocking`, with
// `count` unknown instances, and tapped nothing.
fn assert_blocked(
    case: &str,
    (result, device): (RunResult, &RunDevice),
    kind: &str,
    blocking: &str,
    count: u32,
) {
    let error = failed(case, result);
    assert_eq!(error.code().as_str(), RESULT_BLOCKED, "{case}: {error}");
    assert_eq!(
        value(&error.outcome(), "selection_kind"),
        json!(kind),
        "{case}"
    );
    assert_eq!(
        value(&error.outcome(), "selection_blocking"),
        json!(blocking),
        "{case}"
    );
    assert_eq!(value(&error.outcome(), "count"), json!(count), "{case}");
    assert!(taps(device).is_empty(), "{case}: nothing tapped");
}

// Test 1 (fixed slots): both slots read a key and the wanted key is on neither. With `others` the
// run ends on the `on_empty` key on the list, as without it; the row passes over nothing.
// Re-pinned by EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the
// end is confirmed on the next frame, whose decision is recorded too, so there are two alike
// records; with `others`, one row, after the step's frame's record (fix round 1: the record of the
// frame that confirmed the end writes none).
#[test]
fn k1s_fixed_slots_every_name_known_and_the_wanted_key_absent_ends_on_the_on_empty_key() {
    let screens = [two_cards((BRAVO, SURE), (CHARLIE, SURE)), page(DETAIL)];
    for passing_over in [true, false] {
        let case = format!("passing over {passing_over}");
        let task = step_plan(false, &["member_a"], passing_over);
        let (result, device) = run(&task, &screens);
        let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
        assert_eq!(outcome, completed(LIST_PAGE, Some(ABSENT)), "{case}");
        let record = records_alike(&case, &device, 2);
        assert_eq!(
            record.selection_result,
            TaskSelectionOutcome::Empty,
            "{case}"
        );
        assert_eq!(
            check(&case, &record),
            (
                0,
                TaskSelectionBlocking::None,
                TaskSelectionUpperBound::NoneUnknown
            ),
            "{case}"
        );
        if passing_over {
            let row = row(&case, &device);
            assert_eq!(value(row, "pack_operation_id"), json!("pick"));
            assert_eq!(value(row, "count"), json!(0));
            assert_eq!(value(row, "passed_over_slots"), Value::Null);
        } else {
            assert!(device.rows.is_empty(), "{case}: no row without the member");
        }
    }
}

// Test 2 (fixed slots): slot 0 reads `zulu`, a name out of the dictionary, slot 1 `bravo`, and the
// wanted key is `member_a`. The empty decision does not stand: `selection_result_blocked`,
// `unknown_instances`, count 1, nothing tapped, never the `on_empty` key; the row names slot 0 as
// the cell that blocked it. Without `others` the run fails the same way and writes no row.
#[test]
fn k1s_fixed_slots_a_name_out_of_the_dictionary_still_blocks_the_empty_end_and_is_named() {
    let screens = [two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)];
    for passing_over in [true, false] {
        let case = format!("passing over {passing_over}");
        let task = step_plan(false, &["member_a"], passing_over);
        let (result, device) = run(&task, &screens);
        assert_blocked(&case, (result, &device), "empty", "unknown_instances", 1);
        let record = record(&case, &device);
        assert_eq!(
            record.selection_result,
            TaskSelectionOutcome::Empty,
            "{case}"
        );
        let (unknown_instances, blocking, _) = check(&case, &record);
        assert_eq!(
            (unknown_instances, blocking),
            (1, TaskSelectionBlocking::UnknownInstances),
            "{case}"
        );
        if passing_over {
            let row = row(&case, &device);
            assert_eq!(value(row, "count"), json!(1));
            assert_eq!(
                value(row, "passed_over_slots"),
                json!([{"slot_index": 0, "selection_blocking": "unknown_instances"}])
            );
        } else {
            assert!(device.rows.is_empty(), "{case}: no row without the member");
        }
    }
}

// Test 3 (fixed slots): one key wanted (`member_b`), slot 0 before it reads `zulu`. The step selects
// slot 1 and taps its click box; the run ends on the detail page. The passed-over slot is bounded
// over every key but `member_b`, none of which is wanted: the record's bound is `none_eligible`
// and the row names slot 0 without blocking. Without `others` the slot is bounded over every key,
// `member_b` included, at the chosen score (-1), a tie that does not block either.
#[test]
fn k1s_fixed_slots_one_wanted_key_is_selected_beside_a_name_out_of_the_dictionary() {
    let screens = [two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)];
    for (passing_over, bound) in [
        (true, TaskSelectionUpperBound::NoneEligible),
        (false, TaskSelectionUpperBound::Max { milli: -1 }),
    ] {
        let case = format!("passing over {passing_over}");
        let task = step_plan(false, &["member_b"], passing_over);
        let (result, device) = run(&task, &screens);
        let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
        assert_eq!(outcome, completed(DETAIL_PAGE, None), "{case}");
        let tapped = taps(&device);
        assert!(
            matches!(tapped.as_slice(), [point] if inside(*point, SECOND_CLICK)),
            "{case}: {tapped:?}"
        );
        let record = record(&case, &device);
        assert_eq!(record.selected, ["layout/slots#01"], "{case}");
        assert_eq!(
            check(&case, &record),
            (1, TaskSelectionBlocking::None, bound),
            "{case}"
        );
        if passing_over {
            let row = row(&case, &device);
            assert_eq!(value(row, "count"), json!(1));
            assert_eq!(value(row, "passed_over_slots"), json!([{"slot_index": 0}]));
        } else {
            assert!(device.rows.is_empty(), "{case}: no row without the member");
        }
    }
}

// Test 4 (fixed slots): two keys wanted in order (`member_a`, then `member_b`); slot 0 reads `zulu`
// and slot 1 `bravo`, the second key. The passed-over slot might be `member_a`, ranked above the
// chosen one (-1 above -2): the decision does not stand, `outranked_possible`, count 1, nothing
// tapped; the record's bound is -1 and the row names slot 0 as the cell that blocked it.
#[test]
fn k1s_fixed_slots_the_second_of_two_wanted_keys_is_blocked_by_a_name_out_of_the_dictionary() {
    let task = step_plan(false, &["member_a", "member_b"], true);
    let case = "two keys";
    let (result, device) = run(
        &task,
        &[two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)],
    );
    assert_blocked(case, (result, &device), "selected", "outranked_possible", 1);
    let record = record(case, &device);
    assert_eq!(record.selected, ["layout/slots#01"]);
    assert_eq!(
        check(case, &record),
        (
            1,
            TaskSelectionBlocking::OutrankedPossible,
            TaskSelectionUpperBound::Max { milli: -1 }
        )
    );
    let row = row(case, &device);
    assert_eq!(value(row, "count"), json!(1));
    assert_eq!(
        value(row, "passed_over_slots"),
        json!([{"slot_index": 0, "selection_blocking": "outranked_possible"}])
    );
}

// Test 5 (fixed slots): a slot read near a key's name without matching it (`alpzz`, 2 from
// `alpha`), and a slot read below its floor (`zulu` at 50), are not passed over: each is an unknown
// instance as before, the empty decision is blocked (`unknown_instances`, count 1) and the row
// passes over nothing.
#[test]
fn k1s_fixed_slots_a_name_near_a_key_or_below_its_floor_is_unknown_as_before() {
    let task = step_plan(false, &["member_a"], true);
    for (case, first) in [
        ("near", (NEAR_ALPHA, SURE)),
        ("below the floor", (ZULU, UNSURE)),
    ] {
        let (result, device) = run(&task, &[two_cards(first, (BRAVO, SURE)), page(DETAIL)]);
        assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
        let row = row(case, &device);
        assert_eq!(value(row, "count"), json!(0), "{case}");
        assert_eq!(value(row, "passed_over_slots"), Value::Null, "{case}");
    }
}

// The scan's position `position_index` the record lists as unknown, with the viewport that first
// read it.
fn unknown_position(case: &str, record: &TaskSelectionRecord, position_index: u32) -> u32 {
    let TaskSelectionProjection::V2(projection) = &record.projection else {
        panic!("{case}: a select over a scan records the v2 projection");
    };
    projection
        .unknown()
        .iter()
        .find(|unknown| unknown.position_index == position_index)
        .unwrap_or_else(|| panic!("{case}: position {position_index} is unknown"))
        .first_read_viewport
}

// Test 6 (a scanned list, on one screen): every card known and the wanted key absent ends on the
// `on_empty` key; a card out of the dictionary blocks the empty end (`unknown_instances`) and the
// row names it by viewport 0 and position 0, as the record's `unknown[]` does; one key wanted beside
// it is selected and tapped, the row naming it without blocking; two keys wanted, the second
// chosen, are blocked (`outranked_possible`) and the row names it as the cell that blocked it.
#[test]
fn k1s_a_scanned_list_ends_empty_blocks_or_selects_as_a_fixed_one_does() {
    let known = two_cards((BRAVO, SURE), (CHARLIE, SURE));
    let other = two_cards((ZULU, SURE), (BRAVO, SURE));

    let case = "every card known";
    let (result, device) = run(
        &step_plan(true, &["member_a"], true),
        &[known, page(DETAIL)],
    );
    let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
    assert_eq!(outcome, completed(LIST_PAGE, Some(ABSENT)));
    assert_eq!(value(row(case, &device), "count"), json!(0));

    let case = "a card out of the dictionary, the wanted key absent";
    let (result, device) = run(
        &step_plan(true, &["member_a"], true),
        &[other.clone(), page(DETAIL)],
    );
    assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
    assert_eq!(unknown_position(case, &record(case, &device), 0), 0);
    let passed = row(case, &device);
    assert_eq!(value(passed, "count"), json!(1));
    assert_eq!(value(passed, "passed_over_slots"), Value::Null);
    assert_eq!(
        value(passed, "passed_over_positions"),
        json!([{"viewport_index": 0, "position_index": 0,
                "selection_blocking": "unknown_instances"}])
    );

    let case = "one key wanted";
    let (result, device) = run(
        &step_plan(true, &["member_b"], true),
        &[other.clone(), page(DETAIL)],
    );
    let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
    assert_eq!(outcome, completed(DETAIL_PAGE, None));
    let tapped = taps(&device);
    assert!(
        matches!(tapped.as_slice(), [point] if inside(*point, SECOND_CLICK)),
        "{case}: {tapped:?}"
    );
    assert_eq!(
        check(case, &record(case, &device)),
        (
            1,
            TaskSelectionBlocking::None,
            TaskSelectionUpperBound::NoneEligible
        )
    );
    assert_eq!(
        value(row(case, &device), "passed_over_positions"),
        json!([{"viewport_index": 0, "position_index": 0}])
    );

    let case = "two keys wanted, the second chosen";
    let (result, device) = run(
        &step_plan(true, &["member_a", "member_b"], true),
        &[other, page(DETAIL)],
    );
    assert_blocked(case, (result, &device), "selected", "outranked_possible", 1);
    assert_eq!(
        value(row(case, &device), "passed_over_positions"),
        json!([{"viewport_index": 0, "position_index": 0,
                "selection_blocking": "outranked_possible"}])
    );
}

// Test 7 (a scanned list): a card read near a key's name, or below its floor, is unknown as before
// (`unknown_instances`, nothing passed over). Over two viewports (offsets 0 and 24, the end mark on
// the second), card 2 reads `zulu` on the first and `alpzz` on the second: it was not marked out of
// the dictionary on every viewport, so it is not passed over (the row's count 0) and stays
// unknown; read `zulu` on both it is passed over, named by the viewport that first read it, 0, and
// its position, 2. Either way the empty decision is blocked.
#[test]
fn k1s_a_scanned_card_is_passed_over_only_when_every_viewport_marks_it() {
    let task = step_plan(true, &["member_a"], true);
    for (case, first) in [
        ("near", (NEAR_ALPHA, SURE)),
        ("below the floor", (ZULU, UNSURE)),
    ] {
        let (result, device) = run(&task, &[two_cards(first, (BRAVO, SURE)), page(DETAIL)]);
        assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
        assert_eq!(value(row(case, &device), "count"), json!(0), "{case}");
    }

    // The six cards, card 2 reading `third`.
    let cards = |third: usize| {
        [
            card(0, BRAVO, SURE),
            card(1, CHARLIE, SURE),
            card(2, third, SURE),
            card(3, BRAVO, SURE),
            card(4, CHARLIE, SURE),
            card(5, BRAVO, SURE),
        ]
    };
    for (case, second, passed) in [
        ("far, then near", NEAR_ALPHA, json!(null)),
        (
            "far on both",
            ZULU,
            json!([{"viewport_index": 0, "position_index": 2,
                    "selection_blocking": "unknown_instances"}]),
        ),
    ] {
        let viewports = [
            list_at(0, false, &cards(ZULU)),
            list_at(24, true, &cards(second)),
            page(DETAIL),
        ];
        let (result, device) = run(&task, &viewports);
        assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
        assert_eq!(
            unknown_position(case, &record(case, &device), 2),
            0,
            "{case}"
        );
        let row = row(case, &device);
        let count = if passed.is_null() { 0 } else { 1 };
        assert_eq!(value(row, "count"), json!(count), "{case}");
        assert_eq!(value(row, "passed_over_positions"), passed, "{case}");
    }
}

// Test 8 (admission): `others: pass_over` is admitted over the fixed slots and over the scanned
// list, with `on_empty` and without it. It is refused, `contained_task_select_invalid` with its
// detail, beside a scan that seeks its page, on a select that opens a loop's round, over a layout
// that reads attributes of an unknown identity, over a picture identity, and on a single-frame
// select over a `repeated_anchor` layout. The declaration gate takes the word `pass_over` alone
// (`InvalidValue` for another word, `InvalidType` for a number, at `/operations/0/select/others`)
// and `null` as absent.
#[test]
fn k1s_admission_takes_others_where_its_rules_hold_and_refuses_each_rule() {
    let others = || Some(json!("pass_over"));
    let one_key = control(&["member_b"], 1, 1);
    for (case, declared) in [
        (
            "fixed slots, on_empty",
            select("layout/slots", None, true, others()),
        ),
        (
            "fixed slots, no on_empty",
            select("layout/slots", None, false, others()),
        ),
        (
            "a scan, on_empty",
            select("layout/cards", Some(scan()), true, others()),
        ),
        (
            "a scan, no on_empty",
            select("layout/cards", Some(scan()), false, others()),
        ),
        (
            "null",
            select("layout/slots", None, true, Some(Value::Null)),
        ),
    ] {
        admitted(case, &one_key, &pick_task(declared));
    }

    let cases = [
        (
            "a scan that seeks its page",
            control(&["member_b"], 1, 1),
            pick_task(select("layout/cards", Some(seek_scan()), false, others())),
            "others seek=declared",
        ),
        (
            "the select that opens a loop's round",
            control(&["member_b"], 1, 4),
            loop_task(select("layout/slots", None, false, others())),
            "others loop=declared",
        ),
        (
            "a layout that reads attributes of an unknown identity",
            control(&["member_b"], 1, 1),
            pick_task(select("layout/open_slots", None, true, others())),
            "others layout=not_reject",
        ),
        (
            "a picture identity",
            control(&["member_b"], 1, 1),
            pick_task(select("layout/icon_slots", None, true, others())),
            "others identity=not_text",
        ),
        (
            "a single frame over a repeated_anchor layout",
            control(&["member_b"], 1, 1),
            pick_task(select("layout/cards", None, false, others())),
            "others layout=not_fixed_slots",
        ),
    ];
    for (case, declared_control, task, detail) in cases {
        let error = match load(&declared_control, &task) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        assert_eq!(error.code().as_str(), SELECT_INVALID, "{case}: {error}");
        let expected = format!("operation=pick {detail}");
        assert_eq!(error.detail(), Some(expected.as_str()), "{case}");
    }

    for (word, reason) in [
        (json!("keep"), ResourceDeclarationReason::InvalidValue),
        (json!(7), ResourceDeclarationReason::InvalidType),
    ] {
        let error = match load(
            &one_key,
            &pick_task(select("layout/slots", None, true, Some(word.clone()))),
        ) {
            Ok(_) => panic!("{word}: admitted"),
            Err(error) => error,
        };
        assert_eq!(
            error.code().as_str(),
            SharedCode::ResourceDeclarationInvalid.as_str(),
            "{word}: {error}"
        );
        let issue = error
            .declaration_issue()
            .unwrap_or_else(|| panic!("{word}: the declaration issue"));
        assert_eq!(issue.field_path, "/operations/0/select/others", "{word}");
        assert_eq!(issue.reason, reason, "{word}");
    }
}

// Workflow #482 K1-S2 (0.12.112; `package` revision 39; contracts/selection-graph.md, "A second key
// for a passed-over end"; the coordinator's rulings of 12-01): a step that passes over may give its
// `on_empty` a second key, `passed_over_key`, mapped by a mapping that declares `uncertain`. An
// empty decision whose every unknown instance the step passed over ends there, on the list, with
// no input, its record the one a blocked decision writes; one unknown instance that was not passed
// over keeps the decision blocked; an empty decision with nothing unknown still ends on the
// `on_empty` key, and a step that selects is not changed. The packages are K1-S1's above, the
// second key `card_unsure` mapped, uncertain, to the list.

const UNSURE_KEY: &str = "card_unsure";
const OUTCOME_INVALID: &str = ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.as_str();
const LINEAR_INVALID: &str = ExecutionKernelCode::ContainedTaskLinearInvalid.as_str();
const SECOND_KEY_POINTER: &str = "/operations/0/select/on_empty/passed_over_key";

// The `select` of `pick` over the two fixed slots (`scanned` false) or the scanned list, its
// `on_empty` key `card_absent` and, where given, its second key, with `others: pass_over` where
// `passing_over`.
fn second_key_select(scanned: bool, passing_over: bool, second: Option<&str>) -> Value {
    let others = passing_over.then(|| json!("pass_over"));
    let mut declared = if scanned {
        select("layout/cards", Some(scan()), true, others)
    } else {
        select("layout/slots", None, true, others)
    };
    if let Some(key) = second {
        declared["on_empty"]["passed_over_key"] = json!(key);
    }
    declared
}

// An `uncertain` mapping of `key` under no designated effect listing `pages`.
fn unsure_mapping(key: &str, pages: &[&str]) -> Value {
    json!({"outcome_key": key, "effect": "no_designated_effect", "terminal_pages": pages,
           "uncertain": true})
}

// `task` with `mappings` added to its own.
fn with_mappings(mut task: Value, mappings: &[Value]) -> Value {
    task["scheduling_outcome"]["mappings"]
        .as_array_mut()
        .expect("the task's mappings")
        .extend(mappings.iter().cloned());
    task
}

// The task of `pick` passing over with the second key `card_unsure`, mapped to the list.
fn second_key_task(scanned: bool) -> Value {
    with_mappings(
        pick_task(second_key_select(scanned, true, Some(UNSURE_KEY))),
        &[unsure_mapping(UNSURE_KEY, &["list"])],
    )
}

// The package of `pick` with the second key, `wanted` the variable's default.
fn second_key_plan(scanned: bool, wanted: &[&str]) -> PreparedContainedTask {
    admitted(
        &format!("scanned {scanned}, wanted {wanted:?}, second key"),
        &control(wanted, 2, 1),
        &second_key_task(scanned),
    )
}

// The run ended on the list with `key`, tapping nothing, its `records` records each an `empty`
// decision with `unknown_instances` unknown instances and `blocking`. Re-pinned by EMPTY-CONFIRM
// (`contracts/selection-graph.md`, "Confirming a one-frame end"): two records over the fixed slots,
// the step's frame's and the confirmation frame's, and one over a scan, which confirms no end.
fn assert_ended_on_the_list(
    case: &str,
    (result, device): (RunResult, &RunDevice),
    (key, records): (&str, usize),
    (unknown_instances, blocking): (u32, TaskSelectionBlocking),
) {
    let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
    assert_eq!(outcome, completed(LIST_PAGE, Some(key)), "{case}");
    assert!(taps(device).is_empty(), "{case}: nothing tapped");
    let record = records_alike(case, device, records);
    assert_eq!(
        record.selection_result,
        TaskSelectionOutcome::Empty,
        "{case}"
    );
    let (unknown, blocked, _) = check(case, &record);
    assert_eq!((unknown, blocked), (unknown_instances, blocking), "{case}");
}

// K1-S2 test 1 (fixed slots): every name known and the wanted key absent ends on `card_absent`, the
// row passing over nothing; slot 0 out of the dictionary beside `bravo` ends on `card_unsure`, with
// no input, its record the blocked one (`empty`, `unknown_instances`, 1) and the row naming slot 0;
// slot 0 out of the dictionary beside slot 1 read near `alpha` is blocked as before
// (`selection_result_blocked`, `unknown_instances`, count 2), the row naming slot 0 alone; a slot
// read near a key or below its floor beside `bravo` is blocked, nothing passed over; one wanted key
// beside a name out of the dictionary is selected and tapped as without the second key. Re-pinned
// by EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): each of the two
// ends is confirmed on the next frame and recorded there too, so it has two alike records, and one
// row, after the step's frame's record (fix round 1: the confirming record writes none).
#[test]
fn k1s2_fixed_slots_an_empty_end_beside_passed_over_names_only_takes_the_second_key() {
    let task = second_key_plan(false, &["member_a"]);

    let case = "every name known";
    let (result, device) = run(
        &task,
        &[two_cards((BRAVO, SURE), (CHARLIE, SURE)), page(DETAIL)],
    );
    assert_ended_on_the_list(
        case,
        (result, &device),
        (ABSENT, 2),
        (0, TaskSelectionBlocking::None),
    );
    assert_eq!(value(row(case, &device), "count"), json!(0), "{case}");

    let case = "a name out of the dictionary";
    let (result, device) = run(
        &task,
        &[two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)],
    );
    assert_ended_on_the_list(
        case,
        (result, &device),
        (UNSURE_KEY, 2),
        (1, TaskSelectionBlocking::UnknownInstances),
    );
    let passed = row(case, &device);
    assert_eq!(value(passed, "count"), json!(1), "{case}");
    assert_eq!(
        value(passed, "passed_over_slots"),
        json!([{"slot_index": 0, "selection_blocking": "unknown_instances"}]),
        "{case}"
    );

    let case = "a name out of the dictionary and one not read";
    let (result, device) = run(
        &task,
        &[two_cards((ZULU, SURE), (NEAR_ALPHA, SURE)), page(DETAIL)],
    );
    assert_blocked(case, (result, &device), "empty", "unknown_instances", 2);
    let passed = row(case, &device);
    assert_eq!(value(passed, "count"), json!(1), "{case}");
    assert_eq!(
        value(passed, "passed_over_slots"),
        json!([{"slot_index": 0, "selection_blocking": "unknown_instances"}]),
        "{case}"
    );

    for (case, first) in [
        ("near", (NEAR_ALPHA, SURE)),
        ("below the floor", (ZULU, UNSURE)),
    ] {
        let (result, device) = run(&task, &[two_cards(first, (BRAVO, SURE)), page(DETAIL)]);
        assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
        assert_eq!(value(row(case, &device), "count"), json!(0), "{case}");
    }

    let case = "one wanted key beside a name out of the dictionary";
    let (result, device) = run(
        &second_key_plan(false, &["member_b"]),
        &[two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)],
    );
    let outcome = result.unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));
    assert_eq!(outcome, completed(DETAIL_PAGE, None), "{case}");
    let tapped = taps(&device);
    assert!(
        matches!(tapped.as_slice(), [point] if inside(*point, SECOND_CLICK)),
        "{case}: {tapped:?}"
    );
}

// K1-S2 test 2 (a scanned list): on one screen, every card known ends on `card_absent`, and a card
// out of the dictionary beside `bravo` ends on `card_unsure` with no input, the row naming
// viewport 0 and position 0; a card read near a key or below its floor is blocked as before. Over
// two viewports (offsets 0 and 24), card 2 read `zulu` on the first and `alpzz` on the second was
// not passed over, so the empty decision is blocked; read `zulu` on both it was, and the run ends
// on `card_unsure`, the row naming viewport 0 and position 2.
#[test]
fn k1s2_a_scanned_list_ends_on_the_second_key_only_when_every_unknown_card_was_passed_over() {
    let task = second_key_plan(true, &["member_a"]);

    let case = "every card known";
    let (result, device) = run(
        &task,
        &[two_cards((BRAVO, SURE), (CHARLIE, SURE)), page(DETAIL)],
    );
    assert_ended_on_the_list(
        case,
        (result, &device),
        (ABSENT, 1),
        (0, TaskSelectionBlocking::None),
    );

    let case = "a card out of the dictionary";
    let (result, device) = run(
        &task,
        &[two_cards((ZULU, SURE), (BRAVO, SURE)), page(DETAIL)],
    );
    assert_ended_on_the_list(
        case,
        (result, &device),
        (UNSURE_KEY, 1),
        (1, TaskSelectionBlocking::UnknownInstances),
    );
    assert_eq!(
        value(row(case, &device), "passed_over_positions"),
        json!([{"viewport_index": 0, "position_index": 0,
                "selection_blocking": "unknown_instances"}]),
        "{case}"
    );

    for (case, first) in [
        ("near", (NEAR_ALPHA, SURE)),
        ("below the floor", (ZULU, UNSURE)),
    ] {
        let (result, device) = run(&task, &[two_cards(first, (BRAVO, SURE)), page(DETAIL)]);
        assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
    }

    // The six cards, card 2 reading `third`, over two viewports, card 2 reading `zulu` on the
    // first and `second` on the second.
    let cards = |third: usize| {
        [
            card(0, BRAVO, SURE),
            card(1, CHARLIE, SURE),
            card(2, third, SURE),
            card(3, BRAVO, SURE),
            card(4, CHARLIE, SURE),
            card(5, BRAVO, SURE),
        ]
    };
    let viewports = |second: usize| {
        [
            list_at(0, false, &cards(ZULU)),
            list_at(24, true, &cards(second)),
            page(DETAIL),
        ]
    };
    let case = "far, then near";
    let (result, device) = run(&task, &viewports(NEAR_ALPHA));
    assert_blocked(case, (result, &device), "empty", "unknown_instances", 1);
    assert_eq!(value(row(case, &device), "count"), json!(0), "{case}");

    let case = "far on both";
    let (result, device) = run(&task, &viewports(ZULU));
    assert_ended_on_the_list(
        case,
        (result, &device),
        (UNSURE_KEY, 1),
        (1, TaskSelectionBlocking::UnknownInstances),
    );
    assert_eq!(
        value(row(case, &device), "passed_over_positions"),
        json!([{"viewport_index": 0, "position_index": 2,
                "selection_blocking": "unknown_instances"}]),
        "{case}"
    );
}

// The refusal of `task` with the control of K1-S1's step plans.
fn refusal(case: &str, task: &Value) -> ContainedTaskError {
    match load(&control(&["member_a"], 2, 1), task) {
        Ok(_) => panic!("{case}: admitted"),
        Err(error) => error,
    }
}

// The refusal is the declaration gate's, `reason` at `pointer`.
fn assert_gate_refused(
    case: &str,
    error: &ContainedTaskError,
    pointer: &str,
    reason: ResourceDeclarationReason,
) {
    assert_eq!(
        error.code().as_str(),
        SharedCode::ResourceDeclarationInvalid.as_str(),
        "{case}: {error}"
    );
    let issue = error
        .declaration_issue()
        .unwrap_or_else(|| panic!("{case}: the declaration issue"));
    assert_eq!(issue.field_path, pointer, "{case}");
    assert_eq!(issue.reason, reason, "{case}");
}

// The field the declaration's own check refuses the task's `scheduling_outcome` at.
fn refused_member(task: &Value) -> &'static str {
    let declaration: actingcommand_contract::SchedulingOutcomeDeclaration =
        serde_json::from_value(task["scheduling_outcome"].clone()).expect("the declaration reads");
    declaration
        .validate()
        .expect_err("the declaration is refused")
        .field()
}

// K1-S2 test 3 (admission): the second key is admitted over the fixed slots and over the scanned
// list, and a step beside `others` without it keeps K1-S1's admission (revision 38's packages stay
// admitted). Each rule refuses: the second key without `others`, or the same as `outcome_key` (the
// declaration gate, `InvalidValue` at the key); `uncertain` beside `busy` or `remedy` (the
// declaration's field `uncertain`), and two uncertain mappings of the list under one condition
// (`mapping_overlap`), each `InvalidValue` at `/scheduling_outcome`; an uncertain mapping whose key
// is no step's second key, or that lists a page no such step runs from
// (`contained_task_outcome_declaration_invalid`, its detail naming the mapping); and a second key
// no uncertain mapping of the list maps, the state rule (`contained_task_linear_invalid`,
// `select_on_empty_terminal`).
#[test]
fn k1s2_admission_takes_the_second_key_where_its_rules_hold_and_refuses_each_rule() {
    for scanned in [false, true] {
        admitted(
            &format!("the second key, scanned {scanned}"),
            &control(&["member_a"], 2, 1),
            &second_key_task(scanned),
        );
        admitted(
            &format!("revision 38's step, scanned {scanned}"),
            &control(&["member_a"], 2, 1),
            &pick_task(second_key_select(scanned, true, None)),
        );
    }

    let without_others = with_mappings(
        pick_task(second_key_select(false, false, Some(UNSURE_KEY))),
        &[unsure_mapping(UNSURE_KEY, &["list"])],
    );
    let same_key = pick_task(second_key_select(false, true, Some(ABSENT)));
    for (case, task) in [
        ("without others", without_others),
        ("the same key", same_key),
    ] {
        assert_gate_refused(
            case,
            &refusal(case, &task),
            SECOND_KEY_POINTER,
            ResourceDeclarationReason::InvalidValue,
        );
    }

    let beside = |member: Value| {
        let mut mapping = unsure_mapping(UNSURE_KEY, &["list"]);
        for (name, held) in member.as_object().into_iter().flatten() {
            mapping[name] = held.clone();
        }
        with_mappings(
            pick_task(second_key_select(false, true, Some(UNSURE_KEY))),
            &[mapping],
        )
    };
    let overlapping = with_mappings(
        second_key_task(false),
        &[unsure_mapping("card_doubt", &["list"])],
    );
    for (case, task, member) in [
        ("beside busy", beside(json!({"busy": true})), "uncertain"),
        (
            "beside remedy",
            beside(json!({"remedy": {"need": "need_a", "capabilities": ["cap_x"]}})),
            "uncertain",
        ),
        (
            "two uncertain mappings of the list",
            overlapping,
            "mapping_overlap",
        ),
    ] {
        assert_eq!(refused_member(&task), member, "{case}");
        assert_gate_refused(
            case,
            &refusal(case, &task),
            "/scheduling_outcome",
            ResourceDeclarationReason::InvalidValue,
        );
    }

    let orphan = with_mappings(
        pick_task(second_key_select(false, true, None)),
        &[unsure_mapping(UNSURE_KEY, &["list"])],
    );
    let stray_page = with_mappings(
        pick_task(second_key_select(false, true, Some(UNSURE_KEY))),
        &[unsure_mapping(UNSURE_KEY, &["list", "detail"])],
    );
    for (case, task, detail) in [
        (
            "no step's second key",
            orphan,
            "uncertain_mapping outcome_key=card_unsure passed_over_key=absent",
        ),
        (
            "a page no such step runs from",
            stray_page,
            "uncertain_mapping outcome_key=card_unsure page=detail passed_over_step=absent",
        ),
    ] {
        let error = refusal(case, &task);
        assert_eq!(error.code().as_str(), OUTCOME_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }

    let case = "a second key no uncertain mapping maps";
    let error = refusal(
        case,
        &pick_task(second_key_select(false, true, Some(UNSURE_KEY))),
    );
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
    assert_eq!(
        error.detail(),
        Some("reason=select_on_empty_terminal operation=pick"),
        "{case}"
    );
}

// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"), the passed-over end
// `[the end first, then not]`: K1-S2's fixed slots with the second key, `member_a` wanted. On the
// frame the list shows first, slot 0 reads `zulu` beside `bravo`: the end on `card_unsure`, its
// record the blocked one and its row naming slot 0. On every later frame slot 0 reads `alpha`,
// `member_a`: that frame selects it, so no end is taken there; the frame is taken up as the step's
// frame, the card confirmed on one more frame as every selected card is (`matched`) and tapped inside
// its click box, and the run ends on the detail page. Two records (the step's frame's `empty`, the
// taken frame's `selected`) and two rows, one after each: slot 0 passed over, then nothing.
#[test]
fn empty_confirm_a_passed_over_end_that_does_not_hold_on_the_next_frame_selects_there() {
    // The name index of `alpha`, `member_a`'s alias, and the first card's click box.
    const ALPHA_NAME: usize = 0;
    const FIRST_CLICK: [i32; 4] = [6, 11, 4, 4];
    let task = second_key_plan(false, &["member_a"]);
    let mut records = snapshot();
    task.default_run_values().overlay(&mut records, NOW);
    let mut device = RunDevice {
        script: ScriptedRuntime::new(vec![
            vec![
                scripted(&two_cards((ZULU, SURE), (BRAVO, SURE))),
                scripted(&two_cards((ALPHA_NAME, SURE), (BRAVO, SURE))),
            ],
            vec![scripted(&page(DETAIL))],
        ]),
        records: records.records,
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
        rows: Vec::new(),
    };
    let case = "a name out of the dictionary, then the wanted name";

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("{case}: the run ends: {error:?}"));

    assert_eq!(outcome, completed(DETAIL_PAGE, None), "{case}");
    let tapped = taps(&device);
    assert!(
        matches!(tapped.as_slice(), [point] if inside(*point, FIRST_CLICK)),
        "{case}: {tapped:?}"
    );
    let decided = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::SelectionEvaluated { selection, .. } => Some(selection.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [ended, taken] = decided.as_slice() else {
        panic!("{case}: two decision records, got {}", decided.len());
    };
    assert_eq!(
        ended.selection_result,
        TaskSelectionOutcome::Empty,
        "{case}"
    );
    let (unknown_instances, blocking, _) = check(case, ended);
    assert_eq!(
        (unknown_instances, blocking),
        (1, TaskSelectionBlocking::UnknownInstances),
        "{case}"
    );
    assert_eq!(
        taken.selection_result,
        TaskSelectionOutcome::Selected { count: 1 },
        "{case}"
    );
    assert_eq!(taken.selected, ["layout/slots#00"], "{case}");
    assert!(
        matches!(
            taken.confirmation,
            actingcommand_contract::TaskSelectionConfirmation::Matched { .. }
        ),
        "{case}: {:?}",
        taken.confirmation
    );
    let [passed, nothing] = device.rows.as_slice() else {
        panic!("{case}: two passed-over rows, got {}", device.rows.len());
    };
    assert_eq!(
        value(passed, "passed_over_slots"),
        json!([{"slot_index": 0, "selection_blocking": "unknown_instances"}]),
        "{case}"
    );
    assert_eq!(value(nothing, "count"), json!(0), "{case}");
}

// EMPTY-CONFIRM fix round 1 (`contracts/selection-graph.md`, "Confirming a one-frame end"), the one
// redo spent: K1-S2's fixed slots with the second key, `member_a` wanted. The list shows slot 0
// reading `zulu` beside `bravo` (the end on `card_unsure`), then `bravo` beside `charlie` (the end
// on `card_absent`, nothing unknown), then `zulu` beside `bravo` again on every later frame. From
// one of these frames to the next each slot changes by less than the frame-change default (only
// its name patch's red level moves, by at most 8 of 31 levels on 16 of its 128 cells), so each
// next frame is taken at once, with no pause. The second frame decides another end: it is taken up
// as the step's frame, once. The third, which was to confirm `card_absent`, decides `card_unsure`:
// neither that end nor a failure, so the run fails `selection_decision_mismatch` (`selection_kind`
// `empty`), nothing tapped. That frame's decision is recorded before the failure: three records,
// each `empty` and `not_attempted`, with 1, 0 and 1 unknown instances, and a row after each
// (counts 1, 0 and 1), none of them confirming an end.
#[test]
fn empty_confirm_a_taken_up_end_not_confirmed_fails_after_recording_that_frame() {
    let task = second_key_plan(false, &["member_a"]);
    let unsure = two_cards((ZULU, SURE), (BRAVO, SURE));
    let known = two_cards((BRAVO, SURE), (CHARLIE, SURE));
    let mut records = snapshot();
    task.default_run_values().overlay(&mut records, NOW);
    let mut device = RunDevice {
        script: ScriptedRuntime::new(vec![
            vec![scripted(&unsure), scripted(&known), scripted(&unsure)],
            vec![scripted(&page(DETAIL))],
        ]),
        records: records.records,
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
        rows: Vec::new(),
    };
    let case = "an end, another end, the first end again";

    let error = failed(case, task.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionDecisionMismatch.as_str(),
        "{case}: {error}"
    );
    assert_eq!(
        value(&error.outcome(), "selection_kind"),
        json!("empty"),
        "{case}"
    );
    assert!(taps(&device).is_empty(), "{case}: nothing tapped");
    let decided = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::SelectionEvaluated { selection, .. } => Some(selection.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let unknown = decided
        .iter()
        .map(|record| {
            assert_eq!(
                record.selection_result,
                TaskSelectionOutcome::Empty,
                "{case}"
            );
            assert_eq!(
                record.confirmation,
                actingcommand_contract::TaskSelectionConfirmation::NotAttempted,
                "{case}"
            );
            check(case, record).0
        })
        .collect::<Vec<_>>();
    assert_eq!(unknown, [1, 0, 1], "{case}");
    let counts = device
        .rows
        .iter()
        .map(|row| value(row, "count"))
        .collect::<Vec<_>>();
    assert_eq!(counts, [json!(1), json!(0), json!(1)], "{case}");
    assert!(
        device.script.pauses().is_empty(),
        "{case}: {:?}",
        device.script.pauses()
    );
}
