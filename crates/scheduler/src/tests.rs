// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_contract::{IdentifierIssuer, IssuedHolderId};

// #480 PG-1 fix round 2 (register §1.468): only the instance's own queued autostart claim is
// passed over by its pause's hand-back and a dedicated lease, and only under its pause.
mod gate_480_pg1;
// #480 PG-2b (register §1.471): the close lease of an instance pause's hand-back passes only the
// paused member's own entries that its pause holds back.
mod gate_480_pg2b;
// Workflow #501 S4 fix round 1: a lent lease defers its pre-emption.
mod gate_501_s4;
// Workflow #513 B1-3a (the coordinator's ruling 77): the door an instance's removal closes.
mod gate_513_b1_3a;
mod gate_mapp1;
// Workflow #437 MAPP-1c (register §1.350): the grant of the session close ahead.
mod gate_mapp1c;
mod gate_p1;
mod scenario;

fn ids() -> IdentifierIssuer {
    IdentifierIssuer::new().expect("identifier issuer")
}

fn epoch(issuer: &IdentifierIssuer) -> OwnerEpoch {
    *issuer.mint_owner_epoch().expect("epoch").transport()
}

fn instance(issuer: &IdentifierIssuer) -> InstanceId {
    *issuer.mint_instance_id().expect("instance").transport()
}

fn holder(issuer: &IdentifierIssuer) -> (IssuedHolderId, HolderId) {
    let issued = issuer.mint_holder_id().expect("holder");
    let transport = *issued.transport();
    (issued, transport)
}

fn request(issuer: &IdentifierIssuer) -> RequestId {
    *issuer.mint_request_id().expect("request").transport()
}

fn connection(value: u64) -> ConnectionId {
    ConnectionId::new(value).expect("connection")
}

fn queued_request(
    request_id: RequestId,
    instance_id: InstanceId,
    holder_id: HolderId,
    connection_id: ConnectionId,
    priority: LeasePriority,
    timeout_ms: u64,
) -> QueueLeaseRequest {
    QueueLeaseRequest::new(
        request_id,
        instance_id,
        holder_id,
        connection_id,
        priority,
        timeout_ms,
    )
}

fn config() -> SchedulerConfig {
    SchedulerConfig {
        maximum_client_heartbeat_interval_ms: 100,
        takeover_cooldown_ms: 150,
        lease_ttl_ms: 1_000,
        maximum_queue_timeout_ms: 500,
        max_queue_depth_per_instance: 2,
    }
}

#[test]
fn defaults_freeze_c3a_heartbeat_cooldown_and_ttl() {
    let config = SchedulerConfig::default().validate().expect("defaults");
    assert_eq!(config.maximum_client_heartbeat_interval_ms, 5_000);
    assert_eq!(config.takeover_cooldown_ms, 6_000);
    assert_eq!(config.lease_ttl_ms, 120_000);
    assert_eq!(config.maximum_queue_timeout_ms, 60_000);
    assert_eq!(config.max_queue_depth_per_instance, 64);
}

// Task Contract: Workflow #241 / direct contained-task lease deadline v1.
// Test class: specification criterion.
#[test]
fn ordinary_acquire_keeps_the_default_lease_ttl() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), SchedulerConfig::default(), [], 0).expect("scheduler");
    let now_monotonic_ms = 37;
    let token = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection(1),
            now_monotonic_ms,
        )
        .expect("ordinary acquire");

    assert_eq!(
        token.expires_at_monotonic_ms(),
        now_monotonic_ms + DEFAULT_LEASE_TTL_MS
    );
}

// Task Contract: Workflow #241 / direct contained-task lease deadline v1.
// Test class: specification criterion.
#[test]
fn per_acquire_ttl_is_bounded_exact_and_overflow_closed() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let heartbeat_reserve_ms = scheduler.config().maximum_client_heartbeat_interval_ms;
    let maximum_ttl_ms = ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS + heartbeat_reserve_ms;
    let now_monotonic_ms = 42;
    let preparation = scheduler
        .prepare_acquire_with_ttl(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection(1),
            maximum_ttl_ms,
            now_monotonic_ms,
        )
        .expect("bounded per-acquire ttl");
    assert_eq!(
        preparation.token().expires_at_monotonic_ms(),
        now_monotonic_ms + maximum_ttl_ms
    );

    assert_eq!(
        scheduler
            .prepare_acquire_with_ttl(
                request(&issuer),
                instance(&issuer),
                holder(&issuer).1,
                connection(2),
                heartbeat_reserve_ms,
                now_monotonic_ms,
            )
            .expect_err("ttl must retain heartbeat reserve"),
        SchedulerError::InvalidConfig
    );
    assert_eq!(
        scheduler
            .prepare_acquire_with_ttl(
                request(&issuer),
                instance(&issuer),
                holder(&issuer).1,
                connection(3),
                maximum_ttl_ms + 1,
                now_monotonic_ms,
            )
            .expect_err("ttl upper bound"),
        SchedulerError::InvalidConfig
    );
    assert_eq!(
        scheduler
            .prepare_acquire_with_ttl(
                request(&issuer),
                instance(&issuer),
                holder(&issuer).1,
                connection(4),
                maximum_ttl_ms,
                u64::MAX - maximum_ttl_ms + 1,
            )
            .expect_err("expiry arithmetic overflow"),
        SchedulerError::ExpiryOverflow
    );
}

// Since 0.12.206: a queue request may name the TTL of its own lease (a console's window does).
#[test]
fn a_queue_request_is_granted_its_own_ttl_at_once_and_from_the_queue() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let heartbeat_ms = scheduler.config().maximum_client_heartbeat_interval_ms;
    let longest_ms = ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS + heartbeat_ms;
    let asked = |number| {
        queued_request(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(number),
            LeasePriority::Normal,
            400,
        )
    };

    // Held to the bounds of every lease a caller sizes; refused, nothing waits.
    for outside in [heartbeat_ms, longest_ms + 1] {
        assert_eq!(
            scheduler
                .request_queued(asked(1).with_lease_ttl_ms(outside), 10)
                .expect_err("no lease of this length"),
            SchedulerError::InvalidConfig,
            "{outside}"
        );
    }
    assert_eq!(scheduler.queued_count(instance_id), 0);

    // At once on a free instance.
    let QueueAdmissionDecision::Lease(prepared) = scheduler
        .request_queued(asked(1).with_lease_ttl_ms(700), 10)
        .expect("a free instance")
        .into_decision()
    else {
        panic!("granted at once");
    };
    let mut held = scheduler.commit_acquire(prepared, 10).expect("the grant");
    assert_eq!(held.expires_at_monotonic_ms(), 10 + 700);

    // Behind it, one with a TTL of its own and one without: each is handed the instance for its own.
    for request in [asked(2).with_lease_ttl_ms(longest_ms), asked(3)] {
        assert!(matches!(
            scheduler
                .request_queued(request, 20)
                .expect("it waits")
                .into_decision(),
            QueueAdmissionDecision::Queued(_)
        ));
    }
    let configured_ms = scheduler.config().lease_ttl_ms;
    for (giver, now, ttl_ms) in [(1, 30, longest_ms), (2, 40, configured_ms)] {
        let TransferPreparation::Ready(prepared) = scheduler
            .prepare_transfer(
                &held,
                connection(giver),
                LeaseTransferReason::ExplicitRelease,
                Some(request(&issuer)),
                now,
            )
            .expect("the release")
        else {
            panic!("handed to the next one");
        };
        held = scheduler
            .commit_transfer(prepared, now)
            .expect("the hand-over");
        assert_eq!(held.expires_at_monotonic_ms(), now + ttl_ms);
    }
}

#[test]
fn invalid_cooldown_relation_is_fatal() {
    let error = SchedulerConfig {
        maximum_client_heartbeat_interval_ms: 100,
        takeover_cooldown_ms: 100,
        lease_ttl_ms: 1_000,
        maximum_queue_timeout_ms: 500,
        max_queue_depth_per_instance: 2,
    }
    .validate()
    .expect_err("equal cooldown must fail");
    assert!(error.is_fatal());
    assert_eq!(error.code().as_str(), "invalid_scheduler_config");
}

#[test]
fn queue_limits_are_bounded_at_configuration_time() {
    let mut invalid_timeout = config();
    invalid_timeout.maximum_queue_timeout_ms = MAX_LEASE_QUEUE_TIMEOUT_MS + 1;
    assert_eq!(
        invalid_timeout.validate().expect_err("queue timeout bound"),
        SchedulerError::InvalidConfig
    );

    let mut invalid_depth = config();
    invalid_depth.max_queue_depth_per_instance = MAX_QUEUE_DEPTH_PER_INSTANCE + 1;
    assert_eq!(
        invalid_depth.validate().expect_err("queue depth bound"),
        SchedulerError::InvalidConfig
    );
}

#[test]
fn renew_and_release_are_idempotent_by_request_id() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let connection_id = connection(1);
    let token = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection_id,
            1,
        )
        .expect("acquire");
    let renew_request = request(&issuer);
    let renewed = scheduler
        .renew(renew_request, &token, connection_id, 10)
        .expect("renew");
    let renewed_retry = scheduler
        .renew(renew_request, &token, connection_id, 20)
        .expect("renew retry");
    assert_eq!(renewed_retry, renewed);
    assert_eq!(
        scheduler
            .replayed_renew(renew_request, &token, connection_id)
            .expect("recover renew"),
        Some(renewed.clone())
    );

    let release_request = request(&issuer);
    let released = scheduler
        .release(release_request, &renewed, connection_id, 30)
        .expect("release");
    let released_retry = scheduler
        .release(release_request, &renewed, connection_id, 40)
        .expect("release retry");
    assert_eq!(released_retry, released);
    assert_eq!(
        scheduler
            .replayed_release(release_request, &renewed, connection_id)
            .expect("recover release"),
        Some(released)
    );
    assert!(scheduler.active_tokens().is_empty());
}

#[test]
fn repeated_request_id_with_mutated_token_is_not_idempotent() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let connection_id = connection(1);
    let token = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection_id,
            1,
        )
        .expect("acquire");
    let renew_request = request(&issuer);
    scheduler
        .renew(renew_request, &token, connection_id, 10)
        .expect("renew");
    let mutated = LeaseToken::new(
        token.owner_epoch(),
        token.lease_id(),
        token.instance_id(),
        holder(&issuer).1,
        token.expires_at_monotonic_ms(),
    )
    .expect("mutated token");
    assert_eq!(
        scheduler
            .renew(renew_request, &mutated, connection_id, 20)
            .expect_err("mutated idempotency request"),
        SchedulerError::LeaseMismatch
    );
}

#[test]
fn released_request_cannot_be_replayed_from_another_connection() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let connection_id = connection(1);
    let token = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection_id,
            1,
        )
        .expect("acquire");
    let release_request = request(&issuer);
    scheduler
        .release(release_request, &token, connection_id, 10)
        .expect("release");
    assert_eq!(
        scheduler
            .release(release_request, &token, connection(2), 20)
            .expect_err("cross-connection replay"),
        SchedulerError::ConnectionMismatch
    );
}

#[test]
fn fencing_rejects_every_mismatched_field_before_write() {
    let issuer = ids();
    let current_epoch = epoch(&issuer);
    let mut scheduler = SeedScheduler::new(current_epoch, config(), [], 0).expect("scheduler");
    let connection_id = connection(1);
    let token = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection_id,
            1,
        )
        .expect("acquire");

    let stale = LeaseToken::new(
        epoch(&ids()),
        token.lease_id(),
        token.instance_id(),
        token.holder_id(),
        token.expires_at_monotonic_ms(),
    )
    .expect("stale token");
    assert_eq!(
        scheduler
            .validate_write(&stale, connection_id, 2)
            .expect_err("stale epoch"),
        SchedulerError::StaleOwnerEpoch
    );

    let wrong_lease = LeaseToken::new(
        current_epoch,
        *issuer.mint_lease_id().expect("lease").transport(),
        token.instance_id(),
        token.holder_id(),
        token.expires_at_monotonic_ms(),
    )
    .expect("wrong lease token");
    assert_eq!(
        scheduler
            .validate_write(&wrong_lease, connection_id, 2)
            .expect_err("wrong lease"),
        SchedulerError::LeaseMismatch
    );

    let wrong_instance = LeaseToken::new(
        current_epoch,
        token.lease_id(),
        instance(&issuer),
        token.holder_id(),
        token.expires_at_monotonic_ms(),
    )
    .expect("wrong instance token");
    assert_eq!(
        scheduler
            .validate_write(&wrong_instance, connection_id, 2)
            .expect_err("wrong instance"),
        SchedulerError::InstanceMismatch
    );

    let wrong_holder = LeaseToken::new(
        current_epoch,
        token.lease_id(),
        token.instance_id(),
        holder(&issuer).1,
        token.expires_at_monotonic_ms(),
    )
    .expect("wrong holder token");
    assert_eq!(
        scheduler
            .validate_write(&wrong_holder, connection_id, 2)
            .expect_err("wrong holder"),
        SchedulerError::HolderMismatch
    );
    assert_eq!(
        scheduler
            .validate_write(&token, connection(2), 2)
            .expect_err("wrong connection"),
        SchedulerError::ConnectionMismatch
    );
    assert_eq!(
        scheduler
            .validate_write(&token, connection_id, token.expires_at_monotonic_ms())
            .expect_err("expired"),
        SchedulerError::LeaseExpired
    );
}

#[test]
fn takeover_cooldown_blocks_only_affected_instances() {
    let issuer = ids();
    let affected = instance(&issuer);
    let unaffected = instance(&issuer);
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), config(), [affected], 1_000).expect("scheduler");
    assert_eq!(scheduler.protected_instance_ids(1_100), vec![affected]);
    let error = scheduler
        .acquire(
            request(&issuer),
            affected,
            holder(&issuer).1,
            connection(1),
            1_100,
        )
        .expect_err("affected instance cooldown");
    assert_eq!(error, SchedulerError::Cooldown { retry_after_ms: 50 });
    scheduler
        .acquire(
            request(&issuer),
            unaffected,
            holder(&issuer).1,
            connection(2),
            1_100,
        )
        .expect("unaffected grant");
    scheduler
        .acquire(
            request(&issuer),
            affected,
            holder(&issuer).1,
            connection(3),
            1_150,
        )
        .expect("grant after cooldown");
    assert!(!scheduler.clear_elapsed_cooldowns(1_150));
}

#[test]
fn elapsed_takeover_cooldowns_leave_the_crash_protection_set() {
    let issuer = ids();
    let affected = instance(&issuer);
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), config(), [affected], 1_000).expect("scheduler");
    assert!(scheduler.clear_elapsed_cooldowns(1_150));
    assert!(scheduler.protected_instance_ids(1_150).is_empty());
}

#[test]
fn current_epoch_write_is_denied_by_takeover_cooldown_before_lease_lookup() {
    let issuer = ids();
    let owner_epoch = epoch(&issuer);
    let affected = instance(&issuer);
    let scheduler =
        SeedScheduler::new(owner_epoch, config(), [affected], 1_000).expect("scheduler");
    let forged = LeaseToken::new(
        owner_epoch,
        *issuer.mint_lease_id().expect("lease").transport(),
        affected,
        holder(&issuer).1,
        2_000,
    )
    .expect("token");
    assert_eq!(
        scheduler
            .validate_write(&forged, connection(1), 1_100)
            .expect_err("cooldown"),
        SchedulerError::Cooldown { retry_after_ms: 50 }
    );
}

#[test]
fn expiry_and_disconnect_release_owned_leases() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let first_connection = connection(1);
    let first = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            first_connection,
            1,
        )
        .expect("first");
    let second = scheduler
        .acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection(2),
            1,
        )
        .expect("second");
    assert_eq!(
        scheduler.tokens_for_connection(first_connection),
        vec![first.clone()]
    );
    let disconnected = scheduler
        .release_owned(&first, first_connection, LeaseReleaseReason::Disconnect)
        .expect("disconnect release");
    assert_eq!(disconnected.token, first);
    assert_eq!(disconnected.reason, LeaseReleaseReason::Disconnect);
    assert_eq!(
        scheduler.due_tokens(second.expires_at_monotonic_ms()),
        vec![second.clone()]
    );
    let expired = scheduler
        .expire_token(&second, second.expires_at_monotonic_ms())
        .expect("expiry release");
    assert_eq!(expired.token, second);
    assert_eq!(expired.reason, LeaseReleaseReason::Expired);
    assert!(scheduler.active_tokens().is_empty());
}

#[test]
fn prepared_lease_does_not_mutate_state_before_commit() {
    let issuer = ids();
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let prepared = scheduler
        .prepare_acquire(
            request(&issuer),
            instance(&issuer),
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("prepare");
    assert!(!prepared.is_existing());
    assert!(scheduler.active_tokens().is_empty());
    let token = scheduler.commit_acquire(prepared, 2).expect("commit");
    assert_eq!(scheduler.active_tokens(), vec![token]);
}

#[test]
fn status_accessors_report_queue_depth_and_takeover_cooldown() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("holder");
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
        .expect("queued request");
    assert_eq!(scheduler.queued_count(instance_id), 1);
    assert!(!scheduler.cooldown_active(instance_id, 2));

    let cooldown = SeedScheduler::new(epoch(&issuer), config(), [instance_id], 10)
        .expect("takeover scheduler");
    assert!(cooldown.cooldown_active(instance_id, 11));
    assert!(!cooldown.cooldown_active(instance_id, 161));
}

#[test]
fn queue_is_bounded_priority_ordered_and_idempotent() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("holder");

    let normal_request = request(&issuer);
    let normal_holder = holder(&issuer).1;
    let normal = scheduler
        .request_queued(
            queued_request(
                normal_request,
                instance_id,
                normal_holder,
                connection(2),
                LeasePriority::Normal,
                400,
            ),
            2,
        )
        .expect("normal queued")
        .into_decision();
    let QueueAdmissionDecision::Queued(normal) = normal else {
        panic!("expected queued normal request");
    };
    assert_eq!(normal.position(), 1);
    assert!(!normal.preempt_requested());

    let high_request = request(&issuer);
    let high_holder = holder(&issuer).1;
    let high = scheduler
        .request_queued(
            queued_request(
                high_request,
                instance_id,
                high_holder,
                connection(3),
                LeasePriority::High,
                400,
            ),
            3,
        )
        .expect("high queued")
        .into_decision();
    let QueueAdmissionDecision::Queued(high) = high else {
        panic!("expected queued high request");
    };
    assert_eq!(high.position(), 1);
    assert!(high.preempt_requested());
    let QueuePoll::Pending(normal_after_reorder) = scheduler
        .poll_queued(normal_request, connection(2), 4)
        .expect("normal pending")
    else {
        panic!("normal request must remain queued");
    };
    assert_eq!(normal_after_reorder.position(), 2);

    let replay = scheduler
        .request_queued(
            queued_request(
                high_request,
                instance_id,
                high_holder,
                connection(3),
                LeasePriority::High,
                400,
            ),
            5,
        )
        .expect("idempotent queue replay")
        .into_decision();
    let QueueAdmissionDecision::Queued(replay) = replay else {
        panic!("expected replayed queue status");
    };
    assert_eq!(replay, high);
    assert_eq!(
        scheduler
            .request_queued(
                queued_request(
                    request(&issuer),
                    instance_id,
                    holder(&issuer).1,
                    connection(4),
                    LeasePriority::Normal,
                    400,
                ),
                6,
            )
            .expect_err("queue capacity"),
        SchedulerError::QueueFull
    );
    assert_eq!(
        scheduler
            .request_queued(
                queued_request(
                    high_request,
                    instance_id,
                    high_holder,
                    connection(9),
                    LeasePriority::High,
                    400,
                ),
                7,
            )
            .expect_err("cross-connection replay"),
        SchedulerError::QueueConnectionMismatch
    );
}

#[test]
fn queues_and_transfers_are_partitioned_by_instance() {
    let issuer = ids();
    let first_instance = instance(&issuer);
    let second_instance = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let first = scheduler
        .acquire(
            request(&issuer),
            first_instance,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("first holder");
    let second = scheduler
        .acquire(
            request(&issuer),
            second_instance,
            holder(&issuer).1,
            connection(2),
            1,
        )
        .expect("second holder");
    let first_queued = request(&issuer);
    let second_queued = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                first_queued,
                first_instance,
                holder(&issuer).1,
                connection(3),
                LeasePriority::High,
                400,
            ),
            2,
        )
        .expect("first queue");
    scheduler
        .request_queued(
            queued_request(
                second_queued,
                second_instance,
                holder(&issuer).1,
                connection(4),
                LeasePriority::Normal,
                400,
            ),
            2,
        )
        .expect("second queue");

    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer(
            &first,
            connection(1),
            LeaseTransferReason::Preempted,
            None,
            3,
        )
        .expect("first preempt")
    else {
        panic!("first instance must preempt");
    };
    scheduler
        .commit_transfer(prepared, 3)
        .expect("first transfer");
    scheduler
        .validate_write(&second, connection(2), 3)
        .expect("second instance remains active");
    assert!(matches!(
        scheduler
            .poll_queued(second_queued, connection(4), 3)
            .expect("second queue remains"),
        QueuePoll::Pending(_)
    ));
    assert!(matches!(
        scheduler
            .poll_queued(first_queued, connection(3), 3)
            .expect("first promoted"),
        QueuePoll::Granted(_)
    ));
}

#[test]
fn destructive_step_defers_preemption_until_prepared_transfer_is_committed() {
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
    let step = scheduler
        .begin_destructive_step(&current, connection(1), 2)
        .expect("begin destructive");
    let queued_id = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                queued_id,
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::High,
                400,
            ),
            3,
        )
        .expect("preempt queue");
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                4,
            )
            .expect("deferred transfer"),
        TransferPreparation::Deferred
    ));
    scheduler
        .finish_destructive_step(step, connection(1))
        .expect("finish destructive");
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer(
            &current,
            connection(1),
            LeaseTransferReason::Preempted,
            None,
            5,
        )
        .expect("prepare transfer")
    else {
        panic!("expected prepared transfer");
    };
    let next = prepared.to_token().clone();
    scheduler
        .validate_write(&current, connection(1), 5)
        .expect("old authority remains before commit");
    assert!(matches!(
        scheduler
            .poll_queued(queued_id, connection(2), 5)
            .expect("still queued before commit"),
        QueuePoll::Pending(_)
    ));
    assert_eq!(
        scheduler
            .commit_transfer(prepared, 5)
            .expect("commit transfer"),
        next
    );
    assert_eq!(
        scheduler
            .validate_write(&current, connection(1), 6)
            .expect_err("old token fenced"),
        SchedulerError::LeaseMismatch
    );
    assert_eq!(
        scheduler
            .poll_queued(queued_id, connection(2), 6)
            .expect("new grant visible"),
        QueuePoll::Granted(next.clone())
    );
    scheduler
        .validate_write(&next, connection(2), 6)
        .expect("new token active");
}

#[test]
fn pending_preemption_blocks_a_new_destructive_step_at_the_safe_boundary() {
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
        .expect("preempt queue");

    assert_eq!(
        scheduler
            .begin_destructive_step(&current, connection(1), 3)
            .expect_err("safe boundary must yield"),
        SchedulerError::TransferNotSafe
    );
    assert_eq!(
        scheduler
            .begin_resource_close(&current, connection(2), 3)
            .expect_err("close remains connection fenced"),
        SchedulerError::ConnectionMismatch
    );
    let step = scheduler
        .begin_resource_close(&current, connection(1), 3)
        .expect("current owner may close before yielding");
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                3
            )
            .expect("prepare while closing"),
        TransferPreparation::Deferred
    ));
    scheduler
        .finish_destructive_step(step, connection(1))
        .expect("resource close finished");
    assert_eq!(
        scheduler
            .begin_destructive_step(&current, connection(1), 3)
            .expect_err("ordinary work still yields"),
        SchedulerError::TransferNotSafe
    );
    assert_eq!(
        scheduler
            .begin_resource_close(&current, connection(1), current.expires_at_monotonic_ms())
            .expect_err("close requires an unexpired lease"),
        SchedulerError::LeaseExpired
    );

    // READ-SESSION-CLOSE-v1: the same owner issues a close-only lease without input authority.
    let mut closing = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("close scheduler");
    let prepared = closing
        .prepare_resource_close(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(3),
            1,
        )
        .expect("prepare close-only lease");
    let close_token = closing
        .commit_acquire(prepared, 1)
        .expect("commit real close lease");
    assert_eq!(
        closing
            .validate_write(&close_token, connection(3), 2)
            .expect_err("no business input"),
        SchedulerError::ResourceCloseOnly
    );
    assert_eq!(
        closing
            .begin_resource_close(&close_token, connection(4), 2)
            .expect_err("connection fenced"),
        SchedulerError::ConnectionMismatch
    );
    let step = closing
        .begin_resource_close(&close_token, connection(3), 2)
        .expect("real close permission");
    assert_eq!(
        closing
            .begin_resource_close(&close_token, connection(3), 2)
            .expect_err("one in-flight close"),
        SchedulerError::DestructiveStateMismatch
    );
    closing
        .finish_destructive_step(step, connection(3))
        .expect("close completed");
    assert_eq!(
        closing
            .validate_write(&close_token, connection(3), 2)
            .expect_err("still close-only"),
        SchedulerError::ResourceCloseOnly
    );
    assert_eq!(
        closing
            .begin_resource_close(
                &close_token,
                connection(3),
                close_token.expires_at_monotonic_ms()
            )
            .expect_err("expiry fenced"),
        SchedulerError::LeaseExpired
    );
    closing
        .release_owned(
            &close_token,
            connection(3),
            LeaseReleaseReason::HostShutdown,
        )
        .expect("release closed resources");
    assert!(
        closing
            .begin_resource_close(&close_token, connection(3), 3)
            .is_err()
    );
}

#[test]
fn equal_priority_waits_but_explicit_release_can_transfer() {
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
    let queued_id = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                queued_id,
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::Normal,
                400,
            ),
            2,
        )
        .expect("queued");
    assert_eq!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                Some(request(&issuer)),
                3,
            )
            .expect_err("preempt cannot carry release identity"),
        SchedulerError::QueueRequestMismatch
    );
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &current,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                3,
            )
            .expect("no equal preempt"),
        TransferPreparation::NoCandidate
    ));
    let release_request = request(&issuer);
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer(
            &current,
            connection(1),
            LeaseTransferReason::ExplicitRelease,
            Some(release_request),
            3,
        )
        .expect("release transfer")
    else {
        panic!("release must promote queue");
    };
    let next = scheduler.commit_transfer(prepared, 3).expect("commit");
    assert_eq!(
        scheduler
            .replayed_release(release_request, &current, connection(1))
            .expect("release replay")
            .expect("release recorded")
            .reason,
        LeaseReleaseReason::Explicit
    );
    assert_eq!(
        scheduler
            .poll_queued(queued_id, connection(2), 4)
            .expect("promoted"),
        QueuePoll::Granted(next)
    );
}

#[test]
fn expiry_cancellation_and_disconnect_are_visible_and_connection_bound() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("holder");
    let expires = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                expires,
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::Normal,
                10,
            ),
            2,
        )
        .expect("expiring queue");
    assert_eq!(
        scheduler
            .poll_queued(expires, connection(2), 12)
            .expect_err("expired queue"),
        SchedulerError::QueueExpired
    );

    let cancelled = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                cancelled,
                instance_id,
                holder(&issuer).1,
                connection(3),
                LeasePriority::Normal,
                100,
            ),
            20,
        )
        .expect("cancel queue");
    assert_eq!(
        scheduler
            .cancel_queued(cancelled, connection(4))
            .expect_err("cross-connection cancel"),
        SchedulerError::QueueConnectionMismatch
    );
    assert_eq!(
        scheduler
            .cancel_queued(cancelled, connection(3))
            .expect("cancelled")
            .queued()
            .request_id(),
        cancelled
    );

    let disconnected = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                disconnected,
                instance_id,
                holder(&issuer).1,
                connection(5),
                LeasePriority::Normal,
                100,
            ),
            30,
        )
        .expect("disconnect queue");
    let removed = scheduler
        .remove_queued_for_connection(connection(5))
        .expect("disconnect cleanup");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].queued().request_id(), disconnected);
    assert_eq!(
        scheduler
            .poll_queued(disconnected, connection(5), 31)
            .expect_err("removed queue"),
        SchedulerError::QueueMissing
    );
}

#[test]
fn queue_timeout_and_request_identity_mismatches_fail_loudly() {
    let issuer = ids();
    let first_instance = instance(&issuer);
    let second_instance = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    scheduler
        .acquire(
            request(&issuer),
            first_instance,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("holder");
    let queued_id = request(&issuer);
    let queued_holder = holder(&issuer).1;
    assert_eq!(
        scheduler
            .request_queued(
                queued_request(
                    queued_id,
                    first_instance,
                    queued_holder,
                    connection(2),
                    LeasePriority::Normal,
                    501,
                ),
                2,
            )
            .expect_err("timeout above configured maximum"),
        SchedulerError::QueueTimeoutInvalid
    );
    scheduler
        .request_queued(
            queued_request(
                queued_id,
                first_instance,
                queued_holder,
                connection(2),
                LeasePriority::Normal,
                100,
            ),
            2,
        )
        .expect("queue");
    assert_eq!(
        scheduler
            .request_queued(
                queued_request(
                    queued_id,
                    second_instance,
                    queued_holder,
                    connection(2),
                    LeasePriority::Normal,
                    100,
                ),
                3,
            )
            .expect_err("request cannot move instances"),
        SchedulerError::QueueRequestMismatch
    );
}

// Workflow #535: the host's extension of one queued wait.
#[test]
fn an_extended_wait_only_grows_keeps_its_place_and_stays_over_once_it_is() {
    let issuer = ids();
    let instance_id = instance(&issuer);
    let mut scheduler = SeedScheduler::new(epoch(&issuer), config(), [], 0).expect("scheduler");
    let held = scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(1),
            1,
        )
        .expect("holder");
    let [first, second] = [(); 2].map(|()| request(&issuer));
    for (queued_id, connection_id) in [(first, connection(2)), (second, connection(3))] {
        scheduler
            .request_queued(
                queued_request(
                    queued_id,
                    instance_id,
                    holder(&issuer).1,
                    connection_id,
                    LeasePriority::Normal,
                    500,
                ),
                2,
            )
            .expect("queue");
    }
    // Past the maximum a client's own request may ask for; a shorter one changes nothing.
    for until in [900, 600] {
        let extended = scheduler
            .extend_queued(first, connection(2), until, 3)
            .expect("extended");
        assert_eq!(
            (extended.deadline_monotonic_ms(), extended.position()),
            (900, 1)
        );
    }
    for (queued_id, connection_id, refusal) in [
        (
            first,
            connection(3),
            SchedulerError::QueueConnectionMismatch,
        ),
        (second, connection(3), SchedulerError::QueueExpired),
        (
            request(&issuer),
            connection(2),
            SchedulerError::QueueMissing,
        ),
    ] {
        assert_eq!(
            scheduler
                .extend_queued(queued_id, connection_id, 2_000, 502)
                .expect_err("not this wait's to extend"),
            refusal
        );
    }
    let expired = scheduler.take_expired_queued(502).expect("the sweep");
    assert_eq!(
        expired
            .iter()
            .map(QueuedLease::request_id)
            .collect::<Vec<_>>(),
        [second]
    );
    scheduler
        .release(request(&issuer), &held, connection(1), 800)
        .expect("release");
    assert_eq!(
        scheduler.grant_candidate_request(instance_id, ClaimGate::Open, 800),
        Some(first)
    );
}

// Workflow #369 S1: one queue per instance (model-369-queue.md v3.1 Q-2 to Q-7, H-1).

fn claim_config() -> SchedulerConfig {
    SchedulerConfig {
        max_queue_depth_per_instance: 8,
        ..config()
    }
}

fn claim(
    issuer: &IdentifierIssuer,
    instance_id: InstanceId,
    holder_id: HolderId,
    connection_id: ConnectionId,
    kind: ClaimKind,
    priority: LeasePriority,
) -> ClaimRequest {
    ClaimRequest {
        request_id: request(issuer),
        instance_id,
        holder_id,
        connection_id,
        kind,
        priority,
        lease_ttl_ms: 900,
    }
}

fn held_instance(
    issuer: &IdentifierIssuer,
    scheduler: &mut SeedScheduler,
) -> (InstanceId, LeaseToken) {
    let instance_id = instance(issuer);
    let token = scheduler
        .acquire(
            request(issuer),
            instance_id,
            holder(issuer).1,
            connection(1),
            1,
        )
        .expect("holder");
    (instance_id, token)
}

#[test]
fn claim_queue_orders_the_continuation_first_then_priority_then_arrival() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    let startup = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(2),
        ClaimKind::StartupPackage,
        LeasePriority::Normal,
    );
    let direct = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(3),
        ClaimKind::DirectTaskRun,
        LeasePriority::High,
    );
    let continuation = claim(
        &issuer,
        instance_id,
        token.holder_id(),
        connection(1),
        ClaimKind::LadderContinuation,
        LeasePriority::Normal,
    );
    for queued in [startup, direct, continuation] {
        let status = scheduler
            .enqueue_claim(queued, 2)
            .expect("internal enqueue");
        assert_eq!(
            status.deadline_monotonic_ms(),
            CLAIM_NO_DEADLINE_MONOTONIC_MS
        );
        assert!(
            !status.preempt_requested(),
            "an internal claim never preempts"
        );
    }
    let client = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                client,
                instance_id,
                holder(&issuer).1,
                connection(4),
                LeasePriority::Normal,
                400,
            ),
            3,
        )
        .expect("client queue");
    let order = scheduler
        .queued_on(instance_id)
        .expect("queue status")
        .iter()
        .map(|queued| (queued.request_id(), queued.kind(), queued.position()))
        .collect::<Vec<_>>();
    assert_eq!(
        order,
        vec![
            (continuation.request_id, ClaimKind::LadderContinuation, 1),
            (direct.request_id, ClaimKind::DirectTaskRun, 2),
            (startup.request_id, ClaimKind::StartupPackage, 3),
            (client, ClaimKind::ClientLease, 4),
        ]
    );
    let active = scheduler.active_lease(instance_id).expect("holder");
    assert!(
        !active.preempt_requested(),
        "a High internal claim behind a Normal lease requests no preemption (Q-7)"
    );
    assert!(matches!(
        scheduler
            .prepare_transfer(
                &token,
                connection(1),
                LeaseTransferReason::Preempted,
                None,
                4
            )
            .expect("preemption check"),
        TransferPreparation::NoCandidate
    ));
}

#[test]
fn closed_gate_skips_routine_entries_and_the_startup_claim_and_passes_operator_and_continuation() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    // emu-watch (Alice's ruling 35): the autostart claim is no routine entry any more; a ladder
    // claim is the routine entry here.
    let routine = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(2),
        ClaimKind::Ladder,
        LeasePriority::High,
    );
    let direct = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(3),
        ClaimKind::DirectTaskRun,
        LeasePriority::Normal,
    );
    scheduler.enqueue_claim(routine, 2).expect("routine");
    scheduler.enqueue_claim(direct, 2).expect("direct run");
    assert_eq!(scheduler.eligible_count(instance_id, ClaimGate::Open, 3), 2);
    assert_eq!(
        scheduler.eligible_count(instance_id, ClaimGate::RoutineHeld, 3),
        1
    );
    let release = request(&issuer);
    let TransferPreparation::Ready(gated) = scheduler
        .prepare_transfer_gated(
            &token,
            connection(1),
            LeaseTransferReason::ExplicitRelease,
            Some(release),
            ClaimGate::RoutineHeld,
            3,
        )
        .expect("gated transfer")
    else {
        panic!("an operator entry passes a closed gate");
    };
    assert_eq!(gated.queued_request_id(), direct.request_id);
    let TransferPreparation::Ready(open) = scheduler
        .prepare_transfer_gated(
            &token,
            connection(1),
            LeaseTransferReason::ExplicitRelease,
            Some(release),
            ClaimGate::Open,
            3,
        )
        .expect("open transfer")
    else {
        panic!("an open gate serves the head");
    };
    assert_eq!(open.queued_request_id(), routine.request_id);
    let next = scheduler
        .commit_transfer(gated, 4)
        .expect("commit past the routine head");
    assert_eq!(next.holder_id(), direct.holder_id);
    assert_eq!(
        scheduler
            .active_lease(instance_id)
            .expect("operator")
            .kind(),
        ClaimKind::DirectTaskRun
    );
    assert_eq!(scheduler.queued_count(instance_id), 1);

    // Since #369 S6b the startup claim is a gated routine entry (H-4, M6); the continuation
    // never is (Q-3 (0)).
    assert!(ClaimKind::StartupPackage.gated_by_pause());
    assert!(!ClaimKind::LadderContinuation.gated_by_pause());
    assert!(ClaimKind::Ladder.gated_by_pause());
    assert!(ClaimKind::PolicyDispatch.gated_by_pause());
    let startup = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(5),
        ClaimKind::StartupPackage,
        LeasePriority::Normal,
    );
    scheduler.enqueue_claim(startup, 5).expect("startup");
    assert_eq!(
        scheduler.eligible_count(instance_id, ClaimGate::RoutineHeld, 6),
        0
    );
    assert_eq!(scheduler.eligible_count(instance_id, ClaimGate::Open, 6), 2);
}

#[test]
fn holder_owned_continuation_is_exempt_from_gate_drain_and_capacity() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    let stranger = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(9),
        ClaimKind::LadderContinuation,
        LeasePriority::Normal,
    );
    assert_eq!(
        scheduler
            .enqueue_claim(stranger, 2)
            .expect_err("only the holder queues its continuation"),
        SchedulerError::HolderMismatch
    );
    let free_instance = instance(&issuer);
    assert_eq!(
        scheduler
            .enqueue_claim(
                claim(
                    &issuer,
                    free_instance,
                    token.holder_id(),
                    connection(1),
                    ClaimKind::LadderContinuation,
                    LeasePriority::Normal,
                ),
                2,
            )
            .expect_err("a continuation needs a holder"),
        SchedulerError::LeaseMissing
    );
    let routine = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(2),
        ClaimKind::Autostart,
        LeasePriority::High,
    );
    let operator = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(3),
        ClaimKind::EmulatorControl,
        LeasePriority::High,
    );
    let continuation = claim(
        &issuer,
        instance_id,
        token.holder_id(),
        connection(1),
        ClaimKind::LadderContinuation,
        LeasePriority::Normal,
    );
    for queued in [routine, operator, continuation] {
        scheduler.enqueue_claim(queued, 2).expect("enqueue");
    }
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer_gated(
            &token,
            connection(1),
            LeaseTransferReason::BackendFailure,
            None,
            ClaimGate::RoutineHeld,
            3,
        )
        .expect("continuation transfer")
    else {
        panic!("a closed gate never holds back the continuation");
    };
    assert_eq!(prepared.queued_request_id(), continuation.request_id);
    assert!(prepared.to_kind().skips_business_capacity());
    assert!(!ClaimKind::DirectTaskRun.skips_business_capacity());
    assert!(!ClaimKind::PolicyDispatch.skips_business_capacity());

    let drained = scheduler
        .remove_queued_for_drain(instance_id)
        .expect("install drain");
    assert_eq!(
        drained
            .iter()
            .map(|cancelled| cancelled.queued().request_id())
            .collect::<Vec<_>>(),
        vec![routine.request_id, operator.request_id]
    );
    assert_eq!(
        scheduler
            .queued_on(instance_id)
            .expect("queue status")
            .iter()
            .map(QueuedLease::request_id)
            .collect::<Vec<_>>(),
        vec![continuation.request_id]
    );
}

#[test]
fn an_immediate_try_never_jumps_an_eligible_entry() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    // emu-watch (Alice's ruling 35): a ladder claim is the routine entry, since a pause no longer
    // holds the autostart claim.
    let routine = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(2),
        ClaimKind::Ladder,
        LeasePriority::Normal,
    );
    scheduler.enqueue_claim(routine, 2).expect("routine");
    scheduler
        .release_owned(&token, connection(1), LeaseReleaseReason::InstancePaused)
        .expect("free instance, entry left standing");

    let refused = scheduler
        .acquire(
            request(&issuer),
            instance_id,
            holder(&issuer).1,
            connection(3),
            3,
        )
        .expect_err("no jump");
    assert_eq!(
        refused,
        SchedulerError::QueueAhead {
            kind: ClaimKind::Ladder,
            position: 1,
        }
    );
    assert_eq!(refused.code().as_str(), "lease_busy");
    assert_eq!(refused.projection().code, RuntimeErrorCode::LeaseBusy);
    assert!(!refused.is_fatal());

    let operator = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(4),
        ClaimKind::EmulatorControl,
        LeasePriority::Normal,
    );
    assert_eq!(
        scheduler
            .prepare_claim_acquire(operator, ClaimGate::Open, 3)
            .expect_err("an open gate makes the routine entry eligible"),
        SchedulerError::QueueAhead {
            kind: ClaimKind::Ladder,
            position: 1,
        }
    );
    let client = request(&issuer);
    let QueueAdmissionDecision::Queued(queued) = scheduler
        .request_queued(
            queued_request(
                client,
                instance_id,
                holder(&issuer).1,
                connection(5),
                LeasePriority::Normal,
                400,
            ),
            3,
        )
        .expect("client queue on a free instance")
        .into_decision()
    else {
        panic!("a client queues behind the waiting entry");
    };
    assert_eq!(queued.position(), 2);
    assert!(!queued.preempt_requested());
    scheduler
        .cancel_queued(client, connection(5))
        .expect("cancel client");

    let preparation = scheduler
        .prepare_claim_acquire(operator, ClaimGate::RoutineHeld, 3)
        .expect("a held gate leaves no eligible entry ahead of an operator");
    let granted = scheduler.commit_acquire(preparation, 3).expect("grant");
    assert_eq!(granted.expires_at_monotonic_ms(), 3 + 900);
    assert_eq!(
        scheduler
            .active_lease(instance_id)
            .expect("operator")
            .kind(),
        ClaimKind::EmulatorControl
    );
    assert_eq!(scheduler.queued_count(instance_id), 1);
}

// Workflow #369 Q-3 (4), S6c (wave 13 coordinator ruling 6; merge ledger :303): while a
// scheduling pause holds the gate, the immediate try of a routine claim that waits in the queue (a
// ladder, a startup package) is never granted on a free instance: it is refused `lease_busy` and
// the instance stays free, so the claim waits queued as a gated entry. An operator claim passes
// the closed gate, a policy dispatch keeps its own admission (it is never queued), and with the
// gate open the routine claim is granted at once. Since emu-watch (Alice's ruling 35) the
// autostart claim is no routine claim.
#[test]
fn s6c_a_routine_claim_under_a_held_gate_is_never_granted_at_once() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let instance_id = instance(&issuer);
    for kind in [ClaimKind::Ladder, ClaimKind::StartupPackage] {
        let routine = claim(
            &issuer,
            instance_id,
            holder(&issuer).1,
            connection(2),
            kind,
            LeasePriority::Normal,
        );
        let refused = scheduler
            .prepare_claim_acquire(routine, ClaimGate::RoutineHeld, 3)
            .expect_err("a held gate holds the routine claim back");
        assert_eq!(refused, SchedulerError::GateHeld, "{kind:?}");
        assert_eq!(refused.code().as_str(), "lease_busy", "{kind:?}");
        assert_eq!(refused.projection().code, RuntimeErrorCode::LeaseBusy);
        assert!(!refused.is_fatal(), "{kind:?}");
        assert!(
            scheduler.active_lease(instance_id).is_none(),
            "{kind:?}: the instance stays free"
        );
    }

    let operator = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(3),
        ClaimKind::EmulatorControl,
        LeasePriority::Normal,
    );
    let preparation = scheduler
        .prepare_claim_acquire(operator, ClaimGate::RoutineHeld, 3)
        .expect("an operator claim passes a held gate");
    let operator_token = scheduler
        .commit_acquire(preparation, 3)
        .expect("operator grant");
    assert_eq!(
        scheduler
            .active_lease(instance_id)
            .expect("operator holds")
            .kind(),
        ClaimKind::EmulatorControl
    );
    scheduler
        .release(request(&issuer), &operator_token, connection(3), 3)
        .expect("operator release");

    let policy = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(4),
        ClaimKind::PolicyDispatch,
        LeasePriority::Normal,
    );
    assert!(
        scheduler
            .prepare_claim_acquire(policy, ClaimGate::RoutineHeld, 4)
            .is_ok(),
        "a policy dispatch is not queued, so the gate is its admission's own check"
    );

    let routine = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(5),
        ClaimKind::Ladder,
        LeasePriority::Normal,
    );
    let preparation = scheduler
        .prepare_claim_acquire(routine, ClaimGate::Open, 4)
        .expect("an open gate grants the routine claim at once");
    scheduler
        .commit_acquire(preparation, 4)
        .expect("routine grant");
    assert_eq!(
        scheduler
            .active_lease(instance_id)
            .expect("the routine claim holds")
            .kind(),
        ClaimKind::Ladder
    );
}

#[test]
fn hand_off_bypasses_and_keeps_the_queue() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    let waiting = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                waiting,
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::Normal,
                400,
            ),
            2,
        )
        .expect("client waits");
    let ladder = ClaimRequest {
        lease_ttl_ms: 1_200,
        ..claim(
            &issuer,
            instance_id,
            holder(&issuer).1,
            connection(7),
            ClaimKind::Ladder,
            LeasePriority::High,
        )
    };
    assert!(matches!(
        scheduler
            .prepare_hand_off(
                &token,
                connection(1),
                LeaseTransferReason::BackendFailure,
                ladder,
                ClaimGate::RoutineHeld,
                3,
            )
            .expect("gated hand-off"),
        TransferPreparation::NoCandidate
    ));
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_hand_off(
            &token,
            connection(1),
            LeaseTransferReason::BackendFailure,
            ladder,
            ClaimGate::Open,
            3,
        )
        .expect("hand-off")
    else {
        panic!("an open gate hands off");
    };
    assert!(prepared.is_hand_off());
    assert_eq!(prepared.to_kind(), ClaimKind::Ladder);
    assert_eq!(prepared.queued_request_id(), ladder.request_id);
    let ladder_token = scheduler
        .commit_transfer(prepared, 4)
        .expect("commit hand-off");
    assert_eq!(ladder_token.holder_id(), ladder.holder_id);
    assert_ne!(ladder_token.lease_id(), token.lease_id());
    assert_eq!(ladder_token.expires_at_monotonic_ms(), 3 + 1_200);
    assert_eq!(
        scheduler.active_lease(instance_id).expect("ladder").kind(),
        ClaimKind::Ladder
    );
    assert_eq!(
        scheduler
            .queued_on(instance_id)
            .expect("queue status")
            .iter()
            .map(QueuedLease::request_id)
            .collect::<Vec<_>>(),
        vec![waiting],
        "the hand-off keeps the queue"
    );
}

#[test]
fn an_expired_head_is_skipped_and_the_next_eligible_entry_is_granted() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    let expiring = request(&issuer);
    scheduler
        .request_queued(
            queued_request(
                expiring,
                instance_id,
                holder(&issuer).1,
                connection(2),
                LeasePriority::High,
                10,
            ),
            2,
        )
        .expect("short client wait");
    let startup = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(3),
        ClaimKind::StartupPackage,
        LeasePriority::Normal,
    );
    scheduler.enqueue_claim(startup, 2).expect("startup");
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer(
            &token,
            connection(1),
            LeaseTransferReason::Disconnect,
            None,
            50,
        )
        .expect("transfer past an expired head")
    else {
        panic!("the next eligible entry receives the lease");
    };
    assert_eq!(prepared.queued_request_id(), startup.request_id);

    scheduler
        .release_owned(&token, connection(1), LeaseReleaseReason::InstancePaused)
        .expect("free instance");
    assert_eq!(
        scheduler.grant_candidate(instance_id, ClaimGate::Open, 50),
        Some(ClaimKind::StartupPackage)
    );
    let prepared = scheduler
        .prepare_queued_grant(instance_id, ClaimGate::Open, 50)
        .expect("pump preparation")
        .expect("an eligible entry");
    assert_eq!(prepared.request_id(), startup.request_id);
    assert_eq!(prepared.kind(), ClaimKind::StartupPackage);
    let granted = scheduler
        .commit_acquire(LeasePreparation::New(prepared), 50)
        .expect("pump grant");
    assert_eq!(granted.holder_id(), startup.holder_id);
    assert_eq!(granted.expires_at_monotonic_ms(), 50 + 900);
    assert_eq!(
        scheduler
            .queued_on(instance_id)
            .expect("queue status")
            .iter()
            .map(QueuedLease::request_id)
            .collect::<Vec<_>>(),
        vec![expiring],
        "the grant leaves the expired entry for the pump's expiry record"
    );
    assert_eq!(
        scheduler.grant_candidate(instance_id, ClaimGate::Open, 50),
        None
    );
    assert!(
        scheduler
            .prepare_queued_grant(instance_id, ClaimGate::Open, 50)
            .expect("held instance")
            .is_none()
    );
}

#[test]
fn claim_ttl_is_granted_and_renewal_is_bounded() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (instance_id, token) = held_instance(&issuer, &mut scheduler);
    let maximum_ttl_ms = ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS
        + scheduler.config().maximum_client_heartbeat_interval_ms;
    let too_long = ClaimRequest {
        lease_ttl_ms: maximum_ttl_ms + 1,
        ..claim(
            &issuer,
            instance_id,
            holder(&issuer).1,
            connection(2),
            ClaimKind::DirectTaskRun,
            LeasePriority::Normal,
        )
    };
    assert_eq!(
        scheduler.enqueue_claim(too_long, 2).expect_err("ttl bound"),
        SchedulerError::InvalidConfig
    );
    let direct = claim(
        &issuer,
        instance_id,
        holder(&issuer).1,
        connection(2),
        ClaimKind::DirectTaskRun,
        LeasePriority::Normal,
    );
    scheduler.enqueue_claim(direct, 2).expect("direct run");
    let release = request(&issuer);
    let TransferPreparation::Ready(prepared) = scheduler
        .prepare_transfer(
            &token,
            connection(1),
            LeaseTransferReason::ExplicitRelease,
            Some(release),
            10,
        )
        .expect("transfer")
    else {
        panic!("transfer to the direct run");
    };
    let held = scheduler.commit_transfer(prepared, 10).expect("commit");
    assert_eq!(
        held.expires_at_monotonic_ms(),
        10 + 900,
        "the entry's own TTL"
    );

    assert_eq!(
        scheduler
            .renew_with_ttl(&held, connection(2), maximum_ttl_ms + 1, 20)
            .expect_err("renew cap"),
        SchedulerError::InvalidConfig
    );
    assert_eq!(
        scheduler
            .renew_with_ttl(&held, connection(9), 500, 20)
            .expect_err("connection fence"),
        SchedulerError::ConnectionMismatch
    );
    let renewed = scheduler
        .renew_with_ttl(&held, connection(2), maximum_ttl_ms, 20)
        .expect("renew to the cap");
    assert_eq!(renewed.lease_id(), held.lease_id());
    assert_eq!(renewed.expires_at_monotonic_ms(), 20 + maximum_ttl_ms);
    assert_eq!(
        scheduler
            .renew_with_ttl(&held, connection(2), 500, 30)
            .expect_err("a renewal replaces the token"),
        SchedulerError::LeaseMismatch
    );
    assert_eq!(
        scheduler
            .renew_with_ttl(&renewed, connection(2), 500, 20 + maximum_ttl_ms)
            .expect_err("a lapsed hold"),
        SchedulerError::LeaseExpired
    );
    scheduler
        .release_owned(&renewed, connection(2), LeaseReleaseReason::BackendFailure)
        .expect("release");
    assert_eq!(
        scheduler
            .renew_with_ttl(&renewed, connection(2), 500, 40)
            .expect_err("a hold that is gone"),
        SchedulerError::LeaseMissing
    );
}

#[test]
fn claim_kind_tokens_are_unique_and_the_stopped_instance_kinds_skip_admission_checks() {
    let kinds = [
        ClaimKind::PolicyDispatch,
        ClaimKind::Ladder,
        ClaimKind::LadderContinuation,
        ClaimKind::StartupPackage,
        ClaimKind::Autostart,
        ClaimKind::DirectTaskRun,
        ClaimKind::EmulatorControl,
        ClaimKind::InputLifecycle,
        ClaimKind::ResumeReconnect,
        ClaimKind::SelfCheck,
        // #402 HS-2 (register §1.270): the backend switch's claim, a kind of its own.
        ClaimKind::BackendSwitch,
        ClaimKind::DaemonStartPreparation,
        ClaimKind::LabOperation,
        ClaimKind::ClientLease,
        ClaimKind::ResourceClose,
    ];
    let tokens = kinds
        .iter()
        .map(|kind| kind.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(tokens.len(), kinds.len());
    assert!(tokens.iter().all(|token| {
        token
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    }));
    // Q-2a: the four kinds that act on a stopped instance skip the bound-endpoint and
    // performance-control checks and use drain capacity; every newly admitted kind that is not
    // one of them keeps both checks and business capacity.
    for kind in kinds {
        let stopped_instance_kind = matches!(
            kind,
            ClaimKind::EmulatorControl
                | ClaimKind::Autostart
                | ClaimKind::ResumeReconnect
                | ClaimKind::SelfCheck
        );
        if stopped_instance_kind {
            assert!(!kind.takes_admission_checks(), "{kind:?}");
            assert!(kind.skips_business_capacity(), "{kind:?}");
        }
        if kind.takes_admission_checks() {
            assert!(!kind.skips_business_capacity(), "{kind:?}");
        }
    }
}

// Workflow #411 A3 (R-1): the shutdown's idle count skips only a routine entry on an instance
// whose routine gate a scheduling pause holds, as the caller reads it. A routine entry on an
// instance that only a #403 resource fence holds (the caller reports no pause there), an operator
// entry, a holder-owned continuation and a client entry all count; with no pause every entry
// counts. Since emu-watch (Alice's ruling 35) a pause never holds the autostart claim, so it counts
// on a paused instance too. Each row is checked as it is queued.
#[test]
fn a3_waiting_total_skips_only_pause_gated_routine_entries() {
    let issuer = ids();
    let mut scheduler =
        SeedScheduler::new(epoch(&issuer), claim_config(), [], 0).expect("scheduler");
    let (paused, paused_holder) = held_instance(&issuer, &mut scheduler);
    let (fenced, _) = held_instance(&issuer, &mut scheduler);
    let held_by_pause = |instance_id: InstanceId| instance_id == paused;
    // (instance, kind, whether the entry counts)
    let rows = [
        (paused, ClaimKind::Autostart, true),
        (paused, ClaimKind::StartupPackage, false),
        (paused, ClaimKind::Ladder, false),
        (fenced, ClaimKind::Autostart, true),
        (fenced, ClaimKind::StartupPackage, true),
        (fenced, ClaimKind::Ladder, true),
        (paused, ClaimKind::DirectTaskRun, true),
        (paused, ClaimKind::EmulatorControl, true),
        (paused, ClaimKind::LadderContinuation, true),
    ];
    let (mut counted, mut queued) = (0, 0);
    for (instance_id, kind, counts) in rows {
        let (holder_id, connection_id) = if kind.holder_owned() {
            (paused_holder.holder_id(), connection(1))
        } else {
            (holder(&issuer).1, connection(2))
        };
        scheduler
            .enqueue_claim(
                claim(
                    &issuer,
                    instance_id,
                    holder_id,
                    connection_id,
                    kind,
                    LeasePriority::Normal,
                ),
                2,
            )
            .expect("queued behind the holder");
        queued += 1;
        counted += usize::from(counts);
        assert_eq!(scheduler.waiting_total(held_by_pause), counted, "{kind:?}");
        assert_eq!(scheduler.waiting_total(|_| false), queued, "{kind:?}");
    }
    let client = scheduler
        .request_queued(
            queued_request(
                request(&issuer),
                paused,
                holder(&issuer).1,
                connection(3),
                LeasePriority::Normal,
                400,
            ),
            3,
        )
        .expect("client queue")
        .into_decision();
    assert!(
        matches!(client, QueueAdmissionDecision::Queued(_)),
        "{client:?}"
    );
    assert_eq!(
        scheduler.waiting_total(held_by_pause),
        counted + 1,
        "a client entry counts"
    );
    assert_eq!(scheduler.waiting_total(|_| false), queued + 1);
}
