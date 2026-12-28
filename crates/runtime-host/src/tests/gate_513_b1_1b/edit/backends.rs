// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.197 (Workflow #513 hot slice 4; the coordinator's ruling of 12-27;
// contracts/runtime-interface.md, "A change of an entry"): the touch and the capture backend of an
// emulator's entry changed in the file, on the bench of `gate_513_b1_1b::edit`. A is registered with the
// backends its entry names, B with none; both are bound to an endpoint (A by discovery in (3)) and
// prepared at the start, and A's pause keeps the session that opened. A touch backend a test names does
// not open. A's stuck recovery is off (`backend_rows`) but in (8), so no failed preparation starts a
// ladder. Nothing reaches a device; the emulator's status is scripted.

use super::super::super::emulator_controller::{
    FAKE_EMULATOR_PORT, FakeEmulatorController, running_state, stopped_state,
};
use super::*;
use actingcommand_contract::RecoveryTriggerStage;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_device::DeviceResourceQuiescence;

/// A's backends, the touch backend first, in the file in use and in the changed file.
const OLD: [&str; 2] = ["maatouch", "adb"];
const NEW: [&str; 2] = ["adb_shell_input", "scrcpy"];
/// The touch backend an instruction sets on A.
const INSTRUCTED: &str = "minitouch";

/// The file that gives A's entry the backends [`NEW`].
fn changed() -> Edit {
    Edit {
        rows: |_| backend_rows(NEW),
        ..backends_changed()
    }
}

/// The file that gives A's entry the backends [`OLD`] again.
fn changed_back() -> Edit {
    Edit {
        rows: |_| backend_rows(OLD),
        ..backends_changed()
    }
}

/// The devices of A, B and C, each one's opens passing their self-check, A registered with [`OLD`].
fn devices() -> [Arc<FakeState>; 3] {
    let states = [(); 3].map(|()| {
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state
    });
    register_backends(&states[0], OLD);
    states
}

/// A start of `root` running the file in use, which gives A the backends [`OLD`].
fn start_backends(root: &TempDir, ids: [InstanceId; 3], states: &[Arc<FakeState>; 3]) -> EditBench {
    start_on(
        provider(ids, states, false).with_device_endpoints(),
        ids[0],
        file_settings(config(root), root.path(), ids, false)
            .with_config_manifest(manifest_with(ids, backend_rows(OLD))),
    )
}

/// Whether the policy may dispatch `alias`, as its availability in effect says.
pub(super) fn available(summary: &InstanceStateSummary, alias: &str) -> Option<bool> {
    let key = (alias.to_owned(), POLICY_INSTANCE_AVAILABLE_KEY.to_owned());
    match &summary.seeded_facts.get(&key)?.0 {
        FactContent::Inline {
            value: ContractFactValue::Boolean(value),
        } => Some(*value),
        _ => None,
    }
}

/// The file that gives A the backends [`NEW`] applied on a root of its own, A paused by a person first,
/// and stopped after the step `stop` when given; then a start of the same root with that file. What the
/// apply left (none when it was stopped) and what the start holds.
fn changed_then_restarted(
    ids: [InstanceId; 3],
    stop: Option<ApplyStep>,
) -> (Option<InstanceStateSummary>, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5600);
    let edit = changed();
    let applied = if stop.is_some() {
        host.stop_apply_after_for_test(stop).expect("arm the stop");
        bench.reader.answer(ChangedFile::of(&root, ids, &edit));
        let (receipt, _, _) = apply(host, CHANGED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{stop:?}: {receipt:?}"
        );
        assert!(host.fatal_error().expect("runtime health").is_some());
        assert!(bench.host.close().is_err(), "{stop:?}: the Runtime halted");
        None
    } else {
        assert_applied(&bench, &root, ids, &edit);
        let applied = summary(host);
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
        Some(applied)
    };
    let restarted = RuntimeHost::start(
        changed_file(config(&root), root.path(), ids, &edit),
        Arc::new(provider(ids, &states, false).with_device_endpoints()),
    )
    .expect("the restart of the changed file");
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    assert_eq!(registered_backends(&states[0]), NEW, "{stop:?}");
    (applied, again)
}

// (1) A file that changes both backends of A's entry: its dry run answers A's change, which needs A
// quiet; its apply with A unpaused is refused `instance_not_quiet`, nothing changed. With A paused it
// completes: A's session closed once and nothing opened, A registered with the new backends, no
// self-check of A standing any more (A unavailable to the policy), B's session, registration and
// availability as they were; the Runtime runs on. Goes red when the file takes the restart, when the new
// backends are opened by the change, or when the old ones' self-check still speaks for A.
#[test]
fn hot4_b1_changed_backends_close_the_session_and_open_nothing() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    let before = summary(host);
    assert_eq!(available(&before, A), Some(true));
    assert_eq!(available(&before, B), Some(true));

    let edit = changed();
    bench.reader.answer(ChangedFile::of(&root, ids, &edit));
    let (checked, outcome, _) = dry_run(host);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&checked, ids, &edit, true);
    let Some(RuntimeResult::InstanceChangeApplied { change }) = checked.result() else {
        panic!("a change: {checked:?}");
    };
    assert!(change.needs_quiet());
    assert_refused(
        &bench,
        ChangedFile::of(&root, ids, &edit),
        InstanceChangeProblem::InstanceNotQuiet,
        "A unpaused",
    );
    assert_eq!(registered_backends(&states[0]), OLD);

    pause_released(host, A, 5610);
    let opened = sessions(&states);
    assert_applied(&bench, &root, ids, &edit);
    assert_eq!(bench.reader.adopted(), [CHANGED]);
    assert_eq!(registered_backends(&states[0]), NEW);
    let [inputs, captures, closes] = opened[0];
    let after = sessions(&states);
    assert_eq!(after[0], [inputs, captures, closes + 1]);
    assert_eq!(after[1..], opened[1..], "no other session moved");
    let applied = summary(host);
    assert_eq!(available(&applied, A), Some(false));
    assert_eq!(available(&applied, B), Some(true));
    assert!(!applied.instance_pauses.contains_key(B), "{applied:?}");
    assert_eq!(applied.global_pause, None);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (2) As (1): a start of the same root with the changed file holds what the apply left, A unavailable
// until it is prepared in both; and so does a start after an apply stopped at each step from the
// configuration facts on. Goes red when the values in effect, or what was dropped, are not a start's.
#[test]
fn hot4_b2_a_restart_of_a_file_with_changed_backends_holds_what_the_apply_left() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let (applied, restarted) = changed_then_restarted(ids, None);
    let applied = applied.expect("the completed apply's summary");
    assert_eq!(available(&applied, A), Some(false));
    assert_eq!(available(&restarted, A), Some(false));
    let reference = compared(restarted);
    assert_eq!(reference, compared(applied));
    for step in [
        ApplyStep::Configured,
        ApplyStep::InEffect,
        ApplyStep::Adopted,
    ] {
        let (_, restarted) = changed_then_restarted(ids, Some(step));
        assert_eq!(compared(restarted), reference, "{step:?}");
    }
}

// (3) A's emulator is stopped, its endpoint pending, as it often is while a file is changed: the change
// completes, nothing opened. A's resume with the emulator still stopped answers `instance_not_running`,
// which says nothing of the new backends; once the emulator runs, A's next resume opens them for the
// first time and passes. Goes red when the change needs the emulator running, as a switch by an
// instruction does (`endpoint_unavailable`), and when the old backends are opened after it.
#[test]
fn hot4_b3_with_the_emulator_stopped_the_next_preparation_opens_the_new_backends() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let mut states = devices();
    states[0] = Arc::new(FakeState {
        emulator: FakeEmulatorController::pending(),
        ..FakeState::default()
    });
    for flag in [
        &states[0].emulator_control,
        &states[0].refuse_pending_opens,
        &states[0].observed_open,
    ] {
        flag.store(true, Ordering::Release);
    }
    register_backends(&states[0], OLD);
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5620);
    assert_applied(&bench, &root, ids, &changed());
    assert_eq!(registered_backends(&states[0]), NEW);

    states[0].emulator.script_read(stopped_state());
    let check = resumed_check(host, 5621);
    assert_eq!(
        check.failure_code.as_deref(),
        Some("instance_not_running"),
        "{check:?}"
    );
    assert_eq!(sessions(&states)[0], [0, 0, 0], "nothing was ever opened");

    pause_released(host, A, 5622);
    states[0]
        .emulator
        .script_read(running_state(FAKE_EMULATOR_PORT));
    let check = resumed_check(host, 5623);
    assert!(
        check.capture.ok && check.touch.ok && check.failure_code.is_none(),
        "{check:?}"
    );
    assert_eq!(sessions(&states)[0], [1, 1, 0]);
    assert_eq!(registered_backends(&states[0]), NEW);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) A's new touch backend does not open. The change completes all the same: nothing opened it. A's
// resume lifts the pause and its self-check says it, `input_backend_open_failed`; A stays unavailable,
// the new backends stay registered, nothing puts the old ones back, and the Runtime runs on. The file
// changed back the same way, A's resume passes and A is available again. Goes red when a backend that
// does not open passes the resume, when the Runtime stops for it, or when the way back is refused.
#[test]
fn hot4_b4_a_backend_that_does_not_open_is_said_at_the_resume_and_the_file_changed_back() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    states[0]
        .failing_touch
        .lock()
        .expect("fake failing touch")
        .insert(NEW[0].to_owned());
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    for (edit, backends, failure, connection) in [
        (changed(), NEW, Some("input_backend_open_failed"), 5630),
        (changed_back(), OLD, None, 5632),
    ] {
        pause_released(host, A, connection);
        assert_applied(&bench, &root, ids, &edit);
        let check = resumed_check(host, connection + 1);
        assert_eq!(check.failure_code.as_deref(), failure, "{check:?}");
        assert_eq!(check.touch.ok, failure.is_none(), "{check:?}");
        assert_eq!(registered_backends(&states[0]), backends);
        let after = summary(host);
        assert!(!after.instance_pauses.contains_key(A), "{after:?}");
        assert_eq!(available(&after, A), Some(failure.is_none()), "{after:?}");
        assert_eq!(available(&after, B), Some(true));
        assert!(host.fatal_error().expect("runtime health").is_none());
    }
    bench.host.close().expect("close the host");
}

/// A's touch backend set to `touch` by an instruction, as `config set` sends it.
pub(super) fn instruct_touch(host: &RuntimeHost, ids: [InstanceId; 3], touch: &str) {
    let (receipt, outcome, _) = ask(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: instance_key(&id_text(ids[0]), TOUCH_BACKEND),
                value: Some(json!(touch)),
            }],
            expected_version: None,
        },
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?} {outcome:?}"
    );
}

/// A change of the backends `members` alone, over which A's entry names those of `rows`.
fn one_changed(members: &'static [&'static str], rows: fn(&Path) -> Rows) -> Edit {
    Edit {
        members,
        rows,
        ..backends_changed()
    }
}

/// How many instruction values a restore said a file superseded.
fn superseded(host: &RuntimeHost) -> usize {
    all_events(host)
        .iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().code().as_str() == "config_override_superseded"
            )
        })
        .count()
}

// (5) An instruction on A's touch backend, set over the file's: a file that changes the capture backend
// alone leaves it in effect beside the new capture backend; a file that changes the touch backend it was
// set over supersedes it, said once, and the file's is in effect. One that names the instructed backend
// itself supersedes it too, but moves nothing: A's session stays open and its self-check stands. Goes red
// when the change keeps or drops an instruction otherwise than a start of the file does, and when a
// session is closed for a backend that stays.
#[test]
fn hot4_b5_an_instruction_stays_until_the_file_changes_the_backend_it_was_set_over() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    instruct_touch(host, ids, INSTRUCTED);
    pause_released(host, A, 5640);
    let capture = one_changed(&[CAPTURE_BACKEND], |_| backend_rows([OLD[0], NEW[1]]));
    assert_applied(&bench, &root, ids, &capture);
    assert_eq!(registered_backends(&states[0]), [INSTRUCTED, NEW[1]]);
    assert_eq!(superseded(host), 0);
    let touch = one_changed(&[TOUCH_BACKEND], |_| backend_rows(NEW));
    assert_applied(&bench, &root, ids, &touch);
    assert_eq!(registered_backends(&states[0]), NEW);
    assert_eq!(superseded(host), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    instruct_touch(host, ids, INSTRUCTED);
    pause_released(host, A, 5641);
    let before = sessions(&states);
    let same = one_changed(&[TOUCH_BACKEND], |_| backend_rows([INSTRUCTED, OLD[1]]));
    assert_applied(&bench, &root, ids, &same);
    assert_eq!(registered_backends(&states[0]), [INSTRUCTED, OLD[1]]);
    assert_eq!(superseded(host), 1);
    assert_eq!(sessions(&states), before, "no session moved");
    assert_eq!(available(&summary(host), A), Some(true));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (6) A fenced and waiting for a person. A fence other backends do not remedy (a capture that failed)
// refuses the change `instance_not_quiet` naming A, that fence its cause, nothing changed, as it refuses
// a switch; one of an input backend that did not open lets it through, and A's resume, which opens the
// new backends, lifts it. Goes red when a fence is passed over, and when the change that remedies one
// is refused.
#[test]
fn hot4_b6_only_a_fence_other_backends_remedy_lets_the_change_through() {
    for (cause, remedied) in [
        (SharedCode::CaptureBackendOperationFailed.code(), false),
        (DeviceSelfCheckFailure::InputBackendOpenFailed.code(), true),
    ] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = devices();
        let bench = start_backends(&root, ids, &states);
        let host = &bench.host;
        pause_released(host, A, 5650);
        host.fence_instance_awaiting_person_for_test(A, cause)
            .expect("A is fenced");
        let before = sessions(&states);
        if remedied {
            assert_applied(&bench, &root, ids, &changed());
            assert_eq!(registered_backends(&states[0]), NEW);
            let check = resumed_check(host, 5651);
            assert!(check.failure_code.is_none(), "{check:?}");
            assert!(status_fence(host, A).is_none(), "the fence is lifted");
        } else {
            let refused = assert_refused(
                &bench,
                ChangedFile::of(&root, ids, &changed()),
                InstanceChangeProblem::InstanceNotQuiet,
                "a fence other backends do not remedy",
            );
            let causes = refused
                .causes()
                .iter()
                .map(|link| link.outcome().code().as_str().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(causes, ["instance_resources_fenced"], "{refused:?}");
            assert_eq!(registered_backends(&states[0]), OLD);
            assert_eq!(sessions(&states), before, "no session moved");
            assert!(status_fence(host, A).is_some());
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (7) The two backends beside a member only a restart takes: `unsupported_change` naming that member
// alone, in a dry run and in an apply alike, A quiet, nothing changed. So is a file that changes neither
// backend but over which the ones in effect would be others, each named: its members would not say that A
// must be quiet. Goes red when a file is applied in part.
#[test]
fn hot4_b7_backends_beside_a_member_only_a_restart_takes_take_the_restart() {
    let member = |name: &str| format!("instances[{A}].{name}");
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    pause_released(&bench.host, A, 5660);
    assert_takes_the_restart(
        &bench,
        &ChangedFile::naming(
            &root,
            ids,
            &changed(),
            &[CAPTURE_BACKEND, "device_group", TOUCH_BACKEND],
        ),
        &[member("device_group")],
    );
    assert_takes_the_restart(
        &bench,
        &ChangedFile::naming(&root, ids, &changed(), &[STUCK_RECOVERY]),
        &[member(TOUCH_BACKEND), member(CAPTURE_BACKEND)],
    );
    assert_eq!(registered_backends(&states[0]), OLD);
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// [`backend_rows`] with A's stuck recovery on.
pub(super) fn recovering_rows(backends: [&str; 2]) -> Rows {
    backend_rows(backends)
        .into_iter()
        .map(|(member, value)| match member {
            STUCK_RECOVERY => (member, FactScalar::Boolean(true)),
            _ => (member, value),
        })
        .collect()
}

/// Whether A's capture backend, whichever it is, does not open from now on: it closed what it acquired
/// and says no more, the failure of a preparation that starts a ladder.
fn capture_fails(state: &FakeState, fails: bool) {
    *state.capture_open_error.lock().expect("capture open error") = fails.then(|| {
        DeviceError::fatal("fixture capture backend does not open")
            .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1)
    });
}

/// A self-check of A a person asked for: the code of what failed.
fn self_checked(host: &RuntimeHost) -> Option<String> {
    let (receipt, outcome, _) = ask(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: A.to_owned(),
            accept_name: None,
        },
    );
    match receipt.result() {
        Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) => {
            selfcheck.failure_code.clone()
        }
        _ => panic!("a self-check: {receipt:?} {outcome:?}"),
    }
}

/// What started each ladder of the host: the stage and the trigger item.
fn ladders(host: &RuntimeHost) -> Vec<(RecoveryTriggerStage, Option<String>)> {
    phases(&all_events(host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => {
                Some((trigger.stage, trigger.rule.clone()))
            }
            _ => None,
        })
        .collect()
}

// (8) Fix rounds 1 and 2: A's stuck recovery is on. Two captures of A failed, one short of the count that
// starts a ladder, when its backends are changed, which drops them; and the new capture backend does not
// open. A's resume and a person's self-check answer `capture_backend_open_failed`, and a fence of A waits
// for a person at once: none of the three starts a ladder or counts toward one, none is suppressed and
// nothing holds or waits for A. Once a self-check passed (and lifted the fence), A's failures do again
// what those of any instance do: the next preparation that fails starts a ladder, and so do, on a bench
// of their own, three captures that fail, counted from none. What counts is read in the counter's own
// window, so no assertion waits for the sweep to do nothing. Goes red when a backend that was changed for
// one that does not open has the application restarted for it, by whichever way, when a failure of the
// backends before counts against the new ones, and when no failure of A starts a ladder any more.
#[test]
fn hot4_b8_a_failure_starts_a_ladder_only_once_the_new_backends_opened() {
    for by_count in [false, true] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = devices();
        let bench = start_on(
            provider(ids, &states, false).with_device_endpoints(),
            ids[0],
            file_settings(config(&root), root.path(), ids, false)
                .with_config_manifest(manifest_with(ids, recovering_rows(OLD))),
        );
        let host = &bench.host;
        let failure = DeviceSelfCheckFailure::CaptureBackendOpenFailed.as_str();
        for _ in 0..2 {
            observation_fails(host, &states[0]);
        }
        assert_eq!(counted(host), (2, 0), "the failures of the backends before");
        pause_released(host, A, 5670);
        let edit = Edit {
            rows: |_| recovering_rows(NEW),
            ..backends_changed()
        };
        assert_applied(&bench, &root, ids, &edit);

        let assert_no_ladder = |label: &str| {
            assert_eq!(counted(host), (0, 0), "{label}");
            assert_eq!(claims_of_a(host), (None, Vec::new()), "{label}");
            assert!(ladders(host).is_empty(), "{label}: {:?}", ladders(host));
            assert!(suppressions(host).is_empty(), "{label}");
        };
        assert_no_ladder("the change");
        capture_fails(&states[0], true);
        let check = resumed_check(host, 5671);
        assert_eq!(check.failure_code.as_deref(), Some(failure), "{check:?}");
        assert_no_ladder("the resume's reconnect");
        assert_eq!(available(&summary(host), A), Some(false));
        assert_eq!(self_checked(host).as_deref(), Some(failure));
        assert_no_ladder("a self-check after it");
        host.fence_instance_for_test(A).expect("A is fenced");
        wait_until("A's fence waits for a person", || {
            status_fence(host, A).is_some_and(|fence| fence.awaiting_person)
        });
        assert_no_ladder("the fence");

        capture_fails(&states[0], false);
        assert_eq!(self_checked(host), None);
        assert!(status_fence(host, A).is_none(), "the fence is lifted");
        assert_eq!(available(&summary(host), A), Some(true));
        assert_no_ladder("the self-check that passed");
        let (stage, rule) = if by_count {
            for before in 0..3 {
                assert_eq!(counted(host), (before, 0), "counted from none");
                assert!(ladders(host).is_empty(), "{before} failures");
                observation_fails(host, &states[0]);
            }
            (RecoveryTriggerStage::StabilityWarnings, STABILITY_BURST)
        } else {
            capture_fails(&states[0], true);
            assert_eq!(self_checked(host).as_deref(), Some(failure));
            (
                RecoveryTriggerStage::ConnectionPreparation,
                "preparation_backend",
            )
        };
        wait_until("the ladder of a failure after one that passed", || {
            !ladders(host).is_empty()
        });
        assert_eq!(ladders(host), [(stage, Some(rule.to_owned()))]);
        assert_eq!(registered_backends(&states[0]), NEW);
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host during the climb");
    }
}

// (9) Fix round 1: A's registration was left on other backends than the configuration names (as after a
// switch that could not go back), its session open. A file that names the backends in effect already
// moves nothing, so no session is closed for it, but the registration would take them: the change is
// refused `instance_not_quiet` caused by the kernel's `execution_endpoint_rebind_session_open`, nothing
// recorded or changed, and the Runtime runs on. With the registration as the configuration says, the same
// file is applied. Goes red when that refusal is met only after the change was recorded, which stops
// the Runtime.
#[test]
fn hot4_b9_a_session_still_open_refuses_the_change_before_anything_is_recorded() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_backends(&root, ids, &states);
    let host = &bench.host;
    instruct_touch(host, ids, INSTRUCTED);
    pause_released(host, A, 5680);
    let before = sessions(&states);
    let [_, captures, closes] = before[0];
    assert_eq!(captures, closes + 1, "A's session is open");
    let same = one_changed(&[TOUCH_BACKEND], |_| backend_rows([INSTRUCTED, OLD[1]]));

    register_backends(&states[0], OLD);
    let refused = assert_refused(
        &bench,
        ChangedFile::of(&root, ids, &same),
        InstanceChangeProblem::InstanceNotQuiet,
        "a session open over another registration",
    );
    let causes = refused
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        causes,
        ["execution_endpoint_rebind_session_open"],
        "{refused:?}"
    );
    assert_eq!(registered_backends(&states[0]), OLD);
    assert!(host.fatal_error().expect("runtime health").is_none());

    register_backends(&states[0], [INSTRUCTED, OLD[1]]);
    assert_applied(&bench, &root, ids, &same);
    assert_eq!(sessions(&states), before, "no session moved");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
