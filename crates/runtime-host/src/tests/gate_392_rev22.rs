// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 (the coordinator's rulings of 12-05; Runtime 0.12.137; `runtime-client` 22;
//! `contracts/display-adapter.md` section 11, "The rule in effect"): `DisplayRuleView` answers how
//! the Runtime's own frame gate judges a frame of a size on an instance for a package of a game,
//! of the base the caller names or else of the coordinate space the game root declares: where the
//! rule comes from (the game root's declaration, the instance's rule, none) and the kind of the
//! frame's map, or the gate's refusal with its code and `display_problem`.
//!
//! The tests ask it on a Lab host of Workflow #392 DA-2b-C1 (`gate_392_da2b_c1`: one instance
//! whose frames and display are the test's size, the synthetic `neutral` game and its 1280x720
//! package). Most then, in the same fixture, have the gate judge a real frame of that size: one
//! `observe --capture` of the package, which reads its frame through the frame gate under the rule
//! and with the insets a Lab request settles. The two agree: under the identity the observation's
//! projection frame is the device frame and the base; under a pure scale it is the base and the
//! device frame is not; under a translation it is the scale frame, not the base; a frame the gate
//! refuses refuses the observation with the answer's code and word. No clock is read.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_412_b3_s2 as lab;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::{DisplayMapKind, DisplayRuleSource, DisplayRuleView, RuntimeChannel};
use actingcommand_display_adapter::{DisplayCode, DisplayProblem};
use actingcommand_runtime_client::{RuntimeClientResult, VerifiedPageObservation};
use serde_json::{Value, json};

/// A game whose standard-pack root holds no directory.
const ABSENT_GAME: &str = "neutral-absent";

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

    /// The refusal `display_map_unresolved` with `problem`.
    fn unresolved(problem: DisplayProblem) -> Self {
        Self::Refused(
            DisplayCode::MapUnresolved.as_str().to_owned(),
            Some(problem.as_str().to_owned()),
        )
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

/// The instance's rule by width on the screen, as its `instances[]` entry writes it.
fn by_width() -> Value {
    json!({"scale": {"by": "width", "area": "screen"}, "anchor_area": "screen"})
}

/// Writes into the standard-pack root `root` the game root's `loading.json` (Workflow #407 LOAD-1),
/// declaring the coordinate space `base`: one template target and one page that reads it.
fn declare_coordinate_space(root: &Path, base: (u32, u32)) {
    let loading = json!({
        "schema_version": "actingcommand.loading.v1",
        "game": c1::GAME,
        "coordinate_space": {"width": base.0, "height": base.1},
        "max_ms": 30_000,
        "anchors": [{
            "id": "loading/spinner",
            "template": "loading/spinner.png",
            "region": {"x": 0, "y": 0, "width": 8, "height": 8}
        }],
        "pages": [{"id": "transition", "required": ["loading/spinner"]}]
    });
    fs::write(
        root.join(c1::GAME).join("loading.json"),
        serde_json::to_vec_pretty(&loading).expect("loading JSON"),
    )
    .expect("write loading.json");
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
        .display_rule_view(lab::ALIAS, c1::GAME, size, Some(c1::BASE))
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
            by_width(),
            DisplayRuleSource::GameRoot,
        ),
    ] {
        let (view, judged) = ask_and_observe(name, size, game_root, (Some(rule), None));
        assert_eq!(view.rule_source, source, "{name}");
        assert_eq!(view.map_kind, Some(DisplayMapKind::Translate), "{name}");
        assert_eq!(Judgement::of(&view), judged, "{name}");
    }
}

/// A frame the gate refuses: on 1560x720 without a rule, another ratio (`layout_undeclared`). The
/// answer names the gate's code and word, and the observation is refused with the same; an alias
/// no instance has is refused `instance_unknown`.
#[test]
fn rev22_a_frame_the_gate_refuses_is_answered_with_its_code_and_word() {
    let (view, judged) = ask_and_observe("undeclared", (1560, 720), false, (None, None));
    assert_eq!(view.rule_source, DisplayRuleSource::None);
    assert_eq!(
        Judgement::of(&view),
        Judgement::unresolved(DisplayProblem::LayoutUndeclared)
    );
    assert_eq!(Judgement::of(&view), judged);

    let temp = TempDir::new().expect("tempdir");
    let (host, _) = c1::lab_host(&temp, (1560, 720), None, None, None);
    let client = lab::lab_client(&temp);
    let refused = client
        .display_rule_view("node.unknown", c1::GAME, (1560, 720), Some(c1::BASE))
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

/// The coordinator's rulings of 12-05 (item 10): under the instance's rule by height measured on the
/// safe area, the answer takes the insets a Lab request's frame of the instance takes, read from the
/// configuration. On 1560x720 an emulator that declares no device model takes 0: the map is as on
/// the screen, a translation, and the observation projects the scale frame 1560x720. One that
/// declares a model takes none (its declaration's forms are named by a rotation only a device's
/// frame records): the answer and the observation are both `safe_area_unavailable`.
#[test]
fn rev22_a_rule_on_the_safe_area_is_answered_with_the_insets_a_lab_request_takes() {
    for (name, model, expected) in [
        (
            "emulator",
            None,
            Judgement::Mapped(DisplayMapKind::Translate),
        ),
        (
            "model",
            Some("neutral-model-a"),
            Judgement::unresolved(DisplayProblem::SafeAreaUnavailable),
        ),
    ] {
        let (view, judged) = ask_and_observe(
            name,
            (1560, 720),
            false,
            (Some(c1::by_height_on_the_safe_area()), model),
        );
        assert_eq!(view.rule_source, DisplayRuleSource::Instance, "{name}");
        assert_eq!(Judgement::of(&view), expected, "{name}");
        assert_eq!(Judgement::of(&view), judged, "{name}");
    }
}

/// The coordinator's rulings of 12-05 (item 11): the caller names the game; one whose standard-pack
/// root holds no directory declares no layout, as for a Lab request of a package of that game, and
/// the rule is the instance's. On 1334x750, with the game root `neutral` declaring by height and the
/// instance's rule by width: `neutral` is `game_root`, `translate`; the absent game is `instance`,
/// `scale`, the answer `neutral` gets on a host without the root, where the observation of the
/// package (its own game without a root) projects the base.
#[test]
fn rev22_a_game_without_a_game_root_is_answered_by_the_instances_rule() {
    let temp = TempDir::new().expect("tempdir");
    let root = da2b_b::game_root(&temp, "height");
    let (host, _) = c1::lab_host(&temp, (1334, 750), Some(root), Some(by_width()), None);
    let client = lab::lab_client(&temp);
    let ask = |game: &str| {
        client
            .display_rule_view(lab::ALIAS, game, (1334, 750), Some(c1::BASE))
            .unwrap_or_else(|error| panic!("{game}: the answer: {error:?}"))
    };
    let declared = ask(c1::GAME);
    let absent = ask(ABSENT_GAME);
    drop(client);
    host.close().expect("close host");
    assert_eq!(declared.rule_source, DisplayRuleSource::GameRoot);
    assert_eq!(declared.map_kind, Some(DisplayMapKind::Translate));
    assert_eq!(absent.rule_source, DisplayRuleSource::Instance);
    assert_eq!(absent.map_kind, Some(DisplayMapKind::Scale));
    let (without_root, judged) =
        ask_and_observe("no-root", (1334, 750), false, (Some(by_width()), None));
    assert_eq!(absent, without_root);
    assert_eq!(Judgement::of(&absent), judged);
}

/// The coordinator's rulings of 12-05 (item 13): a request that names no base takes the coordinate
/// space the game root's `loading.json` declares, and is answered exactly as one that names that
/// base. The game root declares by height and 1280x720: 1280x720 is the identity, 1920x1080 a pure
/// scale and 1560x720 a translation, with or without the base. A game root that declares no
/// coordinate space (no `loading.json`), and a game without a root, are answered
/// `display_map_unresolved` with `base_undeclared` when the request names none, and as before when
/// it names one. A base of one side is refused before anything is sent.
#[test]
fn rev22_without_a_base_the_game_roots_coordinate_space_is_judged_as_if_given() {
    let temp = TempDir::new().expect("tempdir");
    let root = da2b_b::game_root(&temp, "height");
    declare_coordinate_space(&root, c1::BASE);
    let (host, _) = c1::lab_host(&temp, c1::BASE, Some(root), None, None);
    let client = lab::lab_client(&temp);
    for (frame, kind) in [
        (c1::BASE, DisplayMapKind::Identity),
        ((1920, 1080), DisplayMapKind::Scale),
        ((1560, 720), DisplayMapKind::Translate),
    ] {
        let given = client
            .display_rule_view(lab::ALIAS, c1::GAME, frame, Some(c1::BASE))
            .unwrap_or_else(|error| panic!("{frame:?} with the base: {error:?}"));
        let taken = client
            .display_rule_view(lab::ALIAS, c1::GAME, frame, None)
            .unwrap_or_else(|error| panic!("{frame:?} without a base: {error:?}"));
        assert_eq!(taken, given, "{frame:?}");
        assert_eq!(taken.rule_source, DisplayRuleSource::GameRoot, "{frame:?}");
        assert_eq!(taken.map_kind, Some(kind), "{frame:?}");
    }
    let absent = client
        .display_rule_view(lab::ALIAS, ABSENT_GAME, c1::BASE, None)
        .expect("the answer for a game without a root");
    drop(client);
    host.close().expect("close host");
    assert_eq!(absent.rule_source, DisplayRuleSource::None);
    assert_eq!(
        Judgement::of(&absent),
        Judgement::unresolved(DisplayProblem::BaseUndeclared)
    );

    let temp = TempDir::new().expect("tempdir");
    let root = da2b_b::game_root(&temp, "height");
    let (host, _) = c1::lab_host(&temp, (1560, 720), Some(root), None, None);
    let client = lab::lab_client(&temp);
    let undeclared = client
        .display_rule_view(lab::ALIAS, c1::GAME, (1560, 720), None)
        .expect("the answer without a declared base");
    let given = client
        .display_rule_view(lab::ALIAS, c1::GAME, (1560, 720), Some(c1::BASE))
        .expect("the answer with a base");
    drop(client);
    host.close().expect("close host");
    assert_eq!(undeclared.rule_source, DisplayRuleSource::GameRoot);
    assert_eq!(
        Judgement::of(&undeclared),
        Judgement::unresolved(DisplayProblem::BaseUndeclared)
    );
    assert_eq!(given.map_kind, Some(DisplayMapKind::Translate));

    let one_side =
        |base_width: Option<u32>, base_height: Option<u32>| RuntimeOperation::DisplayRuleView {
            instance_alias: lab::ALIAS.to_owned(),
            game: c1::GAME.to_owned(),
            frame_width: 1560,
            frame_height: 720,
            base_width,
            base_height,
        };
    for operation in [one_side(Some(1280), None), one_side(None, Some(720))] {
        assert_eq!(
            operation.validate().map_err(|error| error.code().as_str()),
            Err(RuntimeContractCode::InvalidFrameDimensions.as_str()),
            "{operation:?}"
        );
    }
    let neither = serde_json::to_value(one_side(None, None)).expect("the request's JSON");
    assert!(
        neither.get("base_width").is_none() && neither.get("base_height").is_none(),
        "{neither}"
    );
}

/// The coordinator's rulings of 12-05 (item 9): `DisplayRuleView` is on the UI list. On a connection
/// bound to `ui` it is answered as on the Lab's (the instance's rule by height on 1560x720: `instance`,
/// `translate`), and a read off the list on the same connection is still refused
/// `channel_request_refused`.
#[test]
fn rev22_the_ui_channel_takes_display_rule_view_and_still_refuses_a_kind_off_its_list() {
    let temp = TempDir::new().expect("tempdir");
    let (host, _) = c1::lab_host(&temp, (1560, 720), None, Some(da2b_b::by_height()), None);
    let mut ui = TestClient::connect(&host);
    let bind = ui.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(ui.send(&bind).state(), RuntimeReceiptState::Completed);
    let asked = ui.request(RuntimeOperation::DisplayRuleView {
        instance_alias: lab::ALIAS.to_owned(),
        game: c1::GAME.to_owned(),
        frame_width: 1560,
        frame_height: 720,
        base_width: Some(c1::BASE.0),
        base_height: Some(c1::BASE.1),
    });
    let answered = ui.send(&asked);
    let off_the_list = ui.request(RuntimeOperation::ProjectPolicyInputIdentity {
        as_of_ledger_position: 1,
    });
    let refused = ui.send(&off_the_list);
    drop(ui);
    host.close().expect("close host");
    assert_eq!(
        answered.state(),
        RuntimeReceiptState::Completed,
        "{answered:?}"
    );
    let Some(RuntimeResult::DisplayRuleViewed { view }) = answered.result() else {
        panic!("the answer: {answered:?}");
    };
    assert_eq!(view.rule_source, DisplayRuleSource::Instance);
    assert_eq!(view.map_kind, Some(DisplayMapKind::Translate));
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        HostCode::ChannelRequestRefused.as_str(),
        "{refused:?}"
    );
}
