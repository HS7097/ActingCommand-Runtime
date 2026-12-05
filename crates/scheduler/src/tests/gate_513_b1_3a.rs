// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-3a (the coordinator's ruling 77): the door an instance's removal closes in the
// scheduler (`SeedScheduler::retire_quiet_device`), on an instance alone on its device. Fake ids, a
// fake clock in milliseconds, no sleeps.

use super::{
    claim, claim_config, connection, epoch, held_instance, holder, ids, instance, request,
};
use crate::{ClaimGate, ClaimKind, SchedulerError, SeedScheduler};
use actingcommand_contract::{IdentifierIssuer, InstanceId, LeasePriority, RuntimeErrorCode};

/// Every request a client's or the Runtime's own request makes of `instance_id`'s device at
/// `now`: an immediate try of a claim, a claim queued, a client's queued lease, an acquire, a
/// dedicated close lease and a session close ahead; each refusal, `None` for one taken.
fn requests_of(
    issuer: &IdentifierIssuer,
    scheduler: &mut SeedScheduler,
    instance_id: InstanceId,
    now: u64,
) -> Vec<Option<SchedulerError>> {
    let ladder = |connection_value| {
        claim(
            issuer,
            instance_id,
            holder(issuer).1,
            connection(connection_value),
            ClaimKind::Ladder,
            LeasePriority::Normal,
        )
    };
    vec![
        scheduler
            .prepare_claim_acquire(ladder(11), ClaimGate::Open, now)
            .err(),
        scheduler.enqueue_claim(ladder(12), now).err(),
        scheduler
            .request_queued(
                super::queued_request(
                    request(issuer),
                    instance_id,
                    holder(issuer).1,
                    connection(13),
                    LeasePriority::Normal,
                    200,
                ),
                now,
            )
            .err(),
        scheduler
            .acquire(
                request(issuer),
                instance_id,
                holder(issuer).1,
                connection(14),
                now,
            )
            .err(),
        scheduler
            .prepare_dedicated_lease(
                request(issuer),
                instance_id,
                holder(issuer).1,
                connection(15),
                ClaimKind::ResourceClose,
                ClaimGate::Open,
                now,
            )
            .err(),
        scheduler
            .prepare_session_close_ahead(
                request(issuer),
                instance_id,
                holder(issuer).1,
                connection(16),
                now,
            )
            .err(),
    ]
}

/// Each of the six requests of [`requests_of`] refused `DeviceRetired`.
fn assert_all_retired(refused: &[Option<SchedulerError>]) {
    assert_eq!(refused.len(), 6, "{refused:?}");
    assert!(
        refused
            .iter()
            .all(|refusal| *refusal == Some(SchedulerError::DeviceRetired)),
        "{refused:?}"
    );
}

// A device that holds a lease is not retired and stays as it was; one in its takeover cool-down is
// not retired while the removal has a session to close there, and is without one. A quiet device is
// retired: a preparation made before the door is not granted after it, and every request of it is
// refused `DeviceRetired`, projected `instance_unknown` and not fatal. The removal's own close lease
// (refused on a device that is not retired) is granted, holds the device alone and is released; the
// state it left is forgotten, and the requests then refused build no state of the device again.
// Opened again (an instance of that id added), the device takes a lease as before.
#[test]
fn b1_3a_a_retired_device_refuses_every_request_and_builds_no_state() {
    let issuer = ids();
    let cooled = instance(&issuer);
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [cooled], 0).expect("scheduler");

    let (held, token) = held_instance(&issuer, &mut scheduler);
    assert!(!scheduler.retire_quiet_device(held, false, 2), "a lease");
    assert!(scheduler.active_lease(held).is_some());
    assert_eq!(
        scheduler
            .prepare_retiring_close(request(&issuer), held, holder(&issuer).1, connection(2), 2)
            .err(),
        Some(SchedulerError::InstanceMismatch),
        "not retired"
    );
    scheduler
        .release(request(&issuer), &token, connection(1), 3)
        .expect("the lease ends");

    assert!(
        !scheduler.retire_quiet_device(cooled, true, 10),
        "a session to close in the cool-down"
    );
    assert!(scheduler.retire_quiet_device(cooled, false, 10));

    let quiet = instance(&issuer);
    let before = scheduler
        .prepare_claim_acquire(
            claim(
                &issuer,
                quiet,
                holder(&issuer).1,
                connection(3),
                ClaimKind::Ladder,
                LeasePriority::Normal,
            ),
            ClaimGate::Open,
            4,
        )
        .expect("a preparation before the door");
    assert!(scheduler.retire_quiet_device(quiet, true, 4));
    assert_eq!(
        scheduler.commit_acquire(before, 5).err(),
        Some(SchedulerError::DeviceRetired),
        "prepared before the door"
    );
    assert_all_retired(&requests_of(&issuer, &mut scheduler, quiet, 5));
    let projection = SchedulerError::DeviceRetired.projection();
    assert_eq!(projection.code, RuntimeErrorCode::InstanceUnknown);
    assert!(!projection.fatal);
    assert!(!SchedulerError::DeviceRetired.is_fatal());

    let close = scheduler
        .prepare_retiring_close(request(&issuer), quiet, holder(&issuer).1, connection(4), 6)
        .expect("the removal's close lease");
    let closing = scheduler
        .commit_acquire(close, 6)
        .expect("granted on the retired device");
    assert!(scheduler.active_lease(quiet).is_some());
    assert!(matches!(
        scheduler
            .prepare_retiring_close(request(&issuer), quiet, holder(&issuer).1, connection(5), 7)
            .err(),
        Some(SchedulerError::Busy { .. })
    ));
    scheduler
        .release(request(&issuer), &closing, connection(4), 8)
        .expect("the close lease ends");
    assert!(scheduler.forget_idle_device(quiet));
    assert!(!scheduler.holds_device(quiet));
    assert_all_retired(&requests_of(&issuer, &mut scheduler, quiet, 9));
    assert!(!scheduler.holds_device(quiet), "no state built again");

    scheduler.reopen_device(quiet);
    scheduler
        .acquire(
            request(&issuer),
            quiet,
            holder(&issuer).1,
            connection(6),
            10,
        )
        .expect("an id added again takes a lease");
}
