// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-2b-B (`contracts/runtime-config.md`, "An instance's display layout"): an
// instance's own display layout rule is `instance.<id>.display_layout.scale.by`, `.scale.area` and
// `.anchor_area`, per instance only, the words of a game's `display-layout.json`. A configuration
// that names none renders no row and every instance has no rule, so its manifest is the one it
// was; an instance's entry or an instruction sets the three for that instance alone; one or two of
// them alone is `config_value_invalid` (`section_check`) for the first one missing, a word outside
// a key's list `out_of_range`; clearing the instructions leaves the instance with none.

use super::*;
use crate::display_layout::{ANCHOR_AREA, SCALE_AREA, SCALE_BY};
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

fn by_height_on_the_screen() -> InstanceDisplayRule {
    InstanceDisplayRule {
        scale_by: DisplayScaleBy::Height,
        scale_area: Some(DisplayArea::Screen),
        anchor_area: DisplayArea::Screen,
        factor_milli: None,
    }
}

#[test]
fn da2b_b_the_rule_is_per_instance_none_by_default_settable_and_whole() {
    let keys = |instance: &str| {
        [SCALE_BY, SCALE_AREA, ANCHOR_AREA].map(|member| instance_key(instance, member))
    };
    let [by_a, area_a, anchors_a] = keys(INSTANCE_A);
    let ours = |key: &str| key.contains(".display_layout.");

    // None named: no row at all, so the manifest is the one it was, and no instance has a rule.
    let parameters = render(None).expect("the defaults resolve");
    assert!(
        parameters.iter().all(|parameter| !ours(&parameter.key)),
        "{parameters:?}"
    );
    let none = from_file(None);
    none.check(&context())
        .expect("a configuration without it passes");
    assert_eq!(none.display_layout_rule(INSTANCE_A), Ok(None));
    assert_eq!(none.display_layout_rule(INSTANCE_B), Ok(None));
    assert_eq!(
        EffectiveConfig::default().display_layout_rule(INSTANCE_A),
        Ok(None)
    );

    // Instance A's entry names the game file's mapping side: its three rows alone, explicit and
    // settable; B has none.
    let written = json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"});
    let parameters = render(Some(written.clone())).expect("a rule of the file's words");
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
    let explicit = |key: &str, word: &str| {
        (
            key.to_owned(),
            FactScalar::String(word.to_owned()),
            ConfigParameterSource::Explicit,
            true,
        )
    };
    assert_eq!(
        rows,
        [
            explicit(&by_a, "height"),
            explicit(&area_a, "screen"),
            explicit(&anchors_a, "screen"),
        ]
    );
    let set_in_file = from_file(Some(written));
    set_in_file
        .check(&context())
        .expect("an instance's own rule passes");
    assert_eq!(
        set_in_file.display_layout_rule(INSTANCE_A),
        Ok(Some(by_height_on_the_screen()))
    );
    assert_eq!(set_in_file.display_layout_rule(INSTANCE_B), Ok(None));
    let other = from_file(Some(
        json!({"scale": {"by": "width", "area": "safe_area"}, "anchor_area": "safe_area"}),
    ));
    assert_eq!(
        other.display_layout_rule(INSTANCE_A),
        Ok(Some(InstanceDisplayRule {
            scale_by: DisplayScaleBy::Width,
            scale_area: Some(DisplayArea::SafeArea),
            anchor_area: DisplayArea::SafeArea,
            factor_milli: None,
        }))
    );

    // Not whole: the first key missing is refused, at a start's check as in an instruction.
    let partial = from_file(Some(json!({"scale": {"by": "height"}})));
    let refused = partial.check(&context()).expect_err("one key alone");
    assert_refused(
        &refused,
        &area_a,
        ConfigValueProblem::SectionCheck,
        "one key alone",
    );
    // A word outside a key's list, and another type, are refused where the file is rendered.
    let refused = render(Some(
        json!({"scale": {"by": "diagonal", "area": "screen"}, "anchor_area": "screen"}),
    ))
    .expect_err("a word outside the list");
    assert_refused(
        &refused,
        &by_a,
        ConfigValueProblem::OutOfRange,
        "a word outside the list",
    );
    let refused = render(Some(
        json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": 1}),
    ))
    .expect_err("a number");
    assert_refused(
        &refused,
        &anchors_a,
        ConfigValueProblem::WrongType,
        "a number",
    );

    // Through instructions, over no base: the three together set A's rule alone and check the
    // section `instance`; one alone is refused; clearing them leaves A with none.
    let set = [
        change(&by_a, Some(json!("height"))),
        change(&area_a, Some(json!("screen"))),
        change(&anchors_a, Some(json!("screen"))),
    ];
    let applied = none
        .apply(&set, &stamp(), &context())
        .expect("the keys are settable over no base");
    assert!(applied.sections.contains("instance"));
    assert_eq!(
        applied.config.display_layout_rule(INSTANCE_A),
        Ok(Some(by_height_on_the_screen()))
    );
    assert_eq!(applied.config.display_layout_rule(INSTANCE_B), Ok(None));
    let refused = none
        .apply(&set[..1], &stamp(), &context())
        .expect_err("one key alone");
    assert_refused(
        &refused,
        &area_a,
        ConfigValueProblem::SectionCheck,
        "an instruction of one key",
    );
    let cleared = applied
        .config
        .apply(
            &[
                change(&by_a, None),
                change(&area_a, None),
                change(&anchors_a, None),
            ],
            &stamp(),
            &context(),
        )
        .expect("the instructions are cleared");
    assert_eq!(cleared.config.display_layout_rule(INSTANCE_A), Ok(None));
    assert_eq!(cleared.config.value(&by_a), None);
}
