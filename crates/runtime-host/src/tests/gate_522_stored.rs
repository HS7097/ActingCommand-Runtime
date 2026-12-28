// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 (`contracts/display-adapter.md` section 15, "The entries that only read"; the
//! coordinator's rulings of 12-20 on the first-run calibration, items 21, 22 and 26): on an
//! instance whose rule is `calibrated`, a Lab request, a recovery ladder's comparison and
//! `DisplayRuleView` map by the row stored for their frame's exact shape as by a rule that gives
//! its factor; without that row they answer `calibration_missing`, send nothing and write nothing.
//!
//! The device, the game root and the row are #522 C3's (`gate_522_c3`): a 128x72 base on frames of
//! 280x112, which a calibrated run measures at 7/4, so that the scale frame is 160x64. The row the
//! readers find is the record such a run wrote on a host of its own: no digest and no factor is
//! made up here, and a reader that keyed its row otherwise than a run would find none.

use super::gate_392_da2a as da2a;
use super::gate_392_da2b_b::{manifest, manifest_with_section};
use super::gate_392_da2b_c1 as c1;
use super::gate_411_a35 as a35;
use super::gate_412_b3_s2 as lab;
use super::gate_522_c3::{self as c3, FRAME, Picture};
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_finished, ladder_setup_with_packages, rung_outcomes,
    wait_for_ladder_end, wait_until,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureInsets, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    ContainedObservationRequest, DisplayMapKind, DisplayRuleSource, FactScalar, LabOperationEnd,
    LabOperationSelection, LabOperationStage, ObservationFramePlan, RecoveryRung,
    RecoveryRungOutcome, RuntimePayload,
};
use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
use serde_json::{Value, json};
use std::sync::OnceLock;

const BASE: (u32, u32) = (128, 72);
/// Insets no frame of the measuring run reported: a frame that reports them differs in shape by
/// them alone.
const INSETS: CaptureInsets = CaptureInsets {
    left: 7,
    top: 0,
    right: 0,
    bottom: 0,
};
/// A base point in the last third along both axes, where the room (32 across, 8 less down) counts.
const POINT: (i32, i32) = (108, 56);

/// The record one calibrated run wrote, and the factor in it.
fn measured() -> &'static (ContractFactValue, u32) {
    static MEASURED: OnceLock<(ContractFactValue, u32)> = OnceLock::new();
    MEASURED.get_or_init(|| {
        let fixture = c3::Fixture::new();
        let run = fixture.run(FRAME, Picture::Good);
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Completed,
            "{:?}",
            run.receipt
        );
        let record = fixture
            .host
            .calibration_record_for_test(da2a::ALIAS)
            .expect("the fact store")
            .expect("the run's record");
        fixture.host.close().expect("close the measuring host");
        let FactContent::Inline { value } = record.content else {
            panic!("an inline record");
        };
        let factor = match &value {
            ContractFactValue::RecordList(rows) => match rows[1].get("factor_milli") {
                Some(FactScalar::Integer(factor)) => u32::try_from(*factor).expect("a factor"),
                other => panic!("the row's factor: {other:?}"),
            },
            other => panic!("a record list: {other:?}"),
        };
        (value, factor)
    })
}

fn calibrated() -> Value {
    json!({"scale": {"by": "calibrated"}, "anchor_area": "screen"})
}

fn given(factor_milli: u32) -> Value {
    json!({"scale": {"by": "factor", "factor_milli": factor_milli}, "anchor_area": "screen"})
}

/// The active calibration record of `alias`, byte for byte.
fn stored(host: &RuntimeHost, alias: &str) -> Vec<u8> {
    let record = host
        .calibration_record_for_test(alias)
        .expect("the fact store");
    serde_json::to_vec(&record).expect("the record's JSON")
}

/// How many records of any input `host`'s ledger holds.
fn input_records(host: &RuntimeHost) -> usize {
    all_events(host)
        .iter()
        .filter(|event| matches!(event.payload(), EventPayload::Input(_)))
        .count()
}

/// The outcomes of `host`'s `runtime.failed` records.
fn failures(host: &RuntimeHost) -> Vec<Outcome> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => Some(record.outcome().clone()),
            _ => None,
        })
        .collect()
}

/// `calibration_missing` for a frame of [`FRAME`].
fn missing(outcome: &Outcome) -> bool {
    let word = |key: &str| outcome.value(key).and_then(Value::as_str);
    let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
    outcome.code().as_str() == "display_map_unresolved"
        && word("display_problem") == Some("calibration_missing")
        && word("stage") == Some("display_map_build")
        && number("frame_width") == Some(u64::from(FRAME.0))
        && number("frame_height") == Some(u64::from(FRAME.1))
}

/// A Lab host whose one instance has the rule `rule` on C3's device and game root, which no run
/// has measured.
fn lab_host(temp: &TempDir, rule: Value) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state.physical_task_extent.lock().expect("extent") = Some(FRAME);
    *state.pixel_script.lock().expect("script") =
        Some(Arc::new(|_capture: usize, inputs: usize| {
            c3::pixels(
                FRAME.0 as usize,
                FRAME.1 as usize,
                Picture::Good,
                inputs == 0,
            )
        }));
    let registered = instance_id();
    let host = lab::start_with(
        temp,
        FakeProvider::one(lab::ALIAS, registered, Arc::clone(&state)),
        manifest(registered, Some(rule)),
        Some(c3::root(temp)),
    );
    (host, state)
}

/// The Lab's 128x72 package, whose operation taps [`POINT`].
fn lab_package(temp: &TempDir) -> PathBuf {
    lab::write_package(
        temp,
        BASE,
        json!({
            "id": lab::OPERATION, "from": "page_a", "to": "page_b",
            "click": {"kind": "point", "x": POINT.0, "y": POINT.1},
            "unguarded_trusted_coordinate": true, "retryable": false
        }),
    )
}

/// `observe --capture` and a declared operation on the instance with the stored row answer and
/// press as on one whose rule gives that factor: the same projection of the 160x64 scale frame and
/// the same tap. By hand the tap is ((108 + 32) * 7/4, (56 - 8) * 7/4) = (245, 84), to the pixel
/// that a factor measured a thousandth off moves it; under a factor of 1 it would be (260, 96).
#[test]
fn a_lab_request_maps_and_presses_by_the_stored_row_as_by_the_factor_given() {
    let (record, factor) = measured();
    let mut answers = Vec::new();
    for (rule, seeded) in [(calibrated(), true), (given(*factor), false)] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state) = lab_host(&temp, rule);
        if seeded {
            host.publish_calibration_for_test(lab::ALIAS, record.clone())
                .expect("seed the row");
        }
        let before = stored(&host, lab::ALIAS);
        let package = lab_package(&temp);
        let client = lab::lab_client(&temp);
        let observed = c1::observe(&client, &package).expect("the observation");
        let operated = lab::run_operation(&client, &package, Some(23));
        drop(client);
        assert_eq!(stored(&host, lab::ALIAS), before, "the fact");
        host.close().expect("close host");
        let operation = &operated.operation().record;
        assert!(operation.failure.is_none(), "{:?}", operation.failure);
        assert_eq!(
            operation
                .operation_result
                .as_ref()
                .map(|result| &result.end),
            Some(&LabOperationEnd::Confirmed)
        );
        let sent = state.input_actions.lock().expect("fake inputs").clone();
        answers.push((observed.observation().projection.clone(), sent));
    }
    let [by_the_row, by_the_factor] = answers.as_slice() else {
        panic!("two answers");
    };
    assert_eq!(by_the_row, by_the_factor);
    let (projection, sent) = by_the_row;
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        (160, 64),
        "the scale frame"
    );
    let [InputAction::Tap { x, y }] = sent.as_slice() else {
        panic!("one tap: {sent:?}");
    };
    assert!(
        (244..=246).contains(x) && (83..=85).contains(y),
        "({x}, {y})"
    );
}

/// Without the row of the frame's shape every Lab request is refused `calibration_missing` with
/// the frame's size and sends nothing: with no record, with the row and a frame that differs from
/// it in its insets alone, and with a record that cannot be read whole, of which each request
/// warns once. The fact stays as it was.
#[test]
fn a_lab_request_without_its_frames_row_is_refused_before_any_input() {
    let row = &measured().0;
    let unreadable = ContractFactValue::RecordList(Vec::new());
    for (case, record, insets, warnings) in [
        ("no record", None, None, 0),
        ("other insets", Some(row), Some(INSETS), 0),
        ("unreadable", Some(&unreadable), None, 3),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state) = lab_host(&temp, calibrated());
        if let Some(record) = record {
            host.publish_calibration_for_test(lab::ALIAS, record.clone())
                .expect("seed the record");
        }
        *state.physical_task_safe_insets.lock().expect("insets") = insets;
        let before = stored(&host, lab::ALIAS);
        let package = lab_package(&temp);
        let client = lab::lab_client(&temp);
        let Err(refused) = c1::observe(&client, &package) else {
            panic!("{case}: the observation is refused");
        };
        let declared = lab::run_operation(&client, &package, Some(23));
        let coordinate = c1::press(
            &client,
            &package,
            LabOperationSelection::Coordinates {
                action: InputAction::Tap {
                    x: POINT.0,
                    y: POINT.1,
                },
            },
        );
        drop(client);
        assert!(
            refused.receipt_outcome().is_some_and(missing),
            "{case}: {refused:?}"
        );
        for (operated, stage) in [
            (&declared, LabOperationStage::BeforeFrame),
            (&coordinate, LabOperationStage::BeforeProjection),
        ] {
            assert!(
                missing(operated.receipt().outcome()),
                "{case}: {:?}",
                operated.receipt()
            );
            let failure = operated.operation().record.failure.as_ref();
            assert_eq!(failure.map(|failure| failure.stage), Some(stage), "{case}");
        }
        assert_eq!(input_records(&host), 0, "{case}: no input record");
        assert_eq!(state.input_count.load(Ordering::Acquire), 0, "{case}");
        assert_eq!(stored(&host, lab::ALIAS), before, "{case}: the fact");
        let warned = failures(&host)
            .iter()
            .filter(|outcome| {
                outcome.code().as_str() == DisplayCode::CalibrationRecordUnreadable.as_str()
            })
            .count();
        assert_eq!(warned, warnings, "{case}: the warnings");
        host.close().expect("close host");
    }
}

/// The display's rotation as a device's capture geometry records it.
fn stated(rotation: CaptureRotation) -> Option<CaptureRotationObservation> {
    Some(CaptureRotationObservation::Observed {
        rotation,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    })
}

/// `DisplayRuleView` on the instance a run calibrated answers for that run's shape as for the
/// factor given, a translation by the instance's rule. A shape that differs in one part, the
/// rotation unstated or another, or another size, is `calibration_missing`, and so is every shape
/// on an instance no run has measured. Nothing is sent, and the fact stays as it was.
#[test]
fn the_rule_view_answers_by_the_stored_row_and_by_no_other_shape() {
    let (_, factor) = measured();
    let temp = TempDir::new().expect("tempdir");
    let (host, _) = lab_host(&temp, given(*factor));
    let client = lab::lab_client(&temp);
    let by_the_factor = client
        .display_rule_view(
            lab::ALIAS,
            c1::GAME,
            FRAME,
            Some(BASE),
            stated(CaptureRotation::R0),
        )
        .expect("the answer under the factor given");
    drop(client);
    host.close().expect("close host");

    let fixture = c3::Fixture::new();
    let client = lab::lab_client(&fixture.temp);
    let ask = |frame: (u32, u32), rotation: Option<CaptureRotationObservation>| {
        client
            .display_rule_view(da2a::ALIAS, c1::GAME, frame, Some(BASE), rotation)
            .unwrap_or_else(|error| panic!("{frame:?} at {rotation:?}: {error:?}"))
    };
    let unmeasured = ask(FRAME, stated(CaptureRotation::R0));
    assert_eq!(unmeasured.rule_source, DisplayRuleSource::Instance);
    assert_eq!(unmeasured.map_kind, None);
    assert!(
        unmeasured.unresolved.as_ref().is_some_and(missing),
        "{unmeasured:?}"
    );
    assert_eq!(input_records(&fixture.host), 0);
    assert!(
        fixture
            .host
            .calibration_record_for_test(da2a::ALIAS)
            .expect("the fact store")
            .is_none()
    );

    let run = fixture.run(FRAME, Picture::Good);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let before = stored(&fixture.host, da2a::ALIAS);
    let sent = input_records(&fixture.host);
    let found = ask(FRAME, stated(CaptureRotation::R0));
    assert_eq!(found.rule_source, DisplayRuleSource::Instance);
    assert_eq!(found.map_kind, Some(DisplayMapKind::Translate), "{found:?}");
    assert_eq!(found, by_the_factor);
    for (frame, rotation) in [
        (FRAME, None),
        (FRAME, stated(CaptureRotation::R90)),
        ((320, 128), stated(CaptureRotation::R0)),
    ] {
        let view = ask(frame, rotation);
        assert_eq!(view.rule_source, DisplayRuleSource::Instance);
        assert_eq!(view.map_kind, None);
        assert_eq!(
            view.unresolved,
            Some(
                Outcome::new(DisplayCode::MapUnresolved)
                    .display_problem(DisplayProblem::CalibrationMissing)
                    .stage(DisplayLocation::MapBuild)
                    .frame_width(frame.0)
                    .frame_height(frame.1)
            ),
            "{frame:?} at {rotation:?}"
        );
    }
    drop(client);
    assert_eq!(input_records(&fixture.host), sent, "nothing sent");
    assert_eq!(stored(&fixture.host, da2a::ALIAS), before, "the fact");
    fixture.host.close().expect("close host");
}

/// Since 0.12.198 (`runtime-client` 45; `contracts/display-adapter.md` section 11): a client that
/// observed a frame and names it, stating no rotation, is answered by the stored row as one that
/// states the rotation the frame recorded, which the answer says, although the display is turned by
/// then. A frame that recorded another rotation, or none, has no row and says so; a frame the
/// Runtime does not hold (an identity it never answered, another size) is judged with its rotation
/// unknown, as without its identity, and the answer says no rotation. The fact stays as it was.
///
/// The row is the one a run of this host wrote. The view looks for it under the server of the
/// instance's configured identity, else of the last package a run admitted on it; this instance has
/// no configured identity, so the run gives the server too.
#[test]
fn the_rule_view_of_an_observed_frame_takes_the_rotation_that_frame_recorded() {
    let fixture = c3::Fixture::new();
    let run = fixture.run(FRAME, Picture::Good);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let (host, state) = (&fixture.host, &fixture.state);
    let before = stored(host, da2a::ALIAS);
    let sent = input_records(host);
    let client = lab::lab_client(&fixture.temp);
    let observe = || {
        let observed = client
            .observe_readonly(da2a::ALIAS)
            .expect("the observation");
        let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) =
            observed.receipt().result()
        else {
            panic!("an observation: {:?}", observed.receipt());
        };
        assert_eq!((observation.width(), observation.height()), FRAME);
        *observation
            .artifact()
            .frame_id()
            .expect("the frame's identity")
    };
    let upright = observe();
    *state.physical_task_rotation.lock().expect("rotation") = Some(CaptureRotation::R90);
    let turned = observe();
    state
        .physical_task_rotation_unrecorded
        .store(true, Ordering::Release);
    let unrecorded = observe();

    let by_rotation = |frame: (u32, u32), rotation: Option<CaptureRotationObservation>| {
        client
            .display_rule_view(da2a::ALIAS, c1::GAME, frame, Some(BASE), rotation)
            .unwrap_or_else(|error| panic!("{frame:?} at {rotation:?}: {error:?}"))
    };
    let found = by_rotation(FRAME, stated(CaptureRotation::R0));
    assert_eq!(found.map_kind, Some(DisplayMapKind::Translate), "{found:?}");
    let never_answered = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_frame_id()
        .expect("a frame's identity")
        .transport();
    let other_size = (320, 128);
    for (case, frame, frame_id, rotation, expected) in [
        (
            "the frame of the row's rotation",
            FRAME,
            upright,
            stated(CaptureRotation::R0),
            found,
        ),
        (
            "the turned frame",
            FRAME,
            turned,
            stated(CaptureRotation::R90),
            by_rotation(FRAME, stated(CaptureRotation::R90)),
        ),
        (
            "a frame without a rotation",
            FRAME,
            unrecorded,
            Some(CaptureRotationObservation::NotProvidedBySource),
            by_rotation(FRAME, None),
        ),
        (
            "an identity never answered",
            FRAME,
            never_answered,
            None,
            by_rotation(FRAME, None),
        ),
        (
            "another size",
            other_size,
            upright,
            None,
            by_rotation(other_size, None),
        ),
    ] {
        let view = client
            .display_rule_view_of_frame(da2a::ALIAS, c1::GAME, frame, Some(BASE), frame_id)
            .unwrap_or_else(|error| panic!("{case}: {error:?}"));
        // The answer to the stated rotation says no frame's; every other member is its.
        assert_eq!(expected.frame_rotation, None, "{case}");
        assert_eq!(
            view,
            actingcommand_contract::DisplayRuleView {
                frame_rotation: rotation,
                ..expected
            },
            "{case}"
        );
        assert_eq!(
            view.map_kind.is_some(),
            frame_id == upright && frame == FRAME,
            "{case}: the row is found for its rotation alone"
        );
    }
    drop(client);
    assert_eq!(input_records(host), sent, "nothing sent");
    assert_eq!(stored(host, da2a::ALIAS), before, "the fact");
    fixture.host.close().expect("close host");
}

/// A calibrated instance with the stored row whose scheduled run and return-home run failed on an
/// unknown, moving screen, its ladder holding (#411 A35, A56).
struct HeldLadder {
    root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    /// Whether the screen shows the package's pages: `home` before any input, then `terminal`.
    known: Arc<AtomicBool>,
}

fn held_ladder() -> HeldLadder {
    let root = TempDir::new().expect("tempdir");
    let package = da2a::package_paced(BASE, (10, 50, 5_000));
    let (config, request) = ladder_setup_with_packages(root.path(), &package, &package);
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state.physical_task_extent.lock().expect("extent") = Some(FRAME);
    let known = Arc::new(AtomicBool::new(false));
    let shown = Arc::clone(&known);
    // The page's colour in the top left, over 3x3 scale pixels, and a lower half that turns from
    // black to white and back at every capture.
    *state.pixel_script.lock().expect("script") = Some(Arc::new(
        move |capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let (width, height) = (FRAME.0 as usize, FRAME.1 as usize);
            let page = if !shown.load(Ordering::Acquire) {
                [9; 3]
            } else if inputs == 0 {
                da2a::HOME
            } else {
                da2a::TERMINAL
            };
            let moving = if capture.is_multiple_of(2) {
                [0; 3]
            } else {
                [255; 3]
            };
            (0..width * height)
                .filter_map(|index| {
                    let (x, y) = (index % width, index / width);
                    if x < 6 && y < 6 {
                        Some((index, page))
                    } else {
                        (y >= height / 2).then_some((index, moving))
                    }
                })
                .collect()
        },
    ));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let registered = instance_id();
    let ladder = json!({"busy": {"poll_ms": 100, "screen": a35::screen_config()}});
    let host = RuntimeHost::start(
        config
            .with_runtime_clock(clock.clone())
            .with_standard_packs_root(Some(c3::root(&root)))
            .with_config_manifest(manifest_with_section(
                registered,
                (Some(calibrated()), None),
                Some(("recovery_ladder", ladder)),
            )),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::clone(&state),
        )),
    )
    .expect("the ladder's host");
    host.publish_calibration_for_test(POLICY_INSTANCE_ALIAS, measured().0.clone())
        .expect("seed the row");
    let context = admit_ladder_run(&host, &request);
    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert!(!failed.is_fatal(), "{}", failed.code());
    wait_until("the screen-changing record", || changing(&host) == 1);
    HeldLadder {
        root,
        host,
        state,
        clock,
        known,
    }
}

/// How many verdicts of a changing screen the ladder recorded.
fn changing(host: &RuntimeHost) -> usize {
    rung_outcomes(&all_events(host))
        .iter()
        .filter(|(_, _, code)| {
            code.as_deref() == Some(HostCode::RecoveryRungScreenChanging.as_str())
        })
        .count()
}

/// The screen shows the return-home package's entry page, still moving, and the hold ends: waits
/// for what the recheck does, another verdict or the ladder's end.
fn recheck(ladder: &HeldLadder) {
    ladder.known.store(true, Ordering::Release);
    ladder.clock.advance(a35::RECHECK_MS);
    wait_until("the ladder's end, or a second changing verdict", || {
        ladder_finished(&all_events(&ladder.host)).is_some() || changing(&ladder.host) > 1
    });
}

/// The recheck's frame is compared under the stored row, by which the entry page is recognised, so
/// the return-home rung runs again and recovers. Without a factor this frame, not of the base's
/// shape, maps onto nothing.
#[test]
fn a_ladder_recognises_the_entry_page_under_the_stored_row() {
    let ladder = held_ladder();
    let before = stored(&ladder.host, POLICY_INSTANCE_ALIAS);
    recheck(&ladder);
    assert_eq!(
        changing(&ladder.host),
        1,
        "the entry page is not held again"
    );
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
    let rungs = rung_outcomes(&all_events(&ladder.host));
    let [_, (rung, recovered, _)] = rungs.as_slice() else {
        panic!("two rung records: {rungs:?}");
    };
    assert_eq!(
        (*rung, *recovered),
        (RecoveryRung::ReturnHome, RecoveryRungOutcome::Recovered)
    );
    assert!(!failures(&ladder.host).iter().any(missing));
    assert_eq!(
        stored(&ladder.host, POLICY_INSTANCE_ALIAS),
        before,
        "the fact"
    );
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// The recheck's frame shows the entry page but differs from the row in its insets alone: the
/// comparison is recorded `calibration_missing` once and shows no page, so the ladder holds again.
/// No input was made since the start, and the fact stays as it was.
#[test]
fn a_ladder_without_its_frames_row_compares_nothing_and_holds() {
    let ladder = held_ladder();
    let before = stored(&ladder.host, POLICY_INSTANCE_ALIAS);
    *ladder
        .state
        .physical_task_safe_insets
        .lock()
        .expect("insets") = Some(INSETS);
    recheck(&ladder);
    assert_eq!(changing(&ladder.host), 2, "the screen is held again");
    assert!(
        ladder_finished(&all_events(&ladder.host)).is_none(),
        "the ladder holds"
    );
    // The record carries the stage of the place that refused the ladder's frame, which is not the
    // display map's build: the problem word and the frame are what this test pins.
    let refusals = failures(&ladder.host);
    assert_eq!(
        refusals
            .iter()
            .filter(|outcome| {
                outcome.code().as_str() == "display_map_unresolved"
                    && outcome.value("display_problem").and_then(Value::as_str)
                        == Some("calibration_missing")
                    && outcome.value("frame_width").and_then(Value::as_u64)
                        == Some(u64::from(FRAME.0))
                    && outcome.value("frame_height").and_then(Value::as_u64)
                        == Some(u64::from(FRAME.1))
            })
            .count(),
        1,
        "{refusals:?}"
    );
    assert_eq!(input_records(&ladder.host), 0, "no input record");
    assert_eq!(ladder.state.input_count.load(Ordering::Acquire), 0);
    assert_eq!(
        stored(&ladder.host, POLICY_INSTANCE_ALIAS),
        before,
        "the fact"
    );
    a35::close_while_holding(ladder.host);
    drop(ladder.root);
}

/// On one instance the ladder's comparison, `DisplayRuleView` and a Lab observation each find the
/// row; the fact keeps its bytes, and the seed is its only publication.
#[test]
fn the_three_readers_leave_the_fact_byte_for_byte() {
    let ladder = held_ladder();
    let before = stored(&ladder.host, POLICY_INSTANCE_ALIAS);
    recheck(&ladder);
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(changing(&ladder.host), 1, "the ladder found the row");
    let package = lab_package(&ladder.root);
    let client = lab::lab_client(&ladder.root);
    let view = client
        .display_rule_view(
            POLICY_INSTANCE_ALIAS,
            c1::GAME,
            FRAME,
            Some(BASE),
            stated(CaptureRotation::R0),
        )
        .expect("the rule view");
    assert_eq!(view.map_kind, Some(DisplayMapKind::Translate), "{view:?}");
    let observed = client
        .begin_debug_session()
        .expect("debug session")
        .observe_contained_page(
            POLICY_INSTANCE_ALIAS,
            ContainedObservationRequest::new(package.to_str().expect("path"), Vec::new())
                .expect("observation request"),
            ObservationFramePlan::SINGLE,
        )
        .expect("the observation");
    let frame = &observed.observation().projection.frame;
    assert_eq!((frame.width, frame.height), (160, 64), "the scale frame");
    drop(client);
    assert_eq!(stored(&ladder.host, POLICY_INSTANCE_ALIAS), before);
    let published = all_events(&ladder.host)
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => payload
                .records()
                .any(|record| record.key == crate::display_calibration::KEY),
            _ => false,
        })
        .count();
    assert_eq!(published, 1, "the seed alone");
    ladder.host.close().expect("close host");
    drop(ladder.root);
}
