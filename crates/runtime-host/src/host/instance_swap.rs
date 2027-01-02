// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513, an application between an emulator and a phone (since 0.12.201;
//! `contracts/runtime-interface.md`, "An emulator and a phone"): what the change of one instance's entry
//! that moves it from an emulator its entry names to a phone it has to itself, or back, does beside a
//! change of the emulator (`instance_edit.rs`, whose apply it goes through in every step). The standard is
//! a start of the applied files: what the Runtime holds of the instance afterwards is what such a start
//! would hold of it, and of every other instance what it held.
//!
//! - **What is one** (`HostShared::device_swap`, a dry run's question too). The entry's `device` differs;
//!   the instance the Runtime holds is on an emulator the discovery found (or left without one by the
//!   start) and the file makes it a phone's, or it is a phone's and the file binds it by discovery. Every
//!   member of its entry is taken with it but its id and its group
//!   ([`actingcommand_contract::swap_member_change`]). Everything else that changes `device`, a phone for
//!   another phone and an emulator that gives its address among it, is a restart's.
//! - **What refuses it**: what refuses another emulator, before anything is recorded or forgotten
//!   (`instance_edit.rs`, "Quiet", "The emulator"), and `unsupported_change` for a phone the Runtime holds
//!   bound to nothing, one the private binding file binds to nothing ([`off_the_other_kind`]), and an
//!   instance in a device group. A pause with a deadline is `instance_not_quiet` even at `released`.
//!   Adding the first discovery binding or removing the last changes the subsystems (`subsystems_changed`).
//! - **The phone it leaves** (`HostShared::phone_free_to_leave`): a sample or a link action in flight
//!   refuses the swap. Checked again after the close, with the exit from both machines in the same
//!   critical section, as the registration before is sealed (`HostShared::seal_registrations`, since
//!   0.12.205, both ways). A late refusal can leave the idle session closed but keeps both memberships.
//! - **The facts of the device before** (`HostShared::invalidate_facts_of_device_before`), before the
//!   configuration facts: every fact that says what the device was like, `device.system` and
//!   `device.bound` among them, by which the Lab shows an instance as a phone's. A start does the same of
//!   an instance its file gave another kind of device or another device system than the configuration
//!   facts before it name (`HostShared::drop_facts_of_exchanged_devices`): so a start after an apply that
//!   stopped halfway, and the restart path of the same change, end where the apply does.
//! - **Memory** (`HostShared::settle_on_other_device`, after the registration, the record and the backends
//!   in effect are the file's): all the Runtime keeps in memory alone of the device before and of the
//!   troubles the instance had there ([`HostShared::forget_device_of_instance`], what a removal forgets
//!   of it), its fence before its ladders, which would else hand it to a person; a preparation of the
//!   device before still owed; the idle planner's memory but for a sleep and its wake
//!   ([`crate::idle_action::IdlePlanner::device_changed`]). No failure starts a ladder until the new
//!   device's backends opened once. Its availability is withheld as that of an instance not checked yet.
//!   Kept, by its alias: its pause, a startup package its pause holds back in the queue, its readings, its
//!   goals, its calibration, its display rule, its row of the policy.
//! - **The phone it takes**: an Android phone joins the device-state machine as an added one does, before
//!   anything can run on it, and, with the configuration's gate and the admission guard let go, the
//!   device-link watch (`HostShared::join_or_end_device_watch`): the first phone opens the watch, another
//!   one relists it, no other phone's link moved; the last one left ends it. An iOS phone, which no watch
//!   sees, has its two facts recorded. Nothing is opened on it: the instance is paused, and the reconnect
//!   of its pause's end prepares it, as an added one.

use super::*;
use crate::codes::{ConfigHostLocation, InstanceChangeProblem};
use actingcommand_contract::{
    DEVICE_MEMBER, DeviceSystem, config_parameter_fact_section, config_parameters_fact_key,
};
use actingcommand_runtime_config::{DEVICE_KIND, DEVICE_KIND_HANDSET, DEVICE_SYSTEM, instance_key};

/// Work using a handset, under the lock of the machine that issued it. Workers keep only
/// the ticket, never the lock. A member that leaves and rejoins while an older step is still
/// finishing does not lose that step's ticket. No history is kept: only in-flight work and
/// the last batch's weak references, pruned when the next ticket is issued.
#[derive(Default)]
pub(super) struct PhoneWork(BTreeMap<InstanceId, std::sync::Weak<()>>);

impl PhoneWork {
    pub(super) fn enter(&mut self, instance_id: InstanceId) -> Arc<()> {
        if let Some(ticket) = self.0.get(&instance_id).and_then(std::sync::Weak::upgrade) {
            return ticket;
        }
        self.0.retain(|_, ticket| ticket.strong_count() != 0);
        let ticket = Arc::new(());
        self.0.insert(instance_id, Arc::downgrade(&ticket));
        ticket
    }

    fn busy(&self, instance_id: InstanceId) -> bool {
        self.0
            .get(&instance_id)
            .is_some_and(|ticket| ticket.strong_count() != 0)
    }
}

/// The phone's side of an instance that changes its kind of device (module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeviceSwap {
    /// From an emulator to a phone of this device system.
    ToPhone(DeviceSystem),
    /// From a phone of this device system to an emulator.
    FromPhone(DeviceSystem),
}

/// The kind of device an entry declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeclaredDevice {
    Phone(DeviceSystem),
    /// An emulator, however its entry says so, or a fixture.
    NoPhone,
}

/// The kind of device the configuration rows `rows` of the instance `id` declare; `None` for a value that
/// is no rows, or none at all, which says nothing of it.
fn declared_device(rows: &ContractFactValue, id: &str) -> Option<DeclaredDevice> {
    let ContractFactValue::RecordList(rows) = rows else {
        return None;
    };
    if rows.is_empty() {
        return None;
    }
    let says = |member: &str, word: &str| {
        let key = FactScalar::String(instance_key(id, member));
        let word = FactScalar::String(word.to_owned());
        rows.iter()
            .any(|row| row.get("key") == Some(&key) && row.get("value") == Some(&word))
    };
    Some(if !says(DEVICE_KIND, DEVICE_KIND_HANDSET) {
        DeclaredDevice::NoPhone
    } else if says(DEVICE_SYSTEM, DeviceSystem::Ios.as_str()) {
        DeclaredDevice::Phone(DeviceSystem::Ios)
    } else {
        DeclaredDevice::Phone(DeviceSystem::Android)
    })
}

/// [`declared_device`] of `manifest`'s rows of the instance `id`.
fn device_of_manifest(manifest: &RuntimeConfigManifest, id: &str) -> Option<DeclaredDevice> {
    let key = instance_key(id, DEVICE_KIND);
    let rows = manifest.parameter_section_fact_record(
        config_parameter_fact_section(&key),
        0,
        OriginModule::Runtime,
    );
    declared_device(&rows.value, id)
}

/// Module documentation ("What refuses it"): the refusal of a registration the file's entry gives `alias`
/// that is not one of the device `swap` goes to: a phone bound to nothing, or of the other device system,
/// or no emulator the discovery found. `None` when it is.
pub(super) fn off_the_other_kind(
    swap: DeviceSwap,
    alias: &str,
    registered: &RegisteredInstance,
) -> Option<InstanceChangeRefusal> {
    let phone = super::instance_rebind::handset_of(registered);
    let there = match swap {
        DeviceSwap::ToPhone(system) => phone == Some((system, true)),
        DeviceSwap::FromPhone(_) => phone.is_none() && finds_its_emulator(registered),
    };
    (!there).then(|| {
        InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).with_alias(alias)
    })
}

impl HostShared {
    /// Module documentation ("What is one"): the swap `candidate` makes of the instance the Runtime holds
    /// as `alias` under `instance_id`; `None` for any other change.
    pub(super) fn device_swap(
        &self,
        candidate: &ReassembledCandidate,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<DeviceSwap>> {
        if !candidate.changes(DEVICE_MEMBER) {
            return Ok(None);
        }
        let id = crate::failure_identity::identifier_text(&instance_id);
        let becomes = device_of_manifest(&candidate.manifest, &id);
        let registered = lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?;
        let Some(held) = registered
            .get(&instance_id)
            .filter(|instance| instance.instance_alias == alias)
        else {
            return Ok(None);
        };
        Ok(match (held.handset_system(), becomes) {
            (None, Some(DeclaredDevice::Phone(system))) if finds_its_emulator(held) => {
                Some(DeviceSwap::ToPhone(system))
            }
            (Some(system), Some(DeclaredDevice::NoPhone) | None)
                if candidate.discovery_bound.contains(&instance_id) =>
            {
                Some(DeviceSwap::FromPhone(system))
            }
            _ => None,
        })
    }

    /// The check before the close, under admission: nobody works on the phone. The last check
    /// (`HostShared::seal_registrations`) asks it again and makes the exit. An iOS phone belongs
    /// to neither machine.
    pub(super) fn phone_free_to_leave(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        self.phone_members_free_to_leave(&[instance_id], false)
    }

    /// Under admission, take the link and sample locks in this order for the two checks and
    /// (only on the last check) the exit. Never wait for work, close a session or join a reader
    /// under these locks.
    /// One sample can cover several applications. Check every ticket before removing even
    /// one member, and keep both locks from the first check through the last removal.
    pub(super) fn phone_members_free_to_leave(
        &self,
        members: &[InstanceId],
        leave: bool,
    ) -> RuntimeHostResult<bool> {
        let at = HostLocation::ApplyInstanceChange;
        let mut links = lock(&self.device_links, at)?;
        let mut states = lock(&self.device_states, at)?;
        if members
            .iter()
            .any(|id| links.working.busy(*id) || states.sampling.busy(*id))
        {
            return Ok(false);
        }
        if leave {
            for id in members {
                links.leave_for_swap(*id);
                states.leave_for_swap(*id);
            }
        }
        Ok(true)
    }

    /// Module documentation ("Memory", and of "The phone it takes" the device-state machine): `instance_id`
    /// (`alias`) is registered on the device `swap` went to; its session was closed before, nothing of it
    /// runs and its ladders were cancelled.
    pub(super) fn settle_on_other_device(
        &self,
        swap: DeviceSwap,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        self.forget_device_of_instance(instance_id, alias)?;
        // A raised level can outlive the workload that raised it on the previous device.
        lock(&self.performance_control, at)?.forget_instance(alias);
        lock(&self.start_preparations_held, at)?.remove(&instance_id);
        // Forgotten with the counts just above.
        self.await_first_backend_open(instance_id)?;
        lock(&self.idle, at)?.device_changed(alias);
        self.withhold_policy_instance_availability(instance_id)?;
        if swap == DeviceSwap::ToPhone(DeviceSystem::Android) {
            super::device_state::add_handset(&self.own_host()?, instance_id, alias)?;
        }
        Ok(())
    }

    /// Module documentation ("The phone it takes"): the device-link watch once `swap` of `instance_id`
    /// (`alias`) is in effect, and an iOS phone's two facts. The caller holds neither the admission guard
    /// nor the configuration's gate, which the watch's reader may wait for.
    pub(super) fn join_or_end_device_watch(
        &self,
        swap: DeviceSwap,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        match swap {
            DeviceSwap::ToPhone(DeviceSystem::Android) => {
                super::device_link::add_handset(&self.own_host()?, instance_id, alias)
            }
            DeviceSwap::ToPhone(DeviceSystem::Ios) => super::device_link::record_ios_handsets(self),
            DeviceSwap::FromPhone(DeviceSystem::Android) => {
                super::device_link::end_watch_without_handsets(self)
            }
            DeviceSwap::FromPhone(DeviceSystem::Ios) => Ok(()),
        }
    }

    /// Module documentation ("The facts of the device before"), at a start: each registered instance whose
    /// kind of device or device system in `manifest` is not the one the configuration facts the last start
    /// or change recorded of it declare has the facts of its device before dropped. The caller records
    /// `manifest`'s rows after it. An instance either says nothing of keeps its facts.
    pub(super) fn drop_facts_of_exchanged_devices(
        &self,
        manifest: &RuntimeConfigManifest,
    ) -> RuntimeHostResult<()> {
        let at = ConfigHostLocation::ReadRuntimeConfig;
        let registered = lock(&self.registered_instances, at)?
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for instance_id in registered {
            let id = crate::failure_identity::identifier_text(&instance_id);
            let kind = instance_key(&id, DEVICE_KIND);
            let recorded = lock(&self.runtime_facts, at)?
                .get(
                    &RuntimeFactScope::Runtime,
                    &config_parameters_fact_key(config_parameter_fact_section(&kind)),
                )
                .and_then(|record| declared_device(&record.value, &id));
            if let (Some(was), Some(is)) = (recorded, device_of_manifest(manifest, &id))
                && was != is
            {
                self.invalidate_facts_of_device_before(instance_id)?;
            }
        }
        Ok(())
    }

    /// The host as a machine that spawns its own threads takes it.
    pub(super) fn own_host(&self) -> RuntimeHostResult<Arc<HostShared>> {
        self.own_handle
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })
    }
}

/// Whether the discovery finds the emulator of `instance`: one it found, or one the start did not find.
fn finds_its_emulator(instance: &RegisteredInstance) -> bool {
    instance.unresolved_emulator().is_some()
        || instance
            .adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
            .is_some()
}
