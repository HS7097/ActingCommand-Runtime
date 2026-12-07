// SPDX-License-Identifier: AGPL-3.0-only

// PASSED-CONF test 5 (contracts/resource-readings.md, "List readings", the record's
// `confidence_milli`; contracts/selection-graph.md, "Feature values"), the kernel's half: a list
// whose column is a template's `passed` feature. A card whose template did not pass, its score
// far below the line, is a sure "no", so the list's confidence is no longer pulled down by it: it
// is the lowest of the other features the rows read, the names'.
//
// The shelf is a frame one pixel high, five pixels a card: the card's name on its first pixel, read
// by a scripted OCR provider (its red level names it) at 0.9375 (937 milli), and its mark on the
// next four, a 4 x 1 template of black and white that either shows there or not (all black, a
// score of 0 against the line 0.9). Every name is made up.

use super::*;
use crate::contained_task::list_reading::{ListRead, list_rows_of};
use crate::contained_task::scan::ListPosition;
use actingcommand_contract::{CandidateFeature, FactScalar};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    AssetResolver, NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    OcrProviderTextBlock, RecognitionPackError, RecognitionPackResult, VisionProviderError,
    VisionProviderErrorCode, load_pack_from_json_str,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const CARDS: usize = 3;
const CARD_WIDTH: usize = 5;
const WIDTH: u32 = 15;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const LAYOUT: &str = "layout/shelf";
const MARK_PATH: &str = "assets/mark.png";
const NAMES: [&str; CARDS] = ["alpha", "bravo", "charlie"];
const MEMBERS: [&str; CARDS] = ["member.a", "member.b", "member.c"];
// The red level of the first name; each next name one more.
const NAME_LEVEL: u8 = 10;
// The confidence every name is read at, and as milli.
const NAME_CONFIDENCE: f32 = 0.9375;
const NAME_MILLI: u16 = 937;
// The mark, as it shows on a card: black and white by turns.
const MARK: [[u8; 3]; 4] = [[0, 0, 0], [255, 255, 255], [0, 0, 0], [255, 255, 255]];

// Reads a card's name from the pixel its region starts on, at `NAME_CONFIDENCE`, as one block over
// the region; a level no name has reads as nothing.
#[derive(Debug)]
struct Names;

impl VisionProvider for Names {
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
        let start = usize::try_from(request.region.x).expect("a region on the frame") * 3;
        let level = request.frame.rgb8_pixels[start];
        let text = level
            .checked_sub(NAME_LEVEL)
            .and_then(|name| NAMES.get(usize::from(name)).copied())
            .unwrap_or("")
            .to_owned();
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.clone(),
            blocks: vec![OcrProviderTextBlock {
                text,
                rect: request.region,
                confidence: Some(NAME_CONFIDENCE),
            }],
            confidence: Some(NAME_CONFIDENCE),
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

// The mark's template, 4 x 1.
fn mark_png() -> Vec<u8> {
    Frame::from_pixels(
        4,
        1,
        MARK.concat(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("mark frame")
    .png_for_artifact()
    .expect("mark PNG")
}

// The pack's one asset, the mark's template.
#[derive(Debug)]
struct MarkAsset;

impl AssetResolver for MarkAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == MARK_PATH {
            Ok(mark_png())
        } else {
            Err(RecognitionPackError::fatal(format!(
                "the fixture has no asset '{path}'"
            )))
        }
    }
}

fn region(x: usize, width: usize) -> Value {
    json!({"x": x, "y": 0, "width": width, "height": 1})
}

// The shelf's pack: each card's name (an OCR target) and mark (a template target at the line 0.9),
// and the layout whose cards carry the identity `member` and the check `marked`.
fn pack() -> Value {
    let mut targets = Vec::new();
    let mut slots = Vec::new();
    for card in 0..CARDS {
        let at = CARD_WIDTH * card;
        targets.extend([
            json!({"type": "ocr", "id": format!("card{card}/name"), "region": region(at, 1),
                   "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
                   "expected": ["unused"], "case_sensitive": false, "minimum_confidence": 0.5,
                   "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}),
            json!({"type": "template", "id": format!("card{card}/mark"),
                   "template_path": MARK_PATH, "region": region(at + 1, 4), "threshold": 0.9}),
        ]);
        let mapped = json!({"member": format!("card{card}/name"),
                            "marked": format!("card{card}/mark")});
        let slot = region(at, CARD_WIDTH);
        slots.push(json!({"rect": slot, "click": slot, "targets": mapped}));
    }
    let entries = NAMES
        .iter()
        .zip(MEMBERS)
        .map(|(name, id)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": targets,
        "candidate_layouts": [{
            "id": LAYOUT, "page_id": "neutral/shelf", "kind": "fixed_slots",
            "features": [
                {"name": "member", "value": "identity", "identity": {
                    "entries": entries,
                    "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                    "minimum_margin": 1, "minimum_confidence_milli": 800}}},
                {"name": "marked", "value": "passed"}
            ],
            "slots": slots
        }]
    })
}

// The shelf whose card k shows its name and, where `marked[k]`, its mark.
fn shelf(marked: [bool; CARDS]) -> Scene {
    let mut pixels = vec![0_u8; WIDTH as usize * 3];
    for (card, shown) in marked.into_iter().enumerate() {
        let at = CARD_WIDTH * card * 3;
        pixels[at] = NAME_LEVEL + u8::try_from(card).expect("a card");
        if shown {
            pixels[at + 3..at + 15].copy_from_slice(&MARK.concat());
        }
    }
    Scene::from_rgb8(WIDTH, 1, &pixels).expect("scene")
}

fn row(member: &str, marked: bool) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        ("id".to_owned(), FactScalar::String(member.to_owned())),
        ("marked".to_owned(), FactScalar::Boolean(marked)),
    ])
}

// Test 5: the first card shows its mark, the other two do not, their template's score 0. The two
// are a "no" at 1000 each, the first a "yes" at its score, so the list of the three cards, its
// column `marked`, is whole at the names' 937, the lowest of the other features the rows read,
// where a "no" at its own score would have made it 0.
#[test]
fn passed_conf_t5_a_list_column_of_missed_templates_no_longer_pulls_the_list_down() {
    let evaluator = RecognitionEvaluator::with_vision_provider(
        load_pack_from_json_str(&pack().to_string()).expect("recognition pack"),
        Arc::new(MarkAsset),
        Arc::new(Names),
    )
    .expect("recognition evaluator");
    let scene = shelf([true, false, false]);
    let projection = evaluator
        .scene_context(&scene)
        .project_candidates(LAYOUT)
        .unwrap_or_else(|failure| panic!("the shelf projects: {failure}"));
    let marked = |card: usize| projection.candidates()[card].features["marked"].clone();
    assert!(
        matches!(marked(0), CandidateFeature::Boolean { value: true, .. }),
        "{:?}",
        marked(0)
    );
    for card in 1..CARDS {
        assert_eq!(
            marked(card),
            CandidateFeature::Boolean {
                value: false,
                confidence: Some(1000),
            },
            "card {card}"
        );
    }

    let list = list_rows_of(
        projection
            .candidates()
            .iter()
            .map(|candidate| ListPosition::Row(&candidate.features)),
        "member",
        "id",
        &[("marked".to_owned(), "marked".to_owned())],
    )
    .expect("the rows");
    match list {
        ListRead::Whole(whole) => {
            assert_eq!(
                whole.rows,
                vec![
                    row(MEMBERS[0], true),
                    row(MEMBERS[1], false),
                    row(MEMBERS[2], false)
                ]
            );
            assert_eq!(whole.confidence_milli, NAME_MILLI);
        }
        other => panic!("a whole list, got {other:?}"),
    }
}
