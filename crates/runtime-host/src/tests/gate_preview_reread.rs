// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's ruling of 12-08 on the Lab's gaps, second slice, fix round 1: `actingd
//! check-config`'s catalog preview reads the ledger, then the State's active pointer, with no lock
//! of the daemon's. An activation the running daemon commits between the two reads (the ledger's
//! record and the pointer in one transaction) is read again whole, and only a pointer that
//! disagrees with the ledger at every read is `catalog_active_source_mismatch`.
//! - `preview_reads_again_an_activation_committed_between_its_two_reads`: a running host has the
//!   first catalog active; between the preview's projection of the ledger and its read of the
//!   pointer the host activates the second; the preview answers the second generation, no error.
//! - `preview_a_pointer_the_ledger_never_projects_answers_catalog_active_source_mismatch`: a
//!   stopped root whose pointer holds the first generation while its ledger projects the second
//!   (the older pointer `releases.rs` puts back for the start) is answered
//!   `catalog_active_source_mismatch`, as before, and fatal since 0.12.200, as the start's is.
//!
//! Made-up catalogs of the fixture; no device, no sleep.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The preview of `root` with the configured catalog `catalog`.
fn previewed(root: &Path, catalog: &CatalogSources) -> RuntimeHostResult<CatalogPreview> {
    preview_policy_catalog_transition(&CatalogPreviewRequest {
        state_root: root,
        catalog: Some(catalog),
        transition: None,
        approval_ids: &[],
    })
}

#[test]
fn preview_reads_again_an_activation_committed_between_its_two_reads() {
    let root = TempDir::new().expect("tempdir");
    let host = Rc::new(host_with_state(
        &root,
        POLICY_INSTANCE_ALIAS,
        Arc::new(FakeState::default()),
    ));
    let first = host
        .activate_policy_catalog(&policy_sources(1))
        .expect("activate the first catalog");
    let activated: Rc<RefCell<Option<CatalogGeneration>>> = Rc::new(RefCell::new(None));
    {
        let host = Rc::clone(&host);
        let activated = Rc::clone(&activated);
        crate::policy_host::PREVIEW_BETWEEN_READS_FOR_TEST.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let second = host
                    .activate_policy_catalog(&policy_sources(2))
                    .expect("activate the second catalog between the preview's reads");
                *activated.borrow_mut() = Some(second);
            }));
        });
    }

    let answered = previewed(root.path(), &policy_sources(2));

    let left = crate::policy_host::PREVIEW_BETWEEN_READS_FOR_TEST
        .with(|hook| hook.borrow_mut().take())
        .is_some();
    assert!(!left, "the preview ran the activation between its reads");
    let preview = answered.unwrap_or_else(|error| {
        panic!(
            "read again, the preview answers the new generation: {} / {}",
            error.code(),
            error.operation()
        )
    });
    let second = activated
        .borrow()
        .clone()
        .expect("the second catalog was activated");
    assert_ne!(second, first);
    assert_eq!(preview.active(), Some(&second));
    let host = Rc::try_unwrap(host).unwrap_or_else(|_| panic!("the hook let go of the host"));
    host.close().expect("close host");
}

#[test]
fn preview_a_pointer_the_ledger_never_projects_answers_catalog_active_source_mismatch() {
    let root = TempDir::new().expect("tempdir");
    let host = host_with_state(&root, POLICY_INSTANCE_ALIAS, Arc::new(FakeState::default()));
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate the first catalog");
    host.activate_policy_catalog(&policy_sources(2))
        .expect("activate the second catalog");
    host.close().expect("close host");
    // As `releases.rs` does for the start: the pointer's first revision put back, the ledger's
    // records of the second activation kept.
    let database =
        actingcommand_runtime_database::RuntimeDatabase::open_existing(root.path(), false)
            .expect("existing fixture database");
    database
        .connection(
            actingcommand_runtime_database::DatabaseLocation::OpenExistingDatabase.location(),
        )
        .expect("connection")
        .execute_batch(
            "BEGIN IMMEDIATE;
            DELETE FROM state_documents WHERE state_key='policy.catalog.active';
            DELETE FROM state_document_history WHERE state_key='policy.catalog.active' AND revision>1;
            INSERT INTO state_documents SELECT * FROM state_document_history WHERE state_key='policy.catalog.active' AND revision=1;
            COMMIT;",
        )
        .expect("retain the older pointer with the later ledger records");
    drop(database);

    let error = match previewed(root.path(), &policy_sources(2)) {
        Ok(preview) => panic!("a pointer the ledger never projects is refused: {preview:?}"),
        Err(error) => error,
    };
    assert_eq!(
        error.code(),
        crate::codes::HostCode::CatalogActiveSourceMismatch.as_str(),
        "{error:?}"
    );
    // The preview refuses with the category of the start's refusal: check-config exits 2 by it.
    let outcome = error.daemon_outcome();
    assert_eq!(outcome.category().exit_code(), 2, "{outcome}");
}
