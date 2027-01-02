// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, the metering step (since 0.12.205): the retention class of every event type. That
// each type has one is the compiler's to say (`class_of_type` names them all and takes no rest); here:
// every token of the catalog's `event_type` vocabulary answers a class, a Warning makes key evidence
// of the three classes a profile decides about and of nothing else, and the types the design and the
// coordinator name are where they put them.

use super::RetentionClass;
use crate::EventType;

fn every_type() -> Vec<(String, EventType)> {
    crate::outcome::catalog_json()
        .expect("the embedded catalog")
        .pointer("/vocabularies/event_type/tokens")
        .and_then(serde_json::Value::as_object)
        .expect("the event_type vocabulary")
        .keys()
        .map(|token| {
            let event_type = serde_json::from_value(serde_json::Value::String(token.clone()))
                .unwrap_or_else(|error| panic!("{token} is no event type: {error}"));
            (token.clone(), event_type)
        })
        .collect()
}

#[test]
fn m285_every_event_type_has_a_class_and_a_warning_makes_key_evidence() {
    let types = every_type();
    assert!(!types.is_empty());
    for (token, event_type) in types {
        let ordinary = RetentionClass::of(event_type, false);
        assert_ne!(ordinary, RetentionClass::KeyEvidence, "{token}");
        let expected = if ordinary == RetentionClass::NotByTier {
            RetentionClass::NotByTier
        } else {
            RetentionClass::KeyEvidence
        };
        assert_eq!(RetentionClass::of(event_type, true), expected, "{token}");
    }
}

#[test]
fn m285_what_no_profile_decides_alone_is_in_no_profiles_class() {
    for event_type in [
        // The state in effect and what a start rebuilds it from, with the pauses and budgets.
        EventType::RuntimeStarted,
        EventType::RuntimeTakeover,
        EventType::RuntimeFailed,
        EventType::RuntimeLifecycleObserved,
        EventType::RuntimeInstanceBound,
        EventType::RuntimeFactRecorded,
        EventType::RuntimeFactInvalidated,
        EventType::MonitorProbeCompleted,
        EventType::MonitorProbeFailed,
        EventType::PolicyPlanningSignalObserved,
        EventType::PolicyControlStateRecorded,
        EventType::PolicyActivityStateRecorded,
        // What a repeated request is recognised by, and the operations recorded before they act.
        EventType::CommandReceived,
        EventType::CommandValidated,
        EventType::CommandRejected,
        EventType::PolicyDispatchIntent,
        EventType::CatalogTransitionIntent,
        EventType::ReleaseTransitionIntent,
        EventType::LeaseTransitionIntent,
        EventType::LeaseGranted,
        EventType::LeaseReleased,
        EventType::ApplicationIntent,
        // By these are known a run of the Lab, a client's repeated action and a repeated safe reset.
        EventType::LabRequest,
        EventType::ClientAction,
        EventType::CliCommand,
        EventType::TaskTerminalIntent,
        // A dump's import, gaps and recovery boundaries.
        EventType::LedgerDumpImported,
        EventType::LedgerGapRecorded,
        EventType::LedgerRecovered,
        // The evidence of what was spent.
        EventType::PolicyExecutionRecorded,
        EventType::TaskSelectionEvaluated,
        EventType::TaskEffectIntent,
        EventType::TaskEffectCompleted,
        EventType::TaskEffectRefused,
        EventType::InputIntent,
        EventType::InputCommitted,
        EventType::InputCompleted,
        EventType::InputFailed,
        // What keeps a file, or says it may go.
        EventType::ArtifactVerified,
        EventType::ArtifactPinRecorded,
        EventType::ArtifactPinReleased,
        EventType::ArtifactEvictionIntent,
        EventType::ArtifactEvictionOutcome,
    ] {
        for warning_or_higher in [false, true] {
            assert_eq!(
                RetentionClass::of(event_type, warning_or_higher),
                RetentionClass::NotByTier,
                "{event_type:?}"
            );
        }
    }
}

#[test]
fn m285_the_types_the_design_names_are_in_its_classes() {
    for (event_type, class) in [
        (EventType::TaskRequested, RetentionClass::Summary),
        (EventType::TaskStarted, RetentionClass::Summary),
        (EventType::TaskCompleted, RetentionClass::Summary),
        (EventType::TaskFailed, RetentionClass::Summary),
        (EventType::TaskCancelled, RetentionClass::Summary),
        (EventType::TaskStepStarted, RetentionClass::Steps),
        (EventType::TaskStepFinished, RetentionClass::Steps),
        (EventType::MonitorRecoveryAdmitted, RetentionClass::Steps),
        // The coordinator's: the single facts are steps, the whole fact table is an observation.
        (EventType::FactPublished, RetentionClass::Steps),
        (EventType::FactInvalidated, RetentionClass::Steps),
        (EventType::RuntimeFactSnapshot, RetentionClass::Observations),
        (EventType::CaptureCompleted, RetentionClass::Observations),
        (
            EventType::RecognitionCompleted,
            RetentionClass::Observations,
        ),
        (
            EventType::TaskRecognitionCompleted,
            RetentionClass::Observations,
        ),
        (EventType::PerformanceSummary, RetentionClass::Observations),
    ] {
        assert_eq!(
            RetentionClass::of(event_type, false),
            class,
            "{event_type:?}"
        );
    }
}
