// SPDX-License-Identifier: AGPL-3.0-only

// #285 R2 (since 0.12.206; `contracts/ledger-observer.md` §11.12): the OCR of a saved frame, whose
// closed source ledger is without records that come before the frame's and without the one its
// declared prefix ends with. A record's sequence is then not its position among the records read.
// - Reclaimed: the source is read, the frame's three records are found by their sequences, and the
//   OCR completes.
// - Lost: the source is refused as it always was, in the format every ledger has today and in the one
//   with the tables of the reclaimed records, and the host goes on.

use super::gate_411_a36c::{recognize, reporting_vision, saved_frame, send};
use super::instance_workers::closed_ledger_events;
use super::*;
use actingcommand_ledger::{ReclaimForTest, reclaim_for_test};
use actingcommand_runtime_database::RuntimeDatabase;

#[test]
fn r2_a_saved_frame_is_found_in_a_source_without_its_reclaimed_records() {
    for (outcome, with_the_tables) in [
        (ReclaimForTest::Reclaimed, true),
        (ReclaimForTest::Lost, true),
        (ReclaimForTest::Lost, false),
    ] {
        let source_root = TempDir::new().expect("source tempdir");
        let mut source = saved_frame(&source_root);
        source.through_sequence = source.captured.sequence + 1;
        let head = closed_ledger_events(source_root.path())
            .last()
            .expect("the source's records")
            .sequence();
        assert!(source.created.sequence > 2, "records before the frame's");
        assert!(
            source.through_sequence < head,
            "records after the frame's, up to its host's stop"
        );
        let database =
            RuntimeDatabase::open_existing(source_root.path(), false).expect("the source database");
        if with_the_tables {
            reclaim_for_test(&database, &[], ReclaimForTest::Reclaimed).expect("the tables");
        }
        reclaim_for_test(&database, &[1, 2, source.through_sequence], outcome)
            .expect("change the source");
        drop(database);

        let root = TempDir::new().expect("tempdir");
        let package = root.path().join("saved-ocr.zip");
        fs::write(
            &package,
            neutral_post_admission_ocr_contained_task_package(false),
        )
        .expect("write package");
        let host = RuntimeHost::start(
            config(&root),
            Arc::new(
                FakeProvider::one("r2.instance", instance_id(), Arc::new(FakeState::default()))
                    .with_vision_provider(reporting_vision()),
            ),
        )
        .expect("runtime host");

        let receipt = send(&host, &recognize(&source, &package), 2851);

        if outcome == ReclaimForTest::Reclaimed {
            assert_eq!(
                receipt.state(),
                RuntimeReceiptState::Completed,
                "{receipt:?}"
            );
        } else {
            assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
            assert_eq!(
                receipt.outcome().code().as_str(),
                "sequence_discontinuity",
                "{receipt:?}"
            );
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}
