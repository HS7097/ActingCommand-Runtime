// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants"; the coordinator's rulings
// of 12-06, items 1 and 8): an evaluator given an instance's template variants reads each template
// from `template_variants/<name>/<template_path>` of the first name whose image of it its resolver
// holds, else from the template's own path; targets that share a template read it alike. With no
// names, or only names that hold no image, it reads and judges byte for byte as an evaluator never
// given any, and asks its resolver for nothing more. The template admission that reads pixels
// reads through the same choice.
//
// A synthetic 64 x 32 frame: at (4, 4) a 16 x 16 icon of four flat quadrants, bright at the top
// left and the bottom right (the variant `phone`'s image), and at (36, 4) a 16 x 16 plate of
// horizontal stripes (the template's own image, which no variant holds). The package's icon
// template is the same quadrants dark at the top left, which the frame's icon does not match;
// `tablet` holds that same image as its variant.

use crate::*;
use serde_json::{Value, json};
use std::sync::Mutex;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 32;
const SIDE: u32 = 16;
const DARK: u8 = 30;
const BRIGHT: u8 = 230;
const ICON: &str = "assets/icon.png";
const PLATE: &str = "assets/plate.png";

/// An image's gray values, row-major, read as equal red, green and blue.
fn quadrants(bright_first: bool) -> impl Fn(u32, u32) -> u8 {
    move |x, y| {
        if ((x < SIDE / 2) == (y < SIDE / 2)) == bright_first {
            BRIGHT
        } else {
            DARK
        }
    }
}

fn stripes(_: u32, y: u32) -> u8 {
    if (y / 2).is_multiple_of(2) {
        DARK
    } else {
        BRIGHT
    }
}

// An uncompressed RGB PNG of one stored deflate block.
fn png(width: u32, height: u32, gray: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut scanlines = Vec::new();
    for y in 0..height {
        scanlines.push(0);
        for x in 0..width {
            scanlines.extend_from_slice(&[gray(x, y); 3]);
        }
    }
    let length = u16::try_from(scanlines.len()).expect("one stored block");
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&length.to_le_bytes());
    zlib.extend_from_slice(&(!length).to_le_bytes());
    zlib.extend_from_slice(&scanlines);
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in &scanlines {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut crc = 0xffff_ffff_u32;
    for byte in kind.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    png.extend_from_slice(&(!crc).to_be_bytes());
}

/// The frame: black, the variant's icon at (4, 4) and the plate at (36, 4).
fn scene() -> Scene {
    let icon = quadrants(true);
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let gray = if (4..4 + SIDE).contains(&x) && (4..4 + SIDE).contains(&y) {
                icon(x - 4, y - 4)
            } else if (36..36 + SIDE).contains(&x) && (4..4 + SIDE).contains(&y) {
                stripes(x - 36, y - 4)
            } else {
                0
            };
            pixels.extend_from_slice(&[gray; 3]);
        }
    }
    Scene::from_rgb8(WIDTH, HEIGHT, &pixels).expect("scene")
}

/// The package's images, and every path an evaluator asked its resolver for, in order: a read
/// as the path, a question whether it holds one as `holds <path>`.
#[derive(Debug)]
struct Assets {
    files: HashMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Assets {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("asked").clone()
    }
}

impl AssetResolver for Assets {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        self.asked.lock().expect("asked").push(path.to_owned());
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| RecognitionPackError::fatal("no such fixture asset"))
    }

    fn contains_asset(&self, path: &str) -> bool {
        self.asked
            .lock()
            .expect("asked")
            .push(format!("holds {path}"));
        self.files.contains_key(path)
    }
}

/// The package's images: the icon template, the plate, and the icon's image under `phone`
/// (`flat_phone`: one gray value instead) and under `tablet`.
fn assets(flat_phone: bool) -> Arc<Assets> {
    let phone = if flat_phone {
        png(SIDE, SIDE, |_, _| 200)
    } else {
        png(SIDE, SIDE, quadrants(true))
    };
    Arc::new(Assets {
        files: HashMap::from([
            (ICON.to_owned(), png(SIDE, SIDE, quadrants(false))),
            (PLATE.to_owned(), png(SIDE, SIDE, stripes)),
            (format!("template_variants/phone/{ICON}"), phone),
            (
                format!("template_variants/tablet/{ICON}"),
                png(SIDE, SIDE, quadrants(false)),
            ),
        ]),
        asked: Mutex::new(Vec::new()),
    })
}

/// The pack: `icon` and `icon_twin` on the icon template, `plate` on the plate, each searched
/// around its image at 0.9 under `ccorr_normed`.
fn evaluator(assets: &Arc<Assets>) -> RecognitionEvaluator {
    let template = |id: &str, path: &str, x: u32| {
        json!({"type": "template", "id": id, "template_path": path,
               "region": {"x": x, "y": 0, "width": 24, "height": 24}, "threshold": 0.9})
    };
    let pack: Value = json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccorr_normed"},
        "targets": [
            template("icon", ICON, 0),
            template("icon_twin", ICON, 0),
            template("plate", PLATE, 32)
        ]
    });
    let pack = load_pack_from_json_str(&pack.to_string()).expect("pack loads");
    let resolver = Arc::clone(assets) as Arc<dyn AssetResolver>;
    RecognitionEvaluator::with_asset_resolver(pack, resolver).expect("evaluator")
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn passed(evaluator: &RecognitionEvaluator, target_id: &str) -> bool {
    evaluator
        .evaluate_target(&scene(), target_id)
        .unwrap_or_else(|error| panic!("{target_id}: {error}"))
        .passed
}

// Given `phone`, the icon and its twin are read from the variant's image and found on the frame
// the template itself does not match; the plate, whose image no variant holds, is read at its own
// path and found. The first name that holds an image wins, whether or not it matches: `absent`
// holds none, `tablet` holds the template's own picture.
#[test]
fn da_v_an_evaluator_given_variants_reads_each_template_from_the_first_that_holds_it() {
    let assets = assets(false);
    let plain = evaluator(&assets);
    assert!(!passed(&plain, "icon"), "the template does not match");
    assert!(passed(&plain, "plate"));

    let phone = plain.clone().with_template_variants(&names(&["phone"]));
    assert_eq!(phone.template_variant("icon"), Some("phone"));
    assert_eq!(phone.template_variant("icon_twin"), Some("phone"));
    assert_eq!(phone.template_variant("plate"), None);
    assert_eq!(phone.template_variant("missing"), None);
    let before = assets.asked().len();
    for target in ["icon", "icon_twin", "plate"] {
        assert!(passed(&phone, target), "{target} under phone");
    }
    assert_eq!(
        assets.asked()[before..],
        [
            format!("template_variants/phone/{ICON}"),
            format!("template_variants/phone/{ICON}"),
            PLATE.to_owned(),
        ],
        "each read through the one choice"
    );

    let later = plain
        .clone()
        .with_template_variants(&names(&["absent", "phone"]));
    assert_eq!(later.template_variant("icon"), Some("phone"));
    assert!(passed(&later, "icon"));
    let first = plain
        .clone()
        .with_template_variants(&names(&["tablet", "phone"]));
    assert_eq!(first.template_variant("icon"), Some("tablet"));
    assert!(!passed(&first, "icon"), "tablet's image is the template's");
    // A later call replaces the table.
    let replaced = phone.with_template_variants(&[]);
    assert_eq!(replaced.template_variant("icon"), None);
    assert!(!passed(&replaced, "icon"));
}

// No names, a name that holds no image and a name that breaks the rule of names: each evaluator
// judges every target and serializes every evaluation byte for byte as the evaluator never given
// variants, reads every template at its own path, and was given no question for the name that
// breaks the rule (the empty list asks nothing at all).
#[test]
fn da_v_without_a_variant_that_holds_an_image_the_evaluator_reads_as_before() {
    let assets = assets(false);
    let plain = evaluator(&assets);
    let shown = scene();
    let judged = |evaluator: &RecognitionEvaluator| {
        ["icon", "icon_twin", "plate"]
            .map(|id| {
                serde_json::to_string(&evaluator.evaluate_target(&shown, id).expect("evaluated"))
                    .expect("serialized")
            })
            .to_vec()
    };
    let before = judged(&plain);
    for given in [names(&[]), names(&["absent"]), names(&["Bad Name"])] {
        let asked = assets.asked().len();
        let other = plain.clone().with_template_variants(&given);
        let questions = assets.asked()[asked..].to_vec();
        if given.is_empty() {
            assert!(questions.is_empty(), "{questions:?}");
        }
        assert!(
            questions.iter().all(|question| !question.contains("Bad")),
            "{questions:?}"
        );
        for id in ["icon", "icon_twin", "plate"] {
            assert_eq!(other.template_variant(id), None, "{given:?} {id}");
        }
        let asked = assets.asked().len();
        assert_eq!(judged(&other), before, "{given:?}");
        assert!(
            assets.asked()[asked..]
                .iter()
                .all(|path| path == ICON || path == PLATE),
            "{given:?}: {:?}",
            &assets.asked()[asked..]
        );
    }
}

// The template admission that reads pixels reads through the same choice: the icon's threshold
// 0.9 clears the floor of the template (flat-field score 792 milli of quadrants 30 and 230), and an
// evaluator given `phone`, whose image there is one flat gray (score 1000 milli), is refused at the
// icon's threshold, while the same package without the name is admitted.
#[test]
fn da_v_the_template_admission_reads_the_variants_images() {
    let assets = assets(true);
    let plain = evaluator(&assets);
    plain
        .admit_template_assets()
        .expect("the templates clear their floors");
    let error = plain
        .clone()
        .with_template_variants(&names(&["phone"]))
        .admit_template_assets()
        .expect_err("the flat variant image is below its floor");
    let issue = error.declaration_issue().expect("a declaration refusal");
    assert_eq!(issue.field_path, "/targets/0/threshold");
    assert_eq!(
        issue.reason,
        actingcommand_contract::ResourceDeclarationReason::InvalidValue
    );
    assert!(
        error.message().contains("flat_score_milli=1000"),
        "{}",
        error.message()
    );
}
