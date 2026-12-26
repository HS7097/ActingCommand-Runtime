// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-3a (the coordinator's ruling 77): the door an instance's removal closes in the
// scheduler (`SeedScheduler::retire_quiet_device`), on an instance alone on its device. Fake ids, a
// fake clock in milliseconds, no sleeps.

use super::{
    claim, claim_config, connection, epoch, held_instance, holder, ids, instance, request,
};
use crate::{ClaimGate, ClaimKind, SchedulerError, SeedScheduler};
use actingcommand_contract::{
    IdentifierIssuer, InstanceId, LeasePriority, RequestId, RuntimeErrorCode,
};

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

/// The door of `instance_id`'s device at `now`: the routine entries it took out, `None` when the
/// device was not quiet.
fn retire(
    scheduler: &mut SeedScheduler,
    instance_id: InstanceId,
    needs_close: bool,
    now: u64,
) -> Option<Vec<RequestId>> {
    scheduler
        .retire_quiet_device(instance_id, needs_close, now)
        .expect("the door")
        .map(|dropped| {
            dropped
                .iter()
                .map(|cancelled| cancelled.queued().request_id())
                .collect()
        })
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
    assert_eq!(retire(&mut scheduler, held, false, 2), None, "a lease");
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

    assert_eq!(
        retire(&mut scheduler, cooled, true, 10),
        None,
        "a session to close in the cool-down"
    );
    assert_eq!(retire(&mut scheduler, cooled, false, 10), Some(Vec::new()));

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
    assert_eq!(retire(&mut scheduler, quiet, true, 4), Some(Vec::new()));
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

/// A claim of `kind` on `instance_id`'s free device, queued (no lease is granted by a queue).
fn queue(
    issuer: &IdentifierIssuer,
    scheduler: &mut SeedScheduler,
    instance_id: InstanceId,
    kind: ClaimKind,
) -> RequestId {
    let request = claim(
        issuer,
        instance_id,
        holder(issuer).1,
        connection(20),
        kind,
        LeasePriority::Normal,
    );
    let request_id = request.request_id;
    scheduler.enqueue_claim(request, 1).expect("queued");
    request_id
}

// The coordinator's ruling 83: a request of anyone else waiting in the queue (a self-check, a
// client's lease) keeps the device not quiet, its entries in place; the Runtime's own routine entries
// its pause holds back (a ladder, a startup package) are taken out at the door and answered in
// grant order, the queue left empty, and the device is retired.
#[test]
fn b1_3a_b_the_door_takes_out_the_routine_entries_and_waits_for_no_one() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    for kind in [ClaimKind::SelfCheck, ClaimKind::ClientLease] {
        let waited = instance(&issuer);
        queue(&issuer, &mut scheduler, waited, ClaimKind::Ladder);
        queue(&issuer, &mut scheduler, waited, kind);
        assert_eq!(retire(&mut scheduler, waited, false, 2), None, "{kind:?}");
        assert_eq!(scheduler.queued_count(waited), 2, "{kind:?}");
        assert!(
            scheduler
                .prepare_claim_acquire(
                    claim(
                        &issuer,
                        waited,
                        holder(&issuer).1,
                        connection(21),
                        ClaimKind::Ladder,
                        LeasePriority::Normal,
                    ),
                    ClaimGate::Open,
                    3,
                )
                .err()
                != Some(SchedulerError::DeviceRetired),
            "{kind:?}: not retired"
        );
    }
    let routine = instance(&issuer);
    let ladder = queue(&issuer, &mut scheduler, routine, ClaimKind::Ladder);
    let startup = queue(&issuer, &mut scheduler, routine, ClaimKind::StartupPackage);
    let dropped = retire(&mut scheduler, routine, false, 4).expect("retired");
    assert_eq!(dropped.len(), 2, "{dropped:?}");
    assert!(
        dropped.contains(&ladder) && dropped.contains(&startup),
        "{dropped:?}"
    );
    assert_eq!(scheduler.queued_count(routine), 0);
    assert_all_retired(&requests_of(&issuer, &mut scheduler, routine, 5));
}

// Workflow #513 B1-4 (an instance's entry changed while the Runtime runs): an instance is quiet when
// it holds no lease and nothing of it waits in its device's queue but the routine claims its pause
// holds back (fix round 1: as a removal judges it; a change leaves them in their places): a request
// of anyone else waiting there keeps it not quiet, beside a routine claim too. Another member's lease
// or claim on the same device does not count. Asking changes nothing.
#[test]
fn b1_4_an_instance_is_quiet_without_a_lease_or_a_claim_of_its_own() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (held, token) = held_instance(&issuer, &mut scheduler);
    assert!(!scheduler.instance_is_quiet(held), "a lease");
    scheduler
        .release(request(&issuer), &token, connection(1), 3)
        .expect("the lease ends");
    assert!(scheduler.instance_is_quiet(held), "released");

    let quiet = instance(&issuer);
    assert!(scheduler.instance_is_quiet(quiet), "never seen");
    for kind in [ClaimKind::SelfCheck, ClaimKind::ClientLease] {
        let waiting = instance(&issuer);
        queue(&issuer, &mut scheduler, waiting, ClaimKind::Ladder);
        queue(&issuer, &mut scheduler, waiting, ClaimKind::StartupPackage);
        assert!(scheduler.instance_is_quiet(waiting), "held back alone");
        assert_eq!(scheduler.queued_count(waiting), 2, "left in their places");
        queue(&issuer, &mut scheduler, waiting, kind);
        assert!(!scheduler.instance_is_quiet(waiting), "{kind:?} waits");
        assert!(!scheduler.instance_is_quiet(waiting), "asked again");
    }

    let mut members = [instance(&issuer), instance(&issuer)];
    members.sort();
    let [first, second] = members;
    let mut grouped = SeedScheduler::new_for_devices(
        epoch(&issuer),
        claim_config(),
        std::collections::BTreeMap::from([(first, first), (second, first)]),
        [],
        0,
    )
    .expect("a scheduler of one device");
    queue(&issuer, &mut grouped, first, ClaimKind::SelfCheck);
    assert!(!grouped.instance_is_quiet(first));
    assert!(
        grouped.instance_is_quiet(second),
        "another member's claim does not count"
    );
}
