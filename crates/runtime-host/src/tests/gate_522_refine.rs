// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522, since 0.12.198 (the coordinator's rulings of 12-28 on the factor the marks'
//! places give; `contracts/display-adapter.md` section 15, "The factor the marks' places give"): a
//! calibrated instance's run takes that factor where it holds, stores it as any other, and records
//! what became of it, `display_calibration_refined` or `display_calibration_refinement_refused`.
//!
//! The device and the host are #522 C3's (`gate_522_c3`), on a game root of its own: a base of
//! 176x72 on frames of 288x82, and three generated 15x15 marks that declare no anchor, drawn 6/5
//! as large. `first` and `third` lie 150.5 base pixels from the left edge and `second` as far from
//! the right one, so that a factor of 1.2226 puts their middles 184 device pixels from there, and
//! one of 1.2093 182.
//!
//! Since 0.12.199 a mark is found under that factor by its place, though it scores a little below
//! its bar ([`DIPPING`]).

use super::gate_373_nav6::GameRoot;
use super::gate_392_da2a::{HOME, TERMINAL, package_at};
use super::gate_392_da2b_b::failed_terminals;
use super::gate_392_da3::InputRun;
use super::gate_522_c3::Fixture;
use super::*;
use crate::display_calibration::Calibrations;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{FactScalar, RuntimeLifecyclePhase, RuntimePayload};
use serde_json::{Value, json};

const FEATURES: &str = "neutral.test.features";
pub(super) const BASE: (u32, u32) = (176, 72);
pub(super) const FRAME: (u32, u32) = (288, 82);
const SIDE: u32 = 15;
/// Each mark: its picture of 3x3 cells of 5x5 and its base place.
const MARKS: [(&str, [&str; 3], (u32, u32)); 3] = [
    ("first", ["#.#", ".##", "#.."], (143, 8)),
    ("second", ["##.", "..#", ".#."], (18, 49)),
    ("third", [".#.", "#..", "#.#"], (143, 49)),
];

/// Where the marks are drawn, the device pixel of each one's first corner.
pub(super) type Layout = [(u32, u32); 3];
/// All three by 1.2226.
pub(super) const LAID_OUT: Layout = [(175, 10), (95, 54), (175, 54)];
/// `first` and `second` by 1.2093, `third` by 1.2425, 187 from the left edge.
const ONE_APART: Layout = [(173, 10), (97, 54), (178, 54)];
/// All three by 1.1827, their middles 178 device pixels from their edges. Worked out off the
/// repository by a copy of the calibration's arithmetic: the sweep places 1.175, a scale-frame pixel
/// off, under which `second` scores 0.9809; the places give 1.183, a pixel off too, under which it
/// scores 0.9187, the lowest of the three, on its own place.
const DIPPING: Layout = [(169, 8), (101, 54), (169, 54)];

fn cell(picture: [&str; 3], x: u32, y: u32) -> [u8; 3] {
    let white = picture[(y / 5) as usize].as_bytes()[(x / 5) as usize] == b'#';
    [if white { 255 } else { 0 }; 3]
}

fn template(picture: [&str; 3]) -> Vec<u8> {
    let pixels = (0..SIDE)
        .flat_map(|y| (0..SIDE).flat_map(move |x| cell(picture, x, y)))
        .collect();
    Frame::from_pixels(
        SIDE,
        SIDE,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("template")
    .png_for_artifact()
    .expect("PNG")
}

/// The frame of `layout` whose first corner shows the page's colour `page`.
pub(super) fn drawn(layout: Layout, page: [u8; 3]) -> Vec<(usize, [u8; 3])> {
    let of = |from: u32, at: u32| {
        at.checked_sub(from)
            .map(|off| (2 * off + 1) * 5 / 12)
            .filter(|pixel| *pixel < SIDE)
    };
    (0..FRAME.1)
        .flat_map(|y| (0..FRAME.0).map(move |x| (x, y)))
        .map(|(x, y)| {
            if x < 4 && y < 4 {
                return page;
            }
            MARKS
                .into_iter()
                .zip(layout)
                .find_map(|((_, picture, _), (left, top))| {
                    Some(cell(picture, of(left, x)?, of(top, y)?))
                })
                .unwrap_or([128; 3])
        })
        .enumerate()
        .collect()
}

/// The box a recording declares around a crop on one axis: 48 more on each side, held to the base.
fn grown(at: u32, base: u32) -> (u32, u32) {
    let from = at.saturating_sub(48);
    (from, (at + SIDE + 48).min(base) - from)
}

pub(super) fn root(temp: &TempDir) -> PathBuf {
    let mut root = GameRoot::new(temp.path());
    let templates = MARKS.map(|(id, _, at)| {
        let ((x, width), (y, height)) = (grown(at.0, BASE.0), grown(at.1, BASE.1));
        json!({"id": id, "template": format!("assets/{id}.png"),
               "region": {"mode": "rect",
                          "rect": {"x": x, "y": y, "width": width, "height": height}}})
    });
    let light = json!({"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}});
    root.pack(
        FEATURES,
        "recognize_only",
        json!({
            "schema_version": "0.6", "task_id": "task", "game": "neutral",
            "server_scope": ["test"], "locale": "en-US", "goal": "measure the three marks",
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "defaults": {"template_threshold": 0.87, "color_max_distance": 0.0,
                         "match_metric": "ccoeff_normed"},
            "verify_templates": templates,
            "color_probes": [
                {"id": "home_light", "region": light, "expected": HOME},
                {"id": "away_light", "region": light, "expected": TERMINAL}
            ],
            "page_rules": {"home": {"required": ["home_light"]},
                           "away": {"required": ["away_light"]}},
            "entry_page": "away", "target_page": "home",
            "operations": [{"id": "return", "from": "away", "to": "home",
                            "click": {"kind": "point", "x": 1, "y": 0},
                            "unguarded_trusted_coordinate": true, "retryable": false}]
        }),
    )
    .bundle();
    let game = root.root.join("neutral");
    let assets = game.join(FEATURES).join("resources/operations/task/assets");
    fs::create_dir_all(&assets).expect("assets");
    for (id, picture, _) in MARKS {
        fs::write(assets.join(format!("{id}.png")), template(picture)).expect("template file");
    }
    let marks = MARKS.map(|(id, ..)| id);
    for (file, value) in [
        (
            "pages.json",
            json!({"schema_version": "actingcommand.pages.v1", "game": "neutral",
                   "features": [FEATURES],
                   "pages": [{"id": "home", "kind": "page"}, {"id": "away", "kind": "page"}]}),
        ),
        (
            "display-calibration.json",
            json!({"schema_version": "actingcommand.display-calibration.v1", "game": "neutral",
                   "pages": [{"page": "home", "marks": marks}]}),
        ),
    ] {
        fs::write(
            game.join(file),
            serde_json::to_vec(&value).expect("root JSON"),
        )
        .expect("root file");
    }
    root.root
}

/// [`root`] whose mark `second` has the bar `threshold`.
fn root_with_a_bar(threshold: f64) -> impl FnOnce(&TempDir) -> PathBuf {
    move |temp| {
        let packages = root(temp);
        let path = packages
            .join("neutral")
            .join(FEATURES)
            .join("resources/operations/task/task.json");
        let bytes = fs::read(&path).expect("the feature package's task");
        let mut task: Value = serde_json::from_slice(&bytes).expect("task JSON");
        assert_eq!(task["verify_templates"][1]["id"], "second");
        task["verify_templates"][1]["threshold"] = json!(threshold);
        fs::write(&path, serde_json::to_vec(&task).expect("task JSON")).expect("task file");
        packages
    }
}

/// A run on frames of `layout`, `page` shown until its first input.
fn run(fixture: &Fixture, layout: Layout, page: [u8; 3]) -> InputRun {
    fixture.run_drawn(FRAME, &package_at(BASE.0, BASE.1), move |_, inputs| {
        drawn(layout, if inputs == 0 { page } else { TERMINAL })
    })
}

/// Whether `outcome` says what became of a factor the marks' places gave.
fn of_the_places(outcome: &Outcome) -> bool {
    [
        "display_calibration_refined",
        "display_calibration_refinement_refused",
    ]
    .contains(&outcome.code().as_str())
}

/// The records of the factors the marks' places gave, in order: what was observed, each an Info
/// record of the run, and none of the three record types a list of failures is made of
/// (`actinglab diagnose`).
#[track_caller]
pub(super) fn records(fixture: &Fixture) -> Vec<Outcome> {
    let events = fixture
        .host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger");
    let failures = [
        EventType::RuntimeFailed,
        EventType::CommandRejected,
        EventType::PolicyExecutionRecorded,
    ];
    assert!(
        !events.iter().any(|event| {
            failures.contains(&event.event_type())
                && event.payload().outcome().is_some_and(of_the_places)
        }),
        "neither is a failure"
    );
    events
        .iter()
        .filter_map(|event| {
            let EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) = event.payload()
            else {
                return None;
            };
            let RuntimeLifecyclePhase::DeviceStateObserved { outcome } = payload.phase() else {
                return None;
            };
            if !of_the_places(&outcome) {
                return None;
            }
            assert_eq!(event.severity(), EventSeverity::Info);
            assert!(event.links().run_id().is_some(), "under the run's links");
            Some(outcome)
        })
        .collect()
}

/// The one record of a factor the marks' places gave ([`records`]).
#[track_caller]
fn recorded(fixture: &Fixture) -> Outcome {
    let records = records(fixture);
    let [record] = records.as_slice() else {
        panic!("one record of the places' factor: {records:?}")
    };
    record.clone()
}

fn number(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(Value::as_u64)
}

/// The factor and the distance of the one stored row.
#[track_caller]
fn stored(fixture: &Fixture) -> (i64, i64) {
    let written = fixture.written();
    let [record] = written.as_slice() else {
        panic!("one publication: {written:?}")
    };
    let FactContent::Inline {
        value: ContractFactValue::RecordList(rows),
    } = &record.content
    else {
        panic!("inline record_list")
    };
    let [_, row] = rows.as_slice() else {
        panic!("one row: {rows:?}")
    };
    // Its reader takes a row of the members every calibration writes, and no other.
    assert!(Calibrations::read(&record.content).is_ok(), "{row:?}");
    let (FactScalar::Integer(factor), FactScalar::Integer(off)) =
        (&row["factor_milli"], &row["misplaced_px"])
    else {
        panic!("whole numbers: {row:?}")
    };
    (*factor, *off)
}

/// The sweep places a factor several pixels out of place, which until 0.12.198 ended the run
/// `calibration_misplaced`. The places give 1.222: the run verifies it on its second frame, stores
/// it, maps its input by it, and records both factors.
#[test]
fn refine_a_run_takes_stores_and_records_the_factor_of_the_marks_places() {
    let fixture = Fixture::on_root(root);
    let run = run(&fixture, LAID_OUT, HOME);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_eq!(run.inputs.len(), 1);
    let (factor, off) = stored(&fixture);
    assert!((1220..=1224).contains(&factor), "{factor}");
    assert!(off <= 1, "{off}");
    let map = run.geometry[0].display_map.expect("the stored factor");
    assert_eq!(
        i64::from(map.scale_num) * 1000,
        i64::from(map.scale_den) * factor
    );

    let record = recorded(&fixture);
    assert_eq!(record.code().as_str(), "display_calibration_refined");
    assert_eq!(record.value("page_id"), Some(&json!("home")), "{record:?}");
    assert_eq!(
        number(&record, "refined_factor_milli"),
        u64::try_from(factor).ok(),
        "{record:?}"
    );
    assert_eq!(
        number(&record, "refined_misplaced_px"),
        u64::try_from(off).ok(),
        "{record:?}"
    );
    assert!(
        number(&record, "misplaced_px").is_some_and(|off| off > 2),
        "{record:?}"
    );
    assert_ne!(
        number(&record, "factor_milli"),
        number(&record, "refined_factor_milli"),
        "{record:?}"
    );
    fixture.host.close().expect("close");
}

/// `third` lies apart from the other two: under the factor of the places it is 3 pixels off, where
/// the placed factor has none farther than 2. The placed one is verified and stored as before,
/// beside a record of the other and why it was refused.
#[test]
fn refine_a_factor_no_nearer_is_recorded_and_the_placed_one_is_stored() {
    let fixture = Fixture::on_root(root);
    let run = run(&fixture, ONE_APART, HOME);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let (factor, off) = stored(&fixture);
    assert_eq!(off, 2);
    let record = recorded(&fixture);
    assert_eq!(
        record.code().as_str(),
        "display_calibration_refinement_refused"
    );
    assert_eq!(
        record.value("display_problem"),
        Some(&json!("calibration_misplaced")),
        "{record:?}"
    );
    assert_eq!(
        number(&record, "factor_milli"),
        u64::try_from(factor).ok(),
        "{record:?}"
    );
    assert_eq!(number(&record, "misplaced_px"), Some(2), "{record:?}");
    assert_eq!(
        number(&record, "refined_misplaced_px"),
        Some(3),
        "{record:?}"
    );
    fixture.host.close().expect("close");
}

/// One picture and two bars of `second`, which scores 0.9187 at its place under the factor of the
/// places and reaches either bar under the placed one. 0.020 below its bar it is found and the run
/// stores that factor, 1183; 0.056 below it is not, `calibration_unmatched`, and the run stores the
/// placed one, 1175, as before. Either record names the score.
#[test]
fn refine_a_mark_a_little_below_its_bar_is_found_by_its_place_and_one_far_below_is_not() {
    for (bar, code, problem, factor) in [
        (0.939, "display_calibration_refined", None, 1183),
        (
            0.975,
            "display_calibration_refinement_refused",
            Some("calibration_unmatched"),
            1175,
        ),
    ] {
        let fixture = Fixture::on_root(root_with_a_bar(bar));
        let run = run(&fixture, DIPPING, HOME);
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Completed,
            "{bar}: {:?}",
            run.receipt
        );
        assert_eq!(stored(&fixture), (factor, 1), "{bar}");
        let record = recorded(&fixture);
        assert_eq!(record.code().as_str(), code, "{record:?}");
        assert_eq!(
            record.value("display_problem").and_then(Value::as_str),
            problem,
            "{record:?}"
        );
        for (key, value) in [
            ("factor_milli", Some(1175)),
            ("misplaced_px", Some(1)),
            ("refined_factor_milli", Some(1183)),
            ("refined_misplaced_px", problem.is_none().then_some(1)),
            ("refined_score_milli", Some(918)),
        ] {
            assert_eq!(number(&record, key), value, "{key}: {record:?}");
        }
        fixture.host.close().expect("close");
    }
}

/// The other page shows: the factor of the places finds the marks and not the page. The run fails
/// as before 0.12.198, `calibration_misplaced` told of the placed candidate, sends nothing and
/// stores nothing; its record says what was tried and why it was refused.
#[test]
fn refine_a_factor_the_page_does_not_verify_leaves_the_failure_as_it_was() {
    let fixture = Fixture::on_root(root);
    let run = run(&fixture, LAID_OUT, TERMINAL);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    fixture.assert_no_input_or_write(&run);
    let record = recorded(&fixture);
    assert_eq!(
        record.code().as_str(),
        "display_calibration_refinement_refused"
    );
    assert_eq!(
        record.value("display_problem"),
        Some(&json!("calibration_unverified")),
        "{record:?}"
    );
    // The page's colour kept it from being recognised, which the failure, not of that, cannot say.
    assert_eq!(
        record.value("unmet_target_id"),
        Some(&json!("home_light")),
        "{record:?}"
    );
    assert_eq!(
        record.value("unmet_target_problem"),
        Some(&json!("color_mismatch")),
        "{record:?}"
    );
    let terminals = failed_terminals(&fixture.host);
    let [failure] = terminals.as_slice() else {
        panic!("one failure record: {terminals:?}")
    };
    assert_eq!(
        failure.value("display_problem"),
        Some(&json!("calibration_misplaced")),
        "{failure:?}"
    );
    for key in ["page_id", "factor_milli", "misplaced_px"] {
        assert!(failure.value(key).is_some(), "{key}: {failure:?}");
        assert_eq!(failure.value(key), record.value(key), "{key}");
    }
    for key in ["refined_factor_milli", "unmet_target_id"] {
        assert_eq!(failure.value(key), None, "{key}: {failure:?}");
    }
    fixture.host.close().expect("close");
}
