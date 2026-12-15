// SPDX-License-Identifier: AGPL-3.0-only

//! The forensic export's read of a store diagnostic for its effective configuration
//! (`read_stored_diagnostic`) when the frame cleaner removed the diagnostic JSON object after the
//! open verified it (`contracts/ledger-store.md`, "Frame cleaner"): the diagnostic is missing, so
//! the export lists it under `material_missing` and completes; an object still in the store that
//! does not verify, or cannot be read, still fails the export.

use super::*;
use actingcommand_contract::{IdentifierIssuer, RetentionClass};

/// A store diagnostic below `root`, `bytes` at its object key (not the bytes its digest names).
fn stored(root: &Path, bytes: &[u8]) -> ProjectedArtifactReference {
    let ids = IdentifierIssuer::new().expect("issuer");
    let artifact_id = *ids.mint_artifact_id().expect("artifact").transport();
    let name = match serde_json::to_value(artifact_id) {
        Ok(serde_json::Value::String(name)) => name,
        other => panic!("artifact id text: {other:?}"),
    };
    let object_key = format!("artifacts/ab/{name}.json");
    let reference = ProjectedArtifactReference {
        artifact_id,
        kind: ArtifactKind::DiagnosticJson,
        run_id: None,
        frame_id: None,
        correlation_id: None,
        object_key: Some(object_key.clone()),
        media_type: ArtifactKind::DiagnosticJson.media_type(),
        byte_count: bytes.len() as u64,
        sha256: format!("sha256:{}", "ab".repeat(32)),
        created_at_unix_ms: 1_792_000_000_000,
        producer: ArtifactProducer::ArtifactStore,
        retention_class: RetentionClass::DebugFull,
        redaction_state: ArtifactRedactionState::NotRequired,
    };
    reference.validate().expect("a valid reference");
    let path = root.join(object_key);
    std::fs::create_dir_all(path.parent().expect("shard")).expect("shard folder");
    std::fs::write(path, bytes).expect("the object");
    reference
}

#[test]
fn diag_evict_a_store_diagnostic_removed_after_the_open_is_missing_not_an_export_failure() {
    let temp = tempfile::tempdir().expect("state root");
    let root = temp.path();
    let diagnostic = stored(root, b"{\"schema_version\":\"another\"}");
    let path = root.join(diagnostic.object_key().expect("object key"));
    // In the store, its bytes are not those its digest names: the export fails, as before.
    assert!(
        read_stored_diagnostic(root, &diagnostic).is_err(),
        "an object that does not verify fails the export"
    );
    // The frame cleaner removes it after the open verified it: missing, not a failure.
    std::fs::remove_file(&path).expect("the object is removed");
    assert_eq!(
        read_stored_diagnostic(root, &diagnostic).expect("no failure"),
        StoredDiagnostic::Missing
    );
    // A folder where the object was is no missing object: it fails the export.
    std::fs::create_dir_all(&path).expect("a folder at the object key");
    assert!(
        read_stored_diagnostic(root, &diagnostic).is_err(),
        "an object that cannot be read fails the export"
    );
}
