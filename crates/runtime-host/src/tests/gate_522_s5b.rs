// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S5b (the coordinator's work order; `contracts/display-adapter.md` sections 9.3,
//! 9.4 and 11): a frame whose source records no rotation (`not_provided_by_source`, an emulator's
//! screenshot source) takes the one form of its model's declaration whose display is the frame's
//! logical display; with two or more such forms it is never guessed between, and with none it is
//! refused as before. A run's frame, a Lab request's frame and the question the client forms ask
//! (`DisplayRuleView` without a rotation) are decided by the one function; a source that records
//! its rotation is matched by the display and the rotation as before.
//!
//! The fixture is Workflow #522 S5's (`gate_522_s5`): DA-2b-C1's 1280x720 package on a 1560x720
//! device, the instance's rule by height on the screen with the anchors on the safe area, the
//! instance declaring [`s5::MODEL`]. With insets `left` and `right` the anchor area is (`left`, 0,
//! 1560 - `left` - `right`, 720), its room across 280 - `left` - `right`, so by the contract's hand
//! rule a box of the last third moves by 280 - `right` and one of the middle third by `left` +
//! floor(room / 2). Under 60 left and 20 right (room 200) the badge's click (1180, 300, 40, 40)
//! lands at 1440 (1400 with the sides swapped, 1460 with no insets) and the icon's search region
//! (600, 280, 88, 88) at (760, 280, 88, 88), so the icon drawn at (790, 300), whose right edge 838 is
//! beyond 808 and 828, the region's right edge with the sides swapped and with no insets, is found
//! only under these sides: at (790, 300, 48, 48), the run tapping it at (814, 324).

use super::gate_392_da2b_c1 as c1;
use super::gate_392_da3 as da3;
use super::gate_392_da4bd as da4bd;
use super::gate_412_b3_s2 as lab;
use super::gate_522_s5 as s5;
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureGeometryObservation, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    DisplayMapKind, DisplayRuleSource, DisplayRuleView, LabOperationEnd, LabOperationStage,
};
use actingcommand_runtime_client::{
    RuntimeClientResult, VerifiedLabOperation, VerifiedPageObservation,
};
use serde_json::{Value, json};

/// One form of a declaration: its display (width, height), its rotation and its insets `[left,
/// top, right, bottom]`.
type Form = ((u32, u32), &'static str, [u32; 4]);

/// The insets the forms give, 60 left and 20 right, and the same with the sides swapped.
const SIDES: [u32; 4] = [60, 0, 20, 0];
const SWAPPED: [u32; 4] = [20, 0, 60, 0];
/// Where the device shows the icon, and where it is found under [`SIDES`] alone.
const ICON_AT: (usize, usize) = (790, 300);
const ICON_FOUND: (u32, u32, u32, u32) = (790, 300, 48, 48);

/// Declares [`s5::MODEL`] in `<state root>/display-safe-area/phone.json` with `forms`.
fn declare_forms(temp: &TempDir, forms: &[Form]) {
    let forms = forms
        .iter()
        .map(|((width, height), rotation, [left, top, right, bottom])| {
            json!({
                "display": {"width": width, "height": height},
                "rotation": rotation,
                "insets": {"left": left, "top": top, "right": right, "bottom": bottom}
            })
        })
        .collect::<Vec<_>>();
    da4bd::write_declaration(
        temp,
        "phone.json",
        &json!({
            "schema_version": "actingcommand.display-safe-area.v1",
            "models": [s5::MODEL],
            "forms": forms
        }),
    );
}

/// What one package did on a run's host and on a Lab host whose frames, rule and declaration are
/// the same.
struct Trial {
    run: da3::InputRun,
    /// Where the run found the icon, when it completed.
    run_region: Option<(u32, u32, u32, u32)>,
    run_sent: Vec<InputAction>,
    observed: RuntimeClientResult<VerifiedPageObservation>,
    operated: VerifiedLabOperation,
    lab_sent: Vec<InputAction>,
}

/// One trial of DA-2b-C1's package under [`s5::anchors_on_the_safe_area`] on [`s5::SIZE`], the
/// icon drawn at [`ICON_AT`], the instance declaring [`s5::MODEL`] with `forms`, its frames from a
/// source that records no rotation when `unrecorded`, else from one that records `r0`: a run on a
/// run's host, then, on a Lab host, `observe --capture` and the declared operation `op_a`.
fn run_trial(name: &str, forms: &[Form], unrecorded: bool) -> Trial {
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    let declared = (Some(s5::anchors_on_the_safe_area()), Some(s5::MODEL));

    let run_temp = TempDir::new().expect("tempdir");
    declare_forms(&run_temp, forms);
    let (runs, run_state) = s5::run_host(&run_temp, declared.clone(), Some(ICON_AT));
    run_state
        .physical_task_rotation_unrecorded
        .store(unrecorded, Ordering::Release);
    let run = da3::run(&runs, &run_temp, name, &bytes);
    let run_events = runs
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    runs.close().expect("close the run's host");
    let run_region = (run.receipt.state() == RuntimeReceiptState::Completed)
        .then(|| c1::run_icon(&run_events).1);

    let temp = TempDir::new().expect("tempdir");
    declare_forms(&temp, forms);
    let (host, state) = s5::lab_host(&temp, s5::SIZE, declared, Some(ICON_AT));
    state
        .physical_task_rotation_unrecorded
        .store(unrecorded, Ordering::Release);
    let path = c1::package_file(&temp, name, &bytes);
    let client = lab::lab_client(&temp);
    let observed = c1::observe(&client, &path);
    let operated = lab::run_operation(&client, &path, Some(s5::SEED));
    drop(client);
    host.close().expect("close host");
    Trial {
        run,
        run_region,
        run_sent: s5::sent(&run_state),
        observed,
        operated,
        lab_sent: s5::sent(&state),
    }
}

/// Every geometry record of `run`, and there is one, names a frame whose producer recorded the
/// rotation `rotation`.
fn assert_producer_rotation(run: &da3::InputRun, rotation: CaptureRotationObservation) {
    assert!(!run.geometry.is_empty(), "a geometry record");
    for record in &run.geometry {
        let recorded = match record.frame.as_ref().map(|frame| &frame.producer) {
            Some(CaptureGeometryObservation::Observed(geometry)) => Some(geometry.rotation),
            _ => None,
        };
        assert_eq!(recorded, Some(rotation), "{record:?}");
    }
}

/// The trial's run completed under [`SIDES`] and the Lab answered as it: every frame of the run's
/// records carries 60 left and 20 right, the run found the icon at [`ICON_FOUND`] and tapped
/// (814, 324); the Lab's `observe --capture` answers the scale frame 1560x720 with the badge's
/// element at (1440, 300, 40, 40) and (1460, 320) and the icon's where the run found it, its point
/// (814, 324); its declared operation `op_a`, whose guard finds the icon only under these sides, is
/// confirmed, its attempt keeping the run's base input and the device receiving what the run sent.
fn assert_taken_as_the_run(trial: &Trial) {
    assert_eq!(
        trial.run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        trial.run.receipt
    );
    s5::assert_run_insets(&trial.run, SIDES);
    assert_eq!(trial.run_region, Some(ICON_FOUND), "where the run found it");
    assert_eq!(
        trial.run_sent,
        [InputAction::Tap { x: 814, y: 324 }],
        "the run's"
    );
    let observed = trial.observed.as_ref().expect("the observation");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        s5::SIZE,
        "the scale frame"
    );
    assert_eq!(
        c1::element_input(projection, "to_badge"),
        c1::tap((1440, 300, 40, 40), (1460, 320)),
        "the badge's click, moved by 280 less the right inset"
    );
    assert_eq!(
        c1::element_input(projection, "to_icon"),
        c1::tap(ICON_FOUND, (814, 324)),
        "the icon where the run found it"
    );
    let record = &trial.operated.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    let result = record
        .operation_result
        .as_ref()
        .expect("the declared operation's result");
    assert_eq!(result.end, LabOperationEnd::Confirmed);
    assert_eq!(
        result
            .attempts
            .iter()
            .map(|attempt| attempt.action.clone())
            .collect::<Vec<_>>(),
        trial
            .run
            .effects
            .iter()
            .map(|effect| effect.action.clone())
            .collect::<Vec<_>>(),
        "the run's base input"
    );
    assert_eq!(
        trial.lab_sent, trial.run_sent,
        "the Lab sends what the run sends"
    );
}

/// The declaration's refusal of a 1560x720 frame: `display_map_unresolved`
/// (`safe_area_form_undeclared`) at `display_map_build` with the frame's size and the file.
fn form_undeclared(outcome: &Outcome) -> bool {
    let text = |key: &str| outcome.value(key).and_then(Value::as_str);
    let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
    outcome.code().as_str() == "display_map_unresolved"
        && text("display_problem") == Some("safe_area_form_undeclared")
        && text("stage") == Some("display_map_build")
        && number("frame_width") == Some(1560)
        && number("frame_height") == Some(720)
        && text("path").is_some_and(|path| path.ends_with("phone.json"))
}

/// Work order test 1: the source records no rotation, and the model's file has one form of
/// 1560x720, at `r90` (which the source can neither confirm nor deny), 60 left and 20 right. A run
/// completes, every frame of its records naming a producer that recorded no rotation and carrying
/// those insets; the Lab's observation and its declared operation take them as the run does (see
/// [`assert_taken_as_the_run`]), where until now all three ended `safe_area_form_undeclared`. The
/// icon at (790, 300) is found only under 60 left and 20 right, so neither 0 nor the sides swapped
/// was used.
#[test]
fn s5b_a_source_without_rotation_takes_the_one_form_of_its_display_size() {
    let trial = run_trial("one-form", &[(s5::SIZE, "r90", SIDES)], true);
    assert_producer_rotation(&trial.run, CaptureRotationObservation::NotProvidedBySource);
    assert_taken_as_the_run(&trial);
}

/// Work order test 2: the source records no rotation, and the model's file has two forms of
/// 1560x720, at `r90` (60 left, 20 right) and at `r270` (the sides swapped), or none of it (one
/// form of the portrait 720x1560 at `r0`). Neither is chosen between nor guessed: as before, a run
/// ends at its first frame, the Lab's observation is refused and its declared operation fails at
/// its before frame, each with `display_map_unresolved` (`safe_area_form_undeclared`) at
/// `display_map_build` with the frame's size and the file; nothing is sent.
#[test]
fn s5b_two_forms_of_the_size_or_none_are_refused_as_before() {
    let two: [Form; 2] = [(s5::SIZE, "r90", SIDES), (s5::SIZE, "r270", SWAPPED)];
    let none: [Form; 1] = [((720, 1560), "r0", [0, 60, 0, 20])];
    for (name, forms) in [("two-forms", &two[..]), ("no-form", &none[..])] {
        let trial = run_trial(name, forms, true);
        assert_eq!(
            trial.run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{name}: {:?}",
            trial.run.receipt
        );
        assert!(
            form_undeclared(trial.run.receipt.outcome()),
            "{name}: the run: {:?}",
            trial.run.receipt
        );
        assert!(trial.run_sent.is_empty(), "{name}: the run sent nothing");
        let Err(refused) = &trial.observed else {
            panic!("{name}: the observation is refused");
        };
        assert!(
            refused.receipt_outcome().is_some_and(form_undeclared),
            "{name}: the observation: {refused:?}"
        );
        let failure = trial
            .operated
            .operation()
            .record
            .failure
            .as_ref()
            .expect("the operation fails");
        assert_eq!(failure.stage, LabOperationStage::BeforeFrame, "{name}");
        assert!(
            form_undeclared(trial.operated.receipt().outcome()),
            "{name}: the operation: {:?}",
            trial.operated.receipt()
        );
        assert!(trial.lab_sent.is_empty(), "{name}: the Lab sent nothing");
    }
}

/// Work order test 3, unchanged: the source records `r0`, and the model's file has two forms of
/// 1560x720, at `r0` (60 left, 20 right) and at `r90` (the sides swapped). The frame takes the form
/// of its rotation, as before: a run completes, every frame of its records naming `r0` and
/// carrying 60 left and 20 right, and the Lab's observation and declared operation take them as the
/// run does (see [`assert_taken_as_the_run`]). Two forms of the size refuse only a source that
/// records no rotation; Workflow #522 S5's test 6 keeps the other half, a source that records `r0`
/// refused when the file's one form of the size is at `r90`.
#[test]
fn s5b_a_source_that_records_its_rotation_takes_that_rotations_form_as_before() {
    let trial = run_trial(
        "recorded",
        &[(s5::SIZE, "r0", SIDES), (s5::SIZE, "r90", SWAPPED)],
        false,
    );
    assert_producer_rotation(
        &trial.run,
        CaptureRotationObservation::Observed {
            rotation: CaptureRotation::R0,
            source: CaptureRotationSource::DumpsysDisplayOrientation,
        },
    );
    assert_taken_as_the_run(&trial);
}

/// The display's rotation `rotation` as a device's capture geometry records it.
fn stated(rotation: CaptureRotation) -> Option<CaptureRotationObservation> {
    Some(CaptureRotationObservation::Observed {
        rotation,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    })
}

/// `DisplayRuleView` asked once for each of `asks` (a frame's size, a rotation or none) on a Lab
/// host whose instance (an emulator, or a bound handset when `handset`) declares [`s5::MODEL`] with
/// `forms` under [`s5::anchors_on_the_safe_area`], for the game `neutral` and the package's base
/// 1280x720, as the client forms ask it.
fn ask(
    handset: bool,
    forms: &[Form],
    asks: &[((u32, u32), Option<CaptureRotationObservation>)],
) -> Vec<DisplayRuleView> {
    let temp = TempDir::new().expect("tempdir");
    declare_forms(&temp, forms);
    let declared = (Some(s5::anchors_on_the_safe_area()), Some(s5::MODEL));
    let (host, _) = if handset {
        s5::handset_lab_host(&temp, declared, None)
    } else {
        s5::lab_host(&temp, c1::BASE, declared, None)
    };
    let client = lab::lab_client(&temp);
    let views = asks
        .iter()
        .map(|(frame, rotation)| {
            client
                .display_rule_view(lab::ALIAS, c1::GAME, *frame, Some(c1::BASE), *rotation)
                .unwrap_or_else(|error| panic!("{frame:?} at {rotation:?}: the answer: {error:?}"))
        })
        .collect();
    drop(client);
    host.close().expect("close host");
    views
}

/// Whether `view` refuses a frame of `frame` size with `display_map_unresolved` and
/// `display_problem` `problem` at `display_map_build` with the frame's size (and, for
/// `rotation_unknown`, no base's size).
fn answers_refusal(view: &DisplayRuleView, problem: &str, (width, height): (u32, u32)) -> bool {
    view.map_kind.is_none()
        && view.unresolved.as_ref().is_some_and(|outcome| {
            let text = |key: &str| outcome.value(key).and_then(Value::as_str);
            let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
            outcome.code().as_str() == "display_map_unresolved"
                && text("display_problem") == Some(problem)
                && text("stage") == Some("display_map_build")
                && number("frame_width") == Some(u64::from(width))
                && number("frame_height") == Some(u64::from(height))
                && (problem != "rotation_unknown" || outcome.value("base_width").is_none())
        })
}

/// Work order test 4: the question the three client forms (`do --capture --dry-run`, `ensure
/// --capture`, `wait --capture`) ask for each frame set, `DisplayRuleView` naming the instance, the
/// game, the frame's size and the package's base and no rotation, is answered by the same rule. On
/// 1280x720 the rule scales by height on the screen (`s` = 1, the scale space the base); with 60
/// left and 20 right the anchor area is (60, 0, 1200, 720), not the base, so the frame maps by a
/// translation, where with no insets (an emulator that declares no model) it is the identity.
///
/// - The model's file has one form of 1280x720, at `r90`: asked without a rotation, or with
///   `not_provided_by_source`, the answer is the instance's rule and `translate`, the answer given
///   when `r90` is stated; stating `r0` is answered as before, the declaration's refusal
///   `safe_area_form_undeclared`; a 1560x720 frame, of which the file has no form, is still
///   `rotation_unknown`.
/// - The file has two forms of 1280x720, at `r90` and at `r270` (the sides swapped): asked without
///   a rotation, `rotation_unknown` as before; stating `r270`, `translate`.
/// - The coordinator's ruling: only an emulator instance takes the one form. On a bound handset
///   whose file has one form of 1560x720, at `r90` (60 left, 20 right; the anchor area (60, 0, 1480,
///   720), a translation), asked without a rotation or with `not_provided_by_source` the answer is
///   `rotation_unknown` as before, since the handset turned the other way shows the same size with
///   the sides swapped; stating `r90`, `translate`.
#[test]
fn s5b_the_client_forms_question_takes_the_one_form_of_the_size_and_not_one_of_two() {
    let unknown = Some(CaptureRotationObservation::NotProvidedBySource);
    let views = ask(
        false,
        &[(c1::BASE, "r90", SIDES)],
        &[
            (c1::BASE, None),
            (c1::BASE, unknown),
            (c1::BASE, stated(CaptureRotation::R90)),
            (c1::BASE, stated(CaptureRotation::R0)),
            (s5::SIZE, None),
        ],
    );
    let [absent, not_provided, at_r90, at_r0, other_size] = views.as_slice() else {
        panic!("five answers: {views:?}");
    };
    assert_eq!(absent.rule_source, DisplayRuleSource::Instance);
    assert_eq!(
        absent.map_kind,
        Some(DisplayMapKind::Translate),
        "{absent:?}"
    );
    assert!(absent.unresolved.is_none(), "{absent:?}");
    assert_eq!(
        not_provided, absent,
        "an unknown rotation is answered as none"
    );
    assert_eq!(
        at_r90, absent,
        "the answer when the form's rotation is stated"
    );
    assert!(
        answers_refusal(at_r0, "safe_area_form_undeclared", c1::BASE),
        "{at_r0:?}"
    );
    assert!(
        answers_refusal(other_size, "rotation_unknown", s5::SIZE),
        "{other_size:?}"
    );

    let views = ask(
        false,
        &[(c1::BASE, "r90", SIDES), (c1::BASE, "r270", SWAPPED)],
        &[(c1::BASE, None), (c1::BASE, stated(CaptureRotation::R270))],
    );
    let [absent, at_r270] = views.as_slice() else {
        panic!("two answers: {views:?}");
    };
    assert_eq!(absent.rule_source, DisplayRuleSource::Instance);
    assert!(
        answers_refusal(absent, "rotation_unknown", c1::BASE),
        "never one of two: {absent:?}"
    );
    assert_eq!(
        at_r270.map_kind,
        Some(DisplayMapKind::Translate),
        "{at_r270:?}"
    );

    let views = ask(
        true,
        &[(s5::SIZE, "r90", SIDES)],
        &[
            (s5::SIZE, None),
            (s5::SIZE, unknown),
            (s5::SIZE, stated(CaptureRotation::R90)),
        ],
    );
    let [absent, not_provided, at_r90] = views.as_slice() else {
        panic!("three answers: {views:?}");
    };
    assert_eq!(absent.rule_source, DisplayRuleSource::Instance);
    assert!(
        answers_refusal(absent, "rotation_unknown", s5::SIZE),
        "a handset takes no one form: {absent:?}"
    );
    assert_eq!(
        not_provided, absent,
        "an unknown rotation is answered as none"
    );
    assert_eq!(
        at_r90.map_kind,
        Some(DisplayMapKind::Translate),
        "{at_r90:?}"
    );
}
