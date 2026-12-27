// SPDX-License-Identifier: AGPL-3.0-only

//! #479 PERSON (0.12.116; contracts/package-reference.md, `interrupts.json` `result`;
//! contracts/scheduling-blackout.md, "Order of the deferrals", the person's wait;
//! contracts/instance-fact-store.md, "Person required facts"; contracts/device-group.md;
//! contracts/emulator-control.md): a shared interrupt page whose entry declares
//! `result: "person_required"` ends its run with `contained_task_person_required`; the instance
//! waits for a person (`health.application.person_required` names the page, since when); its tasks
//! and the other members of its device wait, other instances do not; a ladder rung that meets the
//! page stops the ladder; a restart keeps the wait; and only a person's resume of the instance ends
//! it. Fix round 1 (the coordinator's rulings): only a resume with the word `person_dealt_with`
//! ends it (a tool's resume, the installer hold's release among them, ends none; the word for no
//! waiting instance is refused), lifting a pause with it; the release ends the entry blocks'
//! stretch so a later block climbs; a waiting instance's startup package waits for the person, and
//! the idle plan never wakes it for a decision the wait holds; a person's real resume of a waiting
//! member lets the other member go; a timeline reset of `health.` ends no wait. (The kept recovery
//! the wait lets go is `gate_490_entry_a::ladder_hold_t3_person_...`.)
//!
//! The run fixtures are NAV-6's (`gate_373_nav6`): the synthetic `neutral` game, whose overlay
//! page `notice` (a white first pixel) stands here for a screen only a person can deal with, and
//! the handler `close_notice` (a cancel, to `away`). The evaluation fixtures are the policy
//! fixture's two instances, each on its own device or both on one. Manual Runtime clocks; nothing
//! sleeps. Every expected value is the brief's or the contract's.

use super::gate_369_s6c::{instance_scope, send};
use super::gate_373_nav6::{
    B43_TASK, CLOSE_NOTICE, GameRoot, Overlay, RED, TO_AWAY, away_to_home,
    b43_failed_scheduled_run, b43_recorded_failure, clock_now, frame, handler_task, interrupt,
    ladder_started, overlay_then_away_then_home, pausing_policy_sources, run, script, start, text,
};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::*;
use crate::codes::{HostCode, PersonRequiredCode};
use crate::failure_identity::failure_accumulates;
use crate::person_required::PersonWait;
use crate::schedule_explanation::ScheduleExplanationTable;
use actingcommand_contract::outcome::{Category, CodeStr, LadderClass, Outcome};
use actingcommand_contract::{
    DeviceLinkState, InstanceStuckRecovery, OwnerEpoch, RuntimeChannel, SchedulingPauseExpectation,
    SchedulingPauseReason, SchedulingPauseScope, StartupPackageDisposition, TaskInterruptThen,
};
use actingcommand_execution_kernel::DeviceLinkWatchEvent;
use actingcommand_policy::{
    DeviceGroupWait, EligibilityState, PolicyCode, PolicyEvaluation, SchedulingDecisionState,
    TaskDecision,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

/// NAV-6's instance of the run fixtures.
const ALIAS: &str = "neutral.instance";
/// NAV-6's handler of the overlay `alert`.
const CLOSE_ALERT: &str = "neutral.test.close_alert";
const PERSON_REQUIRED: &str = "contained_task_person_required";
const PERSON_PENDING: &str = "person_required_pending";
const PERSON_KEY: &str = "health.application.person_required";
const PERSON_NOT_WAITING: &str = "person_required_not_waiting";
const MINUTE_MS: u64 = 60_000;

/// The shared interrupt page `page` as one only a person can deal with: `then: end_run`, `result:
/// person_required`, handled first by `handler`, or by no handler.
fn person_entry(page: &str, handler: Option<&str>) -> Value {
    json!({
        "page": page,
        "handlers": handler.map_or_else(Vec::new, |handler| vec![handler]),
        "then": "end_run",
        "max_per_run": 1,
        "result": "person_required"
    })
}

/// A game root whose `notice` is a page for a person, with NAV-6's handler `close_notice` when
/// `handler` says so.
fn person_root(base: &Path, handler: bool) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features();
    if handler {
        root.pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        );
    }
    root.bundle().pages().interrupts(json!([person_entry(
        "notice",
        handler.then_some(CLOSE_NOTICE)
    )]));
    root
}

/// Every publication of `health.application.person_required` for `alias` in `events`, in ledger
/// order: its event's sequence, its text and its `source_snapshot_id`.
fn person_publications(events: &[PersistedEvent], alias: &str) -> Vec<(u64, String, String)> {
    let scope = FactScope::Instance {
        instance_id: alias.to_owned(),
    };
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                Some((event.sequence(), payload.record()))
            }
            _ => None,
        })
        .filter(|(_, record)| record.key == PERSON_KEY && record.scope == scope)
        .filter_map(|(sequence, record)| match &record.content {
            FactContent::Inline {
                value: ContractFactValue::String(value),
            } => Some((sequence, value.clone(), record.source_snapshot_id.clone())),
            _ => None,
        })
        .collect()
}

/// The sequence of the first failed task terminal (`task.failed`) in `events`.
fn failed_terminal_sequence(events: &[PersistedEvent]) -> u64 {
    events
        .iter()
        .find(|event| event.event_type() == EventType::TaskFailed)
        .map(PersistedEvent::sequence)
        .expect("a failed task terminal")
}

// ---- The run's end: with a handler and without.

/// The brief's "with a handler and without": a direct run meets the page for a person. With the
/// entry's handler (a cancel) the handler runs as a layer and `interrupt_handled` (`end_run`)
/// follows; without one nothing is pressed and nothing is handled. Either way the run ends with
/// `contained_task_person_required` (warning, `page_id`), the instance's fact names the page,
/// published from the run's own source before the terminal, no ladder starts and no application
/// action runs. The code is of the class `planned_stop` and never accumulates toward a pause.
#[test]
fn person_a_run_meeting_the_page_ends_with_its_code_with_a_handler_or_without() {
    for handler in [true, false] {
        let case = if handler {
            "with its handler"
        } else {
            "without a handler"
        };
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let root = person_root(temp.path(), handler);
        overlay_then_away_then_home(&state, 0, Overlay::Notice);
        let host = start(&temp, &state, Some(&root));
        let ended = run(&host, &temp, "run", &away_to_home());
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events");
        let (wait, _) = host
            .person_required_for_test(ALIAS)
            .expect("the instance fact");
        host.close().expect("close runtime host");

        assert_eq!(ended.receipt.state(), RuntimeReceiptState::Failed, "{case}");
        let failure = ended.failure();
        assert_eq!(failure.code().as_str(), PERSON_REQUIRED, "{case}");
        assert_eq!(failure.category(), Category::Warning, "{case}");
        assert_eq!(text(&failure, "page_id"), Some("notice"), "{case}");
        let handled = ended.handled();
        let (admitted, completed, failed) = ended.handler_layers();
        if handler {
            let [(_, _, then, 1, _)] = handled.as_slice() else {
                panic!("{case}: one handled interrupt: {handled:?}");
            };
            assert_eq!(*then, TaskInterruptThen::EndRun, "{case}");
            assert_eq!(
                (admitted, completed.len(), failed.len()),
                (1, 1, 0),
                "{case}"
            );
        } else {
            assert!(handled.is_empty(), "{case}: {handled:?}");
            assert_eq!(
                (admitted, completed.len(), failed.len()),
                (0, 0, 0),
                "{case}"
            );
        }
        assert_eq!(
            state.input_count.load(Ordering::Acquire),
            if handler { 1 } else { 0 },
            "{case}: the handler's tap only"
        );
        assert_eq!(
            state.application_count.load(Ordering::Acquire),
            0,
            "{case}: no application is restarted"
        );
        let publications = person_publications(&events, ALIAS);
        let [(published_at, page, source)] = publications.as_slice() else {
            panic!("{case}: one publication of the page: {publications:?}");
        };
        assert_eq!(page, "notice", "{case}");
        assert!(
            source.starts_with("person_required:run:"),
            "{case}: the run's write: {source}"
        );
        assert!(
            *published_at < failed_terminal_sequence(&events),
            "{case}: the fact before the terminal"
        );
        let wait = wait.unwrap_or_else(|| panic!("{case}: the instance waits for a person"));
        assert_eq!(wait.page_id, "notice", "{case}");
        assert!(!ladder_started(&events), "{case}: no ladder starts");
    }

    let code = PersonRequiredCode::RunEnded;
    assert_eq!(code.as_str(), PERSON_REQUIRED);
    assert_eq!(code.category(), Category::Warning);
    assert_eq!(code.ladder_class(), LadderClass::PlannedStop);
    let code = CodeStr::from(code.code());
    for scope in ["prepare", "gate", "pre:0123abcd", "main"] {
        for restart_segment in [false, true] {
            assert!(
                !failure_accumulates(&code, scope, restart_segment),
                "{scope} {restart_segment}"
            );
        }
    }
}

/// Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section"): the page for a person,
/// with its handler and without, on a bound handset the watch sees gone. The handset showed the page
/// and took the handler's tap, so the page is why the run ends, not the lost link: it ends with
/// `contained_task_person_required`, names no link state, and the instance waits for the person as on
/// any device.
#[test]
fn person_a_run_meeting_the_page_on_a_handset_the_watch_sees_gone_still_waits_for_the_person() {
    const SERIAL: &str = "TESTSERIAL0480";
    for handler in [true, false] {
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        state.observed_open.store(true, Ordering::Release);
        let temp = TempDir::new().expect("tempdir");
        let root = person_root(temp.path(), handler);
        overlay_then_away_then_home(&state, 0, Overlay::Notice);
        let instance = instance_id();
        let handset = resolved_handset(ALIAS, instance, bound(ALIAS, SERIAL));
        let host = RuntimeHost::start(
            config(&temp).with_standard_packs_root(Some(root.root.clone())),
            Arc::new(
                FakeProvider::one(ALIAS, instance, Arc::clone(&state))
                    .with_resolved_for(ALIAS, handset)
                    .with_link_watch(Arc::default()),
            ),
        )
        .expect("runtime host with a handset");
        host.device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
            ALIAS.to_owned(),
            DeviceLinkState::Absent,
        )])))
        .expect("the host applies the list");
        let ended = run(&host, &temp, "run", &away_to_home());
        let (wait, _) = host
            .person_required_for_test(ALIAS)
            .expect("the instance fact");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close runtime host");

        let failure = ended.failure();
        assert_eq!(
            failure.code().as_str(),
            PERSON_REQUIRED,
            "handler {handler}: {failure:?}"
        );
        assert_eq!(text(&failure, "page_id"), Some("notice"));
        assert_eq!(text(&failure, "device_link_state"), None);
        assert_eq!(wait.map(|wait| wait.page_id).as_deref(), Some("notice"));
    }
}

// ---- A scheduled run, the instance's wait and a person's resume.

/// The brief's "the instance waits, only a person lets it go", on a scheduled run of a page-graph
/// task under the catalog value that pauses a repeated failure. The run meets the page for a
/// person (with its handler): it ends with the new code, the fact names the page before its
/// terminal, no ladder starts and no application is restarted, and its settlement is a condition
/// termination under the shipped `scheduling.rerun.condition_codes`: refunded, count 1, no streak.
/// While the instance waits, the pair's owed rerun waits with `person_required_pending` (the
/// instance, the key, the page and since when), no immediate rerun, nothing dispatched. A person's
/// resume of the instance, which is not paused, with the word that the page is dealt with (fix
/// round 1: `person_dealt_with`) ends the wait (the fact's empty text from the resume's own source),
/// and the pair is dispatched again first, as the owed rerun.
#[test]
fn person_a_scheduled_run_waits_for_a_person_whose_resume_lets_its_rerun_go() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = person_root(temp.path(), true);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let package = away_to_home();
    let package_path = temp.path().join("scheduled.zip");
    fs::write(&package_path, &package).expect("write the scheduled package");
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("scheduled request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        config(&temp)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &package,
                vec!["after_observation".to_owned()],
            ))
            .with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&pausing_policy_sources())
        .expect("activate policy catalog");

    let (context, error) = b43_failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), PERSON_REQUIRED);
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let publications = person_publications(&events, POLICY_INSTANCE_ALIAS);
    let [(published_at, page, _)] = publications.as_slice() else {
        panic!("one publication of the page: {publications:?}");
    };
    assert_eq!(page, "notice");
    assert!(*published_at < failed_terminal_sequence(&events));
    assert!(
        !ladder_started(&events),
        "class planned_stop opens no ladder"
    );
    assert_eq!(
        state.application_count.load(Ordering::Acquire),
        0,
        "no application is restarted"
    );
    let failure = b43_recorded_failure(&host, context.run_id());
    assert_eq!(
        actingcommand_contract::scheduled_failure_code_str(&failure.outcome).as_str(),
        PERSON_REQUIRED
    );
    assert!(
        matches!(
            failure.condition,
            Some(actingcommand_contract::PolicyConditionSettlement {
                refunded: true,
                count: 1,
                ..
            })
        ),
        "a condition termination: {failure:?}"
    );
    assert_eq!(failure.consecutive_same_error, 0);
    assert_eq!(failure.escalation_streak, 0);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);

    let evaluate = |at: u64, seed: u64| {
        advance_manual_clock_to(&clock, at);
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample at the evaluation time");
        host.evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            seed,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("an evaluation")
    };
    let at = context
        .admission()
        .activity
        .next_eligible_unix_ms
        .max(clock_now(&clock) + 10 * MINUTE_MS);
    let held = evaluate(at, 8);
    let reasons = held
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == B43_TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .map(|reason| reason.outcome.clone())
        .collect::<Vec<_>>();
    let pending = reasons
        .iter()
        .find(|outcome| outcome.code().as_str() == PERSON_PENDING)
        .unwrap_or_else(|| panic!("the pair waits for a person: {reasons:?}"));
    let (wait, _) = host
        .person_required_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    let wait = wait.expect("the instance waits for a person");
    assert_pending(
        pending,
        POLICY_INSTANCE_ALIAS,
        wait.since_unix_ms,
        "the pair",
    );
    assert!(
        !reasons
            .iter()
            .any(|outcome| outcome.code().as_str() == "failure_retry_immediate"),
        "no immediate rerun: {reasons:?}"
    );
    assert!(
        !held
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == B43_TASK),
        "nothing is dispatched while the instance waits"
    );

    // A person deals with the page and resumes the instance, which is not paused, saying so.
    let mut client = TestClient::connect(&host);
    let resume = client.request(RuntimeOperation::ResumeScheduling {
        scope: actingcommand_contract::SchedulingPauseScope::Instance {
            instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        expected: None,
        person_dealt_with: true,
    });
    let receipt = client.send(&resume);
    drop(client);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let (wait, source) = host
        .person_required_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert!(wait.is_none(), "the resume ends the wait: {wait:?}");
    assert!(
        source
            .as_deref()
            .is_some_and(|source| source.starts_with("person_required:resume:")),
        "the resume's write: {source:?}"
    );
    let after = evaluate(clock_now(&clock) + 1_000, 9);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
    let rerun = after
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == B43_TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("the pair is dispatched again: {after:#?}"));
    let chain = after
        .reason_chains
        .iter()
        .find(|chain| chain.id == rerun.reason_chain_id)
        .expect("the rerun's reason chain");
    assert!(
        chain
            .reasons
            .iter()
            .any(|reason| reason.outcome.code().as_str() == "policy_rerun_owed"),
        "the owed rerun: {chain:#?}"
    );
}

// ---- The ladder.

/// The brief's "the ladder does not climb on and restarts nothing for it", as UPD-1 A4: a
/// scheduled run fails by the pack's logic (a notice that ends it, no `result`) and opens the
/// `pack_logic` ladder. Its return-home rung is skipped (the run binds no return-home package); its
/// application restart runs the startup package, which meets the page for a person (`alert`, with
/// `result: person_required`): the rung fails with `recovery_ladder_interrupted` caused by the new
/// code, the ladder ends `exhausted` at Warning with the same outcome and climbs no further (no
/// emulator restart rung is recorded). The instance waits for a person on `alert`.
#[test]
fn person_the_ladder_s_application_restart_meeting_the_page_stops_the_ladder() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("end_run"), 1),
            person_entry("alert", Some(CLOSE_ALERT))
        ]));
    let (host_config, bound) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    // The scheduled run binds no return-home package: the ladder's first rung is skipped.
    let request = ContainedTaskRequest::new(bound.package_path().to_owned())
        .expect("scheduled request without a return-home binding");
    // Before the application restart the notice, then `away`; after it the page for a person
    // until the next input (its handler's tap), then `away`.
    let device = Arc::downgrade(&state);
    let restarted_at = std::sync::Mutex::new(None::<usize>);
    script(&state, move |_, inputs| {
        let applications = device
            .upgrade()
            .map_or(0, |state| state.application_count.load(Ordering::Acquire));
        if applications == 0 {
            return frame(RED, (inputs == 0).then_some(Overlay::Notice));
        }
        let mut restarted_at = restarted_at.lock().expect("the restart's inputs");
        if *restarted_at.get_or_insert(inputs) == inputs {
            frame(RED, Some(Overlay::Alert))
        } else {
            frame(RED, None)
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let context = super::instance_workers::admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert_eq!(error.code(), "contained_task_interrupt_escalated");
    super::instance_workers::wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = super::instance_workers::all_events(&host);
    let (wait, _) = host
        .person_required_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");

    let rungs = super::instance_workers::rung_outcomes(&events);
    assert!(
        !rungs
            .iter()
            .any(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::EmulatorRestart),
        "no emulator restart rung: {rungs:?}"
    );
    let restart = rungs
        .iter()
        .find(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::ApplicationRestart)
        .unwrap_or_else(|| panic!("the application restart rung: {rungs:?}"));
    assert_eq!(
        (restart.1, restart.2.as_deref()),
        (
            actingcommand_contract::RecoveryRungOutcome::Failed,
            Some(PERSON_REQUIRED)
        ),
        "{rungs:?}"
    );
    let (finished, result, _) =
        super::instance_workers::ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        result,
        actingcommand_contract::RecoveryLadderOutcome::Exhausted
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    assert_eq!(
        super::instance_workers::ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(
        wait.map(|wait| wait.page_id),
        Some("alert".to_owned()),
        "the instance waits for a person"
    );
}

// ---- The status answer (the coordinator's requirement after the 0.12.114 deploy).

/// Every member a `Status` answer could carry in 0.12.114.
const STATUS_MEMBERS_0_12_114: [&str; 6] = [
    "owner_epoch",
    "instances",
    "source",
    "scheduling_pause",
    "agent_wake",
    "emulator_host",
];

/// Every member an instance of a `Status` answer could carry in 0.12.114.
const INSTANCE_MEMBERS_0_12_114: [&str; 22] = [
    "instance_alias",
    "instance_id",
    "lease_active",
    "queued_request_count",
    "takeover_cooldown_active",
    "destructive_step_active",
    "preempt_requested",
    "backend_provenance",
    "capabilities",
    "adb_port",
    "resource_package",
    "game_id",
    "pause",
    "resource_fence",
    "device_held",
    "emulator_state",
    "ladder_busy_hold",
    "activity",
    "player_hold",
    "player_hold_operation",
    "control",
    "unavailable",
];

/// The members of `object` that `known` does not list.
fn unknown_members<'a>(object: &'a Value, known: &[&str]) -> Vec<&'a String> {
    object
        .as_object()
        .expect("an object")
        .keys()
        .filter(|member| !known.contains(&member.as_str()))
        .collect()
}

/// The wait is no member of the status: an instance waits for a person, and a `Status` answered
/// on every channel carries, at its top and in each instance, no member a 0.12.114 answer could
/// not carry, so a reader of 0.12.114 decodes it as before. The wait is read where it is, the
/// instance's fact (and the held candidates' `why`).
#[test]
fn person_a_waiting_instance_s_status_carries_no_member_0_12_114_could_not() {
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    host.record_person_required_for_test(ALIAS, "notice", "person_required:test:notice")
        .expect("the instance waits for a person");
    for (channel, actor, source) in [
        (RuntimeChannel::Lab, EventActor::Lab, EventSource::Lab),
        (RuntimeChannel::Cli, EventActor::Cli, EventSource::Cli),
        (RuntimeChannel::Mcp, EventActor::Cli, EventSource::Cli),
        (RuntimeChannel::Ui, EventActor::Cli, EventSource::Cli),
    ] {
        let mut client = super::gate_511_hostdesk1::bound(&host, channel);
        let status = super::gate_511_hostdesk1::status_of(&mut client, actor, source);
        let encoded = serde_json::to_value(&status).expect("a status encodes");
        let unknown = unknown_members(&encoded, &STATUS_MEMBERS_0_12_114);
        assert!(unknown.is_empty(), "{channel:?}: {unknown:?}: {encoded}");
        let instances = encoded
            .get("instances")
            .and_then(Value::as_array)
            .expect("the instances");
        assert_eq!(instances.len(), 1, "{channel:?}: {encoded}");
        for instance in instances {
            let unknown = unknown_members(instance, &INSTANCE_MEMBERS_0_12_114);
            assert!(unknown.is_empty(), "{channel:?}: {unknown:?}: {instance}");
        }
    }
    let (wait, _) = host
        .person_required_for_test(ALIAS)
        .expect("the instance fact");
    assert_eq!(wait.map(|wait| wait.page_id), Some("notice".to_owned()));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

// ---- The hold on a cycle: two instances, on two devices or on one.

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
const TASK_A1: &str = "fixture.person-a1";
const TASK_A2: &str = "fixture.person-a2";
const TASK_B: &str = "fixture.person-b";
const GROUP: &str = "device.one";
const SEED: u64 = 11;

/// One task of `instance`, due at every evaluation (a local interval clock of 1 ms), from the
/// fixture catalog's generic task, as gate_437_g1's.
fn instance_task(base: &Value, id: &str, instance: &str, priority: u32) -> Value {
    let mut spec = base.clone();
    spec["id"] = json!(id);
    spec["scope"] = json!({"kind": "instance", "instance_id": instance});
    spec["priority"] = json!(priority);
    spec["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                     "every_ms": 1, "anchor_ms": 0}
    });
    spec["cooldown_ms"] = json!(0);
    spec["instance_overrides"] = json!([]);
    spec["produces"] = json!([]);
    spec["on_failure"]["escalation_threshold"] = json!(1000);
    spec["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 300_000
    });
    spec
}

/// The catalog: TASK_A1 and TASK_A2 on A, TASK_B on B, under the fixture's game-wide activity
/// profile with no interval between dispatches, as gate_437_g1's.
fn pair_sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut document: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let base = document["tasks"][0].clone();
    document["tasks"] = json!([
        instance_task(&base, TASK_A1, A, 300),
        instance_task(&base, TASK_A2, A, 250),
        instance_task(&base, TASK_B, B, 200),
    ]);
    sources.tasks.bytes = serde_json::to_vec_pretty(&document).expect("task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("fixture activity");
    let mut profile = activity["profiles"][1].clone();
    profile["daily_budget"] = json!(48);
    profile["max_window_iterations"] = json!(48);
    profile["minimum_interval_ms"] = json!(1);
    profile["maximum_interval_ms"] = json!(1);
    activity["profiles"] = json!([profile]);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

/// The policy fixture's facts with its instance A and the instance B, without outcomes.
fn pair_facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances.push(InstanceSnapshot {
        instance_id: B.to_owned(),
        server_id: "fixture-server-b".to_owned(),
        game_id: "fixture-game-a".to_owned(),
        host_id: "fixture-host-b".to_owned(),
        available: true,
        capability_operation_ids: vec!["operation.observe".to_owned()],
        preferred_task_ids: Vec::new(),
    });
    facts
}

/// A host of A and B (`ids`) on `root`, on `clock`, stuck recovery off; with `one_device`, A and B
/// are the device group `GROUP`.
fn open_pair(
    root: &TempDir,
    (a, b): (InstanceId, InstanceId),
    one_device: bool,
    clock: &Arc<ManualRuntimeClock>,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
) -> RuntimeHost {
    let stuck_off = |alias: &str| {
        (
            alias.to_owned(),
            InstanceStuckRecovery {
                enabled: false,
                cooldown_secs: 600,
            },
        )
    };
    let mut host_config = config(root)
        .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), resources.clone()))
        .with_runtime_clock(clock.clone())
        .with_stuck_recovery(BTreeMap::from([stuck_off(A), stuck_off(B)]));
    if one_device {
        let device = a.min(b);
        host_config = host_config
            .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ]));
    }
    RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::from_entries([
            (A.to_owned(), a, Arc::new(FakeState::default())),
            (B.to_owned(), b, Arc::new(FakeState::default())),
        ])),
    )
    .expect("start the host of A and B")
}

/// A host of A and B with the catalog of [`pair_sources`] active, on a manual Runtime clock.
struct Pair {
    root: TempDir,
    ids: (InstanceId, InstanceId),
    one_device: bool,
    clock: Arc<ManualRuntimeClock>,
    facts: EvaluationFacts,
    resources: EvaluationResources,
    host: RuntimeHost,
}

impl Pair {
    /// The host at the fixture's noon.
    fn start(one_device: bool) -> Self {
        Self::start_with(one_device, &pair_sources())
    }

    /// The host at the fixture's noon, `sources` its active catalog.
    fn start_with(one_device: bool, sources: &CatalogSources) -> Self {
        let root = TempDir::new().expect("tempdir");
        let ids = (instance_id(), instance_id());
        let facts = pair_facts();
        let resources = pending_policy_resources();
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = open_pair(&root, ids, one_device, &clock, &facts, &resources);
        host.activate_policy_catalog(sources)
            .expect("activate the catalog");
        Self {
            root,
            ids,
            one_device,
            clock,
            facts,
            resources,
            host,
        }
    }

    /// The host closed and started again on the same state root, configuration and instances
    /// (the active catalog is the state root's), its clock at `unix_ms`.
    fn restart(self, unix_ms: u64) -> Self {
        let Self {
            root,
            ids,
            one_device,
            facts,
            resources,
            host,
            ..
        } = self;
        host.close().expect("close the host");
        let clock = Arc::new(ManualRuntimeClock::new(unix_ms, 0));
        let host = open_pair(&root, ids, one_device, &clock, &facts, &resources);
        Self {
            root,
            ids,
            one_device,
            clock,
            facts,
            resources,
            host,
        }
    }

    /// One evaluation at `unix_ms`, the capacity sampled there first.
    fn evaluate(&self, unix_ms: u64) -> PolicyEvaluation {
        self.clock.set_unix_ms(unix_ms);
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("capacity sample");
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &self.facts,
                &self.resources,
                EvaluationTime {
                    unix_ms,
                    monotonic_ms: unix_ms,
                },
                SEED,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("evaluate at {unix_ms}: {error}"))
            .evaluation
            .expect("an evaluated cycle")
    }

    /// A's fact names the page `notice`, from `source`, observed now.
    fn a_waits(&self, source: &str) {
        self.host
            .record_person_required_for_test(A, "notice", source)
            .expect("A waits for a person");
    }

    /// The clock a millisecond on. A record of the person's wait is observed after the one before
    /// it and never after now (`record_person_required`), so the next write of the fact needs a
    /// later reading than the last one's: a person's resume never comes in the millisecond the
    /// page was met, and this clock moves only when a test moves it.
    fn a_millisecond_on(&self) {
        self.clock.advance(1);
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

/// The decision of `task_id` on `instance`.
fn decision_of<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    instance: &str,
) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(instance)
        })
        .unwrap_or_else(|| panic!("the decision of {task_id} on {instance}: {evaluation:#?}"))
}

/// Whether `evaluation` dispatches `task_id` on `instance`.
fn dispatched(evaluation: &PolicyEvaluation, instance: &str, task_id: &str) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.instance_id == instance && intent.task_id == task_id)
}

/// Asserts that `pending` is `person_required_pending` naming `instance`, the key, the page
/// `notice` and `since_unix_ms`.
fn assert_pending(pending: &Outcome, instance: &str, since_unix_ms: u64, case: &str) {
    assert_eq!(pending.code().as_str(), PERSON_PENDING, "{case}");
    assert_eq!(text(pending, "instance_id"), Some(instance), "{case}");
    assert_eq!(text(pending, "fact_key"), Some(PERSON_KEY), "{case}");
    assert_eq!(text(pending, "page_id"), Some("notice"), "{case}");
    assert_eq!(
        pending.value("observed_at_unix_ms"),
        Some(&json!(since_unix_ms)),
        "{case}: since when"
    );
}

/// Asserts that `evaluation` dispatches nothing on A and holds each of A's tasks with
/// `person_required_pending` (A, the key, the page `notice`, `since_unix_ms`) and no wake of its
/// own.
fn assert_a_waits(evaluation: &PolicyEvaluation, since_unix_ms: u64, case: &str) {
    assert!(
        !evaluation
            .dispatch_intents
            .iter()
            .any(|intent| intent.instance_id == A),
        "{case}: nothing on A: {:#?}",
        evaluation.dispatch_intents
    );
    for task_id in [TASK_A1, TASK_A2] {
        let decision = decision_of(evaluation, task_id, A);
        assert_eq!(
            decision.state,
            SchedulingDecisionState::Deferred,
            "{case}: {task_id}: {:?}",
            decision.reasons
        );
        let pending = decision
            .reasons
            .iter()
            .map(|reason| &reason.outcome)
            .find(|outcome| outcome.code().as_str() == PERSON_PENDING)
            .unwrap_or_else(|| panic!("{case}: {task_id} waits: {:?}", decision.reasons));
        assert_pending(pending, A, since_unix_ms, &format!("{case}: {task_id}"));
        assert_eq!(
            decision.next_wake_unix_ms, None,
            "{case}: {task_id}: no wake of its own"
        );
    }
}

/// The brief's "this instance's other tasks are not dispatched, the other instances' are": A and B
/// each on its own device, A with two tasks due and B with one. While A's fact names a page, both
/// of A's tasks wait with `person_required_pending` and no wake of their own, and B's task is
/// dispatched.
#[test]
fn person_the_waiting_instance_s_tasks_wait_and_another_instance_s_run() {
    let pair = Pair::start(false);
    pair.a_waits("person_required:test:notice");
    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + MINUTE_MS);
    assert_a_waits(&evaluation, POLICY_NOW_UNIX_MS, "A waits");
    assert!(
        dispatched(&evaluation, B, TASK_B),
        "B is not held: {:#?}",
        evaluation.dispatch_intents
    );
    pair.close();
}

/// The brief's "after a Runtime restart it still waits": A's fact is kept as it was (the page, its
/// first time, its source), nothing seeds or clears it at the start, and the first evaluation after
/// the restart holds A's tasks with the same reason while B's task is dispatched.
#[test]
fn person_a_restart_keeps_the_wait() {
    let pair = Pair::start(false);
    pair.a_waits("person_required:test:notice");
    let pair = pair.restart(POLICY_NOW_UNIX_MS + MINUTE_MS);
    let (wait, source) = pair
        .host
        .person_required_for_test(A)
        .expect("the instance fact");
    assert_eq!(
        wait,
        Some(PersonWait {
            page_id: "notice".to_owned(),
            since_unix_ms: POLICY_NOW_UNIX_MS,
        })
    );
    assert_eq!(source.as_deref(), Some("person_required:test:notice"));
    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + 2 * MINUTE_MS);
    assert_a_waits(&evaluation, POLICY_NOW_UNIX_MS, "after the restart");
    assert!(
        dispatched(&evaluation, B, TASK_B),
        "B is not held: {:#?}",
        evaluation.dispatch_intents
    );
    pair.close();
}

/// The brief's device group item, as a unit of the host: A and B are one device group. While A's
/// fact names a page, the cycle dispatches nothing: A's tasks wait for the person, and B's task
/// waits with `device_group_waiting` (`device_group_wait` `person_required`, `alias` A), so no run
/// of B switches the device's application; the admission reads the same wait for B. Once A's wait
/// is let go (its fact's empty text), B no longer waits for it.
#[test]
fn person_the_other_member_of_the_device_waits_for_the_member_that_waits_for_a_person() {
    let pair = Pair::start(true);
    pair.a_waits("person_required:test:notice");
    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + MINUTE_MS);
    assert_a_waits(&evaluation, POLICY_NOW_UNIX_MS, "A waits");
    assert!(
        evaluation.dispatch_intents.is_empty(),
        "{:#?}",
        evaluation.dispatch_intents
    );
    let decision = decision_of(&evaluation, TASK_B, B);
    let outcome = &decision
        .reasons
        .last()
        .unwrap_or_else(|| panic!("a reason of {TASK_B}: {decision:?}"))
        .outcome;
    assert!(
        outcome.is(PolicyCode::DeviceGroupWaiting),
        "device_group_waiting: {outcome:?}"
    );
    assert_eq!(outcome.value("instance_id"), Some(&json!(B)), "{outcome:?}");
    assert_eq!(outcome.value("alias"), Some(&json!(A)), "{outcome:?}");
    assert_eq!(
        outcome.value("device_group_wait"),
        Some(&json!(DeviceGroupWait::PersonRequired.as_str())),
        "{outcome:?}"
    );
    assert_eq!(
        pair.host
            .device_group_wait_for_test(B)
            .expect("B's wait at admission"),
        Some((DeviceGroupWait::PersonRequired, A.to_owned()))
    );

    pair.host
        .record_person_required_for_test(A, "", "person_required:test:released")
        .expect("A's wait is let go");
    assert_eq!(
        pair.host
            .device_group_wait_for_test(B)
            .expect("B's wait at admission"),
        None
    );
    pair.close();
}

// ---- Fix round 1: only a person's word ends the wait.

/// `ResumeScheduling` of `scope`, with `expected` and the word `person_dealt_with`.
fn resume_operation(
    scope: SchedulingPauseScope,
    expected: Option<SchedulingPauseExpectation>,
    person_dealt_with: bool,
) -> RuntimeOperation {
    RuntimeOperation::ResumeScheduling {
        scope,
        expected,
        person_dealt_with,
    }
}

/// A `stand` pause of `scope` with `reason`, as a person's `pause` or the installer's hold sends it.
fn pause_operation(scope: SchedulingPauseScope, reason: &str) -> RuntimeOperation {
    RuntimeOperation::PauseScheduling {
        scope,
        pause_reason: SchedulingPauseReason::new(reason).expect("pause reason"),
        drain_timeout_ms: 5_000,
        pause_mode: actingcommand_contract::SchedulingPauseMode::Stand,
        expires_at_unix_ms: None,
    }
}

/// The owner epoch the host's status names.
fn owner_epoch(host: &RuntimeHost) -> OwnerEpoch {
    let receipt = send(host, RuntimeOperation::status(), 4_780);
    let Some(RuntimeResult::Status { status }) = receipt.result() else {
        panic!("a status: {receipt:?}");
    };
    status.owner_epoch()
}

/// `receipt` completed.
#[track_caller]
fn assert_completed(receipt: &RuntimeReceipt, case: &str) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{case}: {receipt:?}"
    );
}

/// `receipt` was denied with `code`.
#[track_caller]
fn assert_denied(receipt: &RuntimeReceipt, code: &str, case: &str) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Denied,
        "{case}: {receipt:?}"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        code,
        "{case}: {receipt:?}"
    );
}

/// The instance pauses the host holds, by alias.
fn instance_pauses(
    host: &RuntimeHost,
) -> BTreeMap<String, actingcommand_contract::InstancePauseState> {
    host.scheduling_pauses_for_test()
        .expect("the held pauses")
        .1
}

/// `alias` still waits for a person on `notice`.
#[track_caller]
fn assert_still_waits(host: &RuntimeHost, alias: &str, case: &str) {
    let (wait, _) = host
        .person_required_for_test(alias)
        .expect("the instance fact");
    assert_eq!(
        wait.map(|wait| wait.page_id),
        Some("notice".to_owned()),
        "{case}"
    );
}

/// The coordinator's ruling 1 of fix round 1 ("a tool's resume ends no wait"): A waits for a
/// person. A resume of A without the word, A not paused, is refused `scheduling_not_paused` as in
/// 0.12.114 and ends nothing. The installer's hold (a pause of A with its own reason) and its
/// release (`release_own`: a resume naming the owner epoch and the revision the Runtime shows,
/// without the word, as every tool's release sends it) lift the hold and end no wait. A global pause
/// and its resume end none either. A's tasks still wait for the person, since the same first time.
#[test]
fn person_a_resume_without_the_word_ends_no_wait() {
    let pair = Pair::start(false);
    pair.a_waits("person_required:test:notice");
    let refused = send(
        &pair.host,
        resume_operation(instance_scope(A), None, false),
        4_781,
    );
    assert_denied(
        &refused,
        HostCode::SchedulingNotPaused.as_str(),
        "A is not paused",
    );
    assert_still_waits(&pair.host, A, "after a resume without the word");

    // The installer's hold of A and its release.
    let held = send(
        &pair.host,
        pause_operation(instance_scope(A), "install.hold"),
        4_782,
    );
    assert_completed(&held, "the hold");
    let expected = SchedulingPauseExpectation {
        owner_epoch: owner_epoch(&pair.host),
        revision: instance_pauses(&pair.host)[A].revision,
    };
    let released = send(
        &pair.host,
        resume_operation(instance_scope(A), Some(expected), false),
        4_783,
    );
    assert_completed(&released, "the hold's release");
    assert!(
        !instance_pauses(&pair.host).contains_key(A),
        "the hold is lifted"
    );
    assert_still_waits(&pair.host, A, "after the hold's release");

    // A global pause and its resume.
    let paused = send(
        &pair.host,
        pause_operation(SchedulingPauseScope::Global, "operator.pause"),
        4_784,
    );
    assert_completed(&paused, "the global pause");
    let resumed = send(
        &pair.host,
        resume_operation(SchedulingPauseScope::Global, None, false),
        4_785,
    );
    assert_completed(&resumed, "the global resume");
    assert_still_waits(&pair.host, A, "after the global resume");

    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + MINUTE_MS);
    assert_a_waits(
        &evaluation,
        POLICY_NOW_UNIX_MS,
        "after every resume without the word",
    );
    pair.close();
}

/// Fix round 1, ruling 1: the word. Given for B, which waits for no person, or for no instance, it
/// is refused `person_required_not_waiting` (`instance_id` the alias named) and lifts nothing. A
/// waits and is paused: one resume of A with the word lifts the pause and ends the wait (the fact's
/// empty text from the resume's own source); the word again is refused, A waiting no more. A waits
/// again, not paused: the word with an expectation that names the owner epoch and a revision no
/// status shows ends it all the same (an unpaused instance's expectation is held to its epoch). A's
/// tasks then wait for no person.
#[test]
fn person_a_resume_with_the_word_ends_the_wait_and_a_pause_with_it() {
    let pair = Pair::start(false);
    let refused = send(
        &pair.host,
        resume_operation(instance_scope(B), None, true),
        4_786,
    );
    assert_denied(&refused, PERSON_NOT_WAITING, "B waits for no person");
    assert_eq!(
        refused.outcome().value("instance_id"),
        Some(&json!(B)),
        "{refused:?}"
    );
    let refused = send(
        &pair.host,
        resume_operation(SchedulingPauseScope::Global, None, true),
        4_787,
    );
    assert_denied(&refused, PERSON_NOT_WAITING, "no instance named");

    pair.a_waits("person_required:test:notice");
    let paused = send(
        &pair.host,
        pause_operation(instance_scope(A), "operator.pause"),
        4_788,
    );
    assert_completed(&paused, "a person's pause of A");
    pair.a_millisecond_on();
    let resumed = send(
        &pair.host,
        resume_operation(instance_scope(A), None, true),
        4_789,
    );
    assert_completed(&resumed, "the resume with the word");
    assert!(
        !instance_pauses(&pair.host).contains_key(A),
        "the pause is lifted"
    );
    let (wait, source) = pair
        .host
        .person_required_for_test(A)
        .expect("the instance fact");
    assert_eq!(wait, None, "the wait ends");
    assert!(
        source
            .as_deref()
            .is_some_and(|source| source.starts_with("person_required:resume:")),
        "the resume's write: {source:?}"
    );
    let refused = send(
        &pair.host,
        resume_operation(instance_scope(A), None, true),
        4_790,
    );
    assert_denied(&refused, PERSON_NOT_WAITING, "A waits no more");

    pair.a_millisecond_on();
    pair.host
        .record_person_required_for_test(A, "notice", "person_required:test:again")
        .expect("A waits again");
    let expected = SchedulingPauseExpectation {
        owner_epoch: owner_epoch(&pair.host),
        revision: 99,
    };
    pair.a_millisecond_on();
    let resumed = send(
        &pair.host,
        resume_operation(instance_scope(A), Some(expected), true),
        4_791,
    );
    assert_completed(&resumed, "the word with the owner epoch");
    let (wait, _) = pair
        .host
        .person_required_for_test(A)
        .expect("the instance fact");
    assert_eq!(wait, None, "the wait ends again");

    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + MINUTE_MS);
    for task_id in [TASK_A1, TASK_A2] {
        let decision = decision_of(&evaluation, task_id, A);
        assert!(
            !decision
                .reasons
                .iter()
                .any(|reason| reason.outcome.code().as_str() == PERSON_PENDING),
            "{task_id}: {:?}",
            decision.reasons
        );
    }
    pair.close();
}

/// Fix round 1, ruling 2: the person's word ends the entry blocks' stretch with the wait. A's
/// stretch is as a block's own recovery that met the page leaves it (a climb ended, a person told,
/// no climb again): a block set now would be held, never climbing. A person's resume with the word
/// ends the stretch, and a block set after it climbs at once, in a stretch of its own.
#[test]
fn person_a_release_ends_the_entry_stretch_so_a_later_block_climbs() {
    let pair = Pair::start(false);
    pair.a_waits("person_required:test:notice");
    pair.host
        .seed_person_stopped_stretch_for_test(A)
        .expect("the stretch the page stopped");
    assert!(
        pair.host
            .entry_stretch_for_test(A)
            .expect("the stretch")
            .is_some_and(|(_, told)| told),
        "a person was told in the stretch"
    );
    assert!(
        pair.host
            .entry_climb_paced_for_test(A)
            .expect("the climb")
            .is_some(),
        "the page stopped the stretch's climbs"
    );
    pair.a_millisecond_on();
    let resumed = send(
        &pair.host,
        resume_operation(instance_scope(A), None, true),
        4_792,
    );
    assert_completed(&resumed, "the resume with the word");
    assert_eq!(
        pair.host.entry_stretch_for_test(A).expect("the stretch"),
        None,
        "the stretch ends with the wait"
    );
    assert_eq!(
        pair.host.entry_climb_paced_for_test(A).expect("the climb"),
        None,
        "a later block climbs at once"
    );
    pair.close();
}

/// Fix round 1, ruling 4 (routine claims): a waiting instance's startup package is scheduled (as an
/// emulator start, an idle wake or a ladder hands one on): its claim waits at the routine gate,
/// nothing is pressed and no application is started. Once a person's resume with the word ends the
/// wait, the claim is granted and the package runs to its end.
#[test]
fn person_a_waiting_instance_s_startup_package_waits_for_the_person() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let (host_config, _) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    // The package's `away` (a red first pixel), then `home` (blue) after its tap, once it runs.
    script(&state, |_, inputs| {
        if inputs == 0 {
            frame(RED, None)
        } else {
            vec![(0, [0, 0, 255])]
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.record_person_required_for_test(
        POLICY_INSTANCE_ALIAS,
        "notice",
        "person_required:test:notice",
    )
    .expect("the instance waits for a person");
    assert_eq!(
        host.schedule_startup_package_for_test(POLICY_INSTANCE_ALIAS)
            .expect("schedule the startup package"),
        StartupPackageDisposition::Scheduled
    );
    assert_eq!(
        host.instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("claims"),
        (None, vec![ClaimKind::StartupPackage]),
        "the startup claim waits for the person"
    );
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "nothing pressed"
    );
    assert_eq!(
        state.application_count.load(Ordering::Acquire),
        0,
        "no application started"
    );

    let resumed = send(
        &host,
        resume_operation(instance_scope(POLICY_INSTANCE_ALIAS), None, true),
        4_793,
    );
    assert_completed(&resumed, "the resume with the word");
    super::instance_workers::wait_until("the startup run's end and its release", || {
        let ended = super::instance_workers::all_events(&host)
            .iter()
            .any(|event| {
                matches!(
                    event.event_type(),
                    EventType::TaskCompleted | EventType::TaskFailed
                )
            });
        ended
            && host
                .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
                .expect("claims")
                == (None, Vec::new())
    });
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

/// The idle plan of `node-a` from an evaluation of `decisions` at `at`.
fn idle_plan_of(decisions: Vec<TaskDecision>, at: u64) -> crate::idle_action::IdlePlan {
    let mut table = ScheduleExplanationTable::default();
    table.record(
        &PolicyEvaluation {
            decisions,
            next_wake_unix_ms: None,
            preload_hint: None,
            dispatch_intents: Vec::new(),
            reason_chains: Vec::new(),
        },
        "sha256:person",
        at,
        &|_: &str, _: &str| -> Option<(u64, String)> { None },
    );
    table.idle_plan("node-a").expect("an evaluated plan")
}

/// A decision of `node-a` for `task_id`, deferred by `reasons`, eligible, with no wake of its own.
fn waiting_decision(task_id: &str, reasons: Vec<Outcome>) -> TaskDecision {
    TaskDecision {
        task_id: task_id.to_owned(),
        instance_id: Some("node-a".to_owned()),
        eligibility: EligibilityState::True,
        state: SchedulingDecisionState::Deferred,
        rank: None,
        detection_suggestions: Vec::new(),
        reasons: reasons
            .into_iter()
            .map(|outcome| actingcommand_policy::DecisionReason {
                outcome,
                detail: String::new(),
            })
            .collect(),
        next_wake_unix_ms: None,
        cooldown_until_unix_ms: None,
    }
}

/// Fix round 1, ruling 4 (as UPD-1's B5): a task and the fact refresh the person's wait holds are
/// neither due nor a wake, so the idle plan never wakes the instance for them (its startup package
/// would press on the screen a person is to deal with); the same deferral without the wait is due.
#[test]
fn person_a_decision_the_wait_holds_never_wakes_the_idle_instance() {
    let at = POLICY_NOW_UNIX_MS;
    let pending = || {
        Outcome::new(PersonRequiredCode::Pending)
            .instance_id("node-a")
            .fact_key(PERSON_KEY)
            .page_id("notice")
            .observed_at_unix_ms(at)
    };
    let refresh_pending = || {
        Outcome::new(PolicyCode::FactRefreshPending)
            .instance_id("node-a")
            .fact_key("resource.primary")
            .gate_code(PersonRequiredCode::Pending.code())
    };
    let plan = idle_plan_of(
        vec![
            waiting_decision("task.ordinary", vec![pending()]),
            waiting_decision(
                actingcommand_policy::FACT_REFRESH_TASK_ID,
                vec![refresh_pending()],
            ),
        ],
        at,
    );
    assert!(!plan.due_now, "{plan:?}");
    assert_eq!(plan.next_wake_unix_ms, None, "{plan:?}");
    assert_eq!(plan.reading_due_unix_ms, None, "{plan:?}");
    assert!(
        idle_plan_of(
            vec![waiting_decision(
                "task.ordinary",
                vec![Outcome::new(HostCode::DispatchInstanceHeld)],
            )],
            at,
        )
        .due_now,
        "a deferral with no wake and no wait is due"
    );
}

/// Fix round 1, the device group with a person's real resume: A and B are one device group and A
/// waits. B waits for A (`device_group_waiting` `person_required`); the word for B is refused, B
/// waiting for no person itself. A person's resume of A with the word ends A's wait, B no longer
/// waits for it at the admission nor in the cycle, and the device is given to a member again.
#[test]
fn person_a_resume_of_the_waiting_member_lets_the_other_member_go() {
    let pair = Pair::start(true);
    pair.a_waits("person_required:test:notice");
    assert_eq!(
        pair.host
            .device_group_wait_for_test(B)
            .expect("B's wait at admission"),
        Some((DeviceGroupWait::PersonRequired, A.to_owned()))
    );
    let refused = send(
        &pair.host,
        resume_operation(instance_scope(B), None, true),
        4_794,
    );
    assert_denied(
        &refused,
        PERSON_NOT_WAITING,
        "B waits for A, not for a person",
    );
    pair.a_millisecond_on();
    let resumed = send(
        &pair.host,
        resume_operation(instance_scope(A), None, true),
        4_795,
    );
    assert_completed(&resumed, "the resume of A with the word");
    assert_eq!(
        pair.host
            .device_group_wait_for_test(B)
            .expect("B's wait at admission"),
        None
    );
    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + MINUTE_MS);
    for (task_id, instance) in [(TASK_A1, A), (TASK_A2, A), (TASK_B, B)] {
        let decision = decision_of(&evaluation, task_id, instance);
        assert!(
            !decision.reasons.iter().any(|reason| {
                reason.outcome.code().as_str() == PERSON_PENDING
                    || reason.outcome.value("device_group_wait")
                        == Some(&json!(DeviceGroupWait::PersonRequired.as_str()))
            }),
            "{task_id} on {instance} waits for no person: {:?}",
            decision.reasons
        );
    }
    pair.close();
}

/// Fix round 1, ruling 6: a timeline event that invalidates `health.` (the server reset of A's
/// server at 12:01, after A's wait began at noon) ends no wait: the person's wait reads the fact as
/// recorded, so at 12:02 A's tasks still wait for the person, since noon.
#[test]
fn person_a_timeline_reset_of_health_leaves_the_wait() {
    let mut sources = pair_sources();
    let mut timeline: Value =
        serde_json::from_slice(&sources.timeline.bytes).expect("fixture timeline");
    let mut reset = timeline["events"][0].clone();
    reset["id"] = json!("fixture-person-reset");
    reset["scope"] = json!({"kind": "server", "server_id": pair_facts().instances[0].server_id});
    reset["schedule"]["minutes_of_day"] = json!([12 * 60 + 1]);
    reset["invalidates_fact_prefixes"] = json!(["health."]);
    timeline["events"]
        .as_array_mut()
        .expect("timeline events")
        .push(reset);
    sources.timeline.bytes = serde_json::to_vec_pretty(&timeline).expect("timeline bytes");
    let pair = Pair::start_with(false, &sources);
    pair.a_waits("person_required:test:notice");
    let evaluation = pair.evaluate(POLICY_NOW_UNIX_MS + 2 * MINUTE_MS);
    assert_a_waits(&evaluation, POLICY_NOW_UNIX_MS, "after the reset");
    assert_still_waits(&pair.host, A, "after the reset");
    pair.close();
}
