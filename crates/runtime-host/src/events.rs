// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{HostCode, HostLocation};
use crate::error::spelled;
use crate::{RuntimeClock, RuntimeHostError, RuntimeHostResult};
use actingcommand_contract::codes::{SanitizationCode, SharedCode};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ActionId, CaptureItem, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft,
    EventSeverity, EventSource, IdentifierIssuer, InstanceId, LeaseId, LeaseToken, OriginModule,
    RuntimeErrorCode, RuntimeOperation, RuntimeRequest, SanitizedEventDraft,
    ValidatedRuntimeRequest,
};
use actingcommand_ledger::Sha256SecretFingerprinter;
use std::sync::Arc;

pub(crate) struct RuntimeEvents {
    issuer: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    clock: Arc<dyn RuntimeClock>,
}

impl RuntimeEvents {
    pub(crate) fn new(
        secret_fingerprint_salt: &[u8],
        clock: Arc<dyn RuntimeClock>,
    ) -> RuntimeHostResult<Self> {
        let issuer = IdentifierIssuer::new().map_err(|_| {
            RuntimeHostError::fatal(
                SharedCode::EventIssuerFailed,
                HostLocation::InitializeRuntimeEvents,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let fingerprinter =
            Sha256SecretFingerprinter::new(secret_fingerprint_salt).map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::EventFingerprinterFailed,
                    HostLocation::InitializeRuntimeEvents,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        Ok(Self {
            issuer,
            fingerprinter,
            clock,
        })
    }

    pub(crate) const fn issuer(&self) -> &IdentifierIssuer {
        &self.issuer
    }

    pub(crate) const fn fingerprinter(&self) -> &Sha256SecretFingerprinter {
        &self.fingerprinter
    }

    pub(crate) fn action_id(&self) -> RuntimeHostResult<ActionId> {
        self.issuer
            .mint_action_id()
            .map(|value| *value.transport())
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::ActionIdIssueFailed,
                    HostLocation::BuildRuntimeEvent,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })
    }

    pub(crate) fn request_links(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: Option<InstanceId>,
        lease_id: Option<LeaseId>,
        action_id: Option<ActionId>,
    ) -> EventLinksDraft {
        request.event_links(instance_id, lease_id, action_id)
    }

    /// A request and a correlation the host mints for a record no client request carries
    /// (Workflow #389 U-2: actingd's in-process transcription of its configured approvals).
    pub(crate) fn minted_request_links(&self) -> RuntimeHostResult<EventLinksDraft> {
        let request_id = self.issuer.mint_request_id().map_err(|_| id_error())?;
        let correlation_id = self.issuer.mint_correlation_id().map_err(|_| id_error())?;
        Ok(EventLinksDraft::default()
            .with_request_id(request_id)
            .with_correlation_id(correlation_id))
    }

    pub(crate) fn system_links(&self) -> RuntimeHostResult<EventLinksDraft> {
        let request_id = self.issuer.mint_request_id().map_err(|_| id_error())?;
        let correlation_id = self.issuer.mint_correlation_id().map_err(|_| id_error())?;
        let action_id = self.issuer.mint_action_id().map_err(|_| id_error())?;
        Ok(EventLinksDraft::default()
            .with_request_id(request_id)
            .with_correlation_id(correlation_id)
            .with_action_id(action_id))
    }

    pub(crate) fn synthetic_links(
        &self,
        token: &LeaseToken,
        action_id: ActionId,
    ) -> RuntimeHostResult<EventLinksDraft> {
        let request_id = self.issuer.mint_request_id().map_err(|_| id_error())?;
        let correlation_id = self.issuer.mint_correlation_id().map_err(|_| id_error())?;
        let request = RuntimeRequest::new(
            request_id,
            correlation_id,
            None,
            EventActor::Agent,
            EventSource::Adapter,
            self.timestamp_unix_ms()?,
            RuntimeOperation::ReleaseLease {
                token: token.clone(),
            },
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::SyntheticRequestInvalid,
                HostLocation::BuildRuntimeEvent,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let validated = request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::SyntheticRequestInvalid,
                HostLocation::BuildRuntimeEvent,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        Ok(validated.event_links(
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        ))
    }

    pub(crate) fn draft(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        payload: impl Into<EventPayloadDraft>,
    ) -> RuntimeHostResult<EventDraft> {
        let event_id = self.issuer.mint_event_id().map_err(|_| id_error())?;
        let timestamp_unix_ms = self.timestamp_unix_ms()?;
        // REC-CONTENT (the coordinator's revision of 12-10, W7), tests only: the one draft a test
        // armed on this thread takes the time 0, as a clock that gave 0 would give it.
        #[cfg(test)]
        let timestamp_unix_ms = if ZERO_NEXT_DRAFT_TIME_FOR_TEST.with(|zero| zero.replace(false)) {
            0
        } else {
            timestamp_unix_ms
        };
        Ok(EventDraft::new(
            event_id,
            timestamp_unix_ms,
            severity,
            EventOrigin::new(source, module, actor),
            links,
            payload.into(),
        ))
    }

    /// The console's live view, S5: an Info record of the Runtime's own for the ledger's capture
    /// interface (`actingcommand_contract::LedgerCapture`), its identifier minted here; the ledger
    /// gives it its time as it takes it, and drafts and checks it on its own threads.
    pub(crate) fn capture_item(
        &self,
        links: EventLinksDraft,
        payload: impl Into<EventPayloadDraft>,
    ) -> RuntimeHostResult<CaptureItem> {
        Ok(CaptureItem {
            event_id: self.issuer.mint_event_id().map_err(|_| id_error())?,
            severity: EventSeverity::Info,
            payload: payload.into(),
            links,
            origin: EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            source: None,
        })
    }

    /// A rejected draft fails with the contract's own sanitization code; the rejected
    /// field travels in the native detail. Since 0.12.200 the values the check gives beside its
    /// code, when it gives any, are the failure's (`SanitizationError::with_values`: the target a
    /// recognition record is refused for).
    pub(crate) fn sanitize(&self, draft: EventDraft) -> RuntimeHostResult<SanitizedEventDraft> {
        draft.sanitize(&self.fingerprinter).map_err(|error| {
            let failure = RuntimeHostError::fatal(
                error.code(),
                SANITIZE_RUNTIME_EVENT,
                RuntimeErrorCode::LedgerFailure,
            )
            .with_native_detail(error.to_string());
            if error.has_values() {
                failure.with_outcome_values(|outcome| error.with_values(outcome))
            } else {
                failure
            }
        })
    }

    fn timestamp_unix_ms(&self) -> RuntimeHostResult<u64> {
        self.clock.sample().map(|sample| sample.unix_ms)
    }
}

#[cfg(test)]
thread_local! {
    /// REC-CONTENT (the coordinator's revision of 12-10, W7), tests only: the next draft made on
    /// this thread takes the time 0. Only that one draft, and only on the thread that armed it, so
    /// no other thread's draft (the sweep's, a sampler's) meets the zero.
    static ZERO_NEXT_DRAFT_TIME_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// REC-CONTENT (revision W7), tests only: the next draft made on the calling thread takes the time
/// 0 ([`RuntimeEvents::draft`]).
#[cfg(test)]
pub(crate) fn zero_next_draft_time_on_this_thread_for_test() {
    ZERO_NEXT_DRAFT_TIME_FOR_TEST.with(|zero| zero.set(true));
}

/// The operation every `RuntimeEvents::sanitize` failure carries.
pub(crate) const SANITIZE_RUNTIME_EVENT: HostLocation = HostLocation::SanitizeRuntimeEvent;

/// True when `error` is a draft rejected by contract sanitization.
pub(crate) fn is_sanitization_failure(error: &RuntimeHostError) -> bool {
    error.operation() == SANITIZE_RUNTIME_EVENT.as_str()
}

/// REC-CONTENT (the coordinator's ruling of 12-10, C2; `contracts/runtime-outcomes.md`, "A breach
/// of one run's own account"): the codes of the ledger's content check (`SanitizationError`) that
/// say something other than what the refused record itself holds. A record a run appends whose
/// draft the check refuses with one of them stays the Runtime's failure; every other refusal of the
/// check is the record's own content ([`record_content_refusal`]). The judgement goes by this
/// table, not by a list of the codes a record was seen refused with: a code missing here ends a run
/// where a Runtime failure was meant, and a Runtime that can no longer write still stops on the
/// run's breach warning. Each, and why:
/// - `fingerprinter_failed`: the fingerprinter failed (the input path uses it for a lock it could
///   not take too), not a value of the record;
/// - `invalid_fingerprint`: the fingerprinter's product, or a fingerprint made before and kept,
///   not a value the record's writer gave;
/// - `artifact_id_issuance_failed`: the identifier issuer of the artifact store;
/// - `artifact_verification_failed`: stored bytes that do not match their reference (the store);
/// - `invalid_artifact_byte_count`: the artifact store's issue of an artifact's bytes, never a
///   record's draft;
/// - `invalid_event_query_instance_filter`, `invalid_event_query_event_type_filter`,
///   `invalid_event_query_fact_key_filter`, `invalid_event_query_policy_task_prefix_filter`: a
///   query of the ledger, not a record;
/// - `policy_runtime_budget_exceeded`: no refusal at all, the failure code a policy records for a
///   run over its runtime budget;
/// - `invalid_timestamp` (the shared family, which the check also answers with): the clock gave
///   the draft 0.
///
/// The check answers with codes of two families besides its own (revision W8): the shared one (the
/// capture summary's checks among them) and the runtime contract's (an event query's bounds among
/// them). Each of them but `invalid_timestamp` is taken for the record's content; the table's
/// tripwire (`rec_content_9`) pins `SanitizationCode` alone, as no list of those other answers is
/// at hand here.
pub(crate) const NOT_RECORD_CONTENT: [Code; 11] = [
    SanitizationCode::FingerprinterFailed.code(),
    SanitizationCode::InvalidFingerprint.code(),
    SanitizationCode::ArtifactIdIssuanceFailed.code(),
    SanitizationCode::ArtifactVerificationFailed.code(),
    SanitizationCode::InvalidArtifactByteCount.code(),
    SanitizationCode::InvalidEventQueryInstanceFilter.code(),
    SanitizationCode::InvalidEventQueryEventTypeFilter.code(),
    SanitizationCode::InvalidEventQueryFactKeyFilter.code(),
    SanitizationCode::InvalidEventQueryPolicyTaskPrefixFilter.code(),
    SanitizationCode::PolicyRuntimeBudgetExceeded.code(),
    SharedCode::InvalidTimestamp.code(),
];

/// REC-CONTENT (C1, C2): the check's own code when `error` is a draft the ledger's content check
/// refused for what the record itself holds ([`is_sanitization_failure`], its code not in
/// [`NOT_RECORD_CONTENT`]); `None` for every other failure: a draft not made (an identifier, the
/// clock), refused for what is not its content, or anything after the draft.
pub(crate) fn record_content_refusal(error: &RuntimeHostError) -> Option<Code> {
    if !is_sanitization_failure(error) || spelled(error.code(), &NOT_RECORD_CONTENT) {
        return None;
    }
    Code::relayed(error.code())
}

fn id_error() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::EventIdIssueFailed,
        HostLocation::BuildRuntimeEvent,
        RuntimeErrorCode::RuntimeHalted,
    )
}
