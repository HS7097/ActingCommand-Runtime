// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S5 (since 0.12.193; `ledger` revision 20; the coordinator's
//! rulings of 12-20, question 4; `contracts/live-view.md`, "The two records of a view"):
//! `live_view_ended`, the record of a view's end. Its open is a `command.received` of the same
//! action, `runtime.live_view`, that names the view ([`CommandPayloadDraft::live_view_opened`]).
//! The action, this payload and the open's member `view_id` are closed shapes, so a reader of
//! [3, 19] refuses both records: a new revision, not an additive change.

use super::*;
use crate::codes::SanitizationCode;
use crate::{ChannelBinding, ChannelVia, LiveViewEnd, RuntimeChannel};

/// How one view ended: the view, its end's word, the channel its open came on and its counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveViewEnded {
    pub view_id: u64,
    pub end: LiveViewEnd,
    pub channel: Option<ChannelBinding>,
    /// The frames the view wrote and those it left out, as `CloseLiveView` answers them.
    pub frames_delivered: u64,
    pub frames_dropped: u64,
    /// The tries, while no work held the device, to take a frame of it for its views alone, made
    /// while this view was open: every try, whether it gave a frame or failed. One try counts once
    /// on each view of the device open at the time, so the counts of several views name the same
    /// tries and are never added up. No Runtime takes such frames yet, so none writes this member
    /// or the next; the slice that does raises no revision for them, so both mean this from the
    /// start.
    pub idle_captures: Option<u64>,
    /// Those of the `idle_captures` tries that failed: never more than `idle_captures`.
    pub captures_failed: Option<u64>,
}

/// `live_view_ended` (`runtime.lifecycle_observed`, action `runtime.live_view`): one for each view
/// that opened, whatever ended it, under the links of the request that opened it. A count no
/// Runtime keeps is absent, never 0. Its sensitivity is `internal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewEndedPayload {
    view_id: u64,
    end: LiveViewEnd,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<RuntimeChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<ChannelVia>,
    frames_delivered: u64,
    frames_dropped: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle_captures: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    captures_failed: Option<u64>,
    audit: SanitizedAudit,
}

impl LiveViewEndedPayload {
    pub const fn view_id(&self) -> u64 {
        self.view_id
    }

    pub const fn end(&self) -> LiveViewEnd {
        self.end
    }

    /// The channel the view's open came on.
    pub const fn channel(&self) -> Option<RuntimeChannel> {
        self.channel
    }

    /// The counter that handed the open over, on `lab` only.
    pub const fn via(&self) -> Option<ChannelVia> {
        self.via
    }

    pub const fn frames_delivered(&self) -> u64 {
        self.frames_delivered
    }

    pub const fn frames_dropped(&self) -> u64 {
        self.frames_dropped
    }

    pub const fn idle_captures(&self) -> Option<u64> {
        self.idle_captures
    }

    pub const fn captures_failed(&self) -> Option<u64> {
        self.captures_failed
    }

    /// A view numbered from 1, and `via` only on the Lab channel, as a command record's.
    pub(super) fn validate(&self) -> Result<(), SanitizationError> {
        if self.view_id == 0 || (self.via.is_some() && self.channel != Some(RuntimeChannel::Lab)) {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidSanitizedPayload,
                "live_view_ended",
            ));
        }
        Ok(())
    }
}

impl PayloadDetail for LiveViewEndedPayload {
    fn action(&self) -> EventAction {
        EventAction::RuntimeLiveView
    }
    fn diagnostic_code(&self) -> Option<DiagnosticCode> {
        None
    }
    fn effect_disposition(&self) -> Option<EffectDisposition> {
        None
    }
    fn audit(&self) -> &SanitizedAudit {
        &self.audit
    }
}

pub(super) struct LiveViewEndedDraft {
    ended: LiveViewEnded,
    audit: AuditInput,
}

impl RuntimePayloadDraft {
    /// One `live_view_ended` record (the console's live view, S5).
    pub fn live_view_ended(ended: LiveViewEnded) -> Self {
        Self(RuntimeDraftKind::LiveViewEnded(LiveViewEndedDraft {
            ended,
            audit: AuditInput::new(),
        }))
    }
}

impl LiveViewEndedDraft {
    pub(super) fn sanitize(
        self,
        fingerprinter: &dyn SecretFingerprinter,
    ) -> Result<LiveViewEndedPayload, SanitizationError> {
        let LiveViewEnded {
            view_id,
            end,
            channel,
            frames_delivered,
            frames_dropped,
            idle_captures,
            captures_failed,
        } = self.ended;
        let payload = LiveViewEndedPayload {
            view_id,
            end,
            channel: channel.map(|binding| binding.channel),
            via: channel.and_then(|binding| binding.via),
            frames_delivered,
            frames_dropped,
            idle_captures,
            captures_failed,
            audit: self.audit.sanitize(fingerprinter)?,
        };
        payload.validate()?;
        Ok(payload)
    }
}
