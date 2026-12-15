// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S4 fix round 1 (the review's first finding; `contracts/linear-steps.md`, "External
// steps", "The host"): while the holder lends the device to an external step's program, which
// drives it with no destructive step of the holder's, a client's claim of higher priority waits in
// the queue asking a pre-emption, and the pre-emption is deferred as during a destructive step:
// the key stays the holder's. Once the lend ends, the pre-emption is prepared. The lend holds back
// no other end of the lease (an explicit release hands the device on), and a token that is not the
// lease's is refused and changes nothing. Fake ids and a fake clock in milliseconds, no sleeps.

use super::{config, connection, epoch, holder, ids, instance, queued_request, request};
use crate::{
    LeaseTransferReason, QueueAdmissionDecision, SchedulerError, SeedScheduler, TransferPreparation,
};
use actingcommand_contract::LeasePriority;

#[test]
fn s4_a_lent_lease_defers_its_preemption_until_the_lend_ends() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let current = scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("current lease");
    scheduler
        .set_lease_lent(&current, true)
        .expect("the lease lent");
    let queued = scheduler
        .request_queued(
            queued_request(
                request(&issuer),
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::High,
                400,
            ),
            2,
        )
        .expect("the claim queued")
        .into_decision();
    let QueueAdmissionDecision::Queued(queued) = queued else {
        panic!("the claim waits behind the lent lease");
    };
    assert!(queued.preempt_requested());

    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                3,
            )
            .expect("the pre-emption answered"),
        TransferPreparation::Deferred
    ));
    scheduler
        .validate_write(&current, connection(1), 3)
        .expect("the key stays the holder's while it is lent");

    scheduler
        .set_lease_lent(&current, false)
        .expect("the lend ended");
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                4,
            )
            .expect("the pre-emption answered"),
        TransferPreparation::Ready(_)
    ));
}

#[test]
fn s4_a_lend_holds_back_no_other_end_and_names_only_its_own_lease() {
    let issuer = ids();
    let owner = epoch(&issuer);
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(owner, config(), [], 0).expect("scheduler");
    let current = scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("current lease");
    scheduler
        .request_queued(
            queued_request(
                request(&issuer),
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::Normal,
                400,
            ),
            2,
        )
        .expect("the claim queued");
    scheduler
        .set_lease_lent(&current, true)
        .expect("the lease lent");
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::ExplicitRelease,
                Some(request(&issuer)),
                3,
            )
            .expect("the release answered"),
        TransferPreparation::Ready(_)
    ));

    // A lease another scheduler of the same owner granted is no lease of this one.
    let mut other = SeedScheduler::new(owner, config(), [], 0).expect("other scheduler");
    let foreign = other
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection(3),
            1,
        )
        .expect("a lease of the other scheduler");
    assert_eq!(
        scheduler
            .set_lease_lent(&foreign, true)
            .expect_err("not this scheduler's lease"),
        SchedulerError::LeaseMismatch
    );
    scheduler
        .validate_write(&current, connection(1), 3)
        .expect("the holder's key is as it was");
}
