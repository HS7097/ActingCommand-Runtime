// SPDX-License-Identifier: AGPL-3.0-only

// #517 BRIEF (the coordinator's work order of 12-16; contracts/contained-page-observation.md,
// "The brief"): `observe --capture --brief` answers {instance, page, matched, frame, tap, gone,
// text, omitted, truncated, projection, warnings}; the whole line actinglab prints for it, its
// `outcome` included (the coordinator's ruling of 12-16, point 1), is at most 2048 bytes.
//
// - A printed line exactly at its bound is answered whole (its members alone are shorter); one
//   byte more cuts the last text, counted in `omitted`, `truncated` true, and every identity member
//   kept.
// - Cuts take `text` from its end first, then `gone`, then `tap`, the fewest that fit.
// - A name over 40 bytes is cut at a character boundary (a three-byte character included).
// - A rectangle is in the device's pixels: on a display of the base's size as it is, on a pure
//   scale (1920x1080 for 1280x720) and on a translation's scale frame (1281x720 on 1334x750; 1560x720
//   on itself) rounded outward as the display adapter rounds a projection box; every value worked
//   out by hand in its comment.
// - `--brief` with `--fields`, `--verbose` (the verb's or actinglab's global), `--pretty`,
//   `--with-frame`, `--preview` or `--record` is `validation_failed` naming it `conflicting`, and
//   with a saved scene it is refused by the path's read list; without `--brief` those flags are no
//   conflict of it, so every other line is as before.
// - A pin not released is a warning of a line that stands; each pin known is sent once.
//
// The pins of a request's frames found and released through a sealed Runtime host are
// `runtime_capture_backend::tests::brief_517_every_frame_one_request_took_has_its_lab_pin_released`;
// those of a real `observe --capture --brief` (`ObserveContainedPage`) on a Runtime host are
// `tests::gate_392_da2b_c1b::brief_517_a_real_observation_releases_as_many_lab_pins_as_it_took`.

use super::*;
use actingcommand_contract::page_projection::{
    self as shared, ActionKey, ElementInput, ElementResolution, ElementRole, FieldInput,
    FrameIdentity, MissingTarget, Privacy, ProjectionInput,
};

/// The package's base.
const BASE: (u32, u32) = (1280, 720);
const PAGE: &str = "page_one";
const INSTANCE: &str = "neutral.instance";
const SEQUENCE: u64 = 4242;

/// What one recognised page holds: its elements, the targets it misses and its value entries.
#[derive(Default)]
struct Page {
    elements: Vec<ElementInput>,
    missing: Vec<MissingTarget>,
    fields: Vec<FieldInput>,
}

/// `page` projected by the shared owner on a frame of `frame` size: the package's base, or a
/// translation's scale frame.
fn projected(frame: (u32, u32), page: Page) -> PageProjection {
    let mut targets = vec!["unseen".to_owned()];
    for id in page
        .missing
        .iter()
        .map(|missing| missing.id.clone())
        .chain(page.fields.iter().map(|field| field.target_id.clone()))
    {
        if !targets.contains(&id) {
            targets.push(id);
        }
    }
    let navigation = page
        .elements
        .iter()
        .map(|element| json!({"id": element.action.resource_id, "from_page": PAGE}))
        .collect::<Vec<_>>();
    let catalog = shared::ProjectionCatalog::from_resources(
        &json!({
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "targets": targets.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()
        }),
        &json!({"pages": [{"id": PAGE}]}),
        &json!({ "navigation": navigation }),
    )
    .expect("the page's catalog");
    let metadata = shared::VerifiedProjectionMetadata::unannotated(catalog);
    let input = ProjectionInput {
        frame: FrameIdentity {
            kind: shared::FrameKind::Artifact,
            sha256: "5f0c".repeat(16),
            width: frame.0,
            height: frame.1,
        },
        matched_pages: vec![PAGE.to_owned()],
        elements: page.elements,
        missing: page.missing,
        fields: page.fields,
    };
    let projection = if frame == BASE {
        shared::project(input, &metadata)
    } else {
        shared::project_observation_on_scale_frame(input, &metadata, true, frame)
    };
    projection.expect("the page's projection")
}

fn element(id: &str, label: &str, resolution: ElementResolution) -> ElementInput {
    ElementInput {
        action: ActionKey {
            role: ElementRole::Navigate,
            task_id: String::new(),
            resource_id: id.to_owned(),
            page: Some(PAGE.to_owned()),
        },
        purpose: label.to_owned(),
        source: "navigation".to_owned(),
        resolution,
    }
}

/// An element recognised whose input is a tap in `rect` (x, y, width, height) of the projection's
/// frame.
fn tap(id: &str, label: &str, rect: (u32, u32, u32, u32)) -> ElementInput {
    let (x, y, width, height) = rect;
    element(
        id,
        label,
        ElementResolution::Declared(shared::Geometry::Tap {
            rect: shared::Rect {
                x,
                y,
                width,
                height,
            },
            point: shared::Point {
                x: x + width / 2,
                y: y + height / 2,
            },
        }),
    )
}

/// An element of the page whose target did not pass: missing.
fn unseen(id: &str, label: &str) -> ElementInput {
    element(
        id,
        label,
        ElementResolution::Target {
            target_id: "unseen".to_owned(),
            passed: false,
            geometry: None,
        },
    )
}

/// An optional target of the page that did not pass.
fn missing(id: &str) -> MissingTarget {
    MissingTarget {
        passed: false,
        id: id.to_owned(),
        role: "optional".to_owned(),
        group_index: None,
        group_satisfied: None,
    }
}

/// The value entry of `target`, an OCR target that read `text`.
fn read(target: &str, text: &str) -> FieldInput {
    FieldInput {
        target_id: target.to_owned(),
        field: None,
        parsed: false,
        raw_text: None,
        value: Some(json!({"evaluations": [{
            "evaluation_index": 0,
            "evaluation": {"kind": "ocr", "passed": true, "ocr": {"text": text}}
        }]})),
        detail: None,
        privacy: None,
    }
}

fn brief(projection: &PageProjection, device: (u32, u32)) -> Value {
    answer(BriefSource {
        instance: INSTANCE,
        projection,
        device,
        sequence: SEQUENCE,
        warnings: Vec::new(),
    })
    .expect("the brief line")
}

/// The bytes of the whole line actinglab prints for the answer `line`, its `outcome` included.
fn bytes(line: &Value) -> usize {
    printed_bytes(line).expect("the printed line")
}

fn names(list: &Value, at: Option<usize>) -> Vec<Value> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|entry| match at {
            Some(index) => entry[index].clone(),
            None => entry.clone(),
        })
        .collect()
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn brief_517_a_line_at_its_bound_is_whole_and_one_byte_more_cuts_the_last_text() {
    let page = |text: &str| Page {
        elements: vec![
            tap("open", "Open", (100, 50, 201, 33)),
            unseen("close", "Close"),
        ],
        missing: vec![missing("badge")],
        fields: vec![read("count", "12"), read("title", text)],
    };
    let empty = bytes(&brief(&projected(BASE, page("")), BASE));
    assert!(
        empty < MIN_PROJECTION_HARD_LIMIT_BYTES,
        "the setup: {empty}"
    );
    let fill = "x".repeat(MIN_PROJECTION_HARD_LIMIT_BYTES - empty);

    let projection = projected(BASE, page(&fill));
    let whole = brief(&projection, BASE);
    assert_eq!(bytes(&whole), MIN_PROJECTION_HARD_LIMIT_BYTES, "{whole}");
    // The bound is the printed line's, its outcome included: the members alone are shorter.
    let printed = crate::cli_module::own_line::success("observe", whole.clone())
        .line
        .expect("the printed line");
    assert_eq!(
        printed.to_string().len(),
        MIN_PROJECTION_HARD_LIMIT_BYTES,
        "{printed}"
    );
    assert!(printed.get("outcome").is_some(), "{printed}");
    assert!(
        whole.to_string().len() < MIN_PROJECTION_HARD_LIMIT_BYTES,
        "{whole}"
    );
    assert_eq!(whole["truncated"], false, "{whole}");
    assert_eq!(whole["omitted"], json!({"tap": 0, "gone": 0, "text": 0}));
    assert_eq!(whole["tap"], json!([["Open", 100, 50, 201, 33]]));
    assert_eq!(whole["gone"], json!(["Close", "badge"]));
    assert_eq!(whole["text"], json!([["count", "12"], ["title", fill]]));
    assert_eq!(whole["instance"], INSTANCE);
    assert_eq!(whole["page"], PAGE);
    assert_eq!(whole["matched"], true);
    assert_eq!(whole["frame"], json!([BASE.0, BASE.1]));
    assert_eq!(
        whole["projection"],
        json!([SEQUENCE, projection.content_sha256[..16]])
    );
    assert_eq!(whole["warnings"], json!([]));

    let projection = projected(BASE, page(&format!("{fill}x")));
    let over = brief(&projection, BASE);
    assert!(bytes(&over) <= MIN_PROJECTION_HARD_LIMIT_BYTES, "{over}");
    assert_eq!(over["truncated"], true, "{over}");
    assert_eq!(over["omitted"], json!({"tap": 0, "gone": 0, "text": 1}));
    assert_eq!(over["text"], json!([["count", "12"]]));
    assert_eq!(over["gone"], whole["gone"]);
    assert_eq!(over["tap"], whole["tap"]);
    for member in ["instance", "page", "matched", "frame", "warnings"] {
        assert_eq!(over[member], whole[member], "{member}");
    }
    assert_eq!(
        over["projection"],
        json!([SEQUENCE, projection.content_sha256[..16]])
    );
}

#[test]
fn brief_517_text_goes_first_then_gone_then_tap_each_from_its_end() {
    // Over the bound by its texts and its missing elements: every text goes, then missing
    // elements from the end, the fewest that fit; every tap stays.
    let gone_names = (0..40)
        .map(|index| format!("gone_{index:02}_{}", "g".repeat(32)))
        .collect::<Vec<_>>();
    let page = Page {
        elements: (0..12)
            .map(|index| {
                let name = format!("tap_{index:02}");
                tap(&name, &name, (10 * index, 10, 8, 8))
            })
            .chain(gone_names.iter().map(|name| unseen(name, name)))
            .collect(),
        missing: Vec::new(),
        fields: (0..3)
            .map(|index| read(&format!("text_{index}"), &"t".repeat(100)))
            .collect(),
    };
    let line = brief(&projected(BASE, page), BASE);
    assert!(bytes(&line) <= MIN_PROJECTION_HARD_LIMIT_BYTES, "{line}");
    assert_eq!(line["truncated"], true);
    assert_eq!(line["omitted"]["text"], 3, "{line}");
    assert_eq!(line["text"], json!([]));
    assert_eq!(line["omitted"]["tap"], 0, "{line}");
    assert_eq!(line["tap"].as_array().map(Vec::len), Some(12));
    let cut = line["omitted"]["gone"].as_u64().expect("a count") as usize;
    assert!(cut > 0, "{line}");
    let kept = &gone_names[..gone_names.len() - cut];
    assert_eq!(
        names(&line["gone"], None),
        json!(kept).as_array().unwrap().clone()
    );
    // The fewest: with the last one cut back the line is over its bound.
    let mut one_more = line.clone();
    one_more["gone"]
        .as_array_mut()
        .unwrap()
        .push(json!(gone_names[kept.len()]));
    one_more["omitted"]["gone"] = json!(cut - 1);
    // Every text was cut, so the line one step before was truncated too.
    one_more["truncated"] = json!(true);
    assert!(bytes(&one_more) > MIN_PROJECTION_HARD_LIMIT_BYTES);

    // Over the bound by its taps alone: taps from the end, the fewest that fit.
    let tap_names = (0..40)
        .map(|index| format!("tap_{index:02}_{}", "p".repeat(33)))
        .collect::<Vec<_>>();
    let page = Page {
        elements: tap_names
            .iter()
            .zip(0u32..)
            .map(|(name, index)| tap(name, name, (30 * index, 100, 20, 20)))
            .collect(),
        ..Page::default()
    };
    let line = brief(&projected(BASE, page), BASE);
    assert!(bytes(&line) <= MIN_PROJECTION_HARD_LIMIT_BYTES, "{line}");
    assert_eq!(line["truncated"], true);
    let cut = line["omitted"]["tap"].as_u64().expect("a count") as usize;
    assert!(cut > 0, "{line}");
    assert_eq!(line["omitted"]["gone"], 0);
    assert_eq!(line["omitted"]["text"], 0);
    let kept = &tap_names[..tap_names.len() - cut];
    assert_eq!(
        names(&line["tap"], Some(0)),
        json!(kept).as_array().unwrap().clone()
    );
    let mut one_more = line.clone();
    let next = kept.len() as u32;
    one_more["tap"].as_array_mut().unwrap().push(json!([
        tap_names[kept.len()],
        30 * next,
        100,
        20,
        20
    ]));
    one_more["omitted"]["tap"] = json!(cut - 1);
    one_more["truncated"] = json!(cut > 1);
    assert!(bytes(&one_more) > MIN_PROJECTION_HARD_LIMIT_BYTES);
}

#[test]
fn brief_517_a_name_over_40_bytes_is_cut_at_a_character_boundary() {
    let forty = "b".repeat(40);
    // Three bytes a character: 60 bytes, cut to 13 characters, 39 bytes.
    let wide = "\u{3042}".repeat(20);
    let page = Page {
        elements: vec![
            tap("first", &"a".repeat(41), (0, 0, 10, 10)),
            tap("second", &forty, (20, 0, 10, 10)),
            tap("third", &wide, (40, 0, 10, 10)),
            unseen("fourth", "Fourth"),
        ],
        missing: vec![missing(&"m".repeat(45))],
        fields: vec![
            read(&"f".repeat(44), "read"),
            FieldInput {
                privacy: Some(Privacy::Personal),
                ..read("secret", "hidden")
            },
        ],
    };
    let line = brief(&projected(BASE, page), BASE);
    assert_eq!(
        names(&line["tap"], Some(0)),
        [
            json!("a".repeat(40)),
            json!(forty),
            json!("\u{3042}".repeat(13))
        ]
    );
    assert_eq!(line["tap"][2][0].as_str().map(str::len), Some(39), "{line}");
    // A missing element by its label, a missing target by its id, a value by its target; a value
    // redacted is named with null.
    assert_eq!(line["gone"], json!(["Fourth", "m".repeat(40)]));
    assert_eq!(
        line["text"],
        json!([["f".repeat(40), "read"], ["secret", null]])
    );
    assert!(!line.to_string().contains("hidden"), "{line}");
}

#[test]
fn brief_517_rectangles_are_device_pixels_on_a_display_of_the_base_or_its_scale() {
    let page = || Page {
        elements: vec![tap("open", "Open", (100, 50, 201, 33))],
        ..Page::default()
    };
    // The base's own size: the identity, the rectangle as it is.
    let line = brief(&projected(BASE, page()), BASE);
    assert_eq!(line["tap"], json!([["Open", 100, 50, 201, 33]]));
    // 1920x1080, a pure scale of 3/2 on both axes, rounded outward: left 100 x 3/2 = 150, top
    // 50 x 3/2 = 75; right 301 x 3/2 = 451.5 up to 452, bottom 83 x 3/2 = 124.5 up to 125: width
    // 452 - 150 = 302, height 125 - 75 = 50.
    let line = brief(&projected(BASE, page()), (1920, 1080));
    assert_eq!(line["tap"], json!([["Open", 150, 75, 302, 50]]));
    assert_eq!(line["frame"], json!([1920, 1080]));
}

#[test]
fn brief_517_rectangles_are_device_pixels_on_a_translations_scale_frame() {
    // 1334x750 by height: the projection's frame is the scale frame 1281x720, 1334/1281 across
    // and 750/720 = 25/24 down, rounded outward: left 640 x 1334 / 1281 = 666.48 down to 666,
    // right 740 x 1334 / 1281 = 770.62 up to 771; top 360 x 25 / 24 = 375, bottom 410 x 25 / 24 =
    // 427.08 up to 428: width 771 - 666 = 105, height 428 - 375 = 53.
    let page = Page {
        elements: vec![tap("open", "Open", (640, 360, 100, 50))],
        ..Page::default()
    };
    let line = brief(&projected((1281, 720), page), (1334, 750));
    assert_eq!(line["tap"], json!([["Open", 666, 375, 105, 53]]));
    assert_eq!(line["frame"], json!([1334, 750]));
    // 1560x720 by height: s is 1, the scale frame is the device frame.
    let page = Page {
        elements: vec![tap("open", "Open", (1400, 600, 100, 50))],
        ..Page::default()
    };
    let line = brief(&projected((1560, 720), page), (1560, 720));
    assert_eq!(line["tap"], json!([["Open", 1400, 600, 100, 50]]));
}

#[test]
fn brief_517_each_switch_it_is_not_given_with_is_a_usage_error() {
    let none = GlobalOptions::default();
    let conflicting = |flag: &str| {
        json!({
            "argument": flag,
            "argument_problem": "conflicting",
            "arguments": [{"argument": flag, "argument_problem": "conflicting"}]
        })
    };
    let lines: [&[&str]; 6] = [
        &["--fields", "page"],
        &["--verbose"],
        &["--pretty"],
        &["--with-frame", "frame.png"],
        &["--preview"],
        &["--record"],
    ];
    for words in lines {
        let flag = words[0];
        let mut line = owned(&["--capture", BRIEF_FLAG]);
        line.extend(owned(words));
        let refused = run_observe(&none, &line).expect_err(flag);
        assert_eq!(refused.code, "validation_failed", "{flag}: {refused}");
        assert_eq!(refused.details, Some(conflicting(flag)), "{flag}");
        // Without the switch they are no conflict of it.
        let mut without = owned(&["--capture"]);
        without.extend(owned(words));
        assert!(
            refuse_conflicts(&none, &FlagArgs::parse_switches(&without, &LAB2_SWITCHES)).is_ok(),
            "{flag}"
        );
    }
    // actinglab's global --verbose too.
    let verbose = GlobalOptions {
        verbose: true,
        ..GlobalOptions::default()
    };
    let refused = run_observe(&verbose, &owned(&["--capture", BRIEF_FLAG]))
        .expect_err("--brief under the global --verbose");
    assert_eq!(refused.code, "validation_failed", "{refused}");
    assert_eq!(refused.details, Some(conflicting("--verbose")));
    // With a saved scene it is not read: the path's read list refuses it.
    let refused = run_observe(&none, &owned(&["--scene", "frame.png", BRIEF_FLAG]))
        .expect_err("--brief on a saved scene");
    assert_eq!(refused.code, "validation_failed", "{refused}");
    let details = refused.details.expect("its details");
    assert_eq!(details["argument"], BRIEF_FLAG);
    assert_eq!(details["argument_problem"], "conflicting");
}

#[test]
fn brief_517_a_pin_not_released_is_a_warning_of_a_line_that_stands() {
    let mut sent = Vec::new();
    let warnings = release_frame_pins(
        vec![
            Ok(1),
            Ok(2),
            Err("its records hold no pin of it".to_owned()),
            Ok(3),
            Ok(4),
        ],
        |frame| {
            sent.push(frame);
            if frame % 2 == 0 {
                Err("the Runtime refused it".to_owned())
            } else {
                Ok(())
            }
        },
    );
    // Each pin known is sent once; the one not known is not sent.
    assert_eq!(sent, [1, 2, 3, 4]);
    assert_eq!(
        warnings,
        [
            "observe_frame_pin_kept (2 frames): the Runtime refused it",
            "observe_frame_pin_kept: its records hold no pin of it",
        ]
    );
    assert!(release_frame_pins(vec![Ok(1), Ok(2)], |_| Ok(())).is_empty());
    let projection = projected(BASE, Page::default());
    let line = answer(BriefSource {
        instance: INSTANCE,
        projection: &projection,
        device: BASE,
        sequence: SEQUENCE,
        warnings: warnings.clone(),
    })
    .expect("the line stands");
    assert_eq!(line["warnings"], json!(warnings));
    assert_eq!(line["page"], PAGE);
    assert_eq!(line["truncated"], false);
}
