// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 (the coordinator's rulings of 12-05; Runtime 0.12.137; `runtime-client` 22;
//! `contracts/display-adapter.md` section 11, "The rule in effect"): `DisplayRuleView` answers how
//! the Runtime's own frame gate judges a frame of a size on an instance for a package of a game and
//! a base: where the rule comes from (the game root's declaration, the instance's rule, none) and
//! the kind of the frame's map, or the gate's refusal with its code and `display_problem`.
//!
//! Each test asks it on a Lab host of Workflow #392 DA-2b-C1 (`gate_392_da2b_c1`: one instance
//! whose frames and display are the test's size, the synthetic `neutral` game and its 1280x720
//! package) and then, in the same fixture, has the gate judge a real frame of that size: one
//! `observe --capture` of the package, which reads its frame through the frame gate under the rule
//! a Lab request settles. The two agree: under the identity the observation's projection frame is
//! the device frame and the base; under a pure scale it is the base and the device frame is not;
//! under a translation it is the scale frame, not the base; a frame the gate refuses refuses the
//! observation with the answer's code and word. No clock is read.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_412_b3_s2 as lab;
use super::*;
use actingcommand_contract::{DisplayMapKind, DisplayRuleSource, DisplayRuleView};
use actingcommand_display_adapter::{DisplayCode, DisplayProblem};
use actingcommand_runtime_client::{RuntimeClientResult, VerifiedPageObservation};
use serde_json::Value;

/// How the gate judged a frame: the kind of its map, or its refusal's code and word.
#[derive(Debug, PartialEq, Eq)]
enum Judgement {
    Mapped(DisplayMapKind),
    Refused(String, Option<String>),
}

impl Judgement {
    /// The judgement an answer states.
    fn of(view: &DisplayRuleView) -> Self {
        match (&view.map_kind, &view.unresolved) {
            (Some(kind), None) => Self::Mapped(*kind),
            (None, Some(unresolved)) => {
                Self::Refused(unresolved.code.clone(), unresolved.display_problem.clone())
            }
            _ => panic!("an answer that does not hold together: {view:?}"),
        }
    }

    /// The judgement the gate made of the frame of `device` size the observation `observed` read,
    /// for the base `base`.
    fn observed(
        observed: &RuntimeClientResult<VerifiedPageObservation>,
        device: (u32, u32),
        base: (u32, u32),
    ) -> Self {
        match observed {
            Ok(observation) => {
                let frame = &observation.observation().projection.frame;
                let projected = (frame.width, frame.height);
                if projected != base {
                    Self::Mapped(DisplayMapKind::Translate)
                } else if device == base {
                    Self::Mapped(DisplayMapKind::Identity)
                } else {
                    Self::Mapped(DisplayMapKind::Scale)
                }
            }
            Err(refused) => {
                let outcome = refused
                    .receipt_outcome()
                    .unwrap_or_else(|| panic!("a refusal with the Runtime's outcome: {refused:?}"));
                Self::Refused(
                    outcome.code().as_str().to_owned(),
                    outcome
                        .value(DisplayProblem::VOCABULARY)
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                )
            }
        }
    }
}

/// One fixture: a Lab host of `size` whose instance declares `rule` (and the device model `model`),
/// with the game root declaring by height when `game_root`. Asks `DisplayRuleView` for a frame of
/// `size` and the package's base, then observes the package once: the answer and the gate's
/// judgement of the observation's frame.
fn ask_and_observe(
    name: &str,
    size: (u32, u32),
    game_root: bool,
    (rule, model): (Option<Value>, Option<&str>),
) -> (DisplayRuleView, Judgement) {
    let temp = TempDir::new().expect("tempdir");
    let root = game_root.then(|| da2b_b::game_root(&temp, "height"));
    let (host, _) = c1::lab_host_declaring(&temp, size, root, (rule, model), None);
    let path = c1::package_file(
        &temp,
        name,
        &c1::package(c1::WIDE_REGION, 0.9, c1::trusted_tap()),
    );
    let client = lab::lab_client(&temp);
    let view = client
        .display_rule_view(lab::ALIAS, c1::GAME, size, c1::BASE)
        .unwrap_or_else(|error| panic!("{name}: the answer: {error:?}"));
    let observed = c1::observe(&client, &path);
    drop(client);
    host.close().expect("close host");
    let judged = Judgement::observed(&observed, size, c1::BASE);
    (view, judged)
}

/// The identity: a 1280x720 frame without a rule. The answer: no rule, `identity`; the observation
/// projects the device frame, the base.
#[test]
fn rev22_the_identity_is_answered_as_the_gate_judges_the_frame() {
    let (view, judged) = ask_and_observe("identity", c1::BASE, false, (None, None));
    assert_eq!(view.rule_source, DisplayRuleSource::None);
    assert_eq!(view.map_kind, Some(DisplayMapKind::Identity));
    assert_eq!(Judgement::of(&view), judged);
}

/// A pure scale: a 1920x1080 frame without a rule. The answer: no rule, `scale`; the observation
/// projects the base, reduced from the device frame.
#[test]
fn rev22_a_pure_scale_is_answered_as_the_gate_judges_the_frame() {
    let (view, judged) = ask_and_observe("scale", (1920, 1080), false, (None, None));
    assert_eq!(view.rule_source, DisplayRuleSource::None);
    assert_eq!(view.map_kind, Some(DisplayMapKind::Scale));
    assert_eq!(Judgement::of(&view), judged);
}

/// A translation, from either source: on 1560x720 the instance's rule by height (scale 1, room 280
/// across), and on 1334x750 the game root's declaration by height deciding over the instance's rule
/// by width (by width alone a pure scale; by height the scale frame 1281x720). The answers:
/// `instance` and `game_root`, each `translate`; each observation projects a scale frame that is
/// not the base.
#[test]
fn rev22_a_translation_is_answered_with_its_rules_source_as_the_gate_judges_the_frame() {
    let by_width = serde_json::json!({
        "scale": {"by": "width", "area": "screen"},
        "anchor_area": "screen"
    });
    for (name, size, game_root, rule, source) in [
        (
            "instance",
            (1560, 720),
            false,
            da2b_b::by_height(),
            DisplayRuleSource::Instance,
        ),
        (
            "game-root",
            (1334, 750),
            true,
            by_width,
            DisplayRuleSource::GameRoot,
        ),
    ] {
        let (view, judged) = ask_and_observe(name, size, game_root, (Some(rule), None));
        assert_eq!(view.rule_source, source, "{name}");
        assert_eq!(view.map_kind, Some(DisplayMapKind::Translate), "{name}");
        assert_eq!(Judgement::of(&view), judged, "{name}");
    }
}

/// A frame the gate refuses: on 1560x720 without a rule, another ratio (`layout_undeclared`); under
/// the instance's rule by height measured on the safe area, with a device model declared, no
/// insets (`safe_area_unavailable`, which the answer gives every rule on the safe area). The answers
/// name the gate's code and word, and the observations are refused with the same; an alias no
/// instance has is refused `instance_unknown`.
#[test]
fn rev22_a_frame_the_gate_refuses_is_answered_with_its_code_and_word() {
    let unresolved = DisplayCode::MapUnresolved.code();
    for (name, rule, model, source, problem) in [
        (
            "undeclared",
            None,
            None,
            DisplayRuleSource::None,
            DisplayProblem::LayoutUndeclared,
        ),
        (
            "safe-area",
            Some(c1::by_height_on_the_safe_area()),
            Some("neutral-model-a"),
            DisplayRuleSource::Instance,
            DisplayProblem::SafeAreaUnavailable,
        ),
    ] {
        let (view, judged) = ask_and_observe(name, (1560, 720), false, (rule, model));
        assert_eq!(view.rule_source, source, "{name}");
        assert_eq!(
            Judgement::of(&view),
            Judgement::Refused(
                unresolved.as_str().to_owned(),
                Some(problem.as_str().to_owned())
            ),
            "{name}"
        );
        assert_eq!(Judgement::of(&view), judged, "{name}");
    }

    let temp = TempDir::new().expect("tempdir");
    let (host, _) = c1::lab_host(&temp, (1560, 720), None, None, None);
    let client = lab::lab_client(&temp);
    let refused = client
        .display_rule_view("node.unknown", c1::GAME, (1560, 720), c1::BASE)
        .expect_err("an alias no instance has");
    drop(client);
    host.close().expect("close host");
    assert_eq!(
        refused
            .receipt_outcome()
            .map(|outcome| outcome.code().as_str()),
        Some(RuntimeErrorCode::InstanceUnknown.as_str()),
        "{refused:?}"
    );
}
