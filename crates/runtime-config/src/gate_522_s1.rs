// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S1 (`contracts/runtime-config.md`, "An instance's display layout"; `actingd-config`
// revision 49; the coordinator's ruling of 12-14, items 2 and 9): an instance's rule may give its
// factor, `instance.<id>.display_layout.scale.by` `factor` with the fourth key
// `instance.<id>.display_layout.scale.factor_milli`, an integer of 1000 to 8000. Under `factor` the
// factor and `anchor_area` are required and `scale.area` is refused; under `height` and `width`
// `scale.area` and `anchor_area` are required and the factor refused. Each refusal is
// `config_value_invalid`: `section_check` for the first key that is missing or must not be there, a
// factor outside its range `out_of_range`, another type `wrong_type`. An instruction sets or clears
// the keys in one request; a rule of before keeps its rows and its reading.

use super::*;
use crate::display_layout::{ANCHOR_AREA, SCALE_AREA, SCALE_BY, SCALE_FACTOR_MILLI};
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

/// The rule by the factor `milli`, its anchors on `anchor_area`.
fn by_factor(milli: u32, anchor_area: DisplayArea) -> InstanceDisplayRule {
    InstanceDisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: None,
        anchor_area,
        factor_milli: Some(milli),
    }
}

/// The entry's `display_layout` by the factor `milli`, its anchors on the screen.
fn written(milli: Value) -> Value {
    json!({"scale": {"by": "factor", "factor_milli": milli}, "anchor_area": "screen"})
}

/// Item 2: in the file a rule by `factor` is three rows, `scale.by`, `anchor_area` and the factor,
/// explicit and settable, and reads as the factor with no scale area; 1000 and 8000 pass, the
/// anchors on the safe area too, and the declaration a run takes of it carries the factor. 999 and
/// 8001 are `out_of_range` and a text `wrong_type` where the file is rendered. A rule of before (by
/// height on the screen) renders and reads as before, its factor none.
#[test]
fn s1_a_rule_by_a_factor_reads_from_the_file_within_1000_to_8000() {
    let keys = |instance: &str| {
        [SCALE_BY, SCALE_AREA, ANCHOR_AREA, SCALE_FACTOR_MILLI]
            .map(|member| instance_key(instance, member))
    };
    let [by_a, _, anchors_a, factor_a] = keys(INSTANCE_A);
    let ours = |key: &str| key.contains(".display_layout.");
    let parameters = render(Some(written(json!(1735)))).expect("a rule by a factor");
    let rows = parameters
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
        .collect::<Vec<_>>();
    let explicit = |key: &str, value: FactScalar| {
        (key.to_owned(), value, ConfigParameterSource::Explicit, true)
    };
    assert_eq!(
        rows,
        [
            explicit(&by_a, FactScalar::String("factor".to_owned())),
            explicit(&anchors_a, FactScalar::String("screen".to_owned())),
            explicit(&factor_a, FactScalar::Integer(1735)),
        ]
    );
    let config = from_file(Some(written(json!(1735))));
    config.check(&context()).expect("a rule by a factor passes");
    assert_eq!(
        config.display_layout_rule(INSTANCE_A),
        Ok(Some(by_factor(1735, DisplayArea::Screen)))
    );
    assert_eq!(config.display_layout_rule(INSTANCE_B), Ok(None));
    let layout = by_factor(1735, DisplayArea::Screen).layout("neutral");
    assert_eq!(
        (layout.scale.by, layout.scale.factor_milli, layout.game),
        (DisplayScaleBy::Factor, Some(1735), "neutral".to_owned())
    );

    for milli in [1000, 8000] {
        let config = from_file(Some(written(json!(milli))));
        config.check(&context()).expect("a bound passes");
        assert_eq!(
            config.display_layout_rule(INSTANCE_A),
            Ok(Some(by_factor(milli, DisplayArea::Screen))),
            "{milli}"
        );
    }
    let safe = from_file(Some(json!({
        "scale": {"by": "factor", "factor_milli": 1735},
        "anchor_area": "safe_area"
    })));
    safe.check(&context())
        .expect("anchors on the safe area pass");
    assert_eq!(
        safe.display_layout_rule(INSTANCE_A),
        Ok(Some(by_factor(1735, DisplayArea::SafeArea)))
    );

    for (case, milli, problem) in [
        ("999", json!(999), ConfigValueProblem::OutOfRange),
        ("8001", json!(8001), ConfigValueProblem::OutOfRange),
        ("a text", json!("1735"), ConfigValueProblem::WrongType),
    ] {
        let refused = render(Some(written(milli))).expect_err(case);
        assert_refused(&refused, &factor_a, problem, case);
    }

    let before = from_file(Some(
        json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"}),
    ));
    before.check(&context()).expect("a rule of before passes");
    assert_eq!(
        before.display_layout_rule(INSTANCE_A),
        Ok(Some(InstanceDisplayRule {
            scale_by: DisplayScaleBy::Height,
            scale_area: Some(DisplayArea::Screen),
            anchor_area: DisplayArea::Screen,
            factor_milli: None,
        }))
    );
}

/// Item 2, one key short or one too many, at a start's check: under `factor` without the factor,
/// without `anchor_area`, or with `scale.area`; under `height` or `width` with the factor; the
/// factor alone. Each is `section_check` for the key named.
#[test]
fn s1_a_rule_by_a_factor_is_whole_and_names_no_scale_area() {
    let key = |member: &str| instance_key(INSTANCE_A, member);
    for (case, written, missing) in [
        (
            "factor without its factor",
            json!({"scale": {"by": "factor"}, "anchor_area": "screen"}),
            SCALE_FACTOR_MILLI,
        ),
        (
            "factor without anchors",
            json!({"scale": {"by": "factor", "factor_milli": 1735}}),
            ANCHOR_AREA,
        ),
        (
            "factor with a scale area",
            json!({"scale": {"by": "factor", "area": "screen", "factor_milli": 1735},
                   "anchor_area": "screen"}),
            SCALE_AREA,
        ),
        (
            "height with a factor",
            json!({"scale": {"by": "height", "area": "screen", "factor_milli": 1735},
                   "anchor_area": "screen"}),
            SCALE_FACTOR_MILLI,
        ),
        (
            "width with a factor",
            json!({"scale": {"by": "width", "area": "safe_area", "factor_milli": 2000},
                   "anchor_area": "safe_area"}),
            SCALE_FACTOR_MILLI,
        ),
        (
            "height without a scale area",
            json!({"scale": {"by": "height", "factor_milli": 1735}, "anchor_area": "screen"}),
            SCALE_AREA,
        ),
        (
            "the factor alone",
            json!({"scale": {"factor_milli": 1735}}),
            SCALE_BY,
        ),
    ] {
        let config = from_file(Some(written));
        let refused = config.check(&context()).expect_err(case);
        assert_refused(
            &refused,
            &key(missing),
            ConfigValueProblem::SectionCheck,
            case,
        );
        assert_eq!(
            config
                .display_layout_rule(INSTANCE_A)
                .map_err(|refused| refused.config_key().to_owned()),
            Err(key(missing)),
            "{case}: the rule"
        );
    }
}

/// Item 2, through instructions over no base: `scale.by` `factor`, the factor and `anchor_area` in
/// one request set the rule and check the section `instance`; without the factor, or with
/// `scale.area` too, the request is refused `section_check`; a factor of 8001 is `out_of_range`;
/// clearing the three leaves the instance with none.
#[test]
fn s1_an_instruction_sets_and_clears_a_rule_by_a_factor_in_one_request() {
    let key = |member: &str| instance_key(INSTANCE_A, member);
    let none = from_file(None);
    let set = [
        change(&key(SCALE_BY), Some(json!("factor"))),
        change(&key(SCALE_FACTOR_MILLI), Some(json!(1735))),
        change(&key(ANCHOR_AREA), Some(json!("screen"))),
    ];
    let applied = none
        .apply(&set, &stamp(), &context())
        .expect("the keys are settable over no base");
    assert!(applied.sections.contains("instance"));
    assert_eq!(
        applied.config.display_layout_rule(INSTANCE_A),
        Ok(Some(by_factor(1735, DisplayArea::Screen)))
    );
    assert_eq!(applied.config.display_layout_rule(INSTANCE_B), Ok(None));

    let without_factor = [set[0].clone(), set[2].clone()];
    let refused = none
        .apply(&without_factor, &stamp(), &context())
        .expect_err("no factor");
    assert_refused(
        &refused,
        &key(SCALE_FACTOR_MILLI),
        ConfigValueProblem::SectionCheck,
        "an instruction without the factor",
    );
    let with_area = [
        set[0].clone(),
        set[1].clone(),
        set[2].clone(),
        change(&key(SCALE_AREA), Some(json!("screen"))),
    ];
    let refused = none
        .apply(&with_area, &stamp(), &context())
        .expect_err("a scale area");
    assert_refused(
        &refused,
        &key(SCALE_AREA),
        ConfigValueProblem::SectionCheck,
        "an instruction with a scale area",
    );
    let too_large = [
        set[0].clone(),
        change(&key(SCALE_FACTOR_MILLI), Some(json!(8001))),
        set[2].clone(),
    ];
    let refused = none
        .apply(&too_large, &stamp(), &context())
        .expect_err("8001");
    assert_refused(
        &refused,
        &key(SCALE_FACTOR_MILLI),
        ConfigValueProblem::OutOfRange,
        "an instruction of 8001",
    );

    let cleared = applied
        .config
        .apply(
            &[
                change(&key(SCALE_BY), None),
                change(&key(SCALE_FACTOR_MILLI), None),
                change(&key(ANCHOR_AREA), None),
            ],
            &stamp(),
            &context(),
        )
        .expect("the instructions are cleared");
    assert_eq!(cleared.config.display_layout_rule(INSTANCE_A), Ok(None));
    assert_eq!(cleared.config.value(&key(SCALE_FACTOR_MILLI)), None);
}
