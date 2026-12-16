// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S5 (the coordinator's work order; `contracts/display-adapter.md` sections 9.3 and
//! 11): on an instance that declares a device model, under a rule that measures on the safe area,
//! the Lab's requests the Runtime serves take, for each frame the Runtime captures for them, the
//! insets the model's declaration gives that frame's logical display and rotation, as a run's frame
//! takes them, where until now they were refused `display_map_unresolved` (`safe_area_unavailable`).
//!
//! Workflow #392 DA-2b-C1's synthetic `neutral` game and 1280x720 package (`gate_392_da2b_c1`): page
//! `home` (its mark (0, 0, 1, 1) red) and `terminal` (green, after one input), the icon template
//! searched in (600, 280, 88, 88), the badge whose declared click is (1180, 300, 40, 40), the
//! navigation edges `to_icon` and `to_badge`, and the operation `op_a`, a `target_center` click on
//! the icon its guard found. The device's frames and display are 1560x720 at `r0`; each frame shows
//! the page in its first three rows, all across (so the anchors put the marks on it wherever the
//! safe area starts), and the icon at a device pixel of the test's. The instance's rule scales by
//! height on the screen (`s` = 1, the scale space 1560x720) and puts the anchors on the safe area:
//! with insets `left` and `right` the anchor area is (`left`, 0, 1560 - `left` - `right`, 720), its
//! room across 280 - `left` - `right`, so by the contract's hand rule a box of the last third moves
//! by 280 - `right` and one of the middle third by `left` + floor(room / 2). Every expected place is
//! worked out so in each test's comment, never by the code under test; a test that compares with a
//! run runs the same package on a run's host whose frames, rule and declaration are the same.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_392_da3 as da3;
use super::gate_392_da4bd as da4bd;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_412_b3_s2 as lab;
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureGeometryObservation, CaptureInsets, LabOperationEnd, LabOperationStage,
};
use serde_json::{Value, json};

/// The device's frames and display, at `r0`.
pub(super) const SIZE: (u32, u32) = (1560, 720);
/// The device model the instances declare.
pub(super) const MODEL: &str = "neutral-model-a";
/// The run hosts' one instance, which Workflow #392 DA-3's `run` runs on.
const RUN_ALIAS: &str = "neutral.instance";
/// The colours of `home` (before any input) and `terminal` (after one), as the package reads them.
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 255, 0];
/// The seed a declared operation is given.
pub(super) const SEED: u64 = 23;
/// The handset's neutral fake serial, distinct from the other test modules'.
const SERIAL: &str = "TESTSERIAL0522";

/// The instance's rule as its `instances[]` entry writes it: by height on the screen, the anchors on
/// the safe area.
pub(super) fn anchors_on_the_safe_area() -> Value {
    json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "safe_area"})
}

/// Declares [`MODEL`] in `<state root>/display-safe-area/phone.json` with one form: the display
/// [`SIZE`] at `rotation` and the insets `[left, top, right, bottom]`.
fn declare(temp: &TempDir, rotation: &str, [left, top, right, bottom]: [u32; 4]) {
    da4bd::write_declaration(
        temp,
        "phone.json",
        &json!({
            "schema_version": "actingcommand.display-safe-area.v1",
            "models": [MODEL],
            "forms": [{
                "display": {"width": SIZE.0, "height": SIZE.1},
                "rotation": rotation,
                "insets": {"left": left, "top": top, "right": right, "bottom": bottom}
            }]
        }),
    );
}

/// `state`'s frames, rows `row` pixels long: the page in the first three rows, all across, `home`
/// before any input and `terminal` after one; with `icon`, the package's icon (four flat quadrants,
/// [`c1::ICON`] a side) at that device pixel.
fn paint(state: &FakeState, row: usize, icon: Option<(usize, usize)>) {
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = if inputs > 0 { TERMINAL } else { HOME };
            let mut pixels = (0..3 * row).map(|at| (at, page)).collect::<Vec<_>>();
            if let Some((left, top)) = icon {
                pixels.extend((0..c1::ICON).flat_map(move |down| {
                    (0..c1::ICON).map(move |across| {
                        (
                            (top + down) * row + left + across,
                            c1::quadrants(across, down),
                        )
                    })
                }));
            }
            pixels
        },
    ));
}

/// A Lab host (Workflow #392 DA-2b-C1's, an emulator) whose instance's frames and display are
/// `size`, painted by [`paint`] with the icon at `icon`; its entry writes the rule and declares the
/// model of `declared` when given.
pub(super) fn lab_host(
    temp: &TempDir,
    size: (u32, u32),
    declared: (Option<Value>, Option<&str>),
    icon: Option<(usize, usize)>,
) -> (RuntimeHost, Arc<FakeState>) {
    let (host, state) = c1::lab_host_declaring(temp, size, None, declared, None);
    paint(&state, size.0 as usize, icon);
    (host, state)
}

/// [`lab_host`] on [`SIZE`] whose one instance is a bound handset.
pub(super) fn handset_lab_host(
    temp: &TempDir,
    (rule, model): (Option<Value>, Option<&str>),
    icon: Option<(usize, usize)>,
) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(SIZE);
    state.observed_open.store(true, Ordering::Release);
    paint(&state, SIZE.0 as usize, icon);
    let registered = instance_id();
    let provider = FakeProvider::one(lab::ALIAS, registered, Arc::clone(&state)).with_resolved_for(
        lab::ALIAS,
        resolved_handset(lab::ALIAS, registered, bound(lab::ALIAS, SERIAL)),
    );
    let host = lab::start_with(
        temp,
        provider,
        da2b_b::manifest_with_model(registered, rule, model),
        None,
    );
    (host, state)
}

/// A run's host (Workflow #392 DA-2b-B's emulator endpoint, alias [`RUN_ALIAS`]) whose frames are
/// the Lab hosts': [`SIZE`], painted by [`paint`] with the icon at `icon`; its entry writes the rule
/// and declares the model of `declared` when given.
pub(super) fn run_host(
    temp: &TempDir,
    (rule, model): (Option<Value>, Option<&str>),
    icon: Option<(usize, usize)>,
) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(SIZE);
    paint(&state, SIZE.0 as usize, icon);
    let registered = instance_id();
    let resolved = actingcommand_execution_kernel::ResolvedExecutionInstance::new(
        registered,
        "127.0.0.1:16384",
    )
    .with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
        "127.0.0.1",
        16384,
        false,
    ));
    let provider = FakeProvider::one(RUN_ALIAS, registered, Arc::clone(&state))
        .with_resolved_override(Arc::new(std::sync::Mutex::new(resolved)));
    let host = RuntimeHost::start(
        config(temp).with_config_manifest(da2b_b::manifest_with_model(registered, rule, model)),
        Arc::new(provider),
    )
    .expect("a run's host");
    (host, state)
}

/// Every geometry record of `run`, and there is one, carries the insets `[left, top, right,
/// bottom]` on its frame (its producer's geometry, where a run's frame takes its declared insets).
pub(super) fn assert_run_insets(run: &da3::InputRun, [left, top, right, bottom]: [u32; 4]) {
    assert!(!run.geometry.is_empty(), "a geometry record");
    for record in &run.geometry {
        let taken = match record.frame.as_ref().map(|frame| &frame.producer) {
            Some(CaptureGeometryObservation::Observed(geometry)) => geometry.safe_insets,
            _ => None,
        };
        assert_eq!(
            taken,
            Some(CaptureInsets {
                left,
                top,
                right,
                bottom
            }),
            "{record:?}"
        );
    }
}

/// The inputs the device received.
pub(super) fn sent(state: &FakeState) -> Vec<InputAction> {
    state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone()
}

/// Work order test 1, insets alike on both sides: the model's declaration gives 1560x720 at `r0` 40
/// left and 40 right. The anchor area is (40, 0, 1480, 720), its room 200: the badge's click (1180,
/// 300, 40, 40), its centre in the last third, lands at 40 + 1180 + 200 = 1420 (1460 with no
/// insets), its point (1200, 320) at (1440, 320); the icon's search region, in the middle third,
/// at 40 + 600 + 100 = 740, where the icon drawn at (760, 300) is found. A run of the package on
/// the same device, rule and declaration completes, every frame of its records carrying 40 and 40,
/// finds the icon at (760, 300, 48, 48) and taps (784, 324). The Lab, which refused both requests
/// before, takes the same insets: its `observe --capture` answers the scale frame 1560x720 with the
/// badge's element at (1420, 300, 40, 40) and (1440, 320) and the icon's where the run found it,
/// its point (784, 324); its declared operation `op_a` is confirmed, its attempt keeping the run's
/// base input and the device receiving what the run sent.
#[test]
fn s5_a_declared_model_gives_the_lab_the_runs_insets_alike_on_both_sides() {
    let insets = [40, 0, 40, 0];
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    let run_temp = TempDir::new().expect("tempdir");
    declare(&run_temp, "r0", insets);
    let (runs, run_state) = run_host(
        &run_temp,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((760, 300)),
    );
    let run = da3::run(&runs, &run_temp, "alike", &bytes);
    let run_events = runs
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_run_insets(&run, insets);
    let (_, run_region) = c1::run_icon(&run_events);
    assert_eq!(run_region, (760, 300, 48, 48), "where the run found it");
    let run_sent = sent(&run_state);
    assert_eq!(run_sent, [InputAction::Tap { x: 784, y: 324 }], "the run's");

    let temp = TempDir::new().expect("tempdir");
    declare(&temp, "r0", insets);
    let (host, state) = lab_host(
        &temp,
        SIZE,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((760, 300)),
    );
    let path = c1::package_file(&temp, "alike", &bytes);
    let client = lab::lab_client(&temp);
    let observed = c1::observe(&client, &path).expect("the observation");
    let operated = lab::run_operation(&client, &path, Some(SEED));
    drop(client);
    host.close().expect("close host");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        SIZE,
        "the scale frame"
    );
    assert_eq!(
        c1::element_input(projection, "to_badge"),
        c1::tap((1420, 300, 40, 40), (1440, 320)),
        "the badge's click, moved by 280 less the right inset"
    );
    assert_eq!(
        c1::element_input(projection, "to_icon"),
        c1::tap(run_region, (784, 324)),
        "the icon where the run found it"
    );
    let record = &operated.operation().record;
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
        run.effects
            .iter()
            .map(|effect| effect.action.clone())
            .collect::<Vec<_>>(),
        "the run's base input"
    );
    assert_eq!(sent(&state), run_sent, "the Lab sends what the run sends");
}

/// Work order test 2, insets that differ by side: the declaration gives 60 left and 20 right. The
/// anchor area is (60, 0, 1480, 720), its room 200: the badge's click lands at 60 + 1180 + 200 =
/// 1440, its point at (1460, 320) (with the sides swapped, 1400; with no insets, 1460); the icon's
/// search region at 60 + 600 + 100 = 760, (760, 280, 88, 88), so the icon drawn at (790, 300),
/// whose right edge 838 is beyond 828 and 808, the region's right edge with no insets and with the
/// sides swapped, is found only under these. A run on the same device, rule and declaration
/// completes, every frame of its records carrying 60 left and 20 right, finds the icon at (790,
/// 300, 48, 48) and taps it at (814, 324): the base box (630, 300, 48, 48), whose centre 654 is in
/// the middle third, moved by 60 + 100. The Lab's `observe --capture` answers the badge's element at
/// (1440, 300, 40, 40) and (1460, 320) and the icon's where the run found it, its point (814, 324);
/// a Lab operation pressing the icon's element keeps that geometry and the device receives what the
/// run sent.
#[test]
fn s5_insets_that_differ_by_side_are_taken_on_their_own_sides() {
    let insets = [60, 0, 20, 0];
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    let run_temp = TempDir::new().expect("tempdir");
    declare(&run_temp, "r0", insets);
    let (runs, run_state) = run_host(
        &run_temp,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((790, 300)),
    );
    let run = da3::run(&runs, &run_temp, "sides", &bytes);
    let run_events = runs
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_run_insets(&run, insets);
    let (_, run_region) = c1::run_icon(&run_events);
    assert_eq!(run_region, (790, 300, 48, 48), "where the run found it");
    let run_sent = sent(&run_state);
    assert_eq!(run_sent, [InputAction::Tap { x: 814, y: 324 }], "the run's");

    let temp = TempDir::new().expect("tempdir");
    declare(&temp, "r0", insets);
    let (host, state) = lab_host(
        &temp,
        SIZE,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((790, 300)),
    );
    let path = c1::package_file(&temp, "sides", &bytes);
    let client = lab::lab_client(&temp);
    let observed = c1::observe(&client, &path).expect("the observation");
    let pressed = c1::press(&client, &path, c1::element("to_icon"));
    drop(client);
    host.close().expect("close host");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert_eq!(
        c1::element_input(projection, "to_badge"),
        c1::tap((1440, 300, 40, 40), (1460, 320)),
        "the badge's click, moved by 280 less the right inset"
    );
    assert_eq!(
        c1::element_input(projection, "to_icon"),
        c1::tap(run_region, (814, 324)),
        "the icon where the run found it"
    );
    let record = &pressed.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    assert_eq!(
        record.prepared.geometry,
        Some(c1::tap(run_region, (814, 324))),
        "the element as found"
    );
    assert_eq!(sent(&state), run_sent, "the Lab sends what the run sends");
}

/// Work order test 3, unchanged: an emulator that declares no device model takes 0, as before,
/// whatever the declaration directory holds (here a file of [`MODEL`] giving 60 left and 20 right).
/// Under the anchors on the safe area its `observe --capture` answers exactly what it answers under
/// the anchors on the screen: the badge's element at (1460, 300, 40, 40) and (1480, 320), moved by
/// the whole room 280, and the icon drawn at (760, 300) found there, its point (784, 324).
#[test]
fn s5_an_emulator_that_declares_no_model_takes_0_as_before() {
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    let mut projections = Vec::new();
    for rule in [anchors_on_the_safe_area(), da2b_b::by_height()] {
        let temp = TempDir::new().expect("tempdir");
        declare(&temp, "r0", [60, 0, 20, 0]);
        let (host, _) = lab_host(&temp, SIZE, (Some(rule), None), Some((760, 300)));
        let path = c1::package_file(&temp, "emulator", &bytes);
        let client = lab::lab_client(&temp);
        let observed = c1::observe(&client, &path).expect("the observation");
        drop(client);
        host.close().expect("close host");
        projections.push(observed.observation().projection.clone());
    }
    let [on_the_safe_area, on_the_screen] = projections.as_slice() else {
        panic!("two projections");
    };
    assert_eq!(
        c1::element_input(on_the_safe_area, "to_badge"),
        c1::tap((1460, 300, 40, 40), (1480, 320)),
        "insets 0"
    );
    assert_eq!(
        c1::element_input(on_the_safe_area, "to_icon"),
        c1::tap((760, 300, 48, 48), (784, 324))
    );
    assert_eq!(
        on_the_safe_area, on_the_screen,
        "the projection under the anchors on the screen"
    );
}

/// Work order test 4, unchanged: a handset that declares no device model takes no insets, and the
/// frame gate refuses the rule on the safe area, as before, whatever the declaration directory
/// holds: the observation is refused and the element operation fails at its before projection,
/// each with `display_map_unresolved` (`safe_area_unavailable`) at `display_map_build` with the
/// frame's size 1560x720 and the base's 1280x720; nothing is sent.
#[test]
fn s5_a_handset_that_declares_no_model_is_refused_as_before() {
    let temp = TempDir::new().expect("tempdir");
    declare(&temp, "r0", [60, 0, 20, 0]);
    let (host, state) = handset_lab_host(
        &temp,
        (Some(anchors_on_the_safe_area()), None),
        Some((790, 300)),
    );
    let path = c1::package_file(
        &temp,
        "handset",
        &c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon()),
    );
    let client = lab::lab_client(&temp);
    let Err(refused) = c1::observe(&client, &path) else {
        panic!("the observation is refused");
    };
    let pressed = c1::press(&client, &path, c1::element("to_badge"));
    drop(client);
    host.close().expect("close host");
    let unavailable = |outcome: &Outcome| {
        let text = |key: &str| outcome.value(key).and_then(Value::as_str);
        let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
        outcome.code().as_str() == "display_map_unresolved"
            && text("display_problem") == Some("safe_area_unavailable")
            && text("stage") == Some("display_map_build")
            && number("frame_width") == Some(1560)
            && number("frame_height") == Some(720)
            && number("base_width") == Some(1280)
            && number("base_height") == Some(720)
    };
    assert!(
        refused.receipt_outcome().is_some_and(unavailable),
        "the observation: {refused:?}"
    );
    let failure = pressed
        .operation()
        .record
        .failure
        .as_ref()
        .expect("the operation fails");
    assert_eq!(failure.stage, LabOperationStage::BeforeProjection);
    assert!(
        unavailable(pressed.receipt().outcome()),
        "the operation: {:?}",
        pressed.receipt()
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}

/// Work order test 5, unchanged: without a rule, or under a rule that measures nothing on the safe
/// area, an instance that declares a device model (its file giving 60 left and 20 right) is
/// answered exactly as one that declares none. On 1560x720 under the rule by height on the screen
/// both `observe --capture` answer the badge's element at (1460, 300, 40, 40) and (1480, 320); on
/// 1920x1080 without a rule (a pure scale) both answer the base, the badge's element where it is
/// declared, (1180, 300, 40, 40) and (1200, 320).
#[test]
fn s5_without_a_rule_on_the_safe_area_a_declared_model_changes_nothing() {
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    for (size, rule, icon, badge) in [
        (
            SIZE,
            Some(da2b_b::by_height()),
            Some((760, 300)),
            ((1460, 300, 40, 40), (1480, 320)),
        ),
        ((1920, 1080), None, None, ((1180, 300, 40, 40), (1200, 320))),
    ] {
        let mut projections = Vec::new();
        for model in [Some(MODEL), None] {
            let temp = TempDir::new().expect("tempdir");
            if model.is_some() {
                declare(&temp, "r0", [60, 0, 20, 0]);
            }
            let (host, _) = lab_host(&temp, size, (rule.clone(), model), icon);
            let path = c1::package_file(&temp, "unchanged", &bytes);
            let client = lab::lab_client(&temp);
            let observed = c1::observe(&client, &path).expect("the observation");
            drop(client);
            host.close().expect("close host");
            projections.push(observed.observation().projection.clone());
        }
        let [declared, undeclared] = projections.as_slice() else {
            panic!("{size:?}: two projections");
        };
        assert_eq!(
            c1::element_input(declared, "to_badge"),
            c1::tap(badge.0, badge.1),
            "{size:?}"
        );
        assert_eq!(
            declared, undeclared,
            "{size:?}: the projection without a model"
        );
    }
}

/// The declaration's refusal is the run's: the model's file covers 1560x720 at `r90` only, and the
/// device's capture geometry records `r0`. A run of the package on that device ends at its first
/// frame with `display_map_unresolved` (`safe_area_form_undeclared`) at `display_map_build` with the
/// frame's size and the file; the Lab answers the same: its `observe --capture` is refused so, and
/// its declared operation `op_a` fails at its before frame so, the frame it captured listed and
/// nothing sent.
#[test]
fn s5_a_frame_its_models_declaration_has_no_form_for_ends_a_lab_request_as_a_run() {
    let bytes = c1::package(c1::WIDE_REGION, 0.9, c1::centre_on_icon());
    let run_temp = TempDir::new().expect("tempdir");
    declare(&run_temp, "r90", [60, 0, 20, 0]);
    let (runs, _) = run_host(
        &run_temp,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((790, 300)),
    );
    let run = da3::run(&runs, &run_temp, "no-form", &bytes);
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );

    let temp = TempDir::new().expect("tempdir");
    declare(&temp, "r90", [60, 0, 20, 0]);
    let (host, state) = lab_host(
        &temp,
        SIZE,
        (Some(anchors_on_the_safe_area()), Some(MODEL)),
        Some((790, 300)),
    );
    let path = c1::package_file(&temp, "no-form", &bytes);
    let client = lab::lab_client(&temp);
    let Err(refused) = c1::observe(&client, &path) else {
        panic!("the observation is refused");
    };
    let operated = lab::run_operation(&client, &path, Some(SEED));
    drop(client);
    host.close().expect("close host");
    let undeclared = |outcome: &Outcome| {
        let text = |key: &str| outcome.value(key).and_then(Value::as_str);
        let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
        outcome.code().as_str() == "display_map_unresolved"
            && text("display_problem") == Some("safe_area_form_undeclared")
            && text("stage") == Some("display_map_build")
            && number("frame_width") == Some(1560)
            && number("frame_height") == Some(720)
            && text("path").is_some_and(|path| path.ends_with("phone.json"))
    };
    assert!(
        undeclared(run.receipt.outcome()),
        "the run: {:?}",
        run.receipt
    );
    assert!(
        refused.receipt_outcome().is_some_and(undeclared),
        "the observation: {refused:?}"
    );
    let record = &operated.operation().record;
    let failure = record.failure.as_ref().expect("the operation fails");
    assert_eq!(failure.stage, LabOperationStage::BeforeFrame);
    assert!(
        undeclared(operated.receipt().outcome()),
        "the operation: {:?}",
        operated.receipt()
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}
