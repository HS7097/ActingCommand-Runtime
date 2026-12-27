// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 (the coordinator's rulings of 12-05; Runtime 0.12.137; `runtime-client` 22;
//! `contracts/display-adapter.md` section 11, "The rule in effect"): `DisplayRuleView` answers how
//! the Runtime's own frame gate judges a frame of a size on an instance for a package of a game,
//! of the base the caller names or else of the coordinate space of the game's admitted packages:
//! where the rule comes from (the game root's declaration, the instance's rule, none) and the kind
//! of the frame's map, or (item 18) the gate's refusal itself, the outcome it gives.
//!
//! The tests ask it on a Lab host of Workflow #392 DA-2b-C1 (`gate_392_da2b_c1`: one instance
//! whose frames and display are the test's size, the synthetic `neutral` game and its 1280x720
//! package). Most then, in the same fixture, have the gate judge a real frame of that size: one
//! `observe --capture` of the package, which reads its frame through the frame gate under the rule
//! and with the insets a Lab request settles. The two agree: under the identity the observation's
//! projection frame is the device frame and the base; under a pure scale it is the base and the
//! device frame is not; under a translation it is the scale frame, not the base; a frame the gate
//! refuses refuses the observation with the answer's code and word. No clock is read.

use super::gate_369_s6c::GATE_WAIT;
use super::gate_392_da2a as da2a;
use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_392_da4bd as da4bd;
use super::gate_412_b3_s2 as lab;
use super::*;
use crate::codes::HostCode;
use crate::pack_admission::PackAdmissionHold;
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::outcome::{Outcome, VocabularyToken};
use actingcommand_contract::{
    CaptureExtent, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    DisplayMapKind, DisplayRuleSource, DisplayRuleView, RuntimeChannel,
};
use actingcommand_display_adapter::{
    DisplayCode, DisplayLocation, DisplayMapUnresolved, DisplayProblem,
};
use actingcommand_runtime_client::{RuntimeClientResult, VerifiedPageObservation};
use serde_json::{Value, json};

/// A game whose standard-pack root holds no directory.
const ABSENT_GAME: &str = "neutral-absent";
/// The coordinate space of the neutral fixture packages the admission tests bind (their 2x1).
const PACKAGE_BASE: (u32, u32) = (2, 1);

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
            (None, Some(unresolved)) => Self::refused(unresolved),
            _ => panic!("an answer that does not hold together: {view:?}"),
        }
    }

    /// A refusal's code and its word of `display_problem`.
    fn refused(outcome: &Outcome) -> Self {
        Self::Refused(
            outcome.code().as_str().to_owned(),
            outcome
                .value(DisplayProblem::VOCABULARY)
                .and_then(Value::as_str)
                .map(str::to_owned),
        )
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
            Err(refused) => Self::refused(
                refused
                    .receipt_outcome()
                    .unwrap_or_else(|| panic!("a refusal with the Runtime's outcome: {refused:?}")),
            ),
        }
    }
}

/// The coordinator's rulings of 12-05 (item 18): the outcome a request without a base answers
/// when the registry gives no one base, `display_map_unresolved` with `problem` at stage
/// `display_map_build` and the frame's size `frame`, without a base's size.
fn without_a_base(problem: DisplayProblem, frame: (u32, u32)) -> Outcome {
    Outcome::new(DisplayCode::MapUnresolved)
        .display_problem(problem)
        .stage(DisplayLocation::MapBuild)
        .frame_width(frame.0)
        .frame_height(frame.1)
}

/// The instance's rule by width on the screen, as its `instances[]` entry writes it.
fn by_width() -> Value {
    json!({"scale": {"by": "width", "area": "screen"}, "anchor_area": "screen"})
}

/// `DisplayRuleView` of a frame of `frame` on the instance `alias` for the game `neutral` with
/// `base`, asked on a connection of its own.
fn ask(
    host: &RuntimeHost,
    alias: &str,
    frame: (u32, u32),
    base: Option<(u32, u32)>,
) -> DisplayRuleView {
    ask_at(host, alias, (frame, base), None)
}

/// [`ask`] stating the display's rotation `rotation` (item 19).
fn ask_at(
    host: &RuntimeHost,
    alias: &str,
    (frame, base): ((u32, u32), Option<(u32, u32)>),
    rotation: Option<CaptureRotationObservation>,
) -> DisplayRuleView {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::DisplayRuleView {
        instance_alias: alias.to_owned(),
        game: c1::GAME.to_owned(),
        frame_width: frame.0,
        frame_height: frame.1,
        base_width: base.map(|base| base.0),
        base_height: base.map(|base| base.1),
        rotation,
        frame_id: None,
    });
    let receipt = client.send(&request);
    match receipt.result() {
        Some(RuntimeResult::DisplayRuleViewed { view }) => view.clone(),
        _ => panic!("the answer for {frame:?} with {base:?} at {rotation:?}: {receipt:?}"),
    }
}

/// The display's rotation `rotation` as a device's capture geometry records it.
fn observed_rotation(rotation: CaptureRotation) -> Option<CaptureRotationObservation> {
    Some(CaptureRotationObservation::Observed {
        rotation,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    })
}

/// A host whose one instance (`lab::ALIAS`) declares the rule by height and whose procedure
/// bindings locate `packages`, each written as `<name>.zip` under `root`; the admission after the
/// start waits for `hold`.
fn admission_host(
    root: &TempDir,
    packages: &[(&str, Vec<u8>)],
    hold: Arc<PackAdmissionHold>,
) -> RuntimeHost {
    let bindings = packages
        .iter()
        .map(|(name, bytes)| {
            let path = root.path().join(format!("{name}.zip"));
            fs::write(&path, bytes).expect("write the package");
            ProcedureBinding::new(
                format!("procedure.{name}"),
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding")
            .with_package_path(path.to_string_lossy())
        })
        .collect::<Vec<_>>();
    let registered = instance_id();
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_config_manifest(da2b_b::manifest(registered, Some(da2b_b::by_height())))
            .with_procedure_manifest(ProcedureManifest::new(bindings).expect("procedure manifest"))
            .with_pack_admission_hold_for_test(hold),
        Arc::new(FakeProvider::one(
            lab::ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// One fixture: a Lab host of `size` whose instance declares `rule` (and the device model `model`),
/// with the game root declaring by height when `game_root`. Asks `DisplayRuleView` for a frame of
/// `size` and the package's base, then observes the package once: the answer and the gate's
/// judgement of the observation's frame.
fn ask_and_observe(
    name: &str,
    size: (u32, u32),
    game_root: bool,
    declared: (Option<Value>, Option<&str>),
) -> (DisplayRuleView, Judgement) {
    let (mut views, judged) = ask_and_observe_at(name, size, game_root, declared, &[None]);
    (views.remove(0), judged)
}

/// [`ask_and_observe`] asking once at each of `rotations` (item 19), in order, before the one
/// observation.
fn ask_and_observe_at(
    name: &str,
    size: (u32, u32),
    game_root: bool,
    (rule, model): (Option<Value>, Option<&str>),
    rotations: &[Option<CaptureRotationObservation>],
) -> (Vec<DisplayRuleView>, Judgement) {
    let temp = TempDir::new().expect("tempdir");
    let root = game_root.then(|| da2b_b::game_root(&temp, "height"));
    let (host, _) = c1::lab_host_declaring(&temp, size, root, (rule, model), None);
    let path = c1::package_file(
        &temp,
        name,
        &c1::package(c1::WIDE_REGION, 0.9, c1::trusted_tap()),
    );
    let client = lab::lab_client(&temp);
    let views = rotations
        .iter()
        .map(|rotation| {
            client
                .display_rule_view(lab::ALIAS, c1::GAME, size, Some(c1::BASE), *rotation)
                .unwrap_or_else(|error| panic!("{name} at {rotation:?}: the answer: {error:?}"))
        })
        .collect::<Vec<_>>();
    let observed = c1::observe(&client, &path);
    drop(client);
    host.close().expect("close host");
    let judged = Judgement::observed(&observed, size, c1::BASE);
    (views, judged)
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

/// The coordinator's rulings of 12-05 (item 20): the gap this request closes, a game root that
/// declares a layout while the instance declares no rule. On 1334x750, with the game root `neutral`
/// declaring by height and no instance rule: `game_root`, `translate` (the scale frame 1281x720),
/// as the observation of the package, which projects that scale frame, judges the frame.
#[test]
fn rev22_a_game_roots_declaration_alone_is_answered_as_the_gate_judges_the_frame() {
    let (view, judged) = ask_and_observe("game-root-only", (1334, 750), true, (None, None));
    assert_eq!(view.rule_source, DisplayRuleSource::GameRoot);
    assert_eq!(view.map_kind, Some(DisplayMapKind::Translate));
    assert_eq!(Judgement::of(&view), judged);
}

/// A frame the gate refuses: on 1560x720 without a rule, another ratio (`layout_undeclared`). The
/// answer names the gate's code and word, and the observation is refused with the same; an alias
/// no instance has is refused `instance_unknown`. The coordinator's rulings of 12-05 (item 18): the
/// answer's `unresolved` is the gate's refusal itself, the adapter's `display_map_unresolved` with
/// its `display_problem`, its stage `display_map_build` and the frame's and the base's sizes.
#[test]
fn rev22_a_frame_the_gate_refuses_is_answered_with_its_code_and_word() {
    let (view, judged) = ask_and_observe("undeclared", (1560, 720), false, (None, None));
    assert_eq!(view.rule_source, DisplayRuleSource::None);
    assert_eq!(
        Judgement::of(&view),
        Judgement::unresolved(DisplayProblem::LayoutUndeclared)
    );
    assert_eq!(Judgement::of(&view), judged);
    let extent = |(width, height): (u32, u32)| CaptureExtent::new(width, height).expect("extent");
    assert_eq!(
        view.unresolved,
        Some(
            DisplayMapUnresolved {
                problem: DisplayProblem::LayoutUndeclared,
                stage: DisplayLocation::MapBuild,
                frame: extent((1560, 720)),
                base: extent(c1::BASE),
            }
            .outcome()
        )
    );

    let temp = TempDir::new().expect("tempdir");
    let (host, _) = c1::lab_host(&temp, (1560, 720), None, None, None);
    let client = lab::lab_client(&temp);
    let refused = client
        .display_rule_view("node.unknown", c1::GAME, (1560, 720), Some(c1::BASE), None)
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

/// The coordinator's rulings of 12-05 (items 10 and 19): under the instance's rule by height
/// measured on the safe area, the answer takes the insets a Lab request's frame of the instance
/// takes, read from the configuration. On 1560x720 an emulator that declares no device model takes
/// 0: the map is as on the screen, a translation, and the observation projects the scale frame
/// 1560x720; a stated rotation changes nothing of it (asked without one, at `r90`, at `r0` and
/// `not_provided_by_source`, the same answer). One that declares a model needs the display's
/// rotation (its declaration's forms are named by it): asked without one, or with
/// `not_provided_by_source`, the answer is `rotation_unknown`, the same both ways, at
/// `display_map_build` with the frame's size. Until Workflow #522 S5 the observation, whose frame
/// read back from its picture records no rotation, was refused `safe_area_unavailable`; from it the
/// frame the Runtime captures takes what the model's declaration gives its display and rotation,
/// as a run's frame does, and no file declares the model here: `safe_area_model_undeclared`.
#[test]
fn rev22_a_rule_on_the_safe_area_is_answered_with_the_insets_a_lab_request_takes() {
    let unknown = Some(CaptureRotationObservation::NotProvidedBySource);
    let (views, judged) = ask_and_observe_at(
        "emulator",
        (1560, 720),
        false,
        (Some(c1::by_height_on_the_safe_area()), None),
        &[
            None,
            observed_rotation(CaptureRotation::R90),
            observed_rotation(CaptureRotation::R0),
            unknown,
        ],
    );
    for view in &views {
        assert_eq!(
            view, &views[0],
            "a rotation changes nothing without a model"
        );
    }
    assert_eq!(views[0].rule_source, DisplayRuleSource::Instance);
    assert_eq!(
        Judgement::of(&views[0]),
        Judgement::Mapped(DisplayMapKind::Translate)
    );
    assert_eq!(Judgement::of(&views[0]), judged);

    let (views, judged) = ask_and_observe_at(
        "model",
        (1560, 720),
        false,
        (
            Some(c1::by_height_on_the_safe_area()),
            Some("neutral-model-a"),
        ),
        &[None, unknown],
    );
    let [absent, not_provided] = views.as_slice() else {
        panic!("two answers: {views:?}");
    };
    assert_eq!(
        absent, not_provided,
        "an unknown rotation is answered as none"
    );
    assert_eq!(absent.rule_source, DisplayRuleSource::Instance);
    assert_eq!(
        absent.unresolved,
        Some(without_a_base(DisplayProblem::RotationUnknown, (1560, 720)))
    );
    assert_eq!(
        judged,
        Judgement::unresolved(DisplayProblem::SafeAreaModelUndeclared)
    );
}

/// The coordinator's rulings of 12-05 (item 19): a handset that declares a device model, under the
/// game root's declaration that measures the scale on the screen and the anchors on the safe area,
/// its frames and display the package's 720x1280. The model's declaration file gives that display
/// insets 0 at `r0` and a top inset of 40 at `r90`, and no form at `r180`. Each rotation is asked
/// with the display's rotation stated, and a run of the package on the device whose capture
/// geometry records that rotation is judged by the frame gate; the two agree: at `r0` the identity
/// (the run completes), at `r90` a translation, at `r180` `safe_area_form_undeclared` naming the
/// file (the run ends at its first frame), the refusal at `display_map_build` with the frame's size.
/// At `r90` the anchors on the safe area are below the base: until Workflow #522 S1 the gate refused
/// such a frame (`translation_unsupported`, the run ending at its first frame); from it the gate
/// passes it (the coordinator's ruling of 12-14, item 3), and the run reads its pages where the
/// anchors put them, from row 40, which the device shows as it shows them from row 0, and completes.
#[test]
fn rev22_a_declared_model_at_a_stated_rotation_is_answered_as_a_run_judges_its_frame() {
    const SIZE: (u32, u32) = (720, 1280);
    const MODEL: &str = "neutral-model-a";
    /// The pages at the top of the frame and at the top of the safe area under the top inset of 40
    /// of `r90`: `home` before the run's input, `terminal` after it.
    const ROWS: da4bd::Paint = &[
        (0, da2a::HOME, da2a::TERMINAL),
        (1, da2a::HOME, da2a::TERMINAL),
        (40, da2a::HOME, da2a::TERMINAL),
        (41, da2a::HOME, da2a::TERMINAL),
    ];
    for (rotation, expected) in [
        (
            CaptureRotation::R0,
            Judgement::Mapped(DisplayMapKind::Identity),
        ),
        (
            CaptureRotation::R90,
            Judgement::Mapped(DisplayMapKind::Translate),
        ),
        (
            CaptureRotation::R180,
            Judgement::unresolved(DisplayProblem::SafeAreaFormUndeclared),
        ),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let root = da2a::pack_root(&temp, &da4bd::layout("screen", "safe_area"));
        let form = |rotation: &str, top: u32| {
            json!({
                "display": {"width": SIZE.0, "height": SIZE.1},
                "rotation": rotation,
                "insets": {"left": 0, "top": top, "right": 0, "bottom": 0}
            })
        };
        da4bd::write_declaration(
            &temp,
            "phone.json",
            &json!({
                "schema_version": "actingcommand.display-safe-area.v1",
                "models": [MODEL],
                "forms": [form("r0", 0), form("r90", 40)]
            }),
        );
        let (host, state, _) = da4bd::device_host_on(
            &temp,
            &root,
            (da4bd::Device::Handset, Some(MODEL)),
            Box::new(|| {}),
            SIZE,
            ROWS,
        );
        *state
            .physical_task_rotation
            .lock()
            .expect("fake physical task rotation") = Some(rotation);
        let view = ask_at(
            &host,
            da2a::ALIAS,
            (SIZE, Some(SIZE)),
            observed_rotation(rotation),
        );
        let run = da2a::run(
            &host,
            &temp,
            "stated-rotation",
            &da2a::package_at(SIZE.0, SIZE.1),
        );
        host.close().expect("close host");
        let judged = if run.receipt.state() == RuntimeReceiptState::Completed {
            // A record that names no map is the plain identity.
            let kinds = run
                .geometry()
                .iter()
                .map(|record| {
                    record
                        .display_map
                        .as_ref()
                        .map_or(DisplayMapKind::Identity, |map| map.kind)
                })
                .collect::<Vec<_>>();
            let Some(first) = kinds.first().copied() else {
                panic!("{rotation:?}: a geometry record");
            };
            assert!(
                kinds.iter().all(|kind| *kind == first),
                "{rotation:?}: one map: {kinds:?}"
            );
            Judgement::Mapped(first)
        } else {
            let outcome = run.receipt.outcome();
            let answered = view
                .unresolved
                .as_ref()
                .unwrap_or_else(|| panic!("{rotation:?}: a refusal: {view:?}"));
            for key in ["stage", "frame_width", "frame_height", "path"] {
                assert_eq!(
                    answered.value(key),
                    outcome.value(key),
                    "{rotation:?} {key}: {outcome:?}"
                );
            }
            Judgement::refused(outcome)
        };
        assert_eq!(
            view.rule_source,
            DisplayRuleSource::GameRoot,
            "{rotation:?}"
        );
        assert_eq!(Judgement::of(&view), expected, "{rotation:?}");
        assert_eq!(Judgement::of(&view), judged, "{rotation:?}");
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
            .display_rule_view(lab::ALIAS, game, (1334, 750), Some(c1::BASE), None)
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

/// The coordinator's rulings of 12-05 (items 13, 15 and 16): a request that names no base takes the
/// coordinate space of the game's packages the task package registry holds as admitted, and is
/// answered exactly as one that names that base. Two packages of `neutral`, both 2x1, are bound;
/// the instance declares the rule by height. Before the admission after the start (held by the
/// test) no package is admitted: `base_undeclared`. After it: 2x1 is the identity, 4x2 a pure scale
/// and 6x1 a translation, with the base 2x1 given or without a base. A base given is judged as given
/// (4x2 on the base 4x2 is the identity). A base of one side is refused before anything is sent,
/// and a request without a base serializes without either member.
#[test]
fn rev22_without_a_base_the_admitted_packages_coordinate_space_is_judged_as_if_given() {
    let root = TempDir::new().expect("tempdir");
    let (hold, release, finished) = PackAdmissionHold::open();
    let host = admission_host(
        &root,
        &[
            ("same-a", neutral_contained_task_package(false)),
            (
                "same-b",
                neutral_stability_contained_task_package(false, 2, 3),
            ),
        ],
        hold,
    );
    let before = ask(&host, lab::ALIAS, PACKAGE_BASE, None);
    assert_eq!(before.rule_source, DisplayRuleSource::Instance);
    assert_eq!(
        Judgement::of(&before),
        Judgement::unresolved(DisplayProblem::BaseUndeclared)
    );
    // The coordinator's rulings of 12-05 (item 18): the outcome itself, serialized as an outcome
    // is: the frame's size and no base's.
    assert_eq!(
        before.unresolved,
        Some(without_a_base(DisplayProblem::BaseUndeclared, PACKAGE_BASE))
    );
    assert_eq!(
        serde_json::to_value(&before).expect("the answer's JSON"),
        json!({
            "rule_source": "instance",
            "unresolved": {
                "code": "display_map_unresolved",
                "category": "error",
                "values": {
                    "display_problem": "base_undeclared",
                    "stage": "display_map_build",
                    "frame_width": 2,
                    "frame_height": 1
                }
            }
        })
    );
    release
        .send(())
        .expect("release the admission after the start");
    finished
        .recv_timeout(GATE_WAIT)
        .expect("the admission after the start finishes");
    for (frame, kind) in [
        (PACKAGE_BASE, DisplayMapKind::Identity),
        ((4, 2), DisplayMapKind::Scale),
        ((6, 1), DisplayMapKind::Translate),
    ] {
        let given = ask(&host, lab::ALIAS, frame, Some(PACKAGE_BASE));
        let taken = ask(&host, lab::ALIAS, frame, None);
        assert_eq!(taken, given, "{frame:?}");
        assert_eq!(taken.rule_source, DisplayRuleSource::Instance, "{frame:?}");
        assert_eq!(taken.map_kind, Some(kind), "{frame:?}");
    }
    let own = ask(&host, lab::ALIAS, (4, 2), Some((4, 2)));
    host.close().expect("close host");
    assert_eq!(own.map_kind, Some(DisplayMapKind::Identity));

    let one_side =
        |base_width: Option<u32>, base_height: Option<u32>| RuntimeOperation::DisplayRuleView {
            instance_alias: lab::ALIAS.to_owned(),
            game: c1::GAME.to_owned(),
            frame_width: 1560,
            frame_height: 720,
            base_width,
            base_height,
            rotation: None,
            frame_id: None,
        };
    // A base of one side, or (item 20) one with a side of 0, is refused.
    for operation in [
        one_side(Some(1280), None),
        one_side(None, Some(720)),
        one_side(Some(0), Some(720)),
    ] {
        assert_eq!(
            operation.validate().map_err(|error| error.code().as_str()),
            Err(RuntimeContractCode::InvalidFrameDimensions.as_str()),
            "{operation:?}"
        );
    }
    // Item 19: an unknown rotation is not serialized either.
    let neither = serde_json::to_value(one_side(None, None)).expect("the request's JSON");
    assert!(
        neither.get("base_width").is_none()
            && neither.get("base_height").is_none()
            && neither.get("rotation").is_none(),
        "{neither}"
    );
}

/// The coordinator's rulings of 12-05 (items 13 and 16): two admitted packages of `neutral` of two
/// coordinate spaces, 2x1 and 16x9: without a base `display_map_unresolved` with `base_not_unique`;
/// a base given is judged as given (16x9 on the base 16x9 is the identity). A game of which no
/// package is admitted is `base_undeclared`.
#[test]
fn rev22_without_a_base_admitted_packages_of_two_coordinate_spaces_are_not_unique() {
    let root = TempDir::new().expect("tempdir");
    let (hold, release, finished) = PackAdmissionHold::open();
    let host = admission_host(
        &root,
        &[
            ("small", neutral_contained_task_package(false)),
            ("large", neutral_contained_task_package(true)),
        ],
        hold,
    );
    release
        .send(())
        .expect("release the admission after the start");
    finished
        .recv_timeout(GATE_WAIT)
        .expect("the admission after the start finishes");
    let taken = ask(&host, lab::ALIAS, PACKAGE_BASE, None);
    let given = ask(&host, lab::ALIAS, (16, 9), Some((16, 9)));
    let mut client = TestClient::connect(&host);
    let absent = client.request(RuntimeOperation::DisplayRuleView {
        instance_alias: lab::ALIAS.to_owned(),
        game: ABSENT_GAME.to_owned(),
        frame_width: 2,
        frame_height: 1,
        base_width: None,
        base_height: None,
        rotation: None,
        frame_id: None,
    });
    let absent = client.send(&absent);
    drop(client);
    host.close().expect("close host");
    assert_eq!(taken.rule_source, DisplayRuleSource::Instance);
    assert_eq!(
        Judgement::of(&taken),
        Judgement::unresolved(DisplayProblem::BaseNotUnique)
    );
    assert_eq!(
        taken.unresolved,
        Some(without_a_base(DisplayProblem::BaseNotUnique, PACKAGE_BASE))
    );
    assert_eq!(given.map_kind, Some(DisplayMapKind::Identity));
    let Some(RuntimeResult::DisplayRuleViewed { view }) = absent.result() else {
        panic!("the answer for a game without packages: {absent:?}");
    };
    assert_eq!(
        Judgement::of(view),
        Judgement::unresolved(DisplayProblem::BaseUndeclared)
    );
    assert_eq!(
        view.unresolved,
        Some(without_a_base(DisplayProblem::BaseUndeclared, (2, 1)))
    );
}

/// The coordinator's rulings of 12-05 (item 15): a package a scheduled run's preparation admitted
/// gives the base. On the mapped run fixture (its package of `neutral`, 2x1, located by no binding,
/// so the admission after the start admits nothing) a request without a base is `base_undeclared`
/// before the run; after the run's preparation admitted the package it is answered as with the base
/// 2x1: 2x1 the identity, 4x2 a pure scale.
#[test]
fn rev22_a_package_a_scheduled_runs_preparation_admitted_gives_the_base() {
    let root = TempDir::new().expect("tempdir");
    let (host, _state, context, request) = admitted_mapped_run_fixture(&root, "rev22-prepared");
    let before = ask(&host, POLICY_INSTANCE_ALIAS, PACKAGE_BASE, None);
    assert_eq!(
        Judgement::of(&before),
        Judgement::unresolved(DisplayProblem::BaseUndeclared)
    );
    host.run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    let answers = [
        (PACKAGE_BASE, DisplayMapKind::Identity),
        ((4, 2), DisplayMapKind::Scale),
    ]
    .map(|(frame, kind)| {
        (
            frame,
            kind,
            ask(&host, POLICY_INSTANCE_ALIAS, frame, None),
            ask(&host, POLICY_INSTANCE_ALIAS, frame, Some(PACKAGE_BASE)),
        )
    });
    host.close().expect("close host");
    for (frame, kind, taken, given) in answers {
        assert_eq!(taken, given, "{frame:?}");
        assert_eq!(taken.map_kind, Some(kind), "{frame:?}");
    }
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
        rotation: None,
        frame_id: None,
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
