// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S5 (since 0.12.193; `ledger` revision 20; the coordinator's
//! rulings of 12-20, questions 4 and 5; `contracts/live-view.md`, "The two records of a view"): the
//! two records of a view, its open and its end. Nothing else of a view is recorded: no renewal, no
//! status, no frame and nothing of a stream managed for it.
//!
//! - **The open** is one `command.received` of the action `runtime.live_view` with the view's id
//!   and the channel of its request, made while the hub adds the view to its table. A refused open
//!   records nothing.
//! - **The end** is one `live_view_ended` with the end's word and the view's two counts, made by
//!   the hub's one way to end a view (`HostShared::end_live_view`), whichever way it ended, under
//!   the links of the request that opened it. A view is taken off the table once, so it has one
//!   end; the table's lock orders its open before it.
//! - **Neither waits for the ledger** (the work order's item 6). Both go through the ledger's
//!   capture interface (`contracts/ledger-observer.md` section 2, call 1; section 7), which numbers
//!   the record, queues it and returns: no commit, no reply and no `fact_write_gate` is waited for,
//!   so a ledger that is slow, or whose writer is busy past its reply limit, holds up no request,
//!   no writer of a view, no end of a connection and no shutdown, and gives this path no error that
//!   could stop the Runtime. A record the ledger's check refuses is replaced by the ledger's own
//!   gap record (`ledger.gap_recorded`, `record_rejected`). What the host does besides with a record
//!   it appends and waits for is nothing for these two: records of their families wake no policy
//!   cycle, and with no outcome they count for no recovery ladder and trigger no agent.
//! - **A record that could not be made** (no identifier could be minted) is a line in the daemon's
//!   log with the failure's own code; the view, its request and the Runtime go on.

use super::*;
use actingcommand_contract::{
    ChannelBinding, EventPayloadDraft, LedgerCapture, LiveViewEnd, LiveViewEnded,
};

/// What a view's two records share: the links of the request that opened it (its request, its
/// correlation and the application it named) and the channel that request came on.
pub(super) struct ViewRecord {
    links: EventLinksDraft,
    channel: Option<ChannelBinding>,
}

impl HostShared {
    /// What the records of a view that `request` opens of the application `instance_id` share.
    pub(super) fn live_view_record(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
    ) -> ViewRecord {
        ViewRecord {
            links: self
                .events
                .request_links(request, Some(instance_id), None, None),
            channel: request.channel(),
        }
    }

    /// Records that the view `view_id` opened.
    pub(super) fn record_live_view_opened(&self, record: &ViewRecord, view_id: u64) {
        self.hand_view_record(
            record,
            CommandPayloadDraft::live_view_opened(view_id, record.channel),
        );
    }

    /// Records that the view `view_id` ended with `end`, having written `frames_delivered` frames
    /// and left `frames_dropped` out. No frame is taken for an idle view yet, so its two counts
    /// have no source and are absent.
    pub(super) fn record_live_view_ended(
        &self,
        record: &ViewRecord,
        view_id: u64,
        end: LiveViewEnd,
        (frames_delivered, frames_dropped): (u64, u64),
    ) {
        #[cfg(test)]
        if self.live_views.ends_lost() {
            return;
        }
        self.hand_view_record(
            record,
            RuntimePayloadDraft::live_view_ended(LiveViewEnded {
                view_id,
                end,
                channel: record.channel,
                frames_delivered,
                frames_dropped,
                idle_captures: None,
                captures_failed: None,
            }),
        );
    }

    /// Hands one record to the ledger's capture queue and returns.
    fn hand_view_record(&self, record: &ViewRecord, payload: impl Into<EventPayloadDraft>) {
        match self.events.capture_item(record.links.clone(), payload) {
            Ok(item) => {
                self.ledger
                    .capture_handle(Arc::new(self.events.fingerprinter().clone()))
                    .capture(item);
            }
            Err(error) => self.fatal.report_warning(&error.outcome()),
        }
    }
}
