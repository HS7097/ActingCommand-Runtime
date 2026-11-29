// SPDX-License-Identifier: AGPL-3.0-only

//! `RuntimeOperation::InstanceFactSnapshot` (Workflow #389 MCP-4, register W2): one instance's
//! facts, read from the instance fact store and answered with the read's state source (register
//! W1). Like a status read (Workflow #383 AO-4q) it appends no ledger record.
//!
//! The host's own fact projection (`InstanceFactSnapshot`, which policy admission and contained
//! runs read) is pinned to a ledger position and carries a snapshot id derived from it. Neither
//! goes on the wire (`contracts/ledger-observer.md` §13): this read builds an `InstanceFactView`
//! from the store's records directly, and the source names the ledger's committed head instead.
//!
//! Workflow #428 S168-LB1a (since 0.12.55, `runtime-client` 7; `contracts/instance-fact-store.md`,
//! "The frame bound with long lists"): a request's `key_prefix` keeps only the records whose key
//! starts with it before the view is built and measured against the frame, and the answer then
//! carries `records_total`, the instance's records before the filter. A request without it is
//! answered as before.
//!
//! Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16; same section): a request's `page`
//! keeps, of the view after the prefix, the records after the page's cursor, cut by their bytes
//! (`page_of`), and the answer then carries `page`, the view's count and the next page's cursor.
//! Each page reads the store as it is then. A request without it is answered as before, its
//! refusal past the frame included.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::{
    InstanceFactCursor, InstanceFactPage, InstanceFactPageAnswer, InstanceFactView,
    MAX_INSTANCE_FACT_PAGE_BYTES,
};

/// What `instance_fact_view` read: the view, the instance's records before the key prefix, and,
/// for a request that asked for a page, what the page answers beside its records.
type ViewRead = (InstanceFactView, usize, Option<InstanceFactPageAnswer>);

impl HostShared {
    /// The facts of the registered instance `instance_alias`: its own records, and those of the
    /// server and game the configuration binds it to (none when it binds none), only those whose
    /// key starts with `key_prefix` when it is given, and of those one page when `page` is given.
    /// An alias the registry does not hold is refused `instance_unknown`; an answer larger than one
    /// IPC frame is refused `instance_fact_snapshot_too_large_for_frame` instead of failing the
    /// frame write.
    pub(super) fn instance_fact_snapshot_read(
        &self,
        request: &RuntimeRequest,
        instance_alias: &str,
        key_prefix: Option<&str>,
        page: Option<&InstanceFactPage>,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.resolve_instance(instance_alias)?;
        // The configured server and game, read and released before the fact gate.
        let shared = lock(&self.policy_inputs, HostLocation::ReadInstanceFactSnapshot)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == instance_alias)
                    .map(|identity| (identity.server_id.to_owned(), identity.game_id.to_owned()))
            });
        let ((snapshot, total, page_answer), source) = self.observe_runtime_state(|| {
            self.instance_fact_view(instance_alias, shared, key_prefix, page)
                .map_err(|error| {
                    if error.is_fatal() {
                        RequestFailure::poison_without_terminal(error)
                    } else {
                        RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                    }
                })
        })?;
        let result = RuntimeResult::InstanceFactSnapshot {
            snapshot: Box::new(snapshot),
            source,
            records_total: key_prefix.map(|_| u32::try_from(total).unwrap_or(u32::MAX)),
            page: page_answer.map(Box::new),
        };
        let reply_bytes = RuntimeReceipt::success(
            request,
            RuntimeReceiptState::Completed,
            None,
            result.clone(),
        )
        .ok()
        .and_then(|receipt| serde_json::to_vec(&receipt).ok())
        .ok_or_else(|| RequestFailure::poison_without_terminal(receipt_error()))?
        .len();
        if reply_bytes > self.maximum_frame_bytes {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::InstanceFactSnapshotTooLargeForFrame,
                    HostLocation::ReadInstanceFactSnapshot,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_native_detail(format!(
                    "reply is {reply_bytes} bytes; one frame carries at most {} bytes",
                    self.maximum_frame_bytes
                )),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result,
            failure_outcome: None,
        })
    }

    /// The instance's records under the fact write gate, after the store caught up with the
    /// ledger, as every fact read does, and how many there were before `key_prefix` kept those
    /// whose key starts with it; with `page`, only that page of them (`page_of`, its bound three
    /// quarters of this host's frame when that is less than `MAX_INSTANCE_FACT_PAGE_BYTES`).
    /// Workflow #503 FACT-P fix round 1 (ruling 4): the prefix and the page keep their records
    /// among the store's own, and only the records answered are cloned. Nothing is appended.
    fn instance_fact_view(
        &self,
        instance_alias: &str,
        shared: Option<(String, String)>,
        key_prefix: Option<&str>,
        page: Option<&InstanceFactPage>,
    ) -> RuntimeHostResult<ViewRead> {
        let _gate = lock(
            &self.fact_write_gate,
            HostLocation::ReadInstanceFactSnapshot,
        )?;
        self.synchronize_fact_store_under_gate()?;
        let store = lock(&self.facts, HostLocation::ReadInstanceFactSnapshot)?;
        let mut kept = store.instance_records(
            instance_alias,
            shared
                .as_ref()
                .map(|(server_id, game_id)| (server_id.as_str(), game_id.as_str())),
        );
        let total = kept.len();
        if let Some(prefix) = key_prefix {
            kept.retain(|record| record.key.starts_with(prefix));
        }
        let page_bytes = MAX_INSTANCE_FACT_PAGE_BYTES.min(self.maximum_frame_bytes / 4 * 3);
        let page_answer = page.map(|page| page_of(&mut kept, page.after.as_ref(), page_bytes));
        let records = kept.into_iter().cloned().collect::<Vec<_>>();
        drop(store);
        let (server_id, game_id) = shared.unzip();
        let view = InstanceFactView {
            instance_alias: instance_alias.to_owned(),
            server_id,
            game_id,
            records,
        };
        view.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::FactSnapshotInvalid,
                HostLocation::ReadInstanceFactSnapshot,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        Ok((view, total, page_answer))
    }
}

/// Workflow #503 FACT-P (ruling 1): keeps of `records`, a view's records in its order (the store's
/// own, borrowed: fix round 1, ruling 4), one page: those `after` precedes (all of them without a
/// cursor), up to the record that would make their serialized bytes, each with its separator,
/// pass `page_bytes`, and at least one while any remain. Answers how many records the view held
/// before the page was taken and, when records are left after the page, the page's last record as
/// the next page's cursor.
fn page_of(
    records: &mut Vec<&FactRecord>,
    after: Option<&InstanceFactCursor>,
    page_bytes: usize,
) -> InstanceFactPageAnswer {
    let view_records = u32::try_from(records.len()).unwrap_or(u32::MAX);
    if let Some(after) = after {
        records.retain(|record| after.precedes(record));
    }
    let mut kept = 0;
    let mut bytes = 0_usize;
    for record in records.iter() {
        // A record that does not serialize takes the whole page; the answer's own encoding then
        // fails loudly.
        let encoded = serde_json::to_vec(record)
            .map_or(usize::MAX, |encoded| encoded.len())
            .saturating_add(1);
        if kept > 0 && bytes.saturating_add(encoded) > page_bytes {
            break;
        }
        bytes = bytes.saturating_add(encoded);
        kept += 1;
    }
    // Records are left after the page exactly when one is at `kept`; the page then holds one.
    let next = records
        .get(kept)
        .and(kept.checked_sub(1))
        .map(|last| InstanceFactCursor::of(records[last]));
    records.truncate(kept);
    InstanceFactPageAnswer { view_records, next }
}
