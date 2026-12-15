// SPDX-License-Identifier: AGPL-3.0-only

//! FACT-PREFIX (`runtime-client` 27; `contracts/runtime-fact-store.md`, "Read operation"): the
//! Lab's reads of the Runtime's own facts by key prefix. The whole image of a store that grew past
//! one IPC frame is refused (`runtime_fact_snapshot_too_large_for_frame`), so each reader names the
//! keys it reads and asks the Runtime to keep only those. A Runtime of 26 or lower does not know
//! the request member, so it is sent only to a Runtime whose manifest says it can keep them: as
//! FGBG-1 reads a Runtime's revisions before it asks `pending_move` (the Runtime itself carries no
//! revision a client could read), the program root's `runtime\BUILD-MANIFEST.json` declaring
//! `runtime-client` [`FACT_PREFIX_REVISION`] or later under `interfaces`. Without a program root or
//! that manifest, or with one that cannot be read or declares less, the read is the whole one every
//! revision answers, its refusal answered as it is, and the prefixes are kept here.

use crate::locate;
use crate::overview::read_bounded;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Outcome, RawSource};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, RuntimeFactRead};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The `runtime-client` revision from which a Runtime keeps a `RuntimeFactSnapshot` read's
/// `key_prefixes`.
pub const FACT_PREFIX_REVISION: u64 = 27;
/// The schema of a component interface declaration (`contracts/component-interfaces.md`).
const INTERFACES_SCHEMA: &str = "actingcommand.component-interfaces.v1";
/// A build manifest is read whole up to this size, as the overview reads it.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// The highest `runtime-client` revision the Runtime of the program root `root` declares: the
/// second number of `interfaces.speaks.runtime-client` in its `runtime\BUILD-MANIFEST.json`,
/// whose `interfaces.schema_version` is the component interfaces' schema. `None` when there is no
/// such file or it declares none; the failure when the file cannot be read or is no JSON.
pub fn runtime_client_max(root: &Path) -> Result<Option<u64>, Outcome> {
    let manifest = root.join("runtime").join("BUILD-MANIFEST.json");
    if !manifest.is_file() {
        return Ok(None);
    }
    let bytes = read_bounded(&manifest, MAX_MANIFEST_BYTES)?;
    let document = serde_json::from_slice::<Value>(&bytes).map_err(|error| {
        Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Json)
            .raw_text(error.to_string())
            .path(&manifest)
    })?;
    let interfaces = document.get("interfaces");
    if interfaces
        .and_then(|interfaces| interfaces.get("schema_version"))
        .and_then(Value::as_str)
        != Some(INTERFACES_SCHEMA)
    {
        return Ok(None);
    }
    Ok(interfaces
        .and_then(|interfaces| interfaces.pointer("/speaks/runtime-client/1"))
        .and_then(Value::as_u64))
}

/// Whether the Runtime of the program root `root` keeps a read's prefixes: its manifest declares
/// `runtime-client` [`FACT_PREFIX_REVISION`] or later. No root, no manifest, a manifest that cannot
/// be read and one that declares less all answer no: the whole read follows, which every revision
/// answers, and whose own failure is the one answered.
pub fn by_prefixes(root: Option<&Path>) -> bool {
    root.is_some_and(|root| {
        runtime_client_max(root)
            .ok()
            .flatten()
            .is_some_and(|max| max >= FACT_PREFIX_REVISION)
    })
}

/// The install root of this process's program ([`locate::locate`]), whose Runtime the readers
/// without a place of their own reach; `None` when the program finds none (it runs from no
/// installation).
pub fn program_root() -> Option<PathBuf> {
    locate::locate().ok().map(|location| location.root)
}

/// The Runtime's own facts whose key starts with one of `key_prefixes`, read through `client` the
/// one way the Runtime of the program root `root` allows ([`by_prefixes`]): kept by the Runtime,
/// or read whole and kept here. `records_total` counts the store's records either way.
pub fn read<S: AsRef<str>>(
    client: &RuntimeClient,
    key_prefixes: &[S],
    root: Option<&Path>,
) -> Result<RuntimeFactRead, RuntimeClientError> {
    client.runtime_fact_snapshot_kept(key_prefixes, by_prefixes(root))
}
