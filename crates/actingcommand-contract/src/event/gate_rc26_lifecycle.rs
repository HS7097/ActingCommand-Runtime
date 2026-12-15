// SPDX-License-Identifier: AGPL-3.0-only

// LIFECYCLE-PHASE (the coordinator's rulings of 12-15; `runtime-client` 26;
// contracts/global-ledger-query.md, the paragraph of `with_lifecycle_phase`;
// contracts/component-interfaces.md, the runtime-client row of revision 26): a page request may ask
// for its lifecycle records' phases, and a runtime lifecycle record's public projection asked so
// carries `lifecycle_phase {kind, decision?, drill?}`, open words and no identity.
// - T1: a page request without the member serializes byte for byte as under revision 25 and reads
//   back; one with it, alone or beside `with_sampling`, names it and round-trips.
// - T2: a shutdown request carries `{kind: shutdown_request, decision}` for each of the four
//   decisions, the decision's word its serialized word; no pid, start time, owner epoch or target.
// - T3: `shutdown_requested` carries its kind alone; a phase that names a process, a rule, an event
//   or an instance carries its kind alone, none of those values; a drill's own ladder record
//   carries `drill: true`, the same phase without the tag none. The asked projection is the plain
//   one plus the member.
// - T4: a device self-check (the same event type, no phase) and an effect intent are projected
//   asked as they are plain; asked for both members, the intent carries its sampling alone.
// - T5: every phase's `kind_word` is its serialized `kind`, one phase per word; the plain
//   projection carries no `lifecycle_phase` (nor the word `phase`).
// - The word type: lowercase ASCII letters, digits and `_`, starting with a letter, 1 to 64 bytes,
//   refused otherwise when read (upper case, empty, too long, a hyphen); a word no phase writes
//   today reads; the phase object refuses an unknown member and the public payload with a bad word.
// Fixed timestamps, no clock.

use crate::codes::SharedCode;
use crate::outcome::Outcome;
use crate::{
    AuditInput, BackendObservationStatus, DeviceSelfCheck, DeviceSelfCheckEntry,
    DeviceSelfCheckStatus, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayload,
    EventPayloadDraft, EventSeverity, EventSource, EventType, IdentifierIssuer, InputAction,
    InputSamplingEvidence, InputSamplingRegion, LifecycleWord, MAX_LIFECYCLE_WORD_BYTES,
    OriginModule, OwnerEpoch, OwnerResourceDisposition, PublicEventPayload, PublicLifecyclePhase,
    PublicProjectionAsked, RecoveryLadderOutcome, RecoveryLadderSuppression, RecoveryLadderTrigger,
    RecoveryRung, RecoveryRungOutcome, RecoveryRungPlan, RecoveryRungState, RecoveryTriggerStage,
    ResourceQuiescence, RuntimeEventQueryPageRequest, RuntimeLifecyclePhase, RuntimePayloadDraft,
    RuntimeShutdownDecision, RuntimeShutdownTarget, SanitizationError, SecretField,
    SecretFingerprinter, Sha256Fingerprint, TaskPayloadDraft, TaskSemanticFact, TerminalEvent,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const AT_MS: u64 = 1_752_147_200_000;
const PID: u32 = 48_213;
const STARTED_AT_MS: u64 = 1_752_140_000_123;
const UNTIL_MS: u64 = 1_752_147_260_456;
const RULE: &str = "neutral_trigger_rule";
const LIMIT: u16 = 16;
/// The projection a page asked `with_lifecycle_phase` alone makes.
const PHASE: PublicProjectionAsked = PublicProjectionAsked {
    sampling: false,
    lifecycle_phase: true,
};
/// The projection a page asked both members makes.
const BOTH: PublicProjectionAsked = PublicProjectionAsked {
    sampling: true,
    lifecycle_phase: true,
};
const DECISIONS: [(RuntimeShutdownDecision, &str); 4] = [
    (RuntimeShutdownDecision::Accepted, "accepted"),
    (RuntimeShutdownDecision::Busy, "busy"),
    (RuntimeShutdownDecision::OwnerMismatch, "owner_mismatch"),
    (RuntimeShutdownDecision::AlreadyStopping, "already_stopping"),
];

/// The records here carry no secret: any fingerprint asked for is refused.
struct NoSecrets;

impl SecretFingerprinter for NoSecrets {
    fn fingerprint(
        &self,
        _field: SecretField,
        _original: &str,
    ) -> Result<Sha256Fingerprint, SanitizationError> {
        Err(SanitizationError::fingerprinter_failure())
    }
}

fn issuer() -> IdentifierIssuer {
    IdentifierIssuer::new().expect("identifier issuer")
}

/// The payload of a record of `payload`, sanitized and checked as a Runtime record is.
fn record(payload: EventPayloadDraft) -> EventPayload {
    EventDraft::new(
        issuer().mint_event_id().expect("event id"),
        AT_MS,
        EventSeverity::Info,
        EventOrigin::new(
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
        ),
        EventLinksDraft::default(),
        payload,
    )
    .sanitize(&NoSecrets)
    .expect("a sanitized record")
    .payload()
    .clone()
}

/// A runtime lifecycle record of `phase` under `owner`, tagged `drill` when `drill`.
fn lifecycle(owner: OwnerEpoch, phase: RuntimeLifecyclePhase, drill: bool) -> EventPayload {
    let draft = if drill {
        RuntimePayloadDraft::recovery_drill_observed(owner, phase, AuditInput::new())
    } else {
        RuntimePayloadDraft::lifecycle_observed(owner, phase, AuditInput::new())
    };
    record(draft.into())
}

/// The JSON of `payload`'s public projection as `asked` asks it: its family's payload.
fn public_json(payload: &EventPayload, asked: PublicProjectionAsked) -> Value {
    serde_json::to_value(payload.public_projection_asked(asked)).expect("a public payload's JSON")
        ["payload"]
        .clone()
}

/// The text an identifier serializes as.
fn id_text<T: serde::Serialize>(id: &T) -> String {
    serde_json::to_value(id)
        .expect("an identifier's JSON")
        .as_str()
        .expect("an identifier is a string")
        .to_owned()
}

/// `payload`'s public phase asked `with_lifecycle_phase`, checked to be the plain projection
/// plus that one member and to name none of `absent`.
fn asked_phase(payload: &EventPayload, absent: &[String]) -> Value {
    let plain = public_json(payload, PublicProjectionAsked::default());
    assert!(plain.get("lifecycle_phase").is_none(), "{plain}");
    let mut asked = public_json(payload, PHASE);
    let text = asked.to_string();
    for value in absent {
        assert!(!text.contains(value.as_str()), "{value} in {text}");
    }
    let phase = asked
        .as_object_mut()
        .expect("a public payload is an object")
        .remove("lifecycle_phase")
        .expect("a lifecycle record asked carries its phase");
    assert_eq!(
        asked, plain,
        "the asked projection is the plain one plus the phase"
    );
    let PublicEventPayload::Runtime(public) = payload.public_projection_asked(PHASE) else {
        panic!("a runtime record's public payload");
    };
    assert_eq!(
        serde_json::to_value(public.lifecycle_phase().expect("the phase")).expect("JSON"),
        phase
    );
    phase
}

/// The effect intent of step 1, a tap at (110, 310) sampled uniformly in (100, 300, 40, 40).
fn sampled_intent() -> EventPayload {
    record(
        TaskPayloadDraft::semantic_with_sampling(
            TaskSemanticFact::EffectIntent {
                step_index: 1,
                operation_label: "neutral-press".to_owned(),
                action: InputAction::Tap { x: 110, y: 310 },
                frame_extent: None,
            },
            InputSamplingEvidence::new(
                77,
                vec![InputSamplingRegion::new(100, 300, 40, 40).expect("a sampling region")],
            )
            .expect("sampling evidence"),
            AuditInput::new(),
        )
        .into(),
    )
}

fn page(with_sampling: bool, with_lifecycle_phase: bool) -> RuntimeEventQueryPageRequest {
    let mut request = RuntimeEventQueryPageRequest::new(LIMIT, None).expect("a page request");
    if with_sampling {
        request = request.with_sampling();
    }
    if with_lifecycle_phase {
        request = request.with_lifecycle_phase();
    }
    request
}

#[test]
fn rc26_t1_a_page_request_without_the_member_is_revision_25s_and_one_with_it_round_trips() {
    let plain = page(false, false);
    assert_eq!(
        serde_json::to_string(&plain).expect("JSON"),
        r#"{"limit":16}"#
    );
    assert!(!plain.carries_lifecycle_phase());
    assert_eq!(
        serde_json::from_str::<RuntimeEventQueryPageRequest>(r#"{"limit":16}"#)
            .expect("a request of revision 25"),
        plain
    );
    assert_eq!(
        serde_json::from_str::<RuntimeEventQueryPageRequest>(
            r#"{"limit":16,"with_lifecycle_phase":false}"#
        )
        .expect("a request naming the member false"),
        plain
    );
    for (request, text) in [
        (
            page(false, true),
            r#"{"limit":16,"with_lifecycle_phase":true}"#,
        ),
        (
            page(true, true),
            r#"{"limit":16,"with_sampling":true,"with_lifecycle_phase":true}"#,
        ),
    ] {
        assert!(request.carries_lifecycle_phase());
        assert_eq!(serde_json::to_string(&request).expect("JSON"), text);
        assert_eq!(
            serde_json::from_str::<RuntimeEventQueryPageRequest>(text).expect("it reads back"),
            request
        );
    }
    assert!(page(true, true).carries_sampling());
    assert!(!page(false, true).carries_sampling());
}

#[test]
fn rc26_t2_a_shutdown_request_carries_its_decision_and_no_identity() {
    let ids = issuer();
    let owner = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let other = *ids
        .mint_owner_epoch()
        .expect("another owner epoch")
        .transport();
    for (decision, word) in DECISIONS {
        assert_eq!(decision.as_str(), word);
        assert_eq!(
            serde_json::to_value(decision).expect("a decision's JSON"),
            json!(word)
        );
        // Only an accepted request must target the recording owner; a mismatch targets another.
        let target = RuntimeShutdownTarget {
            owner_epoch: if decision == RuntimeShutdownDecision::OwnerMismatch {
                other
            } else {
                owner
            },
            pid: PID,
            started_at_unix_ms: STARTED_AT_MS,
        };
        let payload = lifecycle(
            owner,
            RuntimeLifecyclePhase::ShutdownRequest { target, decision },
            false,
        );
        let absent = [
            "pid".to_owned(),
            "started_at_unix_ms".to_owned(),
            "owner_epoch".to_owned(),
            "target".to_owned(),
            PID.to_string(),
            STARTED_AT_MS.to_string(),
            id_text(&owner),
            id_text(&other),
        ];
        assert_eq!(
            asked_phase(&payload, &absent),
            json!({"kind": "shutdown_request", "decision": word}),
            "{word}"
        );
        let PublicEventPayload::Runtime(public) = payload.public_projection_asked(PHASE) else {
            panic!("a runtime record's public payload");
        };
        let phase = public.lifecycle_phase().expect("the phase");
        assert_eq!(phase.kind().as_str(), "shutdown_request");
        assert_eq!(phase.decision().map(LifecycleWord::as_str), Some(word));
        assert!(!phase.drill());
    }
}

#[test]
fn rc26_t3_a_phase_that_names_identities_carries_its_kind_alone_and_a_drill_says_so() {
    let ids = issuer();
    let owner = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let entered = *ids.mint_event_id().expect("entered event").transport();
    let instance = *ids.mint_instance_id().expect("instance").transport();
    let cases: [(RuntimeLifecyclePhase, &str, Vec<String>); 6] = [
        (
            RuntimeLifecyclePhase::ShutdownRequested,
            "shutdown_requested",
            vec![id_text(&owner)],
        ),
        (
            RuntimeLifecyclePhase::PriorEpochOwnerReleasedByExit {
                pid: PID,
                started_at_unix_ms: STARTED_AT_MS,
                last_disposition: OwnerResourceDisposition::InUse,
            },
            "prior_epoch_owner_released_by_exit",
            vec![
                "pid".to_owned(),
                PID.to_string(),
                STARTED_AT_MS.to_string(),
                "last_disposition".to_owned(),
                "in_use".to_owned(),
            ],
        ),
        (
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason: RecoveryLadderSuppression::Cooldown,
                until_unix_ms: UNTIL_MS,
                rule: Some(RULE.to_owned()),
            },
            "recovery_ladder_suppressed",
            vec![
                RULE.to_owned(),
                UNTIL_MS.to_string(),
                "until_unix_ms".to_owned(),
                "cooldown".to_owned(),
            ],
        ),
        (
            RuntimeLifecyclePhase::PolicyForwardReturned {
                entered_event_id: entered,
            },
            "policy_forward_returned",
            vec![id_text(&entered), "entered_event_id".to_owned()],
        ),
        (
            RuntimeLifecyclePhase::ResourceQuiescence {
                instance_id: instance,
                resource_count: 3,
                quiescence: ResourceQuiescence::Confirmed,
                owner_disposition: OwnerResourceDisposition::ConfirmedClosed,
                resource_dispositions: None,
            },
            "resource_quiescence",
            vec![
                id_text(&instance),
                "instance_id".to_owned(),
                "resource_count".to_owned(),
                "owner_disposition".to_owned(),
                "confirmed".to_owned(),
            ],
        ),
        (
            RuntimeLifecyclePhase::RecoveryLadderFinished {
                ladder_result: RecoveryLadderOutcome::Recovered,
                rungs_tried: 1,
                outcome: None,
            },
            "recovery_ladder_finished",
            vec!["ladder_result".to_owned(), "rungs_tried".to_owned()],
        ),
    ];
    for (phase, word, absent) in cases {
        let payload = lifecycle(owner, phase, false);
        assert_eq!(
            asked_phase(&payload, &absent),
            json!({"kind": word}),
            "{word}"
        );
    }
    // A drill's own ladder record: the same phase word, with the tag.
    let drill = lifecycle(
        owner,
        RuntimeLifecyclePhase::RecoveryLadderFinished {
            ladder_result: RecoveryLadderOutcome::Planned,
            rungs_tried: 0,
            outcome: None,
        },
        true,
    );
    assert_eq!(
        asked_phase(&drill, &["planned".to_owned()]),
        json!({"kind": "recovery_ladder_finished", "drill": true})
    );
    let PublicEventPayload::Runtime(public) = drill.public_projection_asked(PHASE) else {
        panic!("a runtime record's public payload");
    };
    let phase = public.lifecycle_phase().expect("the phase");
    assert!(phase.drill());
    assert_eq!(phase.decision(), None);
}

#[test]
fn rc26_t4_a_self_check_and_a_task_record_are_projected_as_before_when_asked() {
    let self_check = record(
        RuntimePayloadDraft::device_self_check(DeviceSelfCheck {
            instance_alias: "neutral-one".to_owned(),
            entry: DeviceSelfCheckEntry::Capture,
            status: DeviceSelfCheckStatus::Passed,
            selected: None,
            capture: None,
            touch: None,
            failure_code: None,
            generation: 1,
        })
        .into(),
    );
    assert_eq!(self_check.event_type(), EventType::RuntimeLifecycleObserved);
    let intent = sampled_intent();
    for payload in [&self_check, &intent] {
        assert_eq!(
            payload.public_projection_asked(PHASE),
            payload.public_projection()
        );
        assert!(
            public_json(payload, PHASE).get("lifecycle_phase").is_none(),
            "{}",
            public_json(payload, PHASE)
        );
    }
    // Asked for both, the intent carries its sampling evidence and no phase, the self-check
    // neither.
    assert_eq!(
        intent.public_projection_asked(BOTH),
        intent.public_projection_with_sampling()
    );
    assert_ne!(
        intent.public_projection_asked(BOTH),
        intent.public_projection()
    );
    assert!(public_json(&intent, BOTH).get("lifecycle_phase").is_none());
    assert_eq!(
        self_check.public_projection_asked(BOTH),
        self_check.public_projection()
    );
}

#[test]
fn rc26_t5_each_phase_writes_its_serialized_kind_and_a_plain_projection_carries_none() {
    let ids = issuer();
    let owner = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let instance = *ids.mint_instance_id().expect("instance").transport();
    let event = || *ids.mint_event_id().expect("event id").transport();
    let terminal = |sequence: u64| TerminalEvent {
        sequence,
        event_id: event(),
    };
    let outcome = || Outcome::new(SharedCode::ResourceDeclarationInvalid);
    let trigger: RecoveryLadderTrigger = serde_json::from_value(json!({
        "stage": "resource_fence",
        "failure_code": "capture_backend_operation_failed",
        "start": "immediately",
    }))
    .expect("a resource fence's trigger");
    let phases = [
        RuntimeLifecyclePhase::BackendOpenObserved,
        RuntimeLifecyclePhase::PriorEpochOwnerImported,
        RuntimeLifecyclePhase::PriorEpochScopeClosed,
        RuntimeLifecyclePhase::PriorEpochOwnerReleasedByExit {
            pid: PID,
            started_at_unix_ms: STARTED_AT_MS,
            last_disposition: OwnerResourceDisposition::Unconfirmed,
        },
        RuntimeLifecyclePhase::VendorStdioClose {
            instance_id: Some(instance),
        },
        RuntimeLifecyclePhase::AdbTargetRecovery,
        RuntimeLifecyclePhase::DeviceDiagnosticDetail,
        RuntimeLifecyclePhase::DeviceDiagnosticSummary,
        RuntimeLifecyclePhase::PolicyForwardEntered,
        RuntimeLifecyclePhase::PolicyForwardReturned {
            entered_event_id: event(),
        },
        RuntimeLifecyclePhase::StrategicReportEntered,
        RuntimeLifecyclePhase::StrategicReportReturned {
            entered_event_id: event(),
        },
        RuntimeLifecyclePhase::ShutdownRequested,
        RuntimeLifecyclePhase::ShutdownRequest {
            target: RuntimeShutdownTarget {
                owner_epoch: owner,
                pid: PID,
                started_at_unix_ms: STARTED_AT_MS,
            },
            decision: RuntimeShutdownDecision::Busy,
        },
        RuntimeLifecyclePhase::ResourceQuiescence {
            instance_id: instance,
            resource_count: 2,
            quiescence: ResourceQuiescence::Unconfirmed,
            owner_disposition: OwnerResourceDisposition::Unconfirmed,
            resource_dispositions: None,
        },
        RuntimeLifecyclePhase::StartupPackageScheduled {
            instance_id: instance,
        },
        RuntimeLifecyclePhase::RecoveryLadderStarted {
            trigger,
            rungs: vec![RecoveryRungPlan {
                rung: RecoveryRung::ApplicationRestart,
                state: RecoveryRungState::Pending,
                reason: None,
            }],
            config_digest: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_owned(),
            profile: None,
        },
        RuntimeLifecyclePhase::RecoveryRungFinished {
            rung: RecoveryRung::ReturnHome,
            rung_result: RecoveryRungOutcome::Skipped,
            run_id: None,
            outcome: Some(outcome()),
            environment: None,
        },
        RuntimeLifecyclePhase::InstancePreparationFinished {
            stage: RecoveryTriggerStage::StartupPreparation,
            capture: BackendObservationStatus::Passed,
            input: BackendObservationStatus::Unknown,
            outcome: None,
        },
        RuntimeLifecyclePhase::RecoveryEnvironmentReady {
            stop: terminal(1),
            start: terminal(2),
            preparation: terminal(3),
        },
        RuntimeLifecyclePhase::RecoveryInstanceStopped { stop: terminal(4) },
        RuntimeLifecyclePhase::RecoveryLadderFinished {
            ladder_result: RecoveryLadderOutcome::Exhausted,
            rungs_tried: 2,
            outcome: Some(outcome()),
        },
        RuntimeLifecyclePhase::RecoveryLadderSuppressed {
            reason: RecoveryLadderSuppression::Blackout,
            until_unix_ms: UNTIL_MS,
            rule: None,
        },
        RuntimeLifecyclePhase::FactSnapshotSetSkipped {
            snapshot_id: 7,
            parts_found: 1,
            parts: 2,
        },
        RuntimeLifecyclePhase::ResourceFenceLifted {
            instance_id: instance,
            preparation: terminal(5),
            outcome: outcome(),
        },
        RuntimeLifecyclePhase::StandardPackRead { outcome: outcome() },
        RuntimeLifecyclePhase::DeviceLinkObserved { outcome: outcome() },
        RuntimeLifecyclePhase::DeviceStateObserved { outcome: outcome() },
        RuntimeLifecyclePhase::TaggedStateLoaded {
            stores: Vec::new(),
            outcome: None,
        },
        RuntimeLifecyclePhase::TaggedStateEnabled { outcome: None },
    ];
    for phase in &phases {
        let serialized = serde_json::to_value(phase).expect("a phase's JSON");
        assert_eq!(serialized["kind"], json!(phase.kind_word()), "{phase:?}");
        assert!(
            LifecycleWord::parse(phase.kind_word()).is_some(),
            "{phase:?}"
        );
    }
    let words = phases
        .iter()
        .map(RuntimeLifecyclePhase::kind_word)
        .collect::<BTreeSet<_>>();
    assert_eq!(words.len(), phases.len(), "one phase per word");
    for (decision, word) in DECISIONS {
        assert_eq!(
            LifecycleWord::parse(decision.as_str()).map(|parsed| parsed.as_str().to_owned()),
            Some(word.to_owned())
        );
    }
    // Not asked, a lifecycle record's public projection carries no phase, as before.
    for (phase, drill) in [
        (RuntimeLifecyclePhase::ShutdownRequested, false),
        (
            RuntimeLifecyclePhase::ShutdownRequest {
                target: RuntimeShutdownTarget {
                    owner_epoch: owner,
                    pid: PID,
                    started_at_unix_ms: STARTED_AT_MS,
                },
                decision: RuntimeShutdownDecision::Accepted,
            },
            false,
        ),
        (
            RuntimeLifecyclePhase::RecoveryLadderFinished {
                ladder_result: RecoveryLadderOutcome::Planned,
                rungs_tried: 0,
                outcome: None,
            },
            true,
        ),
    ] {
        let payload = lifecycle(owner, phase, drill);
        let plain = serde_json::to_string(&payload.public_projection()).expect("JSON");
        assert!(!plain.contains("phase"), "{plain}");
        assert_eq!(
            payload.public_projection_asked(PublicProjectionAsked::default()),
            payload.public_projection()
        );
        let EventPayload::Runtime(crate::RuntimePayload::LifecycleObserved(recorded)) = &payload
        else {
            panic!("a runtime lifecycle record");
        };
        let PublicEventPayload::Runtime(public) = payload.public_projection_asked(PHASE) else {
            panic!("a runtime record's public payload");
        };
        assert_eq!(public.lifecycle_phase(), Some(&recorded.public_phase()));
    }
}

#[test]
fn rc26_a_lifecycle_word_is_lowercase_within_64_bytes_and_the_phase_refuses_unknown_members() {
    let longest = format!("a{}", "0".repeat(MAX_LIFECYCLE_WORD_BYTES - 1));
    for word in [
        "a",
        "shutdown_request",
        "phase_2",
        "a_future_phase",
        longest.as_str(),
    ] {
        let read: LifecycleWord =
            serde_json::from_value(json!(word)).unwrap_or_else(|error| panic!("{word}: {error}"));
        assert_eq!(read.as_str(), word);
        assert_eq!(serde_json::to_value(&read).expect("JSON"), json!(word));
        assert_eq!(LifecycleWord::parse(word), Some(read));
    }
    let too_long = format!("a{}", "0".repeat(MAX_LIFECYCLE_WORD_BYTES));
    for word in [
        "",
        "Shutdown_request",
        "SHUTDOWN",
        "shutdown-request",
        too_long.as_str(),
        "_leading",
        "9lives",
        "two words",
        "accepted.",
    ] {
        assert!(
            serde_json::from_value::<LifecycleWord>(json!(word)).is_err(),
            "{word:?} is refused"
        );
        assert_eq!(LifecycleWord::parse(word), None, "{word:?}");
    }
    assert!(serde_json::from_value::<LifecycleWord>(json!(7)).is_err());

    // A word no phase or decision writes today reads: the vocabulary is open.
    let open = json!({"kind": "a_later_phase", "decision": "a_later_decision", "drill": true});
    let phase: PublicLifecyclePhase = serde_json::from_value(open.clone()).expect("open words");
    assert_eq!(phase.kind().as_str(), "a_later_phase");
    assert_eq!(serde_json::to_value(&phase).expect("JSON"), open);
    let bare: PublicLifecyclePhase =
        serde_json::from_value(json!({"kind": "shutdown_requested"})).expect("a kind alone");
    assert_eq!(
        serde_json::to_value(&bare).expect("JSON"),
        json!({"kind": "shutdown_requested"})
    );
    for refused in [
        json!({"kind": "shutdown_request", "pid": 1}),
        json!({"kind": "shutdown_request", "decision": "Busy"}),
        json!({"kind": "Shutdown_request"}),
        json!({"decision": "busy"}),
    ] {
        assert!(
            serde_json::from_value::<PublicLifecyclePhase>(refused.clone()).is_err(),
            "{refused} is refused"
        );
    }

    // The public payload asked reads back; one whose phase holds a bad word does not.
    let owner = *issuer()
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let payload = lifecycle(owner, RuntimeLifecyclePhase::ShutdownRequested, false);
    let projected = payload.public_projection_asked(PHASE);
    let mut wire = serde_json::to_value(&projected).expect("JSON");
    assert_eq!(
        serde_json::from_value::<PublicEventPayload>(wire.clone()).expect("it reads back"),
        projected
    );
    wire["payload"]["lifecycle_phase"]["kind"] = json!("Shutdown-Requested");
    assert!(serde_json::from_value::<PublicEventPayload>(wire).is_err());
}
