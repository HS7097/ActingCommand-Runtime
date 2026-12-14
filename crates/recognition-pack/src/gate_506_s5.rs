// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S5 (0.12.108; register §1.571; contracts/ocr-fields.md, the paragraph of Workflow
// #506 S5; contracts/business-identity-consensus.md, "A check that stands for a number"), the
// recognition pack's half. A declared word reads its number on a layout's `ocr_integer` feature
// and on a value-test side, and a word nobody declared stays unread; a card whose check of the
// same card passed reads the number the check stands for at the check's confidence, its text not
// read, while a card whose check did not pass, or that carries none, reads its text; the entries
// are judged in their order; and each rule refuses its member. A scripted OCR provider answers
// each region with its own text on a blank neutral frame; every text is made up.

use crate::*;
use actingcommand_contract::{
    CandidateFeature, CandidateProjection, CandidateRecognitionInput, CandidateUnknownReason,
};
use serde_json::{Value, json};
use std::sync::Mutex;

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FRAME_WIDTH: u32 = 640;
const FRAME_HEIGHT: u32 = 360;
const LAYOUT: &str = "layout/shelf";
/// The made-up word a card shows where its number stands when nothing is left.
const NIL_WORD: &str = "STOCK-NIL";
/// A made-up word nobody declares.
const OTHER_WORD: &str = "OTHER-NIL";
/// The made-up texts the two checks of a card read when their marks are shown.
const STAMP: &str = "STAMP-ON";
const VEIL: &str = "VEIL-ON";

// Each region reads its own text at its own confidence as one block; a region it does not know
// reads no text and no confidence. Every region asked is kept.
struct RegionTexts {
    texts: Vec<(PackRect, String, f32)>,
    asked: Mutex<Vec<PackRect>>,
}

impl fmt::Debug for RegionTexts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RegionTexts")
    }
}

impl RegionTexts {
    fn new(texts: &[(PackRect, &str, f32)]) -> Arc<Self> {
        Arc::new(Self {
            texts: texts
                .iter()
                .map(|(region, text, confidence)| (*region, (*text).to_owned(), *confidence))
                .collect(),
            asked: Mutex::new(Vec::new()),
        })
    }

    // How many times `region` was read.
    fn reads_of(&self, region: PackRect) -> usize {
        self.asked
            .lock()
            .expect("the asked regions")
            .iter()
            .filter(|asked| **asked == region)
            .count()
    }
}

impl VisionProvider for RegionTexts {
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
        self.asked
            .lock()
            .expect("the asked regions")
            .push(request.region);
        let (text, confidence) = self
            .texts
            .iter()
            .find(|(region, _, _)| *region == request.region)
            .map(|(_, text, confidence)| (text.clone(), Some(*confidence)))
            .unwrap_or_default();
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.clone(),
            blocks: vec![OcrProviderTextBlock {
                text,
                rect: request.region,
                confidence,
            }],
            confidence,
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

// The regions of card `slot`: its stamp check, its veil check and its count.
fn stamp(slot: i32) -> PackRect {
    PackRect {
        x: 10 + 200 * slot,
        y: 10,
        width: 60,
        height: 20,
    }
}

fn veil(slot: i32) -> PackRect {
    PackRect {
        x: 10 + 200 * slot,
        y: 70,
        width: 60,
        height: 20,
    }
}

fn count(slot: i32) -> PackRect {
    PackRect {
        x: 10 + 200 * slot,
        y: 40,
        width: 60,
        height: 20,
    }
}

// The provider of a shelf whose regions read `overrides`, and every other region of the three cards
// a text of its own: each check `OFF` (no mark shown), each count `0`.
fn shown(overrides: &[(PackRect, &str, f32)]) -> Arc<RegionTexts> {
    let mut texts = overrides.to_vec();
    for slot in 0..3 {
        texts.extend([
            (stamp(slot), "OFF", 0.9375),
            (veil(slot), "OFF", 0.9375),
            (count(slot), "0", 0.9375),
        ]);
    }
    RegionTexts::new(&texts)
}

fn rect(region: PackRect) -> Value {
    json!({"x": region.x, "y": region.y, "width": region.width, "height": region.height})
}

// An OCR target that passes when its region reads `expected`.
fn ocr_target(id: String, region: PackRect, expected: &str) -> Value {
    json!({
        "type": "ocr", "id": id, "region": rect(region), "languages": ["en"],
        "timeout_ms": 1000, "match_mode": "exact", "expected": [expected],
        "case_sensitive": false, "minimum_confidence": 0.5, "model_ref": "PP-OCRv6_medium",
        "model_sha256": MODEL_SHA256
    })
}

// A pack with a three-card layout: `features` in their order (`stamp` and `veil` are `passed`
// checks, `left` the integer), each card's `stamp`, `veil` and `left` mapped to its own targets,
// but card 2's `stamp` mapped to none.
fn shelf_pack(features: Vec<Value>) -> Value {
    let mut targets = Vec::new();
    let mut slots = Vec::new();
    for slot in 0..3 {
        targets.push(ocr_target(format!("s{slot}/stamp"), stamp(slot), STAMP));
        targets.push(ocr_target(format!("s{slot}/veil"), veil(slot), VEIL));
        targets.push(ocr_target(format!("s{slot}/left"), count(slot), "unused"));
        let mut mapped = json!({"veil": format!("s{slot}/veil"), "left": format!("s{slot}/left")});
        if slot < 2 {
            mapped["stamp"] = json!(format!("s{slot}/stamp"));
        }
        let card = PackRect {
            x: 200 * slot,
            y: 0,
            width: 200,
            height: 100,
        };
        slots.push(json!({"rect": rect(card), "click": rect(card), "targets": mapped}));
    }
    json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": FRAME_WIDTH, "height": FRAME_HEIGHT},
        "targets": targets,
        "candidate_layouts": [{
            "id": LAYOUT, "page_id": "neutral/shelf", "kind": "fixed_slots",
            "features": features, "slots": slots
        }]
    })
}

fn check(name: &str) -> Value {
    json!({"name": name, "value": "passed"})
}

fn left(declared: Value) -> Value {
    json!({"name": "left", "value": "ocr_integer", "integer": declared})
}

// The integer `left` reads: 0..=99, at least 800 milli, with `members` added.
fn integer(members: Value) -> Value {
    let mut declared = json!({"min": 0, "max": 99, "minimum_confidence_milli": 800});
    for (name, member) in members.as_object().into_iter().flatten() {
        declared[name] = member.clone();
    }
    declared
}

fn evaluator(pack: &Value, provider: Arc<RegionTexts>) -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(&pack.to_string())
        .unwrap_or_else(|error| panic!("the pack loads: {}", error.message()));
    RecognitionEvaluator::with_vision_provider(
        pack,
        Arc::new(FsAssetResolver::new(PathBuf::new())),
        provider,
    )
    .unwrap_or_else(|error| panic!("the pack is admitted: {}", error.message()))
}

fn blank() -> Scene {
    Scene::from_rgb8(
        FRAME_WIDTH,
        FRAME_HEIGHT,
        &vec![0; (FRAME_WIDTH * FRAME_HEIGHT * 3) as usize],
    )
    .expect("blank scene")
}

fn project(pack: &Value, provider: Arc<RegionTexts>) -> CandidateProjection {
    let scene = blank();
    evaluator(pack, provider)
        .scene_context(&scene)
        .project_candidates(LAYOUT)
        .unwrap_or_else(|failure| panic!("the shelf projects: {failure}"))
}

// The `left` feature of card `slot`.
fn left_of(projection: &CandidateProjection, slot: usize) -> CandidateFeature {
    projection.candidates()[slot].features["left"].clone()
}

// The one evidence sample's input of card `slot`'s `left`.
fn left_input(projection: &CandidateProjection, slot: usize) -> CandidateRecognitionInput {
    let candidate = format!("{LAYOUT}#{slot:02}");
    let evidence = projection
        .recognition_evidence()
        .iter()
        .find(|evidence| evidence.candidate_id == candidate && evidence.feature == "left")
        .unwrap_or_else(|| panic!("{candidate} carries the evidence of left"));
    assert_eq!(evidence.samples.len(), 1, "{candidate}");
    evidence.samples[0].input.clone()
}

fn integer_of(value: i64, confidence: i64) -> CandidateFeature {
    CandidateFeature::Integer {
        value,
        confidence: Some(confidence),
    }
}

// Why the pack is refused: the refused member's pointer (when the reader names one) and the
// message, from loading the pack or from admitting it.
fn refusal(pack: &Value) -> String {
    let loaded = match load_pack_from_json_str(&pack.to_string()) {
        Ok(loaded) => loaded,
        Err(error) => {
            let pointer = error
                .declaration_issue()
                .map(|issue| issue.field_path.clone())
                .unwrap_or_default();
            return format!("{pointer} {}", error.message());
        }
    };
    match RecognitionEvaluator::with_vision_provider(
        loaded,
        Arc::new(FsAssetResolver::new(PathBuf::new())),
        RegionTexts::new(&[]),
    ) {
        Ok(_) => panic!("the pack is refused: {pack}"),
        Err(error) => error.message().to_owned(),
    }
}

// Rulings 1 and 3: on a layout's integer, a text equal to a declared word is that word's number
// at the text's confidence, the read text kept as the evidence's input; a readable number is read
// as before; a word nobody declared stays out of the domain, as a sold-out word was before.
#[test]
fn s5_r1_a_declared_word_reads_its_number_on_an_integer_feature_and_an_undeclared_one_does_not() {
    let pack = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        left(integer(
            json!({"dictionary": {"words": [{"text": NIL_WORD, "value": 0}]}}),
        )),
    ]);
    let provider = shown(&[
        (count(0), NIL_WORD, 0.875),
        (count(1), "7", 0.9375),
        (count(2), OTHER_WORD, 0.9375),
    ]);
    let projection = project(&pack, provider);

    assert_eq!(left_of(&projection, 0), integer_of(0, 875));
    assert_eq!(
        left_input(&projection, 0),
        CandidateRecognitionInput::Ocr {
            text: NIL_WORD.to_owned(),
            confidence_milli: Some(875),
        },
        "the read text stays verbatim in the evidence"
    );
    assert_eq!(left_of(&projection, 1), integer_of(7, 937));
    assert_eq!(
        left_of(&projection, 2),
        CandidateFeature::Unknown {
            reason: CandidateUnknownReason::OutOfDomain,
            source: None,
        }
    );
}

// Ruling 1 on a value-test side: a text equal to a declared word reads that word's number, so the
// side compares as a number; a word nobody declared leaves the side unread, `invalid`.
#[test]
fn s5_r2_a_declared_word_reads_its_number_on_a_value_test_side() {
    let side = PackRect {
        x: 10,
        y: 10,
        width: 80,
        height: 20,
    };
    let evaluated = |text: &str| {
        let pack = json!({
            "schema_version": "0.7",
            "coordinate_space": {"width": FRAME_WIDTH, "height": FRAME_HEIGHT},
            "targets": [
                ocr_target("ocr/left".to_owned(), side, "unused"),
                {"type": "value_test", "id": "check/values", "op": "eq",
                 "left": {"target_id": "ocr/left", "trim": "whitespace_v1",
                          "value": {"type": "unsigned_integer", "min": 0, "max": 99,
                                    "dictionary": {"words": [{"text": NIL_WORD, "value": 0}]}}},
                 "right": {"const": 0}}
            ]
        });
        let scene = blank();
        evaluator(&pack, RegionTexts::new(&[(side, text, 0.9375)]))
            .evaluate_target(&scene, "check/values")
            .expect("the value test is evaluated")
    };

    let word = evaluated(NIL_WORD);
    assert!(word.passed, "the word reads 0, which equals 0");
    let data = &word.value_test.as_ref().expect("value test evidence").data;
    assert_eq!(data.left.value, Some(0));
    assert_eq!(data.left.raw_text.as_deref(), Some(NIL_WORD));

    let other = evaluated(OTHER_WORD);
    assert!(!other.passed);
    let data = &other.value_test.as_ref().expect("value test evidence").data;
    assert_eq!(data.left.value, None);
    assert_eq!(
        serde_json::to_value(data.left.problem).expect("problem"),
        json!("invalid")
    );
}

// Rulings 2 and 3: a card whose check of the same card passed reads the number the check stands
// for, at the check's confidence, and its count is never read: its evidence's one sample takes the
// check's own value as its input. A card whose check did not pass reads its count; a card that
// carries no such check (its slot maps no target to it, so nothing can judge it) reads its count
// too, the readable number read as before.
#[test]
fn s5_r3_a_card_whose_check_passed_reads_the_declared_number_at_the_checks_confidence() {
    let pack = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        left(integer(
            json!({"when_seen": [{"feature": "stamp", "value": 0}]}),
        )),
    ]);
    let provider = shown(&[
        (stamp(0), STAMP, 0.875),
        (count(0), "##", 0.9375),
        (count(1), "12", 0.9375),
        (count(2), "6", 0.9375),
    ]);
    let projection = project(&pack, provider.clone());

    assert_eq!(left_of(&projection, 0), integer_of(0, 875));
    assert_eq!(
        left_input(&projection, 0),
        CandidateRecognitionInput::Scalar {
            value: Some(CandidateFeature::Boolean {
                value: true,
                confidence: Some(875),
            }),
        }
    );
    assert_eq!(provider.reads_of(count(0)), 0, "the count under the stamp");
    assert_eq!(left_of(&projection, 1), integer_of(12, 937));
    assert_eq!(provider.reads_of(count(1)), 1);
    assert!(
        !projection.candidates()[2].features.contains_key("stamp"),
        "card 2 carries no stamp check"
    );
    assert_eq!(left_of(&projection, 2), integer_of(6, 937));
}

// Ruling 2: the entries are judged in their order, so where both checks of a card pass the first
// entry's number stands, and the count is read where neither does.
#[test]
fn s5_r4_the_entries_are_judged_in_their_order() {
    let provider = || {
        shown(&[
            (stamp(0), STAMP, 0.875),
            (veil(0), VEIL, 0.75),
            (count(0), "##", 0.9375),
            (count(1), "4", 0.9375),
            (count(2), "5", 0.9375),
        ])
    };
    let seen = |first: (&str, u64), second: (&str, u64)| {
        shelf_pack(vec![
            check("stamp"),
            check("veil"),
            left(integer(json!({"when_seen": [
                {"feature": first.0, "value": first.1},
                {"feature": second.0, "value": second.1}
            ]}))),
        ])
    };

    let stamp_first = project(&seen(("stamp", 0), ("veil", 1)), provider());
    assert_eq!(left_of(&stamp_first, 0), integer_of(0, 875));
    let veil_first = project(&seen(("veil", 1), ("stamp", 0)), provider());
    assert_eq!(left_of(&veil_first, 0), integer_of(1, 750));
    for projection in [&stamp_first, &veil_first] {
        assert_eq!(left_of(projection, 1), integer_of(4, 937));
        assert_eq!(left_of(projection, 2), integer_of(5, 937));
    }
}

// Ruling 4: each rule refuses its member: a word outside the range, a text declared twice, words
// beside current_capacity and clock_hms; a check that is no passed feature declared before the
// integer (one after it, the integer itself), a check's number outside the range, checks beside
// current_capacity, more than four checks; and an entry's member the shape does not know.
#[test]
fn s5_r5_validation_refuses_each_rule_at_its_member() {
    let word = |text: &str, value: u64| json!({"text": text, "value": value});
    let words = |entries: Vec<Value>| json!({"dictionary": {"words": entries}});
    let seen = |feature: &str, value: u64| json!({"feature": feature, "value": value});
    let in_order =
        |members: Value| shelf_pack(vec![check("stamp"), check("veil"), left(integer(members))]);
    let mut capacity_words = words(vec![word(NIL_WORD, 0)]);
    capacity_words["format"] = json!("current_capacity");
    let mut clock_words = words(vec![word(NIL_WORD, 0)]);
    clock_words["format"] = json!("clock_hms");
    let mut capacity_seen = json!({"when_seen": [seen("stamp", 0)]});
    capacity_seen["format"] = json!("current_capacity");
    let integer_at = "/candidate_layouts/0/features/2/integer:";
    let beside = "never beside format current_capacity or clock_hms";
    for (case, pack, expected) in [
        (
            "a word outside the range",
            in_order(words(vec![word(NIL_WORD, 100)])),
            (integer_at, "a word stands for a number within min..=max"),
        ),
        (
            "a text declared twice",
            in_order(words(vec![word(NIL_WORD, 0), word(NIL_WORD, 1)])),
            (
                "/candidate_layouts/0/features/2/integer/dictionary/words/1/text",
                "is refused",
            ),
        ),
        (
            "words beside current_capacity",
            in_order(capacity_words),
            (integer_at, beside),
        ),
        (
            "words beside clock_hms",
            in_order(clock_words),
            (integer_at, beside),
        ),
        (
            "a check's number outside the range",
            in_order(json!({"when_seen": [seen("stamp", 100)]})),
            (integer_at, "when_seen names 1..=4 checks"),
        ),
        (
            "checks beside current_capacity",
            in_order(capacity_seen),
            (integer_at, "when_seen names 1..=4 checks"),
        ),
        (
            "five checks",
            in_order(json!({"when_seen": [
                seen("stamp", 0), seen("veil", 0), seen("stamp", 1), seen("veil", 1),
                seen("stamp", 2)
            ]})),
            (integer_at, "when_seen names 1..=4 checks"),
        ),
        (
            "a check declared after the integer",
            shelf_pack(vec![
                check("stamp"),
                left(integer(json!({"when_seen": [seen("veil", 0)]}))),
                check("veil"),
            ]),
            (
                "/candidate_layouts/0/features/1/integer/when_seen/0/feature",
                "a passed feature of the same layout declared before the integer",
            ),
        ),
        (
            "the integer itself",
            in_order(json!({"when_seen": [seen("stamp", 0), seen("left", 0)]})),
            (
                "/candidate_layouts/0/features/2/integer/when_seen/1/feature",
                "a passed feature of the same layout declared before the integer",
            ),
        ),
        (
            "an entry's member the shape does not know",
            in_order(json!({"when_seen": [{"feature": "stamp", "value": 0, "text": "x"}]})),
            (
                "/candidate_layouts/0/features/2/integer/when_seen/0/text",
                "is refused",
            ),
        ),
        (
            "a word's member the shape does not know",
            in_order(words(vec![
                json!({"text": NIL_WORD, "value": 0, "other": 1}),
            ])),
            (
                "/candidate_layouts/0/features/2/integer/dictionary/words/0/other",
                "is refused",
            ),
        ),
    ] {
        let refused = refusal(&pack);
        assert!(
            refused.contains(expected.0) && refused.contains(expected.1),
            "{case}: {refused}"
        );
    }

    // A value-test side's word outside its range and its words beside clock_hms, at their member.
    let side = |value: Value| {
        json!({
            "schema_version": "0.7",
            "coordinate_space": {"width": FRAME_WIDTH, "height": FRAME_HEIGHT},
            "targets": [
                ocr_target("ocr/left".to_owned(), count(0), "unused"),
                {"type": "value_test", "id": "check/values", "op": "parses",
                 "left": {"target_id": "ocr/left", "trim": "whitespace_v1", "value": value}}
            ]
        })
    };
    for (case, value, pointer) in [
        (
            "a side's word outside its range",
            json!({"type": "unsigned_integer", "min": 0, "max": 9,
                   "dictionary": {"words": [word(NIL_WORD, 10)]}}),
            "/targets/1/left/value/dictionary/words/0/value",
        ),
        (
            "a side's words beside clock_hms",
            json!({"type": "unsigned_integer", "min": 0, "max": 9, "format": "clock_hms",
                   "dictionary": {"words": [word(NIL_WORD, 0)]}}),
            "/targets/1/left/value/dictionary/words",
        ),
    ] {
        let refused = refusal(&side(value));
        assert!(refused.contains(pointer), "{case}: {refused}");
    }
}

// Fix round 1, rulings 4 and 5: a word whose text the format already reads as a number and a word
// with a blank at either end are refused, on a layout's integer and on a value-test side (whose
// `whitespace_all_v1` trim refuses a blank anywhere in a word); a reversed range is refused as a
// range, on the integer and on the side, before the words and checks it would put outside it.
#[test]
fn s5_r6_words_that_cannot_be_right_are_refused_and_a_reversed_range_first() {
    let words = |text: &str| json!({"dictionary": {"words": [{"text": text, "value": 0}]}});
    let in_order =
        |members: Value| shelf_pack(vec![check("stamp"), check("veil"), left(integer(members))]);
    let integer_at = "/candidate_layouts/0/features/2/integer";
    for (case, pack, expected) in [
        (
            "a text the format reads as a number",
            in_order(words("12")),
            (
                integer_at,
                "its text one the format does not read as a number",
            ),
        ),
        (
            "a blank before the text",
            in_order(words(" STOCK-NIL")),
            ("/integer/dictionary/words/0/text", "is refused"),
        ),
        (
            "a blank after the text",
            in_order(words("STOCK-NIL ")),
            ("/integer/dictionary/words/0/text", "is refused"),
        ),
        (
            "a reversed range with a check",
            in_order(json!({"min": 5, "max": 1,
                            "when_seen": [{"feature": "stamp", "value": 0}]})),
            (integer_at, "invalid OCR integer bounds or confidence"),
        ),
    ] {
        let refused = refusal(&pack);
        assert!(
            refused.contains(expected.0) && refused.contains(expected.1),
            "{case}: {refused}"
        );
    }

    let side = |trim: &str, value: Value| {
        json!({
            "schema_version": "0.7",
            "coordinate_space": {"width": FRAME_WIDTH, "height": FRAME_HEIGHT},
            "targets": [
                ocr_target("ocr/left".to_owned(), count(0), "unused"),
                {"type": "value_test", "id": "check/values", "op": "parses",
                 "left": {"target_id": "ocr/left", "trim": trim, "value": value}}
            ]
        })
    };
    let side_words = |text: &str, value: u64| {
        json!({"type": "unsigned_integer", "min": 0, "max": 9,
               "dictionary": {"words": [{"text": text, "value": value}]}})
    };
    let text_at = "/targets/1/left/value/dictionary/words/0/text";
    for (case, trim, value, pointer) in [
        (
            "a side's text the format reads as a number",
            "whitespace_v1",
            side_words("7", 0),
            text_at,
        ),
        (
            "a side's blank after the text",
            "whitespace_v1",
            side_words("STOCK-NIL ", 0),
            text_at,
        ),
        (
            "a side's blank inside the text under whitespace_all_v1",
            "whitespace_all_v1",
            side_words("STOCK NIL", 0),
            text_at,
        ),
        (
            "a side's reversed range with a word",
            "whitespace_v1",
            json!({"type": "unsigned_integer", "min": 9, "max": 0,
                   "dictionary": {"words": [{"text": NIL_WORD, "value": 5}]}}),
            "/targets/1/left/value/min",
        ),
    ] {
        let refused = refusal(&side(trim, value));
        assert!(refused.contains(pointer), "{case}: {refused}");
    }
}

// Fix round 1, rulings 1 and 2: a card whose colour check passed (a check whose kind gives no
// confidence) reads the declared number with no confidence, its count never read; its evidence's
// one sample takes the check's own value, with no confidence, as its input. A card that carries no
// such check reads its count.
#[test]
fn s5_r7_a_card_whose_colour_check_passed_reads_the_declared_number_with_no_confidence() {
    let tint = PackRect {
        x: 100,
        y: 10,
        width: 10,
        height: 10,
    };
    let mut pack = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        check("tint"),
        left(integer(
            json!({"when_seen": [{"feature": "tint", "value": 0}]}),
        )),
    ]);
    pack["targets"]
        .as_array_mut()
        .expect("the pack's targets")
        .push(
            json!({"type": "color", "id": "s0/tint", "region": rect(tint),
                     "expected": [0, 0, 0]}),
        );
    pack["candidate_layouts"][0]["slots"][0]["targets"]["tint"] = json!("s0/tint");
    let provider = shown(&[(count(0), "##", 0.9375), (count(1), "3", 0.9375)]);
    let projection = project(&pack, provider.clone());

    assert_eq!(
        left_of(&projection, 0),
        CandidateFeature::Integer {
            value: 0,
            confidence: None,
        }
    );
    assert_eq!(
        left_input(&projection, 0),
        CandidateRecognitionInput::Scalar {
            value: Some(CandidateFeature::Boolean {
                value: true,
                confidence: None,
            }),
        }
    );
    assert_eq!(provider.reads_of(count(0)), 0, "the count under the veil");
    assert_eq!(left_of(&projection, 1), integer_of(3, 937));
}

// Fix round 1, ruling 3 on a card: an entry that names a check an earlier entry names, and one
// whose check reads the integer's own target (a slot maps both names to one target), are refused
// at the entry's feature, each with its reason.
#[test]
fn s5_r8_a_layout_refuses_a_check_named_twice_and_one_that_reads_the_integers_own_target() {
    let seen = |feature: &str, value: u64| json!({"feature": feature, "value": value});
    let twice = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        left(integer(json!({"when_seen": [
            seen("stamp", 0), seen("veil", 1), seen("stamp", 2)
        ]}))),
    ]);
    let refused = refusal(&twice);
    assert!(
        refused.contains("/candidate_layouts/0/features/2/integer/when_seen/2/feature")
            && refused.contains("is named by one entry only"),
        "{refused}"
    );

    let mut own = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        check("same"),
        left(integer(json!({"when_seen": [seen("same", 0)]}))),
    ]);
    own["candidate_layouts"][0]["slots"][1]["targets"]["same"] = json!("s1/left");
    let refused = refusal(&own);
    assert!(
        refused.contains("/candidate_layouts/0/features/3/integer/when_seen/0/feature")
            && refused.contains("reads another target than the integer's own text"),
        "{refused}"
    );
}

// PASSED-CONF test 6 (contracts/selection-graph.md, "Feature values"), on this file's shelf: only a
// template that did not pass carries 1000 less its score. An OCR check carries its read's
// confidence whatever its verdict: card 0's stamp, shown at 0.875, passed at 875, and card 1's,
// which reads `OFF` at 0.9375, did not pass and still carries 937.
#[test]
fn passed_conf_t6_an_ocr_check_that_did_not_pass_keeps_its_reads_confidence() {
    let pack = shelf_pack(vec![
        check("stamp"),
        check("veil"),
        left(integer(json!({}))),
    ]);
    let projection = project(&pack, shown(&[(stamp(0), STAMP, 0.875)]));
    let stamp_of = |slot: usize| projection.candidates()[slot].features["stamp"].clone();

    assert_eq!(
        stamp_of(0),
        CandidateFeature::Boolean {
            value: true,
            confidence: Some(875),
        }
    );
    assert_eq!(
        stamp_of(1),
        CandidateFeature::Boolean {
            value: false,
            confidence: Some(937),
        }
    );
}
