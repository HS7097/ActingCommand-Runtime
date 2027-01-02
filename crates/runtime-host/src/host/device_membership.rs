// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 (since 0.12.197; `contracts/runtime-interface.md`, "Changing one instance while the
//! Runtime runs"; `contracts/device-group.md`, "Handsets of one Android device"): the applications of
//! one phone changed while the Runtime runs. A handset added joins the handsets already on its device
//! (`instance_add.rs`), and one removed leaves them there (`instance_remove.rs`), without a restart.
//!
//! - **Which device it is** is the member → device key map's, the start's: the smallest id of the
//!   members. A change never moves another member's key: a new id smaller than the others' is refused
//!   (`other_instances_affected`), and the member whose id the others are keyed by leaves by a
//!   restart alone (`unsupported_change`). So the device's queue, lease, cooldown, worker, admission
//!   guard and queue-order lock stay the ones they are, under the key they have.
//! - **When.** Whether a device has one member or several decides how each of its runs goes: whether a
//!   session is kept past the lease, whether another member's application is stopped first, to whom a
//!   lease's end hands the device. So the members change only while nobody has the device
//!   ([`HostShared::device_in_use`]), under the device's admission guard, which every grant of the
//!   device waits for or tries, held from before that judgement until the change is made. Otherwise
//!   the change is `instance_not_quiet`, `aliases` the member that has the device, nothing waited for
//!   and nothing changed: no other member is paused, stopped or waited for.
//! - **One session at a time.** A member of several keeps no session past its lease, an instance alone
//!   does. Before a handset joins one that was alone, the session that one kept is closed on a
//!   dedicated lease of its own ([`HostShared::close_kept_sessions`]), the one step of a join that
//!   reaches the device; it opens again at that member's next turn, as in every group. A close that
//!   leaves its resources unconfirmed refuses the join and fences that member, as any such close does:
//!   the one thing a refused change may leave behind.
//! - **The registration of before takes no request any more** ([`HostShared::seal_registrations`]), since
//!   0.12.205 of every change that gives an instance another registration: a phone bound anew, a group
//!   moved, an emulator renumbered, an emulator given up for a phone or back. While its session closes a
//!   request can still join the device's queue, and one can have named the instance and not have reached
//!   the queue yet: a direct run or a Lab operation reads its package between the two, a command writes its
//!   record. So each brings the registration it named its instance by to the queue. The queue is looked at
//!   once more after the close, under the lock every request takes as it queues or is granted there, and the
//!   registration of before is sealed under that same lock: a person's or a client's request either waits
//!   there already and refuses the change, to be served on the device it was asked for, or finds the
//!   registration it named sealed and is denied (`HostShared::check_registration`). None is granted the
//!   device of after on the word of the one before. A claim of the Runtime's own names none: one that
//!   comes after the change goes to the device of after.

use super::failure_scope::Contained;
use super::instance_remove::not_quiet;
use super::resource_close::RetainedClose;
use super::switch::DeviceFront;
use super::*;
use crate::codes::InstanceChangeProblem;
use crate::error::spelled;
use actingcommand_execution_kernel::ExecutionKernelCode;

/// What the last look before a seal asks beside a device nobody holds
/// ([`HostShared::seal_registrations`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LastLook {
    /// A binding a person confirmed: nothing at all waits for the device, no step of its phone is in hand,
    /// and the members leave the phone's two machines with the seal.
    Confirmed,
    /// A phone given up for an emulator: its phone as [`Self::Confirmed`], its queue as
    /// [`Self::Registration`].
    LeavesPhone,
    /// Every other change: nothing of the members waits but the routine entries the quiet of a change lets
    /// wait (a ladder, a startup package). What becomes of a phone's machines is the change's own step.
    Registration,
}

/// Whether `error` is met for want of its instance: the registered set, the backend table or the fact
/// store holds it no more (the last is what a fact written late for it meets first). A step of a
/// handset removed while the step ran fails so, and that alone is no failure of it (`device_link.rs`,
/// `device_state.rs`): any other, a ledger that takes no record among them, goes its usual way.
pub(super) fn for_want_of_instance(error: &RuntimeHostError) -> bool {
    spelled(
        error.code(),
        &[
            RuntimeErrorCode::InstanceUnknown.code(),
            HostCode::BackendSelfcheckInstanceUnregistered.code(),
            HostCode::RuntimeFactInstanceUnknown.code(),
            ExecutionKernelCode::ExecutionInstanceUnknown.code(),
        ],
    )
}

impl HostShared {
    /// Module documentation ("When"): why the device of `members` is not free for a change of
    /// `alias`, one of them or about to be: a member under a realtime takeover, or whose battle runs
    /// out after one (`hold_reason` that hold, `due_at_unix_ms` its deadline), a policy run or a
    /// contained run registered on a member, or a lease of the device, whoever's it is and lapsed or
    /// not. The refusal names the other member it met (`aliases`), or none when it is `alias`'s own.
    /// `None`: nothing has the device, and nothing gets it while the caller holds the device's
    /// admission guard (`_admission`). An entry waiting in the device's queue holds nothing back: it
    /// keeps its place and its member.
    pub(super) fn device_in_use(
        &self,
        alias: &str,
        members: &[(InstanceId, String)],
        _admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let at = HostLocation::ApplyInstanceChange;
        let met = |held: InstanceId| {
            not_quiet(alias).with_aliases(
                members
                    .iter()
                    .filter(|(member, member_alias)| *member == held && member_alias != alias)
                    .map(|(_, member_alias)| member_alias.clone()),
            )
        };
        for (member, member_alias) in members {
            if let Some((hold, due_unix_ms)) = self.realtime_takeover_until(member_alias)? {
                return Ok(Some(met(*member).held_until(hold, due_unix_ms)));
            }
        }
        let ids = members
            .iter()
            .map(|(member, _)| *member)
            .collect::<Vec<_>>();
        if let Some((member, _)) = self.policy_run_of_members(&ids)? {
            return Ok(Some(met(member)));
        }
        let contained = lock(&self.contained_runs, at)?
            .values()
            .map(|control| control.instance_id)
            .find(|member| ids.contains(member));
        if let Some(member) = contained {
            return Ok(Some(met(member)));
        }
        let holder = {
            let scheduler = lock(&self.scheduler, at)?;
            ids.iter()
                .find_map(|member| scheduler.active_lease(*member))
                .map(|lease| lease.token().instance_id())
        };
        Ok(holder.map(met))
    }

    /// The refusal of a change of `alias` while the fence of one of `members` holds their device for a
    /// close of its own not confirmed yet (`ResourceFence::holds_device`): that member's session may
    /// still be open, so nobody else is given the device, and a change of who shares it waits for the
    /// fence's end (`instance_not_quiet`, that member in `aliases` when it is another one, its
    /// `instance_resources_fenced` the cause). `None` when no such fence does.
    pub(super) fn unconfirmed_close_on_device(
        &self,
        alias: &str,
        members: &[(InstanceId, String)],
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        let fences = lock(&self.resource_fences, HostLocation::ApplyInstanceChange)?;
        let held = members.iter().find(|(member, _)| {
            fences
                .get(member)
                .is_some_and(super::resource_fence::ResourceFence::holds_device)
        });
        Ok(held.map(|(member, member_alias)| {
            let fenced = super::resource_fence::resource_fence_error(
                *member,
                RuntimeErrorCode::InvalidRequest,
            );
            not_quiet(alias)
                .with_aliases((member_alias != alias).then(|| member_alias.clone()))
                .caused_by(fenced.outcome())
        }))
    }

    /// Module documentation ("One session at a time"): the sessions the `members` of a device keep,
    /// closed under the device's admission guard (`admission`) for `alias` to join them, each on a
    /// dedicated lease of its own member and recorded as that member's close. `Some`: the refusal of
    /// the change (`instance_not_quiet`, `aliases` the member whose session it is, that failure its
    /// cause), nothing of the change recorded: the close's lease refused, nothing closed, or a close
    /// that leaves its resources unconfirmed, which fences that member as the current rules say. A
    /// close that failed with its resources confirmed released is recorded and the change goes on.
    pub(super) fn close_kept_sessions(
        &self,
        alias: &str,
        members: &[(InstanceId, String)],
        links: &EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let refused = |member: &str, cause: Outcome| {
            Ok(Some(
                not_quiet(alias)
                    .with_aliases([member.to_owned()])
                    .caused_by(cause),
            ))
        };
        for (member, member_alias) in members {
            let closed = self.close_retained_instance_with(
                *member,
                links.clone(),
                false,
                LeaseReleaseReason::SessionClosed,
                false,
                admission,
            )?;
            let close_error = match closed {
                RetainedClose::Ran(Ok(())) => continue,
                RetainedClose::Ran(Err(close_error)) => close_error,
                RetainedClose::LeaseRefused(error) => {
                    return refused(member_alias, error.outcome());
                }
            };
            let Some(unconfirmed) = self.settle_retained_close_failure(
                HostLocation::ApplyInstanceChange,
                *member,
                &close_error,
            )?
            else {
                continue;
            };
            match self.contain_failure(unconfirmed, Some(*member), links.clone())? {
                Contained::Latched(error) => {
                    return Err(RequestFailure::poison_without_terminal(error));
                }
                Contained::Fenced(error) | Contained::Failed(error) => {
                    return refused(member_alias, error.outcome());
                }
            }
        }
        Ok(None)
    }

    /// Module documentation ("The registration of before takes no request any more"): the last refusal of a
    /// change of `alias` that gives `members`, applications of the device `device`, another registration,
    /// and the seal of those they have, in one step under the device's queue-order lock. The caller holds
    /// the device's admission guard and closed the members' sessions before: the close's lease is released
    /// under that lock, so it is never taken here while a close is waited for. `Some`: the refusal
    /// (`instance_not_quiet`), nothing sealed and every registration as it was. `None`: the members are
    /// sealed together, or with `dry_run` could be, and the caller refuses nothing after it.
    pub(super) fn seal_registrations(
        &self,
        device: InstanceId,
        alias: &str,
        members: &[InstanceId],
        look: LastLook,
        dry_run: bool,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let at = HostLocation::ApplyInstanceChange;
        #[cfg(test)]
        self.run_membership_hook_for_test(MembershipPoint::SessionClosed)?;
        let pins = {
            let registered = lock(&self.registered_instances, at)?;
            members
                .iter()
                .map(|id| {
                    registered
                        .get(id)
                        .map(|entry| Arc::clone(&entry.window_registration))
                })
                .collect::<Option<Vec<_>>>()
        };
        let Some(pins) = pins else {
            return Ok(Some(InstanceChangeRefusal::new(
                InstanceChangeProblem::ChecksDisagree,
            )));
        };
        let order_lock = self.queue_order_lock(device)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        {
            let scheduler = lock(&self.scheduler, at)?;
            let waited_for = match look {
                LastLook::Confirmed => scheduler.queued_count(device) != 0,
                LastLook::LeavesPhone | LastLook::Registration => {
                    !members.iter().all(|id| scheduler.instance_is_quiet(*id))
                }
            };
            if waited_for || scheduler.active_lease(device).is_some() {
                return Ok(Some(not_quiet(alias)));
            }
        }
        if pins.iter().any(|pin| pin.get().is_some())
            || self.pending_phone_control(device)?
            || (look != LastLook::Registration
                && !self.phone_members_free_to_leave(members, !dry_run)?)
        {
            return Ok(Some(not_quiet(alias)));
        }
        if !dry_run {
            // Window checks take the registry lock; requests take admission or queue order.
            // Membership cannot change while this request holds the instance change gate.
            let _registered = lock(&self.registered_instances, at)?;
            for pin in pins {
                pin.set(()).map_err(|_| {
                    RuntimeHostError::fatal(
                        HostCode::RuntimeInstanceIdentityMismatch,
                        at,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            }
        }
        Ok(None)
    }

    /// The registered members of `instance_id`'s device, itself among them, each with its alias, in id
    /// order.
    pub(super) fn members_on_device(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
        let members = self.device_members(instance_id);
        Ok(lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .iter()
        .filter(|(member, _)| members.contains(member))
        .map(|(member, instance)| (*member, instance.instance_alias.clone()))
        .collect())
    }

    /// [`Self::members_on_device`] without `instance_id` itself; none for an instance alone on its device.
    pub(super) fn others_on_device(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
        let mut members = self.members_on_device(instance_id)?;
        members.retain(|(member, _)| *member != instance_id);
        Ok(members)
    }

    /// What the order within the device `device` keeps of `instance_id` (`alias`), which left the
    /// `others` on it (`contracts/device-group.md`, "The member in front"): its queue waits, and the
    /// front it was in, not known from here on. The last one left is alone on its device, whose order
    /// has neither a front nor waits, so both are forgotten of it too, as a start holds none. Nothing
    /// for an instance that was alone. The caller holds the policy's lock (`policy`); the fronts' lock
    /// is a leaf.
    pub(super) fn forget_order_of_member(
        &self,
        policy: &mut PolicyHost,
        device: InstanceId,
        (instance_id, alias): (InstanceId, &str),
        others: &[(InstanceId, String)],
    ) -> RuntimeHostResult<()> {
        if others.is_empty() {
            return Ok(());
        }
        policy.forget_queue_waits_of(alias);
        let mut fronts = lock(&self.device_fronts, HostLocation::ApplyInstanceChange)?;
        if let [(_, alone)] = others {
            policy.forget_queue_waits_of(alone);
            fronts.remove(&device);
        } else if fronts.get(&device) == Some(&DeviceFront::Member(instance_id)) {
            fronts.remove(&device);
        }
        Ok(())
    }
}

/// Tests only: a point where a removal meets another thread, at which a test's hook runs once.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MembershipPoint {
    /// A sample pass listed the handsets due, before it pins any of them.
    SampleListed,
    /// A device was sampled and its members' changes made, none of them written yet.
    SampleTaken,
    /// A list gave the watch work, before it pins any handset.
    LinksListed,
    /// An offline handset's one reconnect is about to reach the provider.
    Reconnecting,
    /// The instance removed left the registered set and the instance table; its pause, its fence and the
    /// other maps still hold it.
    LeftTheTable,
    /// A lease's end asks whether its session is kept (`HostShared::keeps_device_session`), about to
    /// resolve a registered instance.
    SessionKeptAsked,
    /// A person's or a client's request named its instance and made ready what it does, before it meets the
    /// device's admission guard or its queue.
    LeaseAsked,
    /// The sessions of a change that gives its instances other registrations are closed, before the last
    /// look at the device's queue.
    SessionClosed,
}

/// Tests only: the hook armed for each point.
#[cfg(test)]
pub(super) type MembershipHooks = BTreeMap<MembershipPoint, Box<dyn FnOnce() + Send>>;

#[cfg(test)]
impl HostShared {
    /// Runs the hook armed for `point`, once; nothing when none is.
    pub(super) fn run_membership_hook_for_test(
        &self,
        point: MembershipPoint,
    ) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.membership_hooks_for_test,
            HostLocation::ApplyInstanceChange,
        )?
        .remove(&point);
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// `hook` runs once, when a thread next reaches `point`.
    pub(crate) fn run_at_membership_point_for_test(
        &self,
        point: MembershipPoint,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        lock(&self.shared_ref(at)?.membership_hooks_for_test, at)?.insert(point, hook);
        Ok(())
    }

    /// The sweep's pump of `instance_id` alone, registered or not.
    pub(crate) fn pump_for_test(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::PumpInstanceQueue)?
            .pump(instance_id)
    }

    /// Whether some thread holds the registered set, so that no instance comes or goes now.
    pub(crate) fn registered_set_is_held_for_test(&self) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(HostLocation::ReadInstanceRegistry)?;
        Ok(matches!(
            shared.registered_instances.try_lock(),
            Err(TryLockError::WouldBlock)
        ))
    }

    /// The three decisions of the availability of `instance_id` a step may still ask for once its
    /// instance is gone: made again, withheld, and its self-check's facts dropped.
    pub(crate) fn decide_availability_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ApplyInstanceChange)?;
        shared.regate_policy_instance_availability(instance_id)?;
        shared.withhold_policy_instance_availability(instance_id)?;
        shared.invalidate_backend_selfcheck_facts(instance_id)
    }
}
