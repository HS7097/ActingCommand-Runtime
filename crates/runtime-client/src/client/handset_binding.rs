// SPDX-License-Identifier: AGPL-3.0-only

//! One conditional change of a handset or group binding (runtime-client 51/52). Prepare fixes the exact
//! frame before its ids are journalled. An unanswered write must not be replayed or classified
//! as a dropped read of an unsupported extension.

use super::*;
use actingcommand_contract::{
    CommandPayload, DiagnosticCode, EventAction, HandsetBindingExpectation,
    HandsetGroupBindingExpectation, InstanceId,
};

const APPLY: Location = ClientLocation::RuntimeApplyInstanceChange.location();

/// One frame on the original connection. Only the two ids, not the frame, belong in a journal.
#[must_use = "submit the prepared binding once after recording its identity"]
pub struct PreparedHandsetBinding {
    shared: Arc<RuntimeClientShared>,
    transport: Arc<()>,
    selected_correlation: Option<CorrelationId>,
    request: RuntimeRequest,
}

impl PreparedHandsetBinding {
    pub const fn request_id(&self) -> RequestId {
        self.request.request_id()
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.request.correlation_id()
    }
}

impl fmt::Debug for PreparedHandsetBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreparedHandsetBinding(<redacted>)")
    }
}

/// The unique terminal of a journalled write. Reconciliation must still compare the effective
/// registration and both file versions before deciding whether the operation is complete.
#[derive(Debug, Clone, PartialEq)]
pub enum HandsetBindingTerminal {
    Applied {
        sequence: u64,
        event_id: EventId,
    },
    Rejected {
        sequence: u64,
        event_id: EventId,
        cause: Outcome,
    },
}

impl RuntimeClient {
    /// Called after proving that this installation's running program supports revision 51.
    /// With a stage number this prepares only a dry run; without one, the one live apply.
    pub fn prepare_handset_binding(
        &self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> RuntimeClientResult<PreparedHandsetBinding> {
        self.prepare_binding_request(
            expected.owner_epoch,
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: config_sha256.to_owned(),
                part: None,
                dry_run: expected.stage_ms.is_some(),
                with_paused_tasks: false,
                with_device: false,
                expected_binding: Some(Box::new(expected)),
                expected_group_binding: None,
            },
        )
    }

    /// Revision 52 only, on the verified installation. One request covers every member;
    /// the caller records the two returned ids before submitting the live change.
    pub fn prepare_handset_group_binding(
        &self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> RuntimeClientResult<PreparedHandsetBinding> {
        self.prepare_binding_request(
            expected.owner_epoch,
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: config_sha256.to_owned(),
                part: None,
                dry_run: expected.stage_ms.is_some(),
                with_paused_tasks: false,
                with_device: false,
                expected_binding: None,
                expected_group_binding: Some(Box::new(expected)),
            },
        )
    }

    fn prepare_binding_request(
        &self,
        owner_epoch: OwnerEpoch,
        operation: RuntimeOperation,
    ) -> RuntimeClientResult<PreparedHandsetBinding> {
        self.check_binding_owner(owner_epoch)?;
        let mut connection = self.connection(APPLY)?;
        if !binding_channel(&connection) {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeRequestInvalid,
                APPLY,
            ));
        }
        let request = connection.request(APPLY, operation, self.correlation)?;
        let transport = connection
            .binding_transport
            .get_or_insert_with(|| Arc::new(()));
        Ok(PreparedHandsetBinding {
            shared: Arc::clone(&self.shared),
            transport: Arc::clone(transport),
            selected_correlation: self.correlation_id(),
            request,
        })
    }

    /// Send the original frame exactly once. On rejection the received receipt is available
    /// through [`RuntimeClientError::received_receipt`]. A lost receipt remains the original error.
    pub fn submit_handset_binding(
        &self,
        prepared: PreparedHandsetBinding,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        if !Arc::ptr_eq(&self.shared, &prepared.shared)
            || self.correlation_id() != prepared.selected_correlation
        {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeRequestInvalid,
                APPLY,
            ));
        }
        self.check_binding_owner(prepared.shared.info.owner_epoch())?;
        let mut connection = self.connection(APPLY)?;
        if !binding_channel(&connection)
            || !connection
                .binding_transport
                .as_ref()
                .is_some_and(|id| Arc::ptr_eq(id, &prepared.transport))
        {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeRequestInvalid,
                APPLY,
            ));
        }
        let request = prepared.request;
        self.exchange_receipt(
            &mut connection,
            APPLY,
            request.operation().clone(),
            request,
            None,
        )
    }

    fn check_binding_owner(&self, owner_epoch: OwnerEpoch) -> RuntimeClientResult<()> {
        if let Some(error) = &self.connection(APPLY)?.terminal_error {
            return Err(error.clone());
        }
        if self.shared.info.owner_epoch() != owner_epoch {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeOwnerEpochChanged,
                APPLY,
            ));
        }
        self.verify_current_owner(&self.shared.state_root)
    }

    /// Look up the original request, never submit another. `owner_epoch` is the owner this
    /// connection reads from, which has to answer before and after the read; it need not be the
    /// one the request went to, whose records the ledger keeps. For a group, instance_id is the
    /// smallest confirmed instance id. This link never substitutes for checking the complete
    /// membership and registry at settlement.
    pub fn handset_binding_terminal(
        &self,
        owner_epoch: OwnerEpoch,
        request_id: RequestId,
        correlation_id: CorrelationId,
        instance_id: InstanceId,
    ) -> RuntimeClientResult<Option<HandsetBindingTerminal>> {
        self.command_terminal(owner_epoch, request_id, correlation_id, Some(instance_id))
    }

    /// [`Self::handset_binding_terminal`] of the apply of an instance added or removed
    /// ([`RuntimeClient::install_instance_once`]), whose command names no instance: a record that
    /// links one is not of it.
    pub fn instance_change_terminal(
        &self,
        owner_epoch: OwnerEpoch,
        request_id: RequestId,
        correlation_id: CorrelationId,
    ) -> RuntimeClientResult<Option<HandsetBindingTerminal>> {
        self.command_terminal(owner_epoch, request_id, correlation_id, None)
    }

    fn command_terminal(
        &self,
        owner_epoch: OwnerEpoch,
        request_id: RequestId,
        correlation_id: CorrelationId,
        instance_id: Option<InstanceId>,
    ) -> RuntimeClientResult<Option<HandsetBindingTerminal>> {
        self.check_binding_owner(owner_epoch)?;
        let events = self.query_events(
            EventQuery {
                // Do not filter out a conflict on the same request with a different correlation
                // or instance. Both links must hold for every returned command record.
                request_id: Some(request_id),
                event_types: vec![
                    EventType::CommandReceived,
                    EventType::CommandValidated,
                    EventType::CommandRejected,
                ],
                ..EventQuery::default()
            },
            ProjectionProfile::Forensic,
        )?;
        self.check_binding_owner(owner_epoch)?;
        Ok(binding_terminal(
            &events,
            request_id,
            correlation_id,
            instance_id,
        ))
    }
}

// The installer uses the Lab binding with the CLI envelope, never a UI connection, an
// unbound fallback, a dedicated device window or the watchdog's probe.
fn binding_channel(connection: &RuntimeConnection) -> bool {
    !connection.channel_unsupported
        && !connection.device_window
        && connection.actor == EventActor::Cli
        && connection.source == EventSource::Cli
        && matches!(
            connection.channel,
            ChannelBinding {
                channel: RuntimeChannel::Lab,
                via: None,
                initiator: Some(
                    Initiator::LabCli
                        | Initiator::LabMcp
                        | Initiator::LabRescue
                        | Initiator::LabAuthoring
                ),
            }
        )
}

fn binding_terminal(
    events: &[ProjectedEvent],
    request_id: RequestId,
    correlation_id: CorrelationId,
    instance_id: Option<InstanceId>,
) -> Option<HandsetBindingTerminal> {
    let [received, terminal] = events else {
        return None;
    };
    if received.sequence == 0
        || received.sequence >= terminal.sequence
        || received.event_id == terminal.event_id
        || events.iter().any(|event| {
            event.links.request_id() != Some(&request_id)
                || event.links.correlation_id() != Some(&correlation_id)
                || event.links.instance_id() != instance_id.as_ref()
                || event.links.causation_id().is_some()
                || event.links.task_id().is_some()
                || event.links.run_id().is_some()
                || event.links.lease_id().is_some()
                || event.links.frame_id().is_some()
                || event.links.action_id().is_some()
                || event.links.recognition_id().is_some()
                || event.origin.source() != EventSource::Runtime
                || event.origin.module() != OriginModule::Runtime
                || event.origin.actor() != EventActor::Runtime
        })
    {
        return None;
    }
    let (ProjectionPayload::Full(first), ProjectionPayload::Full(last)) =
        (&received.payload, &terminal.payload)
    else {
        return None;
    };
    let EventPayload::Command(CommandPayload::Received(command)) = first.as_ref() else {
        return None;
    };
    // The Lab initiator is recorded as its historical CLI or MCP channel for this envelope.
    if received.event_type != EventType::CommandReceived
        || command.action() != EventAction::RuntimeAction
        || !matches!(
            command.channel(),
            Some(RuntimeChannel::Cli | RuntimeChannel::Mcp)
        )
        || command.via().is_some()
    {
        return None;
    }
    let (sequence, event_id) = (terminal.sequence, terminal.event_id);
    match (terminal.event_type, last.as_ref()) {
        (EventType::CommandValidated, EventPayload::Command(CommandPayload::Validated(done)))
            if done.action() == EventAction::RuntimeAction
                && done.channel().is_none()
                && done.via().is_none()
                && done.effect_disposition() == EffectDisposition::Performed =>
        {
            Some(HandsetBindingTerminal::Applied { sequence, event_id })
        }
        (EventType::CommandRejected, EventPayload::Command(CommandPayload::Rejected(refusal)))
            if refusal.action() == EventAction::RuntimeAction
                && refusal.channel().is_none()
                && refusal.via().is_none()
                && refusal.diagnostic_code() == DiagnosticCode::CommandRejected
                && refusal.effect_disposition() == EffectDisposition::NotPerformed =>
        {
            Some(HandsetBindingTerminal::Rejected {
                sequence,
                event_id,
                cause: refusal.outcome().codes_only(),
            })
        }
        _ => None,
    }
}
