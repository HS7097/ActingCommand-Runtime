// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-BLACK (since 0.12.135; the coordinator's rulings of 12-05;
// contracts/device-binding.md, "The black picture"). Seen on an iOS handset whose device group
// switches between applications: the startup package started the next application and its arrival
// wait took a first frame 3.7 s later, still the application's black start; the capture refused it
// as all black (`capture_backend_operation_failed` caused by `capture_frame_all_black`), the run
// failed and the switch with it (`application_switch_failed` at `startup_package`), the member
// cooling down.
//
// The host's fake answers chosen captures with a picture its backend refuses as all black and
// keeps its session (`FrameRefusal::AllBlack`, holding nothing), as `acib`'s capture does: the
// first captures after each application command, a place after the instance's first input, or the
// next captures from now.
//
// - h1 (fix round 1: a device group of several, `gate_mapp2b`'s fixture): B's direct run with A in
//   front stops A and runs B's startup package, whose first three captures after its restart are
//   black; the startup run waits across them, the switch and the run succeed, no cooldown, exactly
//   three failed captures each caused by `capture_frame_all_black` (ruling 4). Ruling 8: the open
//   of B's capture that the first of them made is recorded, its capture check failed, but no
//   self-check fact of B says `failed`, no availability of B is withdrawn, and B's task is
//   dispatched by the next evaluation.
// - h2: on `gate_479_ios_entry`'s bound iOS handset alone on its device, every capture after the
//   restart black: the startup run's wait ends with its own `page_confirmation_failed`, which names
//   the black picture as its cause, and the switch fails with that code.
// - h3: there, a capture that fails for another cause after two black ones ends the startup run
//   with that failure at once: the switch fails with `capture_backend_operation_failed`, naming no
//   black picture, and the device took no capture after it.
// - h4 (fix round 1, ruling 6; `gate_411_bt_b1`'s package and OCR): a reading mark's agreement
//   frame, the capture after the confirmation's frame, is black: the run ends with that capture's
//   failure, non-fatally, the Runtime has no fatal error, and the next run completes.
// - h5 (fix round 1, ruling 9): the run's first capture is black and the next one a picture; the
//   run then fails for another cause (its confirmation never sees its page), which names no black
//   picture.
// - h6 (fix round 1, ruling 3): a black picture beside an unconfirmed resource after the tap ends
//   the confirmation at once, one capture after the input, the Runtime going on.
// - h7 (fix round 1, ruling 7; `gate_373_nav5`'s navigation): a hop's arrival wait goes on across
//   two black pictures and arrives, the run succeeding; black to its end, the hop is not confirmed
//   as on any frame, and the run's next locate, one observation, ends the run on its black picture.

use super::gate_373_nav5::{
    DONE, HOME as NAV_HOME, SHOP, inputs as nav_inputs, linear_main, run_direct, screens,
    start as nav_start, world,
};
use super::gate_411_bt_b1::{AGREEMENT_ALIAS, TextsInTurn, agreement_package, run_package};
use super::gate_479_ios_entry::{Device, Lone, assert_switch_failed, names_code};
use super::gate_mapp2b::{A, APP_A, APP_B, B, Bench, RUN_DEADLINE_MS, TASK_B, dispatches};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, FactPayload, RuntimePayload,
    TaskEntryRecognitionPhase,
};
use serde_json::{Value, json};

const PAGE_NOT_CONFIRMED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.as_str();
const CAPTURE_FAILED: &str = SharedCode::CaptureBackendOperationFailed.as_str();

/// The cause of `outcome` linked `caused_by` whose code is `code`.
fn cause_named<'a>(outcome: &'a Outcome, code: &str) -> Option<&'a Outcome> {
    outcome
        .causes()
        .iter()
        .find(|link| {
            link.relation().as_str() == "caused_by" && link.outcome().code().as_str() == code
        })
        .map(|link| link.outcome())
}

/// The outcomes of the `capture.failed` records among `events`.
fn failed_captures<'a>(events: impl IntoIterator<Item = &'a PersistedEvent>) -> Vec<&'a Outcome> {
    events
        .into_iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::Failed(failed)) => Some(failed.outcome()),
            _ => None,
        })
        .collect()
}

/// How many of `events`' `capture.failed` records are black pictures: each
/// `capture_backend_operation_failed` caused by `capture_frame_all_black`.
fn black_pictures<'a>(events: impl IntoIterator<Item = &'a PersistedEvent>) -> usize {
    failed_captures(events)
        .into_iter()
        .filter(|outcome| {
            outcome.code().as_str() == CAPTURE_FAILED
                && names_code(outcome, HostCode::CaptureFrameAllBlack.as_str())
        })
        .count()
}

/// The fake answers the capture at each place from `from` (from 1) after the instance's first
/// input with a black picture, `count` of them.
fn black_after_first_input(state: &FakeState, from: usize, count: usize) {
    state
        .black_after_first_input_from
        .store(from, Ordering::Release);
    state
        .black_after_first_input_count
        .store(count, Ordering::Release);
}

/// The ruling's first case through the host, on a device group of several (fix round 1, ruling 9):
/// B's direct run with A's application in front stops A and runs B's startup package, whose first
/// three captures after its restart are black; its arrival wait goes on across them and arrives on
/// B's home, the switch succeeds and B's task completes. No cooldown runs, no run ends failed and
/// no switch failure is recorded; each black picture is recorded as the failed capture it was
/// before, its cause `capture_frame_all_black` (ruling 4). Ruling 8: the first black picture came
/// with the open of B's capture (the restart's resource close left B no session), whose record is
/// kept, its capture check failed; it becomes no self-check fact of B (none says `failed`) and
/// withdraws no availability of B, and the next evaluation dispatches B's task. The fixture's
/// members bind no device endpoint, so no self-check gates their availability: the fact pins the
/// ruling, the publications and the dispatch what follows from it.
#[test]
fn ios_black_h1_a_startup_run_waits_across_black_pictures_and_the_switch_succeeds() {
    let bench = Bench::standard();
    bench.front_until_started(B, APP_A, APP_B);
    bench.state(B).black_pictures_after_application(3);
    let holder = IdentifierIssuer::new().expect("identifier issuer");
    let direct = bench.send(
        RuntimeOperation::run_contained_task(
            B,
            holder.mint_holder_id().expect("holder"),
            bench.request(RUN_DEADLINE_MS),
        ),
        5_135,
    );
    assert_eq!(direct.state(), RuntimeReceiptState::Completed, "{direct:?}");
    assert_eq!(bench.actions(A), [ApplicationLifecycleAction::Stop]);
    assert_eq!(
        bench.actions(B),
        [ApplicationLifecycleAction::Restart],
        "B's startup run's restart only"
    );
    assert_eq!(
        bench
            .host
            .switch_cooldown_entries_for_test()
            .expect("the switch cooldowns"),
        0,
        "the switch did not fail"
    );
    let events = bench.events_after(0);
    for event in &events {
        if let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload()
            && let TaskSemanticFact::TerminalCommitted { task_result, .. } = payload.fact()
        {
            assert_eq!(*task_result, TaskOutcome::Success, "no run ended failed");
        }
        if let EventPayload::Runtime(RuntimePayload::Failed(record)) = event.payload() {
            assert!(
                !names_code(record.outcome(), HostCode::ApplicationSwitchFailed.as_str()),
                "no switch failure: {record:?}"
            );
        }
    }
    let member_b = bench.id(B);
    let of_b = events
        .iter()
        .filter(|event| event.links().instance_id() == Some(&member_b))
        .collect::<Vec<_>>();
    let failed = failed_captures(of_b.iter().copied());
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_eq!(black_pictures(of_b.iter().copied()), 3);
    let capture_opens = of_b
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => value
                .backend_open()
                .filter(|report| report.entry == BackendOpenEntry::Capture),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        capture_opens
            .iter()
            .any(|report| report.capture_check == BackendObservationStatus::Failed),
        "the open the first black picture made is recorded: {capture_opens:?}"
    );
    assert_ne!(
        bench
            .fact(B, "backend.selfcheck.capture.status")
            .map(|record| record.value),
        Some(ContractFactValue::String("failed".to_owned())),
        "no self-check fact of B from the black picture"
    );
    let withdrawn = events.iter().any(|event| {
        let EventPayload::Fact(FactPayload::Published(payload)) = event.payload() else {
            return false;
        };
        let record = payload.record();
        record.key == crate::fact_store::POLICY_INSTANCE_AVAILABLE_KEY
            && record.scope
                == FactScope::Instance {
                    instance_id: B.to_owned(),
                }
            && matches!(
                record.content,
                FactContent::Inline {
                    value: ContractFactValue::Boolean(false),
                }
            )
    });
    assert!(!withdrawn, "B's availability is not withdrawn");
    let evaluation = bench.evaluate(POLICY_NOW_UNIX_MS + 60_000);
    assert!(
        dispatches(&evaluation, TASK_B),
        "B's task is dispatched as before: {evaluation:#?}"
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.close();
}

/// The ruling's second case through the host: every capture after the restart is a black picture.
/// The startup run's arrival wait spends its window and ends with its own
/// `page_confirmation_failed`, whose cause is the black picture (`capture_frame_all_black`); the
/// switch fails at `startup_package` with that code, and the handset's switch cooldown runs.
#[test]
fn ios_black_h2_a_window_of_black_pictures_fails_the_switch_with_the_waits_own_code() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.black_pictures_after_application(1_000_000);
    lone.front(None);
    let receipt = lone.run(5_136);
    assert_switch_failed(&receipt, PAGE_NOT_CONFIRMED);
    let failure = cause_named(receipt.outcome(), PAGE_NOT_CONFIRMED)
        .unwrap_or_else(|| panic!("the startup run's failure as the cause: {receipt:?}"));
    assert!(
        names_code(failure, HostCode::CaptureFrameAllBlack.as_str()),
        "the black picture is the wait's cause: {failure:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(lone.cooldowns(), 1, "the handset's switch cooldown");
    lone.close();
}

/// The ruling's third case through the host: two black pictures, then a capture that fails for
/// another cause. The startup run ends with that failure at once: the switch fails at
/// `startup_package` with `capture_backend_operation_failed`, its cause naming no black picture,
/// and the device took no capture after the failed one.
#[test]
fn ios_black_h3_another_capture_failure_still_ends_the_startup_run() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.black_pictures_after_application(5);
    lone.state.fail_capture_after_application(3);
    lone.front(None);
    let receipt = lone.run(5_137);
    let failed = SharedCode::CaptureBackendOperationFailed.as_str();
    assert_switch_failed(&receipt, failed);
    let failure = cause_named(receipt.outcome(), failed)
        .unwrap_or_else(|| panic!("the startup run's failure as the cause: {receipt:?}"));
    assert!(
        !names_code(failure, HostCode::CaptureFrameAllBlack.as_str()),
        "the other failure carries no black picture: {failure:?}"
    );
    assert!(
        !names_code(receipt.outcome(), PAGE_NOT_CONFIRMED),
        "the wait did not go on: {receipt:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(
        lone.state
            .capture_after_application(lone.state.capture_count.load(Ordering::Acquire)),
        3,
        "no capture after the failed one"
    );
    lone.close();
}

/// `gate_411_bt_b1`'s reading package: a guarded tap from `page_home` to `page_a`, with `readings`
/// when given, written under `root`.
fn reading_package(root: &TempDir, readings: Option<Value>) -> PathBuf {
    let package = root.path().join("reading.zip");
    fs::write(&package, agreement_package(false, readings)).expect("write the reading package");
    package
}

/// The fake device of `gate_411_bt_b1`'s host: `page_home` until its first input and `page_a` after
/// it when `turns`, else `page_home` throughout.
fn reading_device(turns: bool) -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    if turns {
        state
            .transition_capture_after_inputs
            .store(1, Ordering::Release);
    }
    state
}

/// A Runtime of `state`'s one instance, its OCR provider reading `35` on every call.
fn reading_host(root: &TempDir, state: &Arc<FakeState>) -> RuntimeHost {
    RuntimeHost::start(
        config(root),
        Arc::new(
            FakeProvider::one(AGREEMENT_ALIAS, instance_id(), Arc::clone(state))
                .with_vision_provider(TextsInTurn::new(&["35"])),
        ),
    )
    .expect("runtime host")
}

/// Ruling 6 through the host: the reading mark on `page_a` declares an agreement of three frames.
/// After the tap the confirmation's first frame shows `page_a` and is handed to the readings; the
/// agreement's next frame, the second capture after the tap, is black. That capture is no frame of
/// the confirmation: the run ends with its failure, `capture_backend_operation_failed` caused by
/// `capture_frame_all_black`, non-fatal, and the Runtime holds no fatal error (before, the
/// confirmation took the next frame and the run's success found the handed-off frame never
/// joined). The next run of the same package, its agreement frames all pictures, completes.
#[test]
fn ios_black_h4_a_black_agreement_frame_ends_the_run_and_the_runtime_goes_on() {
    let root = TempDir::new().expect("tempdir");
    let package = reading_package(
        &root,
        Some(json!([{
            "id": "count", "fact_key": "resource.count", "page_id": "page_a",
            "target_id": "ocr/count", "trim": "whitespace_v1",
            "value": {"type": "unsigned_integer", "min": 0, "max": 999},
            "minimum_confidence_milli": 900, "valid_for_ms": 60000,
            "agreement": {"frames": 3, "interval_ms": 1}
        }])),
    );
    let state = reading_device(true);
    black_after_first_input(&state, 2, 1);
    let host = reading_host(&root, &state);

    let (failed, _) = run_package(&host, &package);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_eq!(
        failed.outcome().code().as_str(),
        CAPTURE_FAILED,
        "{failed:?}"
    );
    assert!(
        names_code(failed.outcome(), HostCode::CaptureFrameAllBlack.as_str()),
        "{failed:?}"
    );
    let projection = failed.error_projection().expect("the run's failure");
    assert!(!projection.fatal, "{failed:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());

    // The next run: no black picture, and the device turns to `page_a` at its tap.
    black_after_first_input(&state, 0, 0);
    state
        .transition_capture_after_inputs
        .store(2, Ordering::Release);
    let (completed, _) = run_package(&host, &package);
    assert_eq!(
        completed.state(),
        RuntimeReceiptState::Completed,
        "{completed:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Ruling 9, the cause the host keeps: the run's first capture, its entry wait's, is black and the
/// next one shows `page_home`; after the tap the device stays on `page_home`, so the confirmation
/// never sees `page_a` and the run fails with its own task failure. A capture that took a picture
/// came after the black one, so that failure names no black picture.
#[test]
fn ios_black_h5_a_picture_after_a_black_one_leaves_no_black_cause_on_a_later_failure() {
    let root = TempDir::new().expect("tempdir");
    let package = reading_package(&root, None);
    let state = reading_device(false);
    let host = reading_host(&root, &state);
    state.black_next.store(1, Ordering::Release);

    let (failed, correlation) = run_package(&host, &package);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_ne!(
        failed.outcome().code().as_str(),
        CAPTURE_FAILED,
        "{failed:?}"
    );
    assert!(
        !names_code(failed.outcome(), HostCode::CaptureFrameAllBlack.as_str()),
        "a picture came after the black one: {failed:?}"
    );
    let events = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(correlation),
            ..EventQuery::default()
        })
        .expect("the run's records");
    assert_eq!(
        black_pictures(&events),
        1,
        "the entry wait went on across it"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Ruling 3, the second half, in a wait: after the tap the capture answers a picture its backend
/// refused as all black beside a resource it left unconfirmed (`gate_479_f3a`'s h10). That is no
/// capture that saw no picture: the confirmation does not go on, the device is asked for no capture
/// after that one, the run does not complete and the Runtime holds no fatal error.
#[test]
fn ios_black_h6_a_black_picture_beside_an_unconfirmed_resource_ends_the_wait() {
    let root = TempDir::new().expect("tempdir");
    let package = reading_package(&root, None);
    let state = reading_device(true);
    *state
        .capture_error_after_input
        .lock()
        .expect("capture error after input") = Some(
        actingcommand_device::DeviceError::transient(
            "neutral refused picture beside a reader that did not end",
        )
        .with_frame_refused(actingcommand_device::FrameRefusal::AllBlack)
        .with_resource_close_cause(
            actingcommand_device::DeviceResourceKind::PipeReader,
            actingcommand_device::DeviceResourceClosePhase::WorkerJoin,
            "neutral",
            None,
            None,
            actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
            1,
        ),
    );
    let host = reading_host(&root, &state);

    let (failed, _) = run_package(&host, &package);
    assert_ne!(failed.state(), RuntimeReceiptState::Completed, "{failed:?}");
    let before_input = state
        .inputs_completed
        .lock()
        .expect("completed inputs")
        .first()
        .map(|(_, captures)| *captures)
        .expect("the tap");
    let asked = state.capture_floors.lock().expect("capture floors").len();
    assert_eq!(asked - before_input, 1, "one capture after the tap");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The navigation-target checks of `run` that matched (`true`) or not.
fn hop_arrivals(run: &super::gate_373_nav5::Run, matched: bool) -> usize {
    run.facts()
        .into_iter()
        .filter(|fact| {
            matches!(
                fact,
                TaskSemanticFact::EntryRecognition {
                    phase: TaskEntryRecognitionPhase::NavigationTarget,
                    matched: arrived,
                    ..
                } if *arrived == matched
            )
        })
        .count()
}

/// Ruling 7 through the host (`gate_373_nav5`'s N5-3 world): the step plan starts on `shop`, away
/// from its entry `home`; the gate locates `shop` and runs the one hop `shop` -> `home`, whose tap
/// turns the screen to `home`. The hop package's own confirmation takes the first capture after
/// that tap; the feature package's arrival wait for `home` takes the next ones.
/// - The second and third captures after the tap are black: the arrival wait goes on across them
///   and arrives, the hop is confirmed with no warning, and the run goes on to `done` (two inputs).
/// - Every capture from the second on is black: the wait spends the hop's window and the hop is not
///   confirmed, as on any frame (one `contained_task_navigation_hop_unconfirmed`); the run's next
///   locate, one observation, takes a black picture and ends the run with it, as before.
#[test]
fn ios_black_h7_a_hops_arrival_wait_goes_on_across_black_pictures() {
    for (case, count) in [("two black pictures", 2), ("black to the end", usize::MAX)] {
        let state = Arc::new(FakeState::default());
        screens(&state, vec![SHOP, NAV_HOME, DONE]);
        black_after_first_input(&state, 2, count);
        let temp = TempDir::new().expect("tempdir");
        let root = world(temp.path());
        root.bundle().default_navigation();
        let host = nav_start(&temp, &state, &root);
        let run = run_direct(&host, &temp, "main", &linear_main());
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events");
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{case}"
        );
        host.close().expect("close runtime host");

        let unconfirmed = run
            .warnings()
            .into_iter()
            .filter(|warning| {
                warning.code().as_str() == HostCode::ContainedTaskNavigationHopUnconfirmed.as_str()
            })
            .count();
        if count == 2 {
            assert!(run.succeeded(), "{case}");
            assert_eq!(unconfirmed, 0, "{case}");
            assert_eq!(hop_arrivals(&run, true), 1, "{case}");
            assert_eq!(black_pictures(&events), 2, "{case}");
            assert_eq!(
                nav_inputs(&state),
                2,
                "{case}: the hop's tap and the step's"
            );
        } else {
            assert!(!run.succeeded(), "{case}");
            assert_eq!(unconfirmed, 1, "{case}");
            assert_eq!(hop_arrivals(&run, false), 1, "{case}");
            assert_eq!(run.failure().code().as_str(), CAPTURE_FAILED, "{case}");
            assert!(black_pictures(&events) > 2, "{case}");
            assert_eq!(nav_inputs(&state), 1, "{case}: the hop's tap alone");
        }
    }
}
