// SPDX-License-Identifier: AGPL-3.0-only

// #482 S1 (0.12.110; contracts/lab-recording.md, "Checks on a card"): a recorded select declares
// checks each card must pass besides its name, read by a template, a colour, a colour digest or a
// text the card contains, each in a region relative to its slot; record stop generates each as a
// `passed` feature with a target per slot and a `boolean_equals` gate that drops a card whose check
// reads nothing; the self-test reports every check of every slot on every frame and refuses a
// demonstration whose pressed card fails one; a check region outside its slot is refused; a select
// whose text checks need more than 16 OCR evaluations declares them; `--name-contains` expands into
// the wanted names; a select without checks is generated as before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60), the list page's colour mark `state/page` on
// (2, 50, 4, 4). Two slots (8, 8, 32, 32) and (48, 8, 32, 32), slot k's parts at (40k, 0) from slot
// 0's: its name read in (10, 28, 28, 8), a marker pixel at (12, 30) naming it (211 ALPHA, 212
// BRAVO); a sold badge of gray 180 at (10, 10, 6, 6), slot-relative (2, 2, 6, 6); a price text
// read in (10, 20, 20, 8), slot-relative (2, 12, 20, 8), a marker pixel at (12, 22) reading GOLD
// (213); a coin, an 8x8 noise patch, at (30, 10), slot-relative (22, 2, 8, 8); a flat shade at
// (30, 20, 8, 8), slot-relative (22, 12, 8, 8). The next screen holds a noise patch at (40, 46, 12,
// 12). The scripted OCR provider reads one block per marker pixel inside the requested region at
// confidence 0.9. No device is used; the tests read no clock and never sleep. Every expected value
// comes from the brief's and the contract's lines and the values above.

use crate::codes::{LabCode, SelectProblem};
use crate::recording::crosscheck::admit;
use crate::recording::store::{old_record_path, recording_path};
use crate::{
    ClickEffect, CommitClickRequest, LAB_RECORD_MARK_SCHEMA, LabOcr, MarkOutcome, MarkRequest,
    PlanClickRequest, RecordRect, RecordStartOptions, RecordStopOptions, RecordingLock,
    expand_name_contains, record_commit_click, record_mark, record_plan_click, record_start,
    record_stop,
};
use actingcommand_contract::{InputAction, LabError};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_execution_kernel::{OfflineDecision, simulate_contained_task_at};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    OcrProviderTextBlock, PackRect, VisionProvider, VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_s1";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PAGE: &str = "state/page";
const NOT_FOUND: &str = "neutral_task_not_found";
const POLICY: &str = "resources/operations/neutral_task/policies/step_01_select.json";
const TASK: &str = "resources/operations/neutral_task/task.json";
const COIN_ASSET: &str = "resources/operations/neutral_task/assets/select/step_01_check_coin.png";
const NEXT_SEED: u64 = 0x0482_5101;
const COIN_SEED: u64 = 0x0482_5102;
const SOLD: u8 = 180;

// The gray value of a marker pixel and the text the provider reads from it.
const ALPHA: u8 = 211;
const BRAVO: u8 = 212;
const GOLD: u8 = 213;
const MARKERS: [(u8, &str); 3] = [(ALPHA, "ALPHA"), (BRAVO, "BRAVO"), (GOLD, "GOLD")];

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

const PAGE_AREA: RecordRect = rect(2, 50, 4, 4);
const NEXT_PATCH: RecordRect = rect(40, 46, 12, 12);
const SLOTS: [RecordRect; 2] = [rect(8, 8, 32, 32), rect(48, 8, 32, 32)];
const NAMES: [RecordRect; 2] = [rect(10, 28, 28, 8), rect(50, 28, 28, 8)];
// The slot-relative regions of the checks.
const SOLD_REGION: RecordRect = rect(2, 2, 6, 6);
const PRICE_REGION: RecordRect = rect(2, 12, 20, 8);
const COIN_REGION: RecordRect = rect(22, 2, 8, 8);
const SHADE_REGION: RecordRect = rect(22, 12, 8, 8);

// Reads one block per marker pixel of the requested region at confidence 0.9; a region without a
// marker reads nothing, with no confidence.
#[derive(Debug)]
struct MarkersOcr;

impl VisionProvider for MarkersOcr {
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
        let region = request.region;
        let (right, bottom) = (region.x + region.width, region.y + region.height);
        let mut blocks = Vec::new();
        for y in region.y..bottom {
            for x in region.x..right {
                let index = (y as usize * request.frame.width as usize + x as usize) * 3;
                let pixel = request.frame.rgb8_pixels.get(index).copied();
                if let Some((_, text)) = MARKERS.iter().find(|(value, _)| Some(*value) == pixel) {
                    blocks.push(OcrProviderTextBlock {
                        text: (*text).to_owned(),
                        rect: PackRect {
                            x,
                            y,
                            width: 1,
                            height: 1,
                        },
                        confidence: Some(0.9),
                    });
                }
            }
        }
        let text = blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            confidence: (!blocks.is_empty()).then_some(0.9),
            text,
            blocks,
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

// A deterministic generator of neutral gray noise below every marker value.
struct Noise(u64);

impl Noise {
    fn between(&mut self, low: u8, high: u8) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + ((self.0 >> 33) % (u64::from(high - low) + 1)) as u8
    }
}

// What one screen shows: squares of one gray, marker pixels, and noise patches drawn with `seed`.
#[derive(Default)]
struct Paint {
    squares: Vec<(RecordRect, u8)>,
    points: Vec<(i32, i32, u8)>,
    patches: Vec<(RecordRect, u64)>,
}

impl Paint {
    fn square(mut self, area: RecordRect, gray: u8) -> Self {
        self.squares.push((area, gray));
        self
    }

    fn point(mut self, x: i32, y: i32, value: u8) -> Self {
        self.points.push((x, y, value));
        self
    }

    fn patch(mut self, area: RecordRect, seed: u64) -> Self {
        self.patches.push((area, seed));
        self
    }

    // The screen as a PNG of the recording's size.
    fn png(&self) -> Vec<u8> {
        let width = WIDTH as usize;
        let mut values = vec![BACKGROUND; width * HEIGHT as usize];
        let at = |x: i32, y: i32| y as usize * width + x as usize;
        for (area, seed) in &self.patches {
            let mut noise = Noise(*seed);
            for y in area.y..area.y + area.height {
                for x in area.x..area.x + area.width {
                    values[at(x, y)] = noise.between(1, 199);
                }
            }
        }
        for (area, gray) in &self.squares {
            for y in area.y..area.y + area.height {
                for x in area.x..area.x + area.width {
                    values[at(x, y)] = *gray;
                }
            }
        }
        for (x, y, value) in &self.points {
            values[at(*x, *y)] = *value;
        }
        let pixels = values
            .iter()
            .flat_map(|value| [*value; 3])
            .collect::<Vec<_>>();
        Frame::from_pixels(
            WIDTH,
            HEIGHT,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame")
        .encode_png_fast()
        .expect("fixture PNG")
    }
}

// `region`, relative to slot `slot`, as a rectangle of the frame.
fn in_slot(slot: usize, region: RecordRect) -> RecordRect {
    rect(
        SLOTS[slot].x + region.x,
        SLOTS[slot].y + region.y,
        region.width,
        region.height,
    )
}

// The list of two slots: each slot's name marker, and, by slot, a sold badge, the GOLD price and
// the coin where they are asked for.
fn list(names: [u8; 2], sold: [bool; 2], gold: [bool; 2], coin: [bool; 2]) -> Vec<u8> {
    let mut paint = Paint::default();
    let shown = names.into_iter().zip(sold).zip(gold).zip(coin);
    for (slot, (((name, sold), gold), coin)) in shown.enumerate() {
        let offset = SLOTS[slot].x - SLOTS[0].x;
        paint = paint.point(12 + offset, 30, name);
        if sold {
            paint = paint.square(in_slot(slot, SOLD_REGION), SOLD);
        }
        if gold {
            paint = paint.point(12 + offset, 22, GOLD);
        }
        if coin {
            paint = paint.patch(in_slot(slot, COIN_REGION), COIN_SEED);
        }
    }
    paint.png()
}

// The select over the two slots: item_a (ALPHA) and item_b (BRAVO), the package looking for
// item_a first, then item_b; the demonstration presses `pressed`.
fn select(pressed: &str) -> Value {
    json!({
        "slots": [{"rect": SLOTS[0], "name": NAMES[0]}, {"rect": SLOTS[1], "name": NAMES[1]}],
        "read": {"languages": ["en"], "timeout_ms": 1000, "minimum_confidence_milli": 800,
                 "model_ref": "neutral-ocr", "model_sha256": MODEL_SHA256},
        "names": [{"id": "item_a", "aliases": ["ALPHA"]}, {"id": "item_b", "aliases": ["BRAVO"]}],
        "match": {"max_distance": 1, "minimum_margin": 1},
        "wanted": {"name": "list_item", "fixed": ["item_a", "item_b"]},
        "pressed": pressed
    })
}

// The check that the card is not sold out: slot 0's badge on the primary frame is what a sold card
// shows.
fn sold_check() -> Value {
    json!({"name": "sold_out", "region": SOLD_REGION, "want": false,
           "read": {"kind": "color", "from": in_slot(0, SOLD_REGION), "max_distance": 20}})
}

// The check that the card's price reads GOLD.
fn price_check() -> Value {
    json!({"name": "price", "region": PRICE_REGION, "want": true,
           "read": {"kind": "ocr_contains", "text": "gold"}})
}

// The check that the card shows the coin, cut from slot 1 on the primary frame.
fn coin_check() -> Value {
    json!({"name": "coin", "region": COIN_REGION, "want": true,
           "read": {"kind": "template", "from": in_slot(1, COIN_REGION)}})
}

// The check that the card's shade is the flat one of slot 1 on the primary frame.
fn shade_check() -> Value {
    json!({"name": "shade", "region": SHADE_REGION, "want": true,
           "read": {"kind": "color_digest", "from": in_slot(1, SHADE_REGION), "columns": 2,
                    "rows": 2, "max_mean_milli": 100}})
}

fn with_checks(mut select: Value, checks: Value) -> Value {
    select["checks"] = checks;
    select
}

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

fn inside(point: (i32, i32), area: RecordRect) -> bool {
    point.0 >= area.x
        && point.1 >= area.y
        && point.0 < area.x + area.width
        && point.1 < area.y + area.height
}

fn performed() -> CommitClickRequest {
    CommitClickRequest {
        effect: ClickEffect::Performed,
        has_failure: false,
        carrier_package: None,
        req_id: None,
        correlation_id: None,
        action_id: None,
        lease_id: None,
        failure: None,
        before: None,
        after: None,
    }
}

// One frame's decisions as recording.json, the mark's answer and lab.selects report them: the
// pressed name's and the package's (`default`), each `selected` with its slot, and each slot's
// checks.
fn decisions(frame_id: &str, pressed: u32, default: u32, checks: Value) -> Value {
    json!({"frame_id": frame_id,
           "pressed": {"result": "selected", "slot": pressed},
           "default": {"result": "selected", "slot": default},
           "checks": checks})
}

// A state directory with an active session of `INSTANCE` and its Lab recording, before any step,
// with the scripted OCR provider. The lock is dropped before the directory.
struct Recording {
    lock: RecordingLock,
    ocr: LabOcr,
    temp: TempDir,
}

impl Recording {
    fn new() -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        fs::write(
            old_record_path(&state, INSTANCE),
            serde_json::to_vec(&json!({
                "record_id": RECORD_ID,
                "task_id": TASK_ID,
                "instance": INSTANCE,
                "status": "active",
                "started_at_unix_ms": 1_700_000_000_000_u64
            }))
            .expect("session JSON"),
        )
        .expect("session file");
        let lock =
            RecordingLock::acquire(&state, INSTANCE, "gate_s1", "Lab-CLI").expect("recording lock");
        record_start(
            &lock,
            &RecordStartOptions {
                game: Some("neutral".to_owned()),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(MarkersOcr)),
            temp,
        }
    }

    // Writes `bytes` as the frame file `name` and returns its path.
    fn frame(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.temp.path().join(format!("{name}.png"));
        fs::write(&path, bytes).expect("frame file");
        path.display().to_string()
    }

    fn mark(&self, value: Value) -> Result<MarkOutcome, LabError> {
        record_mark(&self.lock, &request(value), false, &self.ocr)
    }

    // Step 1 on `primary`: the page mark at `page` and the select `select`.
    fn step_one(&self, primary: &[u8], page: RecordRect, select: Value) -> Value {
        json!({
            "frame": self.frame("primary", primary),
            "add": [{"id": PAGE, "family": "color", "region": page}],
            "select": select
        })
    }

    // Step 1 marked, its press performed (returning the point), and the next screen marked.
    fn record(&self, primary: &[u8], page: RecordRect, select: Value) -> (Value, (i32, i32)) {
        let marked = self
            .mark(self.step_one(primary, page, select))
            .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details));
        let marked = serde_json::to_value(&marked).expect("mark JSON");
        let plan = record_plan_click(&self.lock, &PlanClickRequest::default())
            .unwrap_or_else(|error| panic!("plan click: {}", error.code));
        record_commit_click(&self.lock, &plan, &performed())
            .unwrap_or_else(|error| panic!("commit click: {}", error.code));
        let next = Paint::default().patch(NEXT_PATCH, NEXT_SEED).png();
        self.mark(json!({
            "frame": self.frame("next", &next),
            "add": [{"id": "ui/next", "family": "template", "region": NEXT_PATCH,
                     "search": NEXT_PATCH}]
        }))
        .unwrap_or_else(|error| panic!("record mark of the next step: {}", error.code));
        (marked, (plan.point.x, plan.point.y))
    }

    // `record stop`: the `lab` output with its status.
    fn stop(&self) -> Value {
        let outcome = record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr)
            .unwrap_or_else(|error| {
                panic!(
                    "record stop: {}: {} {:?}",
                    error.code, error.message, error.details
                )
            });
        let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
        lab["lab_status"] = json!(outcome.lab_status);
        lab
    }

    // The files of the package `record stop` wrote.
    fn package(&self, lab: &Value) -> BTreeMap<String, Vec<u8>> {
        let bytes = fs::read(lab["path"].as_str().expect("package path")).expect("package");
        expand_content_container(&bytes, ContentContainer::Zip, ContainmentLimits::default())
            .expect("package container")
    }

    fn recording(&self) -> Value {
        serde_json::from_slice(
            &fs::read(recording_path(&self.temp.path().join("state"), RECORD_ID))
                .expect("recording file"),
        )
        .expect("recording")
    }
}

fn document(entries: &BTreeMap<String, Vec<u8>>, path: &str) -> Value {
    serde_json::from_slice(entries.get(path).expect("the document")).expect("document JSON")
}

// The target of `family` with the id `id`.
fn target(task: &Value, family: &str, id: &str) -> Value {
    task[family]
        .as_array()
        .and_then(|targets| targets.iter().find(|target| target["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("no {family} target {id} in {task}"))
}

fn region(area: RecordRect) -> Value {
    json!({"mode": "rect", "rect": area})
}

// The gate of the check `name`, as the brief and the contract give it.
fn check_gate(name: &str, want: bool) -> Value {
    json!({"gate_id": format!("check.{name}"),
           "predicate": {"kind": "boolean_equals", "value": {"source": "field", "field": name},
                         "expected": want},
           "on_unknown": {"kind": "drop_candidate"}})
}

// The tap the package's kernel would send on `frame`, which must be its select's.
fn tap(entries: &BTreeMap<String, Vec<u8>>, ocr: &LabOcr, frame: Vec<u8>) -> (i32, i32) {
    let prepared = admit(entries, ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
    let frame = Frame::from_png(frame, CaptureBackendName::AdbScreencap).expect("frame");
    match simulate_contained_task_at(&prepared, vec![frame], 1)
        .expect("simulation")
        .decision
    {
        OfflineDecision::WouldClick {
            operation_label,
            action: InputAction::Tap { x, y },
            ..
        } => {
            assert_eq!(operation_label, "step_01_select");
            (x, y)
        }
        other => panic!("not a tap of the select: {other:?}"),
    }
}

// The `select_problem` of a `record_select_invalid` refusal, its outcome carrying the same word.
fn select_problem(error: LabError) -> String {
    assert_eq!(
        error.code,
        LabCode::RecordSelectInvalid.as_str(),
        "{}",
        error.message
    );
    let details = error.details.expect("details");
    assert_eq!(
        details["outcome"]["values"]["select_problem"], details["select_problem"],
        "{details}"
    );
    details["select_problem"]
        .as_str()
        .expect("a word")
        .to_owned()
}

// The brief's first item: slot 0 shows item_a, the package's first choice, sold out. The colour
// check `sold_out` (want false) measured at slot 0's badge excludes it, so both the package and the
// pressed name choose item_b in slot 1; the mark reports each slot's check on the frame and keeps
// the measured colour; record stop generates the feature, a target per slot and the gate; the
// kernel taps slot 1 on that screen and slot 0 on a screen where nothing is sold out.
#[test]
fn s1_a_sold_out_card_is_excluded_by_its_check() {
    let recording = Recording::new();
    let primary = list(
        [ALPHA, BRAVO],
        [true, false],
        [false, false],
        [false, false],
    );

    let (marked, point) = recording.record(
        &primary,
        PAGE_AREA,
        with_checks(select("item_b"), json!([sold_check()])),
    );

    assert_eq!(
        marked["select"]["self_test"]["status"], "passed",
        "{marked}"
    );
    assert_eq!(
        marked["select"]["self_test"]["frames"],
        json!([decisions(
            "f0001",
            1,
            1,
            json!([
                {"slot": 0, "checks": {"sold_out": "failed"}},
                {"slot": 1, "checks": {"sold_out": "passed"}}
            ])
        )]),
        "{marked}"
    );
    assert_eq!(marked["click"]["rect"], json!(SLOTS[1]), "{marked}");
    assert!(inside(point, SLOTS[1]), "{point:?}");
    assert_eq!(
        recording.recording()["steps"][0]["select"]["measured"],
        json!([{"name": "sold_out", "expected": [SOLD, SOLD, SOLD]}])
    );

    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let task = document(&entries, TASK);
    let layout = &task["candidate_layouts"][0];
    assert_eq!(
        layout["features"][1],
        json!({"name": "sold_out", "value": "passed"}),
        "{layout}"
    );
    assert_eq!(
        layout["slots"][1]["targets"],
        json!({"name": "select/step_01/slot_01", "sold_out": "select/step_01/slot_01/sold_out"}),
        "{layout}"
    );
    assert_eq!(layout.get("provider_evaluations"), None, "{layout}");
    for slot in 0..2 {
        let id = format!("select/step_01/slot_{slot:02}/sold_out");
        assert_eq!(
            target(&task, "color_probes", &id),
            json!({"id": id, "region": region(in_slot(slot, SOLD_REGION)),
                   "expected": [SOLD, SOLD, SOLD], "max_distance": 20})
        );
    }
    let policy = document(&entries, POLICY);
    assert_eq!(
        policy["fields"][1],
        json!({"name": "sold_out", "value_type": {"type": "boolean"}}),
        "{policy}"
    );
    assert_eq!(
        policy["gates"][0]["gate_id"], "wanted.list_item",
        "{policy}"
    );
    assert_eq!(
        policy["gates"][1],
        check_gate("sold_out", false),
        "{policy}"
    );
    assert_eq!(
        lab["selects"][0]["frames"][0]["checks"][0]["checks"]["sold_out"], "failed",
        "{lab}"
    );

    assert!(
        inside(tap(&entries, &recording.ocr, primary), SLOTS[1]),
        "the sold-out item_a is not chosen"
    );
    let nothing_sold = list(
        [ALPHA, BRAVO],
        [false, false],
        [false, false],
        [false, false],
    );
    assert!(
        inside(tap(&entries, &recording.ocr, nothing_sold), SLOTS[0]),
        "item_a is chosen where it is not sold out"
    );
}

// The brief's second item: a text check (`price`, contains gold) that reads nothing on slot 0 drops
// it: the package chooses item_b in slot 1, and the mark reports slot 0's check failed. Its gate
// drops a card whose check is unknown (`on_unknown: drop_candidate`), as the brief has it; two slots
// with one text check need four OCR evaluations, so the layout declares none.
#[test]
fn s1_a_card_whose_check_reads_nothing_is_dropped() {
    let recording = Recording::new();
    let primary = list(
        [ALPHA, BRAVO],
        [false, false],
        [false, true],
        [false, false],
    );

    let (marked, point) = recording.record(
        &primary,
        PAGE_AREA,
        with_checks(select("item_b"), json!([price_check()])),
    );

    assert_eq!(
        marked["select"]["self_test"]["frames"],
        json!([decisions(
            "f0001",
            1,
            1,
            json!([
                {"slot": 0, "checks": {"price": "failed"}},
                {"slot": 1, "checks": {"price": "passed"}}
            ])
        )]),
        "{marked}"
    );
    assert!(inside(point, SLOTS[1]), "{point:?}");
    assert_eq!(
        recording.recording()["steps"][0]["select"].get("measured"),
        None,
        "a text check measures nothing"
    );
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let task = document(&entries, TASK);
    assert_eq!(
        target(&task, "ocr_targets", "select/step_01/slot_00/price"),
        json!({"id": "select/step_01/slot_00/price", "region": region(in_slot(0, PRICE_REGION)),
               "languages": ["en"], "timeout_ms": 1000, "match_mode": "contains",
               "expected": ["gold"], "case_sensitive": false, "minimum_confidence": 0.8,
               "model_ref": "neutral-ocr", "model_sha256": MODEL_SHA256})
    );
    assert_eq!(
        task["candidate_layouts"][0].get("provider_evaluations"),
        None,
        "{task}"
    );
    let policy = document(&entries, POLICY);
    assert_eq!(policy["gates"][1], check_gate("price", true), "{policy}");
    assert!(
        inside(tap(&entries, &recording.ocr, primary), SLOTS[1]),
        "the card that reads no price is not chosen"
    );
}

// The brief's item on regions out of bounds, with the shape's own rules: a check whose region does
// not lie inside its slot is check_region_outside, one measured outside the frame
// check_from_outside_frame; more than 7 checks, a reserved, malformed or repeated name, a from of
// another size, a blank text and a threshold of 0 are the Lab's own reading, validation_failed; a
// demonstration that presses the sold-out card is select_check_failed. Nothing is written.
#[test]
fn s1_each_check_rule_is_refused_with_its_word() {
    let recording = Recording::new();
    let primary = list(
        [ALPHA, BRAVO],
        [true, false],
        [false, false],
        [false, false],
    );
    let base = |checks: Value| {
        recording.step_one(&primary, PAGE_AREA, with_checks(select("item_b"), checks))
    };
    let mut outside = sold_check();
    outside["region"] = json!(rect(30, 2, 6, 6));
    let mut far = sold_check();
    far["read"]["from"] = json!(rect(94, 60, 6, 6));
    for (checks, problem) in [
        (json!([outside]), SelectProblem::CheckRegionOutside),
        (json!([far]), SelectProblem::CheckFromOutsideFrame),
    ] {
        let error = recording.mark(base(checks)).expect_err("refused");
        assert_eq!(select_problem(error), problem.as_str());
        assert_eq!(recording.recording()["steps"], json!([]), "nothing written");
    }

    let named = |name: &str| {
        let mut check = sold_check();
        check["name"] = json!(name);
        check
    };
    let mut resized = sold_check();
    resized["read"]["from"] = json!(rect(10, 10, 5, 6));
    let mut blank = price_check();
    blank["read"]["text"] = json!("  ");
    let mut zero = coin_check();
    zero["read"]["threshold_milli"] = json!(0);
    let eight = (0..8)
        .map(|index| named(&format!("check_{index}")))
        .collect::<Vec<_>>();
    for checks in [
        json!(eight),
        json!([named("name")]),
        json!([named("Sold")]),
        json!([sold_check(), sold_check()]),
        json!([resized]),
        json!([blank]),
        json!([zero]),
    ] {
        let error = recording
            .mark(base(checks.clone()))
            .expect_err("the shape is refused");
        assert_eq!(
            error.code, "validation_failed",
            "{checks}: {}",
            error.message
        );
        assert_eq!(recording.recording()["steps"], json!([]), "nothing written");
    }

    let error = recording
        .mark(recording.step_one(
            &primary,
            PAGE_AREA,
            with_checks(select("item_a"), json!([sold_check()])),
        ))
        .expect_err("the pressed card is sold out");
    assert_eq!(error.code, "record_mark_rejected", "{}", error.message);
    let details = error.details.expect("details");
    let refusal = details["marks"]
        .as_array()
        .and_then(|marks| {
            marks
                .iter()
                .find(|mark| mark["id"] == "select" && mark["reason"] == "select_check_failed")
        })
        .cloned()
        .unwrap_or_else(|| panic!("no select_check_failed in {details}"));
    assert_eq!(refusal["slot"], 0, "{refusal}");
    assert_eq!(refusal["pressed"], "item_a", "{refusal}");
    assert_eq!(
        refusal["checks"],
        json!({"sold_out": "failed"}),
        "{refusal}"
    );
    assert_eq!(recording.recording()["steps"], json!([]), "nothing written");
}

// The brief's `--name-contains` item: the request's select, which gives the wanted value's name
// alone, takes as wanted.fixed every name one of whose aliases contains the text, compared as the
// identity compares a read, in declaration order; a request that gives the wanted names already,
// one without a select, a text no alias contains and a blank text are refused, the request as it
// was.
#[test]
fn s1_name_contains_expands_into_the_wanted_names() {
    let names = json!([{"id": "item_a", "aliases": ["ALPHA"]},
                       {"id": "item_b", "aliases": ["BRAVO", "Bravo Prime"]},
                       {"id": "item_c", "aliases": ["Alpha Plus"]}]);
    let mut declared = select("item_a");
    declared["names"] = names;
    declared["wanted"] = json!({"name": "list_item"});
    declared
        .as_object_mut()
        .expect("a select")
        .remove("pressed")
        .expect("the pressed name");
    let given = request(json!({"step": 1, "select": declared}));

    let mut expanded = given.clone();
    expand_name_contains(&mut expanded, "alpha")
        .unwrap_or_else(|error| panic!("expanded: {} {:?}", error.code, error.details));
    let mut wanted = declared.clone();
    wanted["wanted"]["fixed"] = json!(["item_a", "item_c"]);
    assert_eq!(expanded, request(json!({"step": 1, "select": wanted})));
    let mut width = given.clone();
    expand_name_contains(&mut width, "Ａｌｐｈａ ").expect("the identity's comparison");
    assert_eq!(width, expanded);
    let mut prime = given.clone();
    expand_name_contains(&mut prime, "prime").expect("one name");
    assert_eq!(
        serde_json::to_value(&prime).expect("request JSON")["select"]["wanted"]["fixed"],
        json!(["item_b"])
    );

    let mut defaulted = declared.clone();
    defaulted["wanted"]["default"] = json!("item_a");
    for (mut refused, text, reason) in [
        (
            request(json!({"step": 1, "select": defaulted})),
            "alpha",
            "wanted_given",
        ),
        (request(json!({"step": 1})), "alpha", "no_select"),
        (given.clone(), "zeta", "no_name_contains"),
        (given.clone(), "   ", "text_invalid"),
    ] {
        let before = refused.clone();
        let error = expand_name_contains(&mut refused, text).expect_err("refused");
        assert_eq!(error.code, "validation_failed", "{text}: {}", error.message);
        assert_eq!(
            error.details.expect("details"),
            json!({"argument": "name_contains", "reason": reason, "value": text})
        );
        assert_eq!(refused, before, "{text}: the request as it was");
    }
}

// The brief's declaration-to-admission item: a select with a template, a colour, a colour digest
// and a text check is marked, keeps its measures, and record stop generates their features in
// declaration order, the template's picture as its asset, the digest's measured cells, and a
// package the kernel's admission takes and whose select taps item_b in slot 1, item_a's slot 0
// being sold out.
#[test]
fn s1_every_kind_of_check_goes_from_the_declaration_to_the_kernels_admission() {
    let recording = Recording::new();
    let primary = list([ALPHA, BRAVO], [true, false], [true, true], [true, true]);
    let checks = json!([coin_check(), sold_check(), shade_check(), price_check()]);

    let (marked, point) =
        recording.record(&primary, PAGE_AREA, with_checks(select("item_b"), checks));

    assert_eq!(
        marked["select"]["self_test"]["frames"][0]["checks"],
        json!([
            {"slot": 0, "checks": {"coin": "passed", "sold_out": "failed", "shade": "passed",
                                   "price": "passed"}},
            {"slot": 1, "checks": {"coin": "passed", "sold_out": "passed", "shade": "passed",
                                   "price": "passed"}}
        ]),
        "{marked}"
    );
    assert!(inside(point, SLOTS[1]), "{point:?}");
    let measured = recording.recording()["steps"][0]["select"]["measured"].clone();
    assert_eq!(measured[0]["name"], "sold_out", "{measured}");
    assert_eq!(measured[1]["name"], "shade", "{measured}");
    let cells = measured[1]["cells"].clone();
    assert!(cells.is_string(), "{measured}");

    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let task = document(&entries, TASK);
    let layout = &task["candidate_layouts"][0];
    let features = layout["features"]
        .as_array()
        .expect("features")
        .iter()
        .map(|feature| feature["name"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        features,
        ["name", "coin", "sold_out", "shade", "price"],
        "{layout}"
    );
    assert_eq!(
        target(&task, "verify_templates", "select/step_01/slot_00/coin")["region"],
        region(in_slot(0, COIN_REGION))
    );
    assert_eq!(
        target(&task, "verify_templates", "select/step_01/slot_01/coin")["template"],
        "assets/select/step_01_check_coin.png"
    );
    assert!(entries.contains_key(COIN_ASSET), "{:?}", entries.keys());
    assert_eq!(
        target(&task, "color_probes", "select/step_01/slot_01/shade")["digest"],
        json!({"algorithm": "color_digest.v1", "columns": 2, "rows": 2, "cells": cells,
               "max_mean_milli": 100})
    );
    let policy = document(&entries, POLICY);
    let gates = policy["gates"]
        .as_array()
        .expect("gates")
        .iter()
        .map(|gate| gate["gate_id"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        gates,
        [
            "wanted.list_item",
            "check.coin",
            "check.sold_out",
            "check.shade",
            "check.price"
        ],
        "{policy}"
    );
    assert!(
        inside(tap(&entries, &recording.ocr, primary), SLOTS[1]),
        "item_b, item_a being sold out"
    );
}

// The brief's budget item: sixteen slots with one text check need 32 OCR evaluations in one
// projection, so the layout declares provider_evaluations 32 (its reads are 400 ms, so the step's
// limit holds them), and the kernel's admission takes the package. Slot k is (24 (k mod 4), 16 (k
// div 4), 24, 16), its name read in (x + 1, y + 1, 22, 6) at a marker on (x + 2, y + 2) (ALPHA in
// slot 0, BRAVO elsewhere), its price in (x + 1, y + 8, 22, 6) at GOLD on (x + 2, y + 10).
#[test]
fn s1_sixteen_slots_with_a_text_check_declare_their_evaluations() {
    let recording = Recording::new();
    let slots = (0..16)
        .map(|k| rect(24 * (k % 4), 16 * (k / 4), 24, 16))
        .collect::<Vec<_>>();
    let mut paint = Paint::default();
    for (k, slot) in slots.iter().enumerate() {
        let name = if k == 0 { ALPHA } else { BRAVO };
        paint = paint
            .point(slot.x + 2, slot.y + 2, name)
            .point(slot.x + 2, slot.y + 10, GOLD);
    }
    let primary = paint.png();
    let mut declared = select("item_a");
    declared["slots"] = json!(
        slots
            .iter()
            .map(|slot| json!({"rect": slot,
                               "name": rect(slot.x + 1, slot.y + 1, 22, 6)}))
            .collect::<Vec<_>>()
    );
    declared["read"]["timeout_ms"] = json!(400);
    declared["wanted"]["fixed"] = json!(["item_a"]);
    let mut price = price_check();
    price["region"] = json!(rect(1, 8, 22, 6));
    declared["checks"] = json!([price]);

    let (_, point) = recording.record(&primary, rect(20, 60, 2, 2), declared);

    assert!(inside(point, slots[0]), "{point:?}");
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let task = document(&entries, TASK);
    let layout = &task["candidate_layouts"][0];
    assert_eq!(layout["provider_evaluations"], 32, "{layout}");
    let keys = layout
        .as_object()
        .expect("a layout")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        keys.last().map(String::as_str),
        Some("provider_evaluations")
    );
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's byte-for-byte item: a select without checks generates what an earlier build wrote:
// its policy document byte for byte (the variable form of the contract's example), the layout of
// one identity feature and its slots' one target, its slots' OCR targets alone, no measure kept and
// no checks in any frame's decisions.
#[test]
fn s1_a_select_without_checks_is_generated_as_before() {
    let recording = Recording::new();
    let primary = list(
        [ALPHA, BRAVO],
        [false, false],
        [false, false],
        [false, false],
    );
    let mut declared = select("item_a");
    declared["wanted"] = json!({"name": "list_item", "default": "item_b"});

    let (marked, _) = recording.record(&primary, PAGE_AREA, declared.clone());

    let frame = json!({"frame_id": "f0001", "pressed": {"result": "selected", "slot": 0},
                       "default": {"result": "selected", "slot": 1}});
    assert_eq!(marked["select"]["self_test"]["frames"], json!([frame]));
    let stored = recording.recording()["steps"][0]["select"].clone();
    assert_eq!(stored["declaration"], declared);
    assert_eq!(stored.get("measured"), None, "{stored}");
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    assert_eq!(lab["selects"][0]["frames"], json!([frame]), "{lab}");
    let entries = recording.package(&lab);

    let rank = json!({"source": "keyed_fact", "fact_key": "session.dispatch.parameter.list_item",
                      "key_field": "name", "value_column": "rank",
                      "absent": {"type": "integer", "value": 0}});
    let policy = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "step_01_select",
        "applies_to": {
            "candidate_layout_id": "layout/step_01",
            "outcome_keys": {
                "selected": "neutral_task_step_01_selected",
                "empty": NOT_FOUND,
                "insufficient": "neutral_task_step_01_insufficient",
                "ambiguous": "neutral_task_step_01_ambiguous",
                "unknown": "neutral_task_step_01_unknown"
            }
        },
        "fields": [{"name": "name",
                    "value_type": {"type": "enum_string", "allowed": ["item_a", "item_b"]}}],
        "facts": [{"fact_key": "session.dispatch.parameter.list_item", "max_age_ms": 31_536_000_000_u64,
                   "minimum_confidence_milli": 1000,
                   "value_type": {"type": "record_list", "key_column": "key",
                                  "columns": {"rank": {"type": "integer"}}}}],
        "gates": [{"gate_id": "wanted.list_item",
                   "predicate": {"kind": "integer_at_least", "value": rank, "threshold": 1},
                   "on_unknown": {"kind": "abort_evaluation"}}],
        "scoring": [{"term_id": "rank.list_item", "value": rank, "transform": {"kind": "identity"},
                     "weight_milli": -1000, "on_unknown": {"kind": "abort_evaluation"}}],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    let mut bytes = serde_json::to_vec_pretty(&policy).expect("policy bytes");
    bytes.push(b'\n');
    assert_eq!(
        entries.get(POLICY).map(Vec::as_slice),
        Some(bytes.as_slice()),
        "{}",
        String::from_utf8_lossy(entries.get(POLICY).expect("the policy"))
    );
    let task = document(&entries, TASK);
    assert_eq!(
        task["candidate_layouts"],
        json!([{
            "id": "layout/step_01",
            "page_id": "step_01",
            "kind": "fixed_slots",
            "features": [{"name": "name", "value": "identity", "identity": {
                "entries": [{"id": "item_a", "aliases": ["ALPHA"]},
                            {"id": "item_b", "aliases": ["BRAVO"]}],
                "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                "minimum_confidence_milli": 800}}}],
            "slots": [
                {"rect": SLOTS[0], "click": SLOTS[0], "targets": {"name": "select/step_01/slot_00"}},
                {"rect": SLOTS[1], "click": SLOTS[1], "targets": {"name": "select/step_01/slot_01"}}
            ]
        }]),
        "{task}"
    );
    let ocr = task["ocr_targets"]
        .as_array()
        .expect("ocr targets")
        .iter()
        .map(|target| target["id"].clone())
        .collect::<Vec<_>>();
    assert_eq!(ocr, ["select/step_01/slot_00", "select/step_01/slot_01"]);
    assert_eq!(
        task["color_probes"]
            .as_array()
            .expect("color probes")
            .iter()
            .map(|target| target["id"].clone())
            .collect::<Vec<_>>(),
        [PAGE]
    );
    assert_eq!(
        task["verify_templates"]
            .as_array()
            .expect("templates")
            .iter()
            .map(|target| target["id"].clone())
            .collect::<Vec<_>>(),
        ["ui/next"]
    );
}
