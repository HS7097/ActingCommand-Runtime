// SPDX-License-Identifier: AGPL-3.0-only

//! What went wrong, as candidates for a wake (since 0.12.205; `contracts/agent-wake.md`, "What went
//! wrong, by kind"): what a takeover or a rest left undone, and what stops the Runtime's own work. The
//! tap asks [`HostShared::anomaly`] of each committed record beside the first triggers; each kind is the
//! codes its records carry, and nothing is a wake until a rule names the kind.
//!
//! - **One matter, one candidate.** A record written once per matter is one as it comes. Three come
//!   again while their matter lasts, and only the first of a stretch is taken ([`Stretches`]): a standby
//!   package's failures in a row, the failed moves of a device to one member until a run of that member
//!   succeeds, and an application left stopped until it is stopped anew, which says that it had come
//!   back. A page only a person can deal with is one matter for as long as the instance's wait lasts.
//!   Memory only: a start begins every stretch anew, as it begins the counts in the records themselves.
//! - **One device, one wake.** An emulator withheld from several applications of one device, and a
//!   device that stayed unavailable until it waits for a person, are recorded under each application
//!   ([`of_the_device`]); while the first one's burst gathers, the others join it
//!   ([`HostShared::burst_joined_by`]), but for one a rule covers that does not cover the first.
//! - **The start** writes its own record before any rule is known, past the tap, so it is offered by
//!   the start itself ([`HostShared::offer_start_wake`]): after a crash (`runtime.takeover`, the Runtime
//!   before it never closed; one that met a fatal error closes, so the start after it is none), and with
//!   another build than the last start that looked. That build is the runtime fact [`BUILD_FACT_KEY`],
//!   written only while a rule names `runtime_started`.

use super::super::lifecycle::UNRESOLVED_EMULATOR_DETAIL;
use super::*;
use crate::codes::{IdleCode, PersonRequiredCode, RealtimeCode};
use actingcommand_contract::{CommandPayload, DiagnosticOutcomePayload};
use actingcommand_runtime_config::agent_wake::{
    KIND_APPLICATION_NOT_BACK, KIND_AWAITING_PERSON, KIND_DISK_GATE_CLOSED, KIND_EMULATOR_WITHHELD,
    KIND_REST_HERE_FAILED, KIND_RUNTIME_STARTED, KIND_STANDBY_SET_ASIDE, KIND_SWITCH_FAILING,
    KIND_TAKEOVER_UNRESUMED,
};

/// The runtime fact (scope Runtime, a text): the commit of the build that ran last, as a start with a
/// rule that names `runtime_started` notes it.
const BUILD_FACT_KEY: &str = "host.agent_wake_build";

/// What the tap knows of the matters whose records come more than once (module doc). Memory only.
#[derive(Debug, Default)]
pub(super) struct Stretches {
    /// The members a device could not be moved to, no run of which succeeded since.
    unmoved: BTreeSet<InstanceId>,
    /// The applications a failed move left stopped, and nothing asked to stop since.
    left_down: BTreeSet<InstanceId>,
    /// Since when each instance waits for a person, as it was last taken.
    person_waits: BTreeMap<InstanceId, u64>,
}

impl CandidateQueue {
    fn stretches(&self) -> MutexGuard<'_, Stretches> {
        self.stretches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// How many times in a row the matter of `outcome` failed, this one among them.
fn in_a_row(outcome: &Outcome) -> u64 {
    outcome
        .value("attempts")
        .and_then(Value::as_u64)
        .unwrap_or(1)
}

/// The kind an observation of the Runtime belongs to, with the outcome that says what went wrong: a
/// takeover its deadline handed over says it in the cause of its record.
fn of_observation(outcome: &Outcome) -> Option<(&'static str, &Outcome)> {
    if outcome.is(IdleCode::StandbySetAside) {
        return Some((KIND_STANDBY_SET_ASIDE, outcome));
    }
    if outcome.is(IdleCode::RestHereSetAside) {
        return Some((KIND_REST_HERE_FAILED, outcome));
    }
    if outcome.is(IdleCode::RestHereNotBack) {
        return Some((KIND_APPLICATION_NOT_BACK, outcome));
    }
    if outcome.is(RealtimeCode::HandOverUnresumed) {
        return Some((KIND_TAKEOVER_UNRESUMED, outcome));
    }
    if outcome.is(RealtimeCode::HandOverAtDeadline) {
        return outcome
            .causes()
            .iter()
            .map(|link| link.outcome())
            .find(|cause| cause.is(RealtimeCode::HandOverUnresumed))
            .map(|cause| (KIND_TAKEOVER_UNRESUMED, cause));
    }
    None
}

/// The kind a `runtime.failed` belongs to. An instance without its emulator has the code its entry was
/// refused with, so the start's record of it is known by its detail.
fn of_failure(record: &DiagnosticOutcomePayload) -> Option<(&'static str, &Outcome)> {
    let outcome = record.outcome();
    let waits = [
        HostCode::InstanceUnavailableAwaitingPerson,
        HostCode::InstanceEntryBlockedAwaitingPerson,
        HostCode::InstanceEntryTaskFailingAwaitingPerson,
        HostCode::PolicyEvaluationAwaitingPerson,
    ];
    let without_emulator = outcome.is(HostCode::EmulatorNameMismatch)
        || record.detail().is_some_and(|detail| {
            detail.category() == UNRESOLVED_EMULATOR_DETAIL
                && detail.stage() == HostLocation::AdbEndpointUnresolved.as_str()
        });
    let kind = if outcome.is(HostCode::CapacityGateClosed) {
        KIND_DISK_GATE_CLOSED
    } else if outcome.is(HostCode::InstanceSwitchFailingAwaitingPerson) {
        KIND_SWITCH_FAILING
    } else if waits.into_iter().any(|code| outcome.is(code)) {
        KIND_AWAITING_PERSON
    } else if without_emulator {
        KIND_EMULATOR_WITHHELD
    } else {
        return None;
    };
    Some((kind, outcome))
}

/// Whether `candidate` is a matter of its device, which every application of the device records under
/// its own instance: no emulator, or a device unavailable for so long that it waits for a person.
fn of_the_device(candidate: &TriggerCandidate) -> bool {
    match candidate.kind {
        KIND_EMULATOR_WITHHELD => true,
        KIND_AWAITING_PERSON => candidate
            .outcome
            .is(HostCode::InstanceUnavailableAwaitingPerson),
        _ => false,
    }
}

/// The candidate of `event` of the kind `kind`, matched by the code of `outcome`.
fn candidate(kind: &'static str, event: &PersistedEvent, outcome: &Outcome) -> TriggerCandidate {
    let links = event.links();
    TriggerCandidate {
        kind,
        instance_id: links.instance_id().copied(),
        code: outcome.code().clone(),
        event_type: identifier_text(&event.event_type()),
        event_id: identifier_text(event.event_id()),
        sequence: event.sequence(),
        correlation_id: links.correlation_id().map(identifier_text),
        request_id: links.request_id().map(identifier_text),
        run_id: links.run_id().map(identifier_text),
        outcome: outcome.clone(),
    }
}

impl HostShared {
    /// The candidate the committed record `event` is beside the first triggers, if it is the first
    /// record of something that went wrong (module doc). Called by the tap, in memory only, under leaf
    /// locks; it cannot fail.
    pub(super) fn anomaly(
        &self,
        queue: &CandidateQueue,
        event: &PersistedEvent,
    ) -> Option<TriggerCandidate> {
        let instance_id = event.links().instance_id().copied();
        let (kind, outcome) = match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => {
                of_observation(value.outcome()?)?
            }
            EventPayload::Runtime(RuntimePayload::Failed(value)) => of_failure(value)?,
            EventPayload::Task(TaskPayload::Semantic(value)) => match value.fact() {
                // The application of a run that succeeded is in front of its device.
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Success,
                    ..
                } => {
                    queue.stretches().unmoved.remove(&instance_id?);
                    return None;
                }
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    outcome: Some(outcome),
                    ..
                } if outcome.is(PersonRequiredCode::RunEnded) => (KIND_AWAITING_PERSON, outcome),
                _ => return None,
            },
            // A move of a device asks for the stop of the member in front only.
            EventPayload::Command(CommandPayload::Received(command))
                if command.action() == EventAction::ApplicationStop =>
            {
                queue.stretches().left_down.remove(&instance_id?);
                return None;
            }
            _ => return None,
        };
        let first = match kind {
            KIND_STANDBY_SET_ASIDE => in_a_row(outcome) == 1,
            KIND_REST_HERE_FAILED => {
                // A screen found dark or locked counts in the row and has no record here, so the
                // first record of a stretch may be its second failure.
                queue.stretches().unmoved.insert(instance_id?) || in_a_row(outcome) == 1
            }
            KIND_APPLICATION_NOT_BACK => queue.stretches().left_down.insert(instance_id?),
            KIND_AWAITING_PERSON if outcome.is(PersonRequiredCode::RunEnded) => {
                self.person_wait_is_new(queue, instance_id?)
            }
            _ => true,
        };
        first.then(|| candidate(kind, event, outcome))
    }

    /// Whether the wait for a person of `instance_id`, which a run that ended on the page has just
    /// begun or met again, was not taken yet.
    fn person_wait_is_new(&self, queue: &CandidateQueue, instance_id: InstanceId) -> bool {
        let since = lock(&self.person_waits, HostLocation::ReadPersonWaits)
            .ok()
            .and_then(|waits| waits.get(&instance_id).copied());
        since.is_none_or(|since| {
            queue.stretches().person_waits.insert(instance_id, since) != Some(since)
        })
    }

    /// The burst `trigger`, of the instance `alias`, joins under the rules `configured`: its
    /// instance's, or for a matter of the device the one that gathers the same matter of the device's
    /// first application (module doc).
    pub(super) fn burst_joined_by(
        &self,
        trigger: &TriggerCandidate,
        alias: Option<&str>,
        configured: &[WakeRule],
    ) -> Option<InstanceId> {
        let own = trigger.instance_id;
        let Some(instance_id) = own.filter(|_| of_the_device(trigger)) else {
            return own;
        };
        let members = self.device_members(instance_id);
        let covers = |rule: &WakeRule, alias: Option<&str>| {
            rules::matches(rule, trigger.kind, trigger.code.as_str(), alias)
        };
        let memory = self.agent_wake.memory();
        members
            .into_iter()
            .find(|member| {
                memory.pending.get(&Some(*member)).is_some_and(|burst| {
                    burst
                        .candidates
                        .iter()
                        .any(|kept| kept.kind == trigger.kind && of_the_device(kept))
                        && configured.iter().all(|rule| {
                            !covers(rule, alias) || covers(rule, burst.instance_alias.as_deref())
                        })
                })
            })
            .or(own)
    }

    /// This start as a candidate of `runtime_started` (module doc): `started` is its own record,
    /// `takeover` whether the Runtime before it never closed, `commit` the build it runs, where that is
    /// known. Called after [`Self::restore_agent_wake`], which says a section that does not read. With
    /// no rule that names the kind nothing is offered and nothing is recorded. Nothing here stops a
    /// start but a real ledger failure.
    pub(in crate::host) fn offer_start_wake(
        &self,
        started: &PersistedEvent,
        takeover: bool,
        commit: Option<&str>,
    ) -> RuntimeHostResult<()> {
        let Some(queue) = self.wake_queue() else {
            return Ok(());
        };
        let Ok(Some(config)) = self.agent_wake_config() else {
            return Ok(());
        };
        let named = config
            .rules
            .iter()
            .any(|rule| rule.kinds.iter().any(|kind| kind == KIND_RUNTIME_STARTED));
        if !named {
            return Ok(());
        }
        let before = lock(&self.runtime_facts, HostLocation::AgentWakeRestore)?
            .get(&RuntimeFactScope::Runtime, BUILD_FACT_KEY)
            .cloned();
        let ran = before.as_ref().and_then(|record| match &record.value {
            ContractFactValue::String(commit) => Some(commit.as_str()),
            _ => None,
        });
        let code = if takeover {
            Some(HostCode::RuntimeStartedAfterCrash)
        } else if ran.is_some() && commit.is_some() && ran != commit {
            Some(HostCode::RuntimeStartedAfterUpdate)
        } else {
            None
        };
        if let Some(code) = code {
            let outcome = Outcome::new(code).operation(HostLocation::AgentWakeRestore);
            queue.offer(WakeCandidate::Trigger(Box::new(candidate(
                KIND_RUNTIME_STARTED,
                started,
                &outcome,
            ))));
        }
        let Some(commit) = commit.filter(|commit| ran != Some(*commit)) else {
            return Ok(());
        };
        let now = self.runtime_clock_sample()?.unix_ms;
        let noted = self.record_runtime_fact(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: BUILD_FACT_KEY.to_owned(),
            value: ContractFactValue::String(commit.to_owned()),
            observed_at_unix_ms: before.as_ref().map_or(now, |record| {
                now.max(record.observed_at_unix_ms.saturating_add(1))
            }),
            source: OriginModule::Runtime,
            ttl_ms: None,
        });
        match noted {
            Ok(_) => Ok(()),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => self.report_wake_failure(&error),
        }
    }
}
