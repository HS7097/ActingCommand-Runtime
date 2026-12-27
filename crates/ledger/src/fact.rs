// SPDX-License-Identifier: AGPL-3.0-only

//! Opaque facts whose sequence and durable identity are owned by the ledger.

use crate::codes::LedgerCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ArtifactId, ArtifactKind, ArtifactMediaType, ArtifactProducer, ArtifactRedactionState,
    ArtifactReference, CorrelationId, EventId, EventLinks, EventOrigin, EventPayload,
    EventSeverity, EventType, FrameId, ProjectedArtifactReference, RecordCapture, RetentionClass,
    RunId, SanitizedEventDraft, Sensitivity, SourceRevision, VerifiedArtifactReference,
};
use serde::{Deserialize, Serialize};
use std::fmt;

mod artifact;
pub use artifact::{ArtifactAvailability, LedgerArtifactReference};
mod metadata;
pub(crate) use metadata::{LedgerEventMetadata, LedgerEventRead};
#[cfg(test)]
mod capture_tests;

/// A ledger-assigned fact. Consumers can inspect and serialize it, but cannot construct or
/// deserialize one. Each refused example is paired with an accepted one that differs only in
/// its last line, so the refusal comes from that line.
///
/// Serializing compiles:
///
/// ```
/// use actingcommand_ledger::PersistedEvent;
///
/// let _ = serde_json::to_string::<PersistedEvent>;
/// ```
///
/// Deserializing does not:
///
/// ```compile_fail
/// use actingcommand_ledger::PersistedEvent;
///
/// let _: PersistedEvent = serde_json::from_str("{}").unwrap();
/// ```
///
/// Reading a field through its accessor compiles:
///
/// ```
/// use actingcommand_ledger::PersistedEvent;
///
/// let _ = PersistedEvent::sequence;
/// ```
///
/// Constructing one does not:
///
/// ```compile_fail
/// use actingcommand_ledger::PersistedEvent;
///
/// let _ = PersistedEvent { sequence: 1 };
/// ```
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct PersistedEvent {
    schema_version: String,
    event_id: EventId,
    sequence: u64,
    timestamp_unix_ms: u64,
    event_type: EventType,
    severity: EventSeverity,
    sensitivity: Sensitivity,
    origin: EventOrigin,
    links: EventLinks,
    payload_schema: String,
    payload: EventPayload,
    artifacts: Vec<LedgerArtifactReference>,
    #[serde(skip)]
    artifact_evictions: artifact::ArtifactRetentionReadState,
    /// Workflow #383 AO-2 (register L4): the record's capture when it passed the capture queue;
    /// stored with the record, not part of its public serialization.
    #[serde(skip)]
    capture: Option<RecordCapture>,
}

impl PersistedEvent {
    pub(crate) fn from_sanitized(
        sequence: u64,
        draft: SanitizedEventDraft,
    ) -> Result<Self, FactValidationError> {
        let event_id = *draft.event_id();
        Self::from_sanitized_with_event_id(sequence, draft, event_id)
    }

    pub(crate) fn from_sanitized_with_event_id(
        sequence: u64,
        draft: SanitizedEventDraft,
        event_id: EventId,
    ) -> Result<Self, FactValidationError> {
        Self::from_sanitized_ref(sequence, &draft, event_id)
    }

    /// Workflow #383 AO-2: the record of a sanitized draft the capture queue still shares.
    pub(crate) fn from_sanitized_ref(
        sequence: u64,
        draft: &SanitizedEventDraft,
        event_id: EventId,
    ) -> Result<Self, FactValidationError> {
        let event = Self {
            schema_version: draft.schema_version().to_string(),
            event_id,
            sequence,
            timestamp_unix_ms: draft.timestamp_unix_ms(),
            event_type: draft.event_type(),
            severity: draft.severity(),
            sensitivity: draft.sensitivity(),
            origin: draft.origin().clone(),
            links: draft.links().clone(),
            payload_schema: draft.payload_schema().to_string(),
            payload: draft.payload().clone(),
            artifacts: draft
                .artifacts()
                .iter()
                .map(LedgerArtifactReference::from_issued)
                .collect(),
            artifact_evictions: artifact::ArtifactRetentionReadState::default(),
            capture: None,
        };
        event.validate()?;
        Ok(event)
    }

    /// Workflow #383 AO-2 (register L4): the record with its capture, which names the record's
    /// own time (`RecordCapture::validate`).
    pub(crate) fn with_capture(
        mut self,
        capture: RecordCapture,
    ) -> Result<Self, FactValidationError> {
        capture
            .validate(self.timestamp_unix_ms)
            .map_err(|error| FactValidationError::new(error.code()))?;
        self.capture = Some(capture);
        Ok(self)
    }

    /// Workflow #383 AO-2 (register L4): the record's capture: its capture number, its capture
    /// time and the revisioned source that applied it; absent for a record the ledger wrote
    /// itself without passing the capture queue.
    pub const fn capture(&self) -> Option<&RecordCapture> {
        self.capture.as_ref()
    }

    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    pub const fn event_id(&self) -> &EventId {
        &self.event_id
    }

    pub const fn timestamp_unix_ms(&self) -> u64 {
        self.timestamp_unix_ms
    }

    pub const fn event_type(&self) -> EventType {
        self.event_type
    }

    pub const fn severity(&self) -> EventSeverity {
        self.severity
    }

    pub const fn sensitivity(&self) -> Sensitivity {
        self.sensitivity
    }

    pub const fn origin(&self) -> &EventOrigin {
        &self.origin
    }

    pub const fn links(&self) -> &EventLinks {
        &self.links
    }

    pub fn payload_schema(&self) -> &str {
        &self.payload_schema
    }

    pub const fn payload(&self) -> &EventPayload {
        &self.payload
    }

    pub fn artifacts(&self) -> &[LedgerArtifactReference] {
        &self.artifacts
    }

    pub fn artifact_evictions(&self) -> &[actingcommand_contract::ArtifactEvictionProof] {
        &self.artifact_evictions.0
    }

    pub(crate) fn apply_artifact_evictions(
        &mut self,
        proofs: Vec<actingcommand_contract::ArtifactEvictionProof>,
    ) {
        for artifact in &mut self.artifacts {
            if let Some(proof) = proofs
                .iter()
                .find(|proof| &proof.identity.artifact.artifact_id == artifact.artifact_id())
            {
                artifact.apply_retention_proof(proof);
            }
        }
        self.artifact_evictions.0 = proofs;
    }

    fn validate(&self) -> Result<(), FactValidationError> {
        metadata::validate(self)
    }
}

impl fmt::Debug for PersistedEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistedEvent")
            .field("sequence", &self.sequence)
            .field("event_id", &self.event_id)
            .field("event_type", &self.event_type)
            .field("severity", &self.severity)
            .field("sensitivity", &self.sensitivity)
            .field("payload", &"<sanitized-payload>")
            .field("artifact_count", &self.artifacts.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredEventRecord {
    schema_version: String,
    event_id: EventId,
    sequence: u64,
    timestamp_unix_ms: u64,
    event_type: EventType,
    severity: EventSeverity,
    sensitivity: Sensitivity,
    origin: EventOrigin,
    links: EventLinks,
    payload_schema: String,
    payload: EventPayload,
    artifacts: Vec<StoredArtifactRecord>,
    /// Workflow #383 (register L4): the record's capture, written from AO-2 on; the record's
    /// `timestamp_unix_ms` is its capture time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<RecordCapture>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredArtifactRecord {
    artifact_id: ArtifactId,
    kind: ArtifactKind,
    run_id: Option<RunId>,
    frame_id: Option<FrameId>,
    correlation_id: Option<CorrelationId>,
    object_key: String,
    media_type: ArtifactMediaType,
    byte_count: u64,
    sha256: String,
    created_at_unix_ms: u64,
    producer: ArtifactProducer,
    retention_class: RetentionClass,
    redaction_state: ArtifactRedactionState,
}

impl StoredArtifactRecord {
    fn from_reference(reference: &LedgerArtifactReference) -> Self {
        Self {
            artifact_id: *reference.artifact_id(),
            kind: reference.kind(),
            run_id: reference.run_id().copied(),
            frame_id: reference.frame_id().copied(),
            correlation_id: reference.correlation_id().copied(),
            object_key: reference.object_key().to_string(),
            media_type: reference.media_type(),
            byte_count: reference.byte_count(),
            sha256: reference.sha256().to_string(),
            created_at_unix_ms: reference.created_at_unix_ms(),
            producer: reference.producer(),
            retention_class: reference.retention_class(),
            redaction_state: reference.redaction_state(),
        }
    }

    fn projected(&self) -> ProjectedArtifactReference {
        ProjectedArtifactReference {
            artifact_id: self.artifact_id,
            kind: self.kind,
            run_id: self.run_id,
            frame_id: self.frame_id,
            correlation_id: self.correlation_id,
            object_key: Some(self.object_key.clone()),
            media_type: self.media_type,
            byte_count: self.byte_count,
            sha256: self.sha256.clone(),
            created_at_unix_ms: self.created_at_unix_ms,
            producer: self.producer,
            retention_class: self.retention_class,
            redaction_state: self.redaction_state,
        }
    }
}

impl StoredEventRecord {
    /// Workflow #375 H1: the artifact references exactly as restore projects them.
    pub(crate) fn projected_artifacts(
        &self,
    ) -> impl Iterator<Item = ProjectedArtifactReference> + '_ {
        self.artifacts.iter().map(StoredArtifactRecord::projected)
    }

    /// Borrow only the fields consumed by SQLite's index-column projection.
    /// Canonical serialization continues to use the complete stored record.
    pub(crate) fn index_fields(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        struct IndexFields<'a> {
            event_id: &'a EventId,
            event_type: EventType,
            severity: EventSeverity,
            sensitivity: Sensitivity,
            origin: &'a EventOrigin,
            links: &'a EventLinks,
            payload_schema: &'a str,
            artifacts: &'a [StoredArtifactRecord],
        }

        IndexFields {
            event_id: &self.event_id,
            event_type: self.event_type,
            severity: self.severity,
            sensitivity: self.sensitivity,
            origin: &self.origin,
            links: &self.links,
            payload_schema: &self.payload_schema,
            artifacts: &self.artifacts,
        }
    }

    pub(crate) fn from_event(event: &PersistedEvent) -> Self {
        Self {
            schema_version: event.schema_version.clone(),
            event_id: event.event_id,
            sequence: event.sequence,
            timestamp_unix_ms: event.timestamp_unix_ms,
            event_type: event.event_type,
            severity: event.severity,
            sensitivity: event.sensitivity,
            origin: event.origin.clone(),
            links: event.links.clone(),
            payload_schema: event.payload_schema.clone(),
            payload: event.payload.clone(),
            artifacts: event
                .artifacts
                .iter()
                .map(StoredArtifactRecord::from_reference)
                .collect(),
            capture: event.capture,
        }
    }

    /// Workflow #383 (register L4): a stored capture names its record's own time.
    fn validate_capture(&self) -> Result<(), FactValidationError> {
        match &self.capture {
            Some(capture) => capture
                .validate(self.timestamp_unix_ms)
                .map_err(|error| FactValidationError::new(error.code())),
            None => Ok(()),
        }
    }

    pub(crate) fn into_event(self) -> Result<PersistedEvent, FactValidationError> {
        // C1 cannot authenticate public artifact metadata without the C2 store owner. Recovery
        // therefore fails closed instead of promoting a syntactically coherent record.
        if !self.artifacts.is_empty() {
            return Err(FactValidationError {
                code: LedgerCode::ArtifactStoreVerificationUnavailable.code(),
            });
        }
        self.into_event_with_artifacts(Vec::new())
    }

    /// Restores a stored record with each artifact's availability. `Ok(None)` from
    /// `availability` leaves that artifact Unrecorded (Workflow #375 R5a: material that is
    /// not read), as `LedgerEventMetadata::into_event_with_artifact_availability` does.
    pub(crate) fn into_event_with_artifact_availability<F>(
        self,
        availability: &mut F,
    ) -> Result<PersistedEvent, FactValidationError>
    where
        F: FnMut(
                &ProjectedArtifactReference,
            ) -> Result<Option<ArtifactAvailability>, FactValidationError>
            + ?Sized,
    {
        if self.artifacts.is_empty() {
            return self.into_event();
        }
        let mut artifacts = Vec::with_capacity(self.artifacts.len());
        for stored in &self.artifacts {
            let reference = stored.projected();
            artifacts.push(match availability(&reference)? {
                Some(state) => LedgerArtifactReference::restored(reference, state)?,
                None => LedgerArtifactReference::recorded(reference)?,
            });
        }
        self.into_event_with_artifacts(artifacts)
    }

    fn into_event_with_artifacts(
        self,
        artifacts: Vec<LedgerArtifactReference>,
    ) -> Result<PersistedEvent, FactValidationError> {
        self.validate_capture()?;
        let event = PersistedEvent {
            schema_version: self.schema_version,
            event_id: self.event_id,
            sequence: self.sequence,
            timestamp_unix_ms: self.timestamp_unix_ms,
            event_type: self.event_type,
            severity: self.severity,
            sensitivity: self.sensitivity,
            origin: self.origin,
            links: self.links,
            payload_schema: self.payload_schema,
            payload: self.payload,
            artifacts,
            artifact_evictions: artifact::ArtifactRetentionReadState::default(),
            capture: self.capture,
        };
        event.validate()?;
        Ok(event)
    }
}

/// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.3): the `draft` of one dump record, a
/// sanitized record that has no ledger sequence yet. It serializes as the sanitized draft does;
/// a reader tolerates unknown members.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct DumpedDraft {
    schema_version: String,
    event_id: EventId,
    timestamp_unix_ms: u64,
    event_type: EventType,
    severity: EventSeverity,
    sensitivity: Sensitivity,
    origin: EventOrigin,
    links: EventLinks,
    payload_schema: String,
    payload: EventPayload,
    artifacts: Vec<ProjectedArtifactReference>,
    /// Workflow #383 AO-2 (§9.3): the revisioned source of a captured record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<SourceRevision>,
}

impl DumpedDraft {
    /// The record a write was attempting when it failed.
    pub(crate) fn from_event(event: &PersistedEvent) -> Self {
        Self {
            schema_version: event.schema_version.clone(),
            event_id: event.event_id,
            timestamp_unix_ms: event.timestamp_unix_ms,
            event_type: event.event_type,
            severity: event.severity,
            sensitivity: event.sensitivity,
            origin: event.origin.clone(),
            links: event.links.clone(),
            payload_schema: event.payload_schema.clone(),
            payload: event.payload.clone(),
            artifacts: event
                .artifacts
                .iter()
                .map(|artifact| artifact.project(true))
                .collect(),
            source: event.capture.and_then(|capture| capture.source),
        }
    }

    /// A draft still waiting for the writer.
    pub(crate) fn from_sanitized(draft: &SanitizedEventDraft) -> Self {
        Self {
            schema_version: draft.schema_version().to_owned(),
            event_id: *draft.event_id(),
            timestamp_unix_ms: draft.timestamp_unix_ms(),
            event_type: draft.event_type(),
            severity: draft.severity(),
            sensitivity: draft.sensitivity(),
            origin: draft.origin().clone(),
            links: draft.links().clone(),
            payload_schema: draft.payload_schema().to_owned(),
            payload: draft.payload().clone(),
            artifacts: draft
                .artifacts()
                .iter()
                .map(|artifact| artifact.project(true))
                .collect(),
            source: None,
        }
    }

    /// Workflow #383 AO-2: the draft of a captured record whose revisioned source is `source`.
    pub(crate) fn with_source(mut self, source: Option<SourceRevision>) -> Self {
        self.source = source;
        self
    }

    /// The draft with `payload`, of the same type as its own, in its place: a dump import moved a
    /// prior-owner import to its place in the ledger (`contracts/ledger-observer.md` §9.4).
    pub(crate) fn with_payload(mut self, payload: EventPayload) -> Self {
        self.payload = payload;
        self
    }

    pub(crate) const fn source(&self) -> Option<&SourceRevision> {
        self.source.as_ref()
    }

    pub(crate) const fn event_id(&self) -> &EventId {
        &self.event_id
    }

    pub(crate) const fn timestamp_unix_ms(&self) -> u64 {
        self.timestamp_unix_ms
    }

    pub(crate) const fn payload(&self) -> &EventPayload {
        &self.payload
    }

    /// The record at ledger sequence `sequence`, checked as every stored record is; its
    /// artifacts are recorded, their material not read.
    pub(crate) fn into_event(self, sequence: u64) -> Result<PersistedEvent, FactValidationError> {
        let artifacts = self
            .artifacts
            .into_iter()
            .map(LedgerArtifactReference::recorded)
            .collect::<Result<Vec<_>, _>>()?;
        let event = PersistedEvent {
            schema_version: self.schema_version,
            event_id: self.event_id,
            sequence,
            timestamp_unix_ms: self.timestamp_unix_ms,
            event_type: self.event_type,
            severity: self.severity,
            sensitivity: self.sensitivity,
            origin: self.origin,
            links: self.links,
            payload_schema: self.payload_schema,
            payload: self.payload,
            artifacts,
            artifact_evictions: artifact::ArtifactRetentionReadState::default(),
            capture: None,
        };
        event.validate()?;
        Ok(event)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FactValidationError {
    code: Code,
}

/// The derived form this error printed before its code was typed: the code prints as a quoted
/// spelling (Workflow #378 keeps developer text unchanged).
impl fmt::Debug for FactValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FactValidationError")
            .field("code", &self.code.as_str())
            .finish()
    }
}

impl FactValidationError {
    pub(crate) const fn new(code: Code) -> Self {
        Self { code }
    }
    pub(crate) const fn code(self) -> Code {
        self.code
    }
}
