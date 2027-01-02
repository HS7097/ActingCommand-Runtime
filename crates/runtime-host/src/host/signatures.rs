// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_artifact_store::verify_projected_read_only;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{
    DiagnosticSignatureDefinition, LedgerPayloadDraft, LedgerSignatureEvent,
    RuntimeSignatureMatchRequest, SignatureRegistrationRef,
};
use actingcommand_ledger::signatures::{
    SignatureCatalog, SignaturePrefix, registration_ref, replay_signatures,
};
use actingcommand_ledger::{GlobalLedgerError, GlobalLedgerEvidenceConfig};

/// #285 S2: the longest database files, in bytes together, of an input root a match reads: 512 MiB,
/// what one maintenance pass reads unless it is given more (`MaintenanceLimits`). The match opens
/// its input whole, inside the running Runtime and at no pace: SQLite's check of the whole file, then
/// every record kept in memory. A match itself takes at most the first 16,384 records and 32 MiB of
/// them (`contracts/diagnostic-signatures.md`), so a longer input costs the Runtime more than a match
/// can use. What is left then is an input of a shorter history: `actingledger signatures` reads whole
/// the ledger the signatures are registered in too, which is this Runtime's own.
const INPUT_LIMIT_BYTES: u64 = 512 * 1024 * 1024;

impl HostShared {
    fn current_signature_catalog(&self) -> Result<SignatureCatalog, RequestFailure> {
        let through = self
            .ledger
            .latest_sequence()
            .map_err(signature_ledger_error)?;
        let prefix = SignaturePrefix::catalog_from_live(&self.ledger, through)
            .map_err(signature_ledger_error)?;
        Ok(SignatureCatalog::from_prefix(&prefix))
    }

    pub(super) fn register_signature(
        &self,
        validated: &ValidatedRuntimeRequest<'_>,
        definition: &DiagnosticSignatureDefinition,
    ) -> Result<OperationSuccess, RequestFailure> {
        let _gate = lock(
            &self.signature_write_gate,
            ContractLocation::RegisterDiagnosticSignature,
        )?;
        let catalog = self.current_signature_catalog()?;
        catalog
            .validate_registration(definition)
            .map_err(signature_ledger_error)?;
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Lab,
            OriginModule::GlobalLedger,
            EventActor::Lab,
            validated.event_links(None, None, None),
            LedgerPayloadDraft::signature(
                LedgerSignatureEvent::Registered {
                    definition: definition.clone(),
                },
                AuditInput::new(),
            ),
        )?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::SignatureRegistered {
                registration: registration_ref(&event, definition),
            },
            failure_outcome: None,
        })
    }

    pub(super) fn retire_signature(
        &self,
        validated: &ValidatedRuntimeRequest<'_>,
        registration: &SignatureRegistrationRef,
    ) -> Result<OperationSuccess, RequestFailure> {
        let _gate = lock(
            &self.signature_write_gate,
            ContractLocation::RetireDiagnosticSignature,
        )?;
        let catalog = self.current_signature_catalog()?;
        catalog
            .validate_retirement(registration)
            .map_err(signature_ledger_error)?;
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Lab,
            OriginModule::GlobalLedger,
            EventActor::Lab,
            validated.event_links(None, None, None),
            LedgerPayloadDraft::signature(
                LedgerSignatureEvent::Retired {
                    registration: registration.clone(),
                },
                AuditInput::new(),
            ),
        )?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::SignatureRetired {
                registration: registration.clone(),
            },
            failure_outcome: None,
        })
    }

    pub(super) fn match_signatures(
        &self,
        validated: &ValidatedRuntimeRequest<'_>,
        request: &RuntimeSignatureMatchRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        let catalog_prefix =
            SignaturePrefix::catalog_from_live(&self.ledger, request.catalog_through)
                .map_err(signature_ledger_error)?;
        let catalog = SignatureCatalog::from_prefix(&catalog_prefix);
        let root = Path::new(&request.input_state_root);
        // #285 S2: a large input, the Runtime's own state root among them, is refused before
        // anything of it is read.
        GlobalLedger::admit_whole_read(root, INPUT_LIMIT_BYTES).map_err(signature_input_refused)?;
        // Workflow #375 R5b: each artifact is verified separately; one that does not verify
        // (a frame deleted by hand) makes the page incomplete evidence, recorded as a Warning,
        // instead of failing the whole opening.
        let snapshot = GlobalLedger::open_evidence(
            GlobalLedgerEvidenceConfig::new(root).sqlite_material_per_artifact(),
            |reference| verify_projected_read_only(root, reference).ok(),
        )
        .map_err(|error| relayed_signature_request_error(error.code()))?;
        let input = SignaturePrefix::from_evidence(&snapshot, request.input_through)
            .map_err(|error| relayed_signature_request_error(error.code()))?;
        let page =
            replay_signatures(&input, &catalog, &request.page).map_err(signature_ledger_error)?;
        let event = self.append_event(
            if page.evidence_complete() {
                EventSeverity::Info
            } else {
                EventSeverity::Warning
            },
            EventSource::Lab,
            OriginModule::GlobalLedger,
            EventActor::Lab,
            validated.event_links(None, None, None),
            LedgerPayloadDraft::signature(
                LedgerSignatureEvent::Matched {
                    page: Box::new(page.clone()),
                },
                AuditInput::new(),
            ),
        )?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::SignaturesMatched {
                page: Box::new(page),
            },
            failure_outcome: None,
        })
    }
}

fn signature_ledger_error(error: GlobalLedgerError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(ledger_error(
            ContractLocation::DiagnosticSignatures,
        ))
    } else {
        relayed_signature_request_error(error.code())
    }
}

/// A signature refusal that relays the ledger's code as a spelling (A2c types the ledger's
/// codes and removes this bridge).
fn relayed_signature_request_error(relayed_code: &'static str) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::relayed_request(
            relayed_code,
            ContractLocation::DiagnosticSignatures.as_str(),
            RuntimeErrorCode::InvalidRequest,
        ),
        RuntimeReceiptState::Denied,
        None,
    )
}

/// #285 S2: an input the match does not read: the request alone is refused, its outcome with the
/// values the ledger attached (the input's bytes and the limit).
fn signature_input_refused(error: GlobalLedgerError) -> RequestFailure {
    let mut refused = relayed_signature_request_error(error.code());
    if let Some(values) = error.outcome_values() {
        *refused.error = refused
            .error
            .as_ref()
            .clone()
            .with_outcome_values(|_| values.clone());
    }
    refused
}
