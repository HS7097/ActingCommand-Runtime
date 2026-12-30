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
//! revision answers, its refusal answered as it is, and the prefixes are kept here ([`Reading`]).
//!
//! Fix round 1 (the independent review's B2 and B6): a reader that has its install root at hand
//! (the overview's place, the installer's root) reads that root's manifest ([`read`]); the others
//! read the manifest of the root this program runs from, found by its place alone
//! ([`program_reading`], `locate::program_root`), so that a configuration that cannot be read hides
//! no root. When the Runtime's revisions cannot be learnt (no program root, or a manifest that
//! cannot be read), a refusal of the whole read past the frame says why ([`Reading::Unlearnt`]),
//! never only that the store is too large.

use crate::codes::ActingctlCode;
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

/// How a read of the Runtime's own facts goes to the Runtime of a program root ([`reading`]).
#[derive(Debug, Clone)]
pub enum Reading {
    /// The root's manifest declares `runtime-client` [`FACT_PREFIX_REVISION`] or later: the
    /// Runtime keeps the read's prefixes.
    ByPrefixes,
    /// The root's manifest declares less, or no `runtime-client` revision at all (no manifest
    /// there, another schema): a Runtime that does not know the member. The whole read every
    /// revision answers, the prefixes kept here.
    Whole,
    /// The whole read too, because the Runtime's revisions could not be learnt, and why: no
    /// program root (`install_root_unresolved`, or the failure that located none) or a manifest
    /// that cannot be read (`install_build_manifest_unreadable`, caused by the read's failure).
    /// [`read_as`] links it `related` to the whole read's refusal past one frame.
    Unlearnt(Outcome),
}

impl Reading {
    /// Whether the Runtime keeps the read's prefixes.
    pub fn by_prefixes(&self) -> bool {
        matches!(self, Self::ByPrefixes)
    }
}

/// The `runtime\BUILD-MANIFEST.json` of the program root `root` (Realtime S4: also the manifest a
/// realtime takeover's refusal names, `takeover::realtime_served`).
pub(crate) fn manifest_of(root: &Path) -> PathBuf {
    root.join("runtime").join("BUILD-MANIFEST.json")
}

/// The highest `runtime-client` revision the Runtime of the program root `root` declares: the
/// second number of `interfaces.speaks.runtime-client` in its `runtime\BUILD-MANIFEST.json`,
/// whose `interfaces.schema_version` is the component interfaces' schema. `None` when there is no
/// such file or it declares none; the failure when the file cannot be read or is no JSON.
pub fn runtime_client_max(root: &Path) -> Result<Option<u64>, Outcome> {
    Ok(runtime_manifest(root)?
        .as_ref()
        .and_then(|manifest| manifest.pointer("/interfaces/speaks/runtime-client/1"))
        .and_then(Value::as_u64))
}

/// Return the very manifest that declares the requested revision, so a caller can also check
/// its executable. A high maximum alone is not a declaration of that revision.
pub(crate) fn runtime_manifest_for(root: &Path, revision: u64) -> Result<Option<Value>, Outcome> {
    Ok(runtime_manifest(root)?.filter(|manifest| {
        matches!(
            manifest.pointer("/interfaces/speaks/runtime-client")
                .and_then(Value::as_array)
                .map(Vec::as_slice),
            Some([min, max]) if min.as_u64().is_some_and(|n| n <= revision)
                && max.as_u64().is_some_and(|n| revision <= n)
        )
    }))
}

fn runtime_manifest(root: &Path) -> Result<Option<Value>, Outcome> {
    let manifest = manifest_of(root);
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
    Ok(Some(document))
}

/// How the Runtime of the program root `root` is read ([`Reading`]): by prefixes when its manifest
/// declares `runtime-client` [`FACT_PREFIX_REVISION`] or later; whole when it declares less or
/// none; whole and [`Reading::Unlearnt`] without a root (`install_root_unresolved`) or with a
/// manifest that cannot be read (`install_build_manifest_unreadable` with the manifest as `path`,
/// caused by the failure, as FGBG-1 says it).
pub fn reading(root: Option<&Path>) -> Reading {
    let Some(root) = root else {
        return Reading::Unlearnt(Outcome::new(ActingctlCode::InstallRootUnresolved));
    };
    match runtime_client_max(root) {
        Ok(Some(max)) if max >= FACT_PREFIX_REVISION => Reading::ByPrefixes,
        Ok(_) => Reading::Whole,
        Err(cause) => {
            let manifest = manifest_of(root);
            Reading::Unlearnt(
                Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                    .path(&manifest)
                    .caused_by(cause),
            )
        }
    }
}

/// [`reading`] of the program root `root` as it was located: of the root, or
/// [`Reading::Unlearnt`] with the outcome that located none.
pub fn located_reading(root: Result<PathBuf, Outcome>) -> Reading {
    match root {
        Ok(root) => reading(Some(&root)),
        Err(why) => Reading::Unlearnt(why),
    }
}

/// B6: [`reading`] of the install root this process's program runs from, found by its place
/// alone (`locate::program_root`, which reads no configuration), for a reader with no root at hand.
pub fn program_reading() -> Reading {
    located_reading(locate::program_root())
}

/// Whether the Runtime of the program root `root` keeps a read's prefixes: its manifest declares
/// `runtime-client` [`FACT_PREFIX_REVISION`] or later ([`reading`]). No root, no manifest, a
/// manifest that cannot be read and one that declares less all answer no: the whole read follows,
/// which every revision answers, and whose own failure is the one answered.
pub fn by_prefixes(root: Option<&Path>) -> bool {
    reading(root).by_prefixes()
}

/// The Runtime's own facts whose key starts with one of `key_prefixes`, read through `client` the
/// one way the Runtime of the program root `root` allows ([`read_as`] of [`reading`]).
pub fn read<S: AsRef<str>>(
    client: &RuntimeClient,
    key_prefixes: &[S],
    root: Option<&Path>,
) -> Result<RuntimeFactRead, RuntimeClientError> {
    read_as(client, key_prefixes, &reading(root))
}

/// The Runtime's own facts whose key starts with one of `key_prefixes`, read through `client` as
/// `reading` says: kept by the Runtime, or read whole and kept here. `records_total` counts the
/// store's records either way. B2: a whole read the Runtime refuses past one frame because the
/// Runtime's revisions could not be learnt ([`Reading::Unlearnt`]) carries why as a `related`
/// link (`RuntimeClientError::with_related_outcome`); every other failure is answered as it is.
pub fn read_as<S: AsRef<str>>(
    client: &RuntimeClient,
    key_prefixes: &[S],
    reading: &Reading,
) -> Result<RuntimeFactRead, RuntimeClientError> {
    client
        .runtime_fact_snapshot_kept(key_prefixes, reading.by_prefixes())
        .map_err(|error| match reading {
            Reading::Unlearnt(why) if too_large_for_frame(&error) => {
                error.with_related_outcome(why.clone())
            }
            _ => error,
        })
}

/// Whether `error` is the Runtime's refusal of a fact read whose answer passes one frame
/// (`runtime_fact_snapshot_too_large_for_frame`, a code of the runtime host, which lab-ops does
/// not depend on), the one failure a read by prefixes is spared.
fn too_large_for_frame(error: &RuntimeClientError) -> bool {
    error.receipt_outcome().is_some_and(|outcome| {
        outcome.code().as_str() == "runtime_fact_snapshot_too_large_for_frame"
    })
}
