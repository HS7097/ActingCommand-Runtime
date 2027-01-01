// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance verify --structure` (`contracts/ledger-maintenance.md`, "The structure of the
//! whole file"), through `RuntimeHost::verify_ledger_structure` on a real closed root: a sound file
//! is said to be sound, a damaged index is named, a running Runtime refuses the check, and a check
//! that is stopped never answers that the file is sound.

use super::gate_375_r3::{UNREAD_INDEX, damage_index_root_page};
use super::gate_ln_verify::{OWNER_JOURNAL, closed_root, damage, files, shape};
use super::*;
use crate::{
    LedgerMaintenanceFailure, LedgerMaintenanceOperation, LedgerMaintenanceRequest,
    LedgerStructureProgress, LedgerStructureReceipt,
};
use actingcommand_runtime_database::MaintenanceLimits;
use std::sync::Mutex;

type Answer = Result<LedgerStructureReceipt, LedgerMaintenanceFailure>;

/// What the check said of itself, in order.
#[derive(Clone, Default)]
struct Looks(Arc<Mutex<Vec<LedgerStructureProgress>>>);

impl Looks {
    fn seen(&self) -> Vec<LedgerStructureProgress> {
        self.0.lock().expect("the looks").clone()
    }
}

/// `verify --structure` of `root`; `stop` is asked at every look.
fn check(
    root: &TempDir,
    looks: &Looks,
    stop: impl Fn(LedgerStructureProgress) -> bool + Send + 'static,
) -> Answer {
    let looks = looks.clone();
    RuntimeHost::verify_ledger_structure(
        config(root),
        &LedgerMaintenanceRequest {
            operation: LedgerMaintenanceOperation::Verify,
            backup: None,
            target: None,
            artifact_root: None,
            limits: MaintenanceLimits::default(),
            frame_query: false,
            full: false,
        },
        move |progress| {
            looks.0.lock().expect("the looks").push(progress);
            stop(progress)
        },
    )
}

/// A table whose rows take the check far more than the thousand steps between two looks.
fn add_many_rows(root: &TempDir) {
    damage(
        root,
        "CREATE TABLE structure_fixture(value INTEGER NOT NULL);
         WITH RECURSIVE counted(value) AS
             (SELECT 1 UNION ALL SELECT value + 1 FROM counted WHERE value < 5000)
         INSERT INTO structure_fixture SELECT value FROM counted;",
    );
}

#[test]
fn structure_s1_a_sound_file_is_sound_and_only_the_owner_journal_changes() {
    let root = closed_root();
    add_many_rows(&root);
    let mut before = files(root.path());
    let looks = Looks::default();
    let receipt = check(&root, &looks, |_| false).expect("the file is sound");
    assert_eq!(receipt.status, "verified-structure");
    assert!(!receipt.activated);

    let seen = looks.seen();
    assert_eq!(seen[0].steps, 0, "the first look comes before the check");
    assert!(seen[0].file_pages > 0);
    assert!(seen.len() > 1, "and it is looked at while it runs");
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].steps < pair[1].steps && pair[0].file_pages == pair[1].file_pages),
        "{seen:?}"
    );

    let mut after = files(root.path());
    before.remove(Path::new(OWNER_JOURNAL));
    after.remove(Path::new(OWNER_JOURNAL));
    assert_eq!(after, before, "no other file changes or appears");
}

#[test]
fn structure_s2_a_damaged_index_is_named() {
    let root = closed_root();
    damage_index_root_page(root.path(), UNREAD_INDEX);
    let refused = check(&root, &Looks::default(), |_| false).expect_err("the index is damaged");
    let (code, operation, _) = shape(&refused);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("state_database_corrupt", Some("verify_existing_database"))
    );
    assert_eq!(refused.outcome().category().exit_code(), 1);
    let damage = refused.structure_damage().expect("what was found");
    assert!(damage.complete, "the check ran to its end: {damage:?}");
    assert!(
        damage
            .findings
            .iter()
            .any(|finding| finding.contains(UNREAD_INDEX)),
        "{damage:?}"
    );
    assert_eq!(
        refused.outcome().value("count"),
        Some(&serde_json::json!(damage.findings.len()))
    );
    assert!(
        refused.to_string().contains(UNREAD_INDEX),
        "the developer line names it too: {refused}"
    );
}

#[test]
fn structure_s3_a_running_runtime_refuses_the_check() {
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    let looks = Looks::default();
    let refused = check(&root, &looks, |_| false).expect_err("the Runtime holds the root");
    let (code, operation, _) = shape(&refused);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("owner_conflict", Some("acquire_owner_file"))
    );
    assert!(looks.seen().is_empty(), "nothing was checked");
    let usage =
        RuntimeHost::ledger_usage(config(&root)).expect_err("usage requires a stopped root");
    assert_eq!(shape(&usage), shape(&refused));
    let plan = RuntimeHost::ledger_archive_plan(config(&root), 0, 1)
        .expect_err("archive-plan requires a stopped root");
    assert_eq!(shape(&plan), shape(&refused));
    host.close().expect("the Runtime closes as usual");

    let receipt = check(&root, &looks, |_| false).expect("the stopped root is checked");
    assert_eq!(receipt.status, "verified-structure");
}

#[test]
fn structure_s4_an_interrupted_check_says_so_and_gives_the_root_back() {
    let root = closed_root();
    add_many_rows(&root);
    // Before the check begins, and in the middle of it.
    for after_steps in [0, 1] {
        let looks = Looks::default();
        let refused = check(&root, &looks, move |progress| progress.steps >= after_steps)
            .expect_err("the check was stopped");
        let (code, operation, _) = shape(&refused);
        assert_eq!(
            (code.as_str(), operation.as_deref()),
            (
                "maintenance_check_interrupted",
                Some("verify_existing_database")
            ),
            "{refused}"
        );
        assert_eq!(refused.outcome().category().exit_code(), 1);
        assert!(refused.structure_damage().is_none());
        let seen = looks.seen();
        assert_eq!(
            seen.last().expect("a look").steps >= 1,
            after_steps == 1,
            "it stopped at the look that asked for it: {seen:?}"
        );
    }

    // What was found before the interrupt is said, with that the check did not reach its end.
    damage_index_root_page(root.path(), UNREAD_INDEX);
    let refused = check(&root, &Looks::default(), |progress| progress.steps > 0)
        .expect_err("the index is damaged");
    let (code, _, _) = shape(&refused);
    assert_eq!(code, "state_database_corrupt");
    let damage = refused.structure_damage().expect("what was found");
    assert!(!damage.complete, "{damage:?}");
    assert!(
        damage
            .findings
            .iter()
            .any(|finding| finding.contains(UNREAD_INDEX)),
        "{damage:?}"
    );
}
