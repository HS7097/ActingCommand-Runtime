// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C2b (`contracts/runtime-config.md`, "An instance's display layout", "A factor the
// Runtime finds"; `actingd-config` revision 62; the coordinator's rulings of 12-20 on the first-run
// calibration, items 4, 5 and 9): an instance's rule may leave its factor to the Runtime,
// `instance.<id>.display_layout.scale.by` `calibrated`, with the fifth key
// `instance.<id>.display_layout.calibration.generation`, an integer of 0 to 4294967295, absent 0.
// Under `calibrated` `anchor_area` is required and `scale.area` and the factor are refused; the
// generation is refused under every other word. Each refusal is `config_value_invalid`:
// `section_check` for the first key, in the order `scale.by`, `scale.area`, `anchor_area`,
// `scale.factor_milli`, `calibration.generation`, that is missing or must not be there, a
// generation outside its range `out_of_range`, another type `wrong_type`. The word is the
// configuration's own: `display_layout_rule`, the rule a run maps under as written, has none for it.

use super::*;
use crate::display_layout::{
    ANCHOR_AREA, CALIBRATION_GENERATION, SCALE_AREA, SCALE_BY, SCALE_FACTOR_MILLI,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, DisplayArea, DisplayScaleBy,
    FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const INSTANCE_A: &str = "instance_0123456789abcdef0123456789abcdef";
const INSTANCE_B: &str = "instance_fedcba9876543210fedcba9876543210";
const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

// The rows a start renders from a file whose instance A names `own_a` as its `display_layout`;
// instance B names none.
fn render(own_a: Option<Value>) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if let Some(own_a) = own_a {
        a["display_layout"] = own_a;
    }
    let b = json!({"instance_id": INSTANCE_B, "alias": "node.b"});
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[INSTANCE_A.to_owned(), INSTANCE_B.to_owned()],
        &defaults,
        &json!({"instances": [a, b]}),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(own_a: Option<Value>) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(own_a).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn change(key: &str, value: Option<Value>) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value,
    }
}

fn assert_refused(refused: &ConfigFailure, key: &str, problem: ConfigValueProblem, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), key, "{case}");
    assert_eq!(refused.problem(), Some(problem), "{case}");
}

/// The rule by `calibrated`, its anchors on `anchor_area`, of the generation `generation`.
fn calibrated(anchor_area: DisplayArea, generation: u32) -> InstanceDisplaySetting {
    InstanceDisplaySetting::Calibrated(InstanceCalibratedRule {
        anchor_area,
        generation,
    })
}

/// The entry's `display_layout` by `calibrated`, its anchors on the screen, with `generation` when
/// given.
fn written(generation: Option<Value>) -> Value {
    let mut written = json!({"scale": {"by": "calibrated"}, "anchor_area": "screen"});
    if let Some(generation) = generation {
        written["calibration"] = json!({ "generation": generation });
    }
    written
}

/// Items 4 and 9: in the file a rule by `calibrated` is two rows, `scale.by` and `anchor_area`,
/// explicit and settable, and reads as `calibrated` on the screen of generation 0; with a
/// generation of 7 it is three rows, the generation's among them, and reads with it; 0 and
/// 4294967295 pass, the anchors on the safe area too. It is no rule a run maps under as written
/// (`display_layout_rule` none). -1 and 4294967296 are `out_of_range` and a text `wrong_type` where
/// the file is rendered. A rule of before (by height on the screen) and one by a factor read as
/// before.
#[test]
fn c2b_a_calibrated_rule_reads_from_the_file_with_its_generation() {
    let keys = |instance: &str| {
        [
            SCALE_BY,
            SCALE_AREA,
            ANCHOR_AREA,
            SCALE_FACTOR_MILLI,
            CALIBRATION_GENERATION,
        ]
        .map(|member| instance_key(instance, member))
    };
    let [by_a, _, anchors_a, _, generation_a] = keys(INSTANCE_A);
    let ours = |key: &str| key.contains(".display_layout.");
    let rows = |own_a: Value| {
        render(Some(own_a))
            .expect("a calibrated rule")
            .iter()
            .filter(|parameter| ours(&parameter.key))
            .map(|parameter| {
                (
                    parameter.key.clone(),
                    parameter.value.clone(),
                    parameter.source,
                    parameter.settable,
                )
            })
            .collect::<Vec<_>>()
    };
    let explicit = |key: &str, value: FactScalar| {
        (key.to_owned(), value, ConfigParameterSource::Explicit, true)
    };
    assert_eq!(
        rows(written(None)),
        [
            explicit(&by_a, FactScalar::String("calibrated".to_owned())),
            explicit(&anchors_a, FactScalar::String("screen".to_owned())),
        ]
    );
    assert_eq!(
        rows(written(Some(json!(7)))),
        [
            explicit(&by_a, FactScalar::String("calibrated".to_owned())),
            explicit(&anchors_a, FactScalar::String("screen".to_owned())),
            explicit(&generation_a, FactScalar::Integer(7)),
        ]
    );

    let config = from_file(Some(written(None)));
    config.check(&context()).expect("a calibrated rule passes");
    assert_eq!(
        config.display_layout_setting(INSTANCE_A),
        Ok(Some(calibrated(DisplayArea::Screen, 0)))
    );
    assert_eq!(config.display_layout_rule(INSTANCE_A), Ok(None));
    assert_eq!(config.display_layout_setting(INSTANCE_B), Ok(None));

    for generation in [0_u32, 7, u32::MAX] {
        let config = from_file(Some(written(Some(json!(generation)))));
        config.check(&context()).expect("a generation passes");
        assert_eq!(
            config.display_layout_setting(INSTANCE_A),
            Ok(Some(calibrated(DisplayArea::Screen, generation))),
            "{generation}"
        );
    }
    let safe = from_file(Some(json!({
        "scale": {"by": "calibrated"},
        "anchor_area": "safe_area",
        "calibration": {"generation": 2}
    })));
    safe.check(&context())
        .expect("anchors on the safe area pass");
    assert_eq!(
        safe.display_layout_setting(INSTANCE_A),
        Ok(Some(calibrated(DisplayArea::SafeArea, 2)))
    );

    for (case, generation, problem) in [
        ("-1", json!(-1), ConfigValueProblem::OutOfRange),
        (
            "4294967296",
            json!(4_294_967_296_i64),
            ConfigValueProblem::OutOfRange,
        ),
        ("a text", json!("7"), ConfigValueProblem::WrongType),
    ] {
        let refused = render(Some(written(Some(generation)))).expect_err(case);
        assert_refused(&refused, &generation_a, problem, case);
    }

    let before = InstanceDisplayRule {
        scale_by: DisplayScaleBy::Height,
        scale_area: Some(DisplayArea::Screen),
        anchor_area: DisplayArea::Screen,
        factor_milli: None,
    };
    let by_factor = InstanceDisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: None,
        anchor_area: DisplayArea::Screen,
        factor_milli: Some(2000),
    };
    for (entry, rule) in [
        (
            json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"}),
            before,
        ),
        (
            json!({"scale": {"by": "factor", "factor_milli": 2000}, "anchor_area": "screen"}),
            by_factor,
        ),
    ] {
        let config = from_file(Some(entry));
        config.check(&context()).expect("a rule as written passes");
        assert_eq!(config.display_layout_rule(INSTANCE_A), Ok(Some(rule)));
        assert_eq!(
            config.display_layout_setting(INSTANCE_A),
            Ok(Some(InstanceDisplaySetting::Rule(rule)))
        );
    }
}

/// Item 4, one key short or one too many, at a start's check: `calibrated` without `anchor_area`,
/// with `scale.area`, with the factor, with both (`scale.area` first); a generation under `height`
/// and under `factor`; the generation alone. Each is `section_check` for the key named, and the
/// setting reads as that refusal.
#[test]
fn c2b_a_calibrated_rule_names_its_anchors_and_neither_a_scale_area_nor_a_factor() {
    let key = |member: &str| instance_key(INSTANCE_A, member);
    for (case, written, refused_at) in [
        (
            "calibrated without anchors",
            json!({"scale": {"by": "calibrated"}}),
            ANCHOR_AREA,
        ),
        (
            "calibrated with a scale area",
            json!({"scale": {"by": "calibrated", "area": "screen"}, "anchor_area": "screen"}),
            SCALE_AREA,
        ),
        (
            "calibrated with a factor",
            json!({"scale": {"by": "calibrated", "factor_milli": 2000}, "anchor_area": "screen"}),
            SCALE_FACTOR_MILLI,
        ),
        (
            "calibrated with a scale area and a factor",
            json!({"scale": {"by": "calibrated", "area": "screen", "factor_milli": 2000},
                   "anchor_area": "screen"}),
            SCALE_AREA,
        ),
        (
            "height with a generation",
            json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen",
                   "calibration": {"generation": 1}}),
            CALIBRATION_GENERATION,
        ),
        (
            "factor with a generation",
            json!({"scale": {"by": "factor", "factor_milli": 2000}, "anchor_area": "screen",
                   "calibration": {"generation": 1}}),
            CALIBRATION_GENERATION,
        ),
        (
            "the generation alone",
            json!({"calibration": {"generation": 1}}),
            SCALE_BY,
        ),
    ] {
        let config = from_file(Some(written));
        let refused = config.check(&context()).expect_err(case);
        assert_refused(
            &refused,
            &key(refused_at),
            ConfigValueProblem::SectionCheck,
            case,
        );
        assert_eq!(
            config
                .display_layout_setting(INSTANCE_A)
                .map_err(|refused| refused.config_key().to_owned()),
            Err(key(refused_at)),
            "{case}: the setting"
        );
    }
}

/// Items 4 and 9, through instructions while the Runtime runs: `scale.by` `calibrated` and
/// `anchor_area` in one request over no base set the rule (generation 0) and check the section
/// `instance`; the generation alone, set over it, is taken (3), and so is its largest value; -1
/// and 4294967296 are `out_of_range`, a text `wrong_type`; `calibrated` with the factor in one
/// request is `section_check` for the factor; clearing the three leaves the instance with none.
#[test]
fn c2b_an_instruction_sets_a_calibrated_rule_and_then_its_generation() {
    let key = |member: &str| instance_key(INSTANCE_A, member);
    let none = from_file(None);
    let set = [
        change(&key(SCALE_BY), Some(json!("calibrated"))),
        change(&key(ANCHOR_AREA), Some(json!("screen"))),
    ];
    let applied = none
        .apply(&set, &stamp(), &context())
        .expect("the keys are settable over no base");
    assert!(applied.sections.contains("instance"));
    assert_eq!(
        applied.config.display_layout_setting(INSTANCE_A),
        Ok(Some(calibrated(DisplayArea::Screen, 0)))
    );
    assert_eq!(applied.config.display_layout_setting(INSTANCE_B), Ok(None));

    let generation = |value: Value| [change(&key(CALIBRATION_GENERATION), Some(value))];
    let regenerated = applied
        .config
        .apply(&generation(json!(3)), &stamp(), &context())
        .expect("the generation is settable");
    assert!(regenerated.sections.contains("instance"));
    assert_eq!(
        regenerated.config.display_layout_setting(INSTANCE_A),
        Ok(Some(calibrated(DisplayArea::Screen, 3)))
    );
    let largest = applied
        .config
        .apply(&generation(json!(u32::MAX)), &stamp(), &context())
        .expect("the largest generation");
    assert_eq!(
        largest.config.display_layout_setting(INSTANCE_A),
        Ok(Some(calibrated(DisplayArea::Screen, u32::MAX)))
    );
    for (case, value, problem) in [
        ("-1", json!(-1), ConfigValueProblem::OutOfRange),
        (
            "4294967296",
            json!(4_294_967_296_i64),
            ConfigValueProblem::OutOfRange,
        ),
        ("a text", json!("3"), ConfigValueProblem::WrongType),
    ] {
        let refused = applied
            .config
            .apply(&generation(value), &stamp(), &context())
            .expect_err(case);
        assert_refused(&refused, &key(CALIBRATION_GENERATION), problem, case);
    }

    let with_factor = [
        set[0].clone(),
        set[1].clone(),
        change(&key(SCALE_FACTOR_MILLI), Some(json!(2000))),
    ];
    let refused = none
        .apply(&with_factor, &stamp(), &context())
        .expect_err("a factor");
    assert_refused(
        &refused,
        &key(SCALE_FACTOR_MILLI),
        ConfigValueProblem::SectionCheck,
        "an instruction with a factor",
    );

    let cleared = regenerated
        .config
        .apply(
            &[
                change(&key(SCALE_BY), None),
                change(&key(ANCHOR_AREA), None),
                change(&key(CALIBRATION_GENERATION), None),
            ],
            &stamp(),
            &context(),
        )
        .expect("the instructions are cleared");
    assert_eq!(cleared.config.display_layout_setting(INSTANCE_A), Ok(None));
    assert_eq!(cleared.config.value(&key(CALIBRATION_GENERATION)), None);
}
