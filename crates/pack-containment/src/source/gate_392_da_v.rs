// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-V (`contracts/package-reference.md`, "Template variants"; the coordinator's
// rulings of 12-06, items 2, 4 and 8): a package's template variants, the files below its
// `resources/template_variants/<name>/`, are admitted with the package, whichever instance it is
// prepared for. A tree that keeps the rules is admitted, and an evaluator given a variant's name
// reads the variant's image; a package without the tree is admitted as before. Each broken rule
// refuses the package with `package_template_variant_invalid` and its own word: `name_invalid` for
// a directory with a capital, `shadows_nothing` for an image at a path that is no template of the
// package, `size_differs` for an image of another height. A variant image that keeps those rules
// and lies below the `ccorr_normed` flat-field floor its template clears is refused with the
// floor's own `resource_declaration_invalid`, its text naming the variant.
//
// A synthetic `neutral` source pack of 16 x 8, server `test`, as LOAD-2's: `home` and `page_b` told
// by a colour probe each, and the verify template `mark/probe`, an 8 x 8 checkerboard of 0 and 255
// (flat-field score 707 milli, so its floor is 757 milli, below the threshold 0.9) searched in the
// left 8 x 8 of the frame.

use super::tests::admission_deadline;
use crate::{
    Containment, ContainmentError, InstanceId, LoadedBundle, PackContainmentCode,
    TemplateVariantProblem,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_recognition_pack::RecognitionTarget;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const WIDTH: u32 = 16;
const HEIGHT: u32 = 8;
const PACKAGE_ID: &str = "neutral.test.variants";
const PROBE: &str = "mark/probe";
const PROBE_ENTRY: &str = "resources/operations/task/assets/probe.png";

// An uncompressed RGB PNG of one stored deflate block.
fn encode_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut scanlines = Vec::new();
    for y in 0..height {
        scanlines.push(0);
        for x in 0..width {
            scanlines.extend_from_slice(&pixel(x, y));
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

// A checkerboard of 0 and 255, `width` by `height`, starting dark at the top left, or bright when
// `inverted`.
fn checkerboard(width: u32, height: u32, inverted: bool) -> Vec<u8> {
    encode_png(width, height, |x, y| {
        if (x + y).is_multiple_of(2) != inverted {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        }
    })
}

fn rect(x: u32, width: u32, height: u32) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": 0, "width": width, "height": height}})
}

// The source pack with its verify template's image.
fn source_entries() -> BTreeMap<String, Vec<u8>> {
    let control = json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": PACKAGE_ID,
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task"
    });
    let probe = |id: &str, expected: [u8; 3]| json!({"id": id, "region": rect(8, 1, 1), "expected": expected});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "DA-V fixture",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0,
                     "match_metric": "ccorr_normed"},
        "color_probes": [probe("home_colour", [0, 0, 255]), probe("page_b_colour", [255, 0, 0])],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "page_b": {"required": ["page_b_colour"]}
        },
        "verify_templates": [{"id": PROBE, "template": "assets/probe.png", "region": rect(0, 8, 8)}],
        "entry_page": "home",
        "target_page": "page_b",
        "operations": [{
            "id": "go", "from": "home", "to": "page_b",
            "click": {"kind": "point", "x": 12, "y": 0},
            "unguarded_trusted_coordinate": true, "retryable": false
        }]
    });
    BTreeMap::from([
        (
            "control.json".to_owned(),
            serde_json::to_vec_pretty(&control).expect("control JSON"),
        ),
        (
            "resources/operations/resources.json".to_owned(),
            br#"{"schema_version":"1.0","resources":[],"resource_count":0}"#.to_vec(),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            serde_json::to_vec_pretty(&task).expect("task JSON"),
        ),
        (PROBE_ENTRY.to_owned(), checkerboard(8, 8, false)),
    ])
}

fn admit(
    containment: &mut Containment,
    entries: BTreeMap<String, Vec<u8>>,
) -> Result<&LoadedBundle, ContainmentError> {
    containment.load_content_entries(
        &InstanceId::new("neutral-da-v").expect("instance"),
        entries,
        false,
        admission_deadline(),
    )
}

// The probe's `template_path` as the pack admitted without variants compiles it, and so the place of
// its image below a variant's directory.
fn probe_template_path() -> String {
    let mut containment = Containment::new();
    let bundle = admit(&mut containment, source_entries())
        .unwrap_or_else(|error| panic!("the pack without variants: {error}"));
    let evaluator = bundle.evaluator().expect("evaluator");
    evaluator
        .pack()
        .targets
        .iter()
        .find_map(|target| match target {
            RecognitionTarget::Template(template) if template.id == PROBE => {
                Some(template.template_path.clone())
            }
            _ => None,
        })
        .expect("the probe is a template target")
}

fn variant_entry(name: &str, template_path: &str) -> String {
    format!("resources/template_variants/{name}/{template_path}")
}

// The source pack with the files `files` added.
fn with_files(files: Vec<(String, Vec<u8>)>) -> BTreeMap<String, Vec<u8>> {
    let mut entries = source_entries();
    entries.extend(files);
    entries
}

// The outcome of a refusal of the package's variants, with its code.
fn variant_refusal(error: &ContainmentError) -> &Outcome {
    match error {
        ContainmentError::LocatedSourceTree { code, outcome } => {
            assert_eq!(
                code.as_str(),
                PackContainmentCode::PackageTemplateVariantInvalid.as_str(),
                "{error}"
            );
            outcome
        }
        other => panic!("not a refusal of the variants: {other}"),
    }
}

fn value(outcome: &Outcome, key: &str) -> Value {
    outcome.value(key).cloned().unwrap_or(Value::Null)
}

// A conforming tree is admitted: two variants of the probe, each an image of its template's size
// (one the checkerboard inverted); an evaluator given a name reads that variant's image, the first
// name that holds one, and without a name reads the template itself. The package without the tree
// is admitted and its probe read at its own path.
#[test]
fn da_v_a_conforming_variant_tree_is_admitted_and_each_name_reads_its_image() {
    let template_path = probe_template_path();
    assert!(
        PROBE_ENTRY.ends_with(&template_path),
        "the probe's image is its template: {template_path}"
    );
    let mut containment = Containment::new();
    let bundle = admit(
        &mut containment,
        with_files(vec![
            (
                variant_entry("phone_a", &template_path),
                checkerboard(8, 8, true),
            ),
            (
                variant_entry("tablet-2", &template_path),
                checkerboard(8, 8, false),
            ),
        ]),
    )
    .unwrap_or_else(|error| panic!("a conforming tree: {error}"));
    let evaluator = bundle.evaluator().expect("evaluator").clone();
    assert_eq!(evaluator.template_variant(PROBE), None);
    let named = |names: &[&str]| {
        evaluator
            .clone()
            .with_template_variants(
                &names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect::<Vec<_>>(),
            )
            .template_variant(PROBE)
            .map(str::to_owned)
    };
    assert_eq!(named(&["phone_a"]), Some("phone_a".to_owned()));
    assert_eq!(named(&["tablet-2", "phone_a"]), Some("tablet-2".to_owned()));
    assert_eq!(named(&["absent", "phone_a"]), Some("phone_a".to_owned()));
    assert_eq!(named(&["absent"]), None);
    assert_eq!(named(&[]), None);

    let mut containment = Containment::new();
    let plain = admit(&mut containment, source_entries())
        .unwrap_or_else(|error| panic!("the pack without variants: {error}"));
    assert_eq!(
        plain
            .evaluator()
            .expect("evaluator")
            .template_variant(PROBE),
        None
    );
}

// Each broken rule refuses the package with its own word, the file's path, the variant's name and
// the package: a directory with a capital, an image at a path that is no template of the package,
// an image of another height.
#[test]
fn da_v_each_broken_rule_of_variants_refuses_the_package_with_its_word() {
    let template_path = probe_template_path();
    let elsewhere = template_path.replace("probe.png", "other.png");
    for (case, path, image, problem, name) in [
        (
            "a capital in the name",
            variant_entry("Phone", &template_path),
            checkerboard(8, 8, true),
            TemplateVariantProblem::NameInvalid,
            "Phone",
        ),
        (
            "an image that stands for no template",
            variant_entry("phone", &elsewhere),
            checkerboard(8, 8, true),
            TemplateVariantProblem::ShadowsNothing,
            "phone",
        ),
        (
            "an image of another height",
            variant_entry("phone", &template_path),
            checkerboard(8, 6, true),
            TemplateVariantProblem::SizeDiffers,
            "phone",
        ),
    ] {
        let mut containment = Containment::new();
        let error = match admit(&mut containment, with_files(vec![(path.clone(), image)])) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        let outcome = variant_refusal(&error);
        assert_eq!(
            value(outcome, "template_variant_problem"),
            json!(problem.as_str()),
            "{case}"
        );
        assert_eq!(value(outcome, "path"), json!(path), "{case}");
        assert_eq!(value(outcome, "template_variant"), json!(name), "{case}");
        assert_eq!(value(outcome, "package_id"), json!(PACKAGE_ID), "{case}");
    }
}

// A variant image of its template's size that is flat (every pixel 200) has the flat-field score
// 1000 milli, so its floor, 1050 milli, is above the threshold 0.9 the checkerboard clears: the
// package is refused with the floor's own code at the threshold in effect, as its template would
// be, the text naming the variant and the score. The same package without it is admitted.
#[test]
fn da_v_a_variant_image_below_its_templates_floor_keeps_the_floors_code() {
    let template_path = probe_template_path();
    let flat = encode_png(8, 8, |_, _| [200, 200, 200]);
    let mut containment = Containment::new();
    let error = match admit(
        &mut containment,
        with_files(vec![(variant_entry("phone", &template_path), flat)]),
    ) {
        Ok(_) => panic!("a flat variant image: admitted"),
        Err(error) => error,
    };
    let ContainmentError::ResourceDeclaration { issue, detail } = &error else {
        panic!("not the floor's refusal: {error}");
    };
    assert_eq!(
        issue.reason,
        actingcommand_contract::ResourceDeclarationReason::InvalidValue,
        "{error}"
    );
    let detail = detail.as_deref().unwrap_or_default();
    assert!(detail.starts_with("template variant 'phone': "), "{detail}");
    assert!(detail.contains("flat_score_milli=1000"), "{detail}");

    let mut containment = Containment::new();
    admit(&mut containment, source_entries())
        .unwrap_or_else(|error| panic!("the pack without the variant: {error}"));
}
