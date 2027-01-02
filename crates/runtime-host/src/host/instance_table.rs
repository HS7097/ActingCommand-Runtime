// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-0 (the coordinator's shape for changing instances while the Runtime runs; this
//! first slice changes no behaviour): the instance table. One record per registered instance of
//! what the configuration gives it, which only an applied change of the file changes: its startup
//! package, whether the daemon starts its emulator (`start_emulator`), its stuck-recovery
//! settings, its admitted default resource package, its device key and the `device_group` it
//! names, whether its entry declares `start_paused`, and its place in the configuration file.
//!
//! - **One entry per instance at the start.** The start admits each registered instance once, in
//!   id order, through [`HostShared::admit_instance_on_start`]: its record into the table and its
//!   registration into the registered set, where the start set each separate map once before;
//!   [`HostShared::end_instance_admission_on_start`] then ends the start's admission. The
//!   admission records nothing in the ledger, so the start's records and their order are as they
//!   were. Workflow #513 B1-1b: an instance added while the Runtime runs is admitted once after
//!   that, by [`HostShared::admit_instance_live`], with the same record of one instance. Workflow
//!   #513 B1-4: an instance whose entry changed while the Runtime runs has its record replaced
//!   ([`HostShared::replace_instance_record_live`]) by the one a start of the changed file gives it.
//! - **A short lock, and a leaf.** The table is behind one lock under which nothing else is taken:
//!   every reader copies what it reads and lets the lock go at once. It may be taken under any
//!   other lock of the host; no path holds it while it takes another.
//! - **Configuration order.** A record carries its place in the configuration file
//!   (`RuntimeHostConfig::with_instance_order`); what the host keeps in configuration order (the
//!   configured emulator starts) is ordered by it. A host given no order places the instances
//!   whose emulator it starts first, in the order it was given them, then the others by alias.
//! - **Read before the admission ended.** The startup packages, the configured emulator starts and
//!   the stuck-recovery settings fail `runtime_component_not_prepared` until the start's admission
//!   ended, as their reads did before the start prepared them. The device keys, the group names,
//!   the resource packages and the instances that declare `start_paused` answer for an instance
//!   the table does not hold as for one the configuration gives none.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::{InstanceResourcePackage, InstanceStuckRecovery};

/// What the configuration gives one registered instance (module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstanceRecord {
    pub(crate) instance_alias: String,
    /// The instance's place in the configuration file (module documentation).
    pub(crate) file_position: usize,
    pub(crate) startup_package: Option<ContainedTaskRequest>,
    /// Whether the daemon starts the instance's emulator at its start (`start_emulator`).
    pub(crate) emulator_autostart: bool,
    /// The stuck-recovery settings the configuration resolves for the instance; `None` takes the
    /// `recovery_ladder` section's.
    pub(crate) stuck_recovery: Option<InstanceStuckRecovery>,
    /// The admitted default resource package (status only).
    pub(crate) resource_package: Option<InstanceResourcePackage>,
    /// Its device group's smallest member id, its own id when it is alone on its device.
    pub(crate) device_key: InstanceId,
    /// The `device_group` its entry names, if any.
    pub(crate) device_group_name: Option<String>,
    /// Whether its entry declares `start_paused` `true`.
    pub(crate) start_paused: bool,
}

/// The table (module documentation).
#[derive(Default)]
pub(super) struct InstanceTable {
    /// Whether the start's admission ended.
    admitted: bool,
    records: BTreeMap<InstanceId, InstanceRecord>,
}

impl InstanceTable {
    /// The records once the start's admission ended; before, `runtime_component_not_prepared`.
    fn admitted_records(&self) -> RuntimeHostResult<&BTreeMap<InstanceId, InstanceRecord>> {
        if self.admitted {
            Ok(&self.records)
        } else {
            Err(RuntimeHostError::fatal(
                HostCode::RuntimeComponentNotPrepared,
                HostLocation::AccessPreparedRuntime,
                RuntimeErrorCode::RuntimeHalted,
            ))
        }
    }

    /// The device key of `instance_id`: its record's, its own id without one.
    pub(super) fn device_key(&self, instance_id: InstanceId) -> InstanceId {
        self.records
            .get(&instance_id)
            .map_or(instance_id, |record| record.device_key)
    }

    /// Every instance whose record names `device` as its device key, in id order.
    pub(super) fn device_members(&self, device: InstanceId) -> BTreeSet<InstanceId> {
        self.records
            .iter()
            .filter(|(_, record)| record.device_key == device)
            .map(|(member, _)| *member)
            .collect()
    }
}

/// What the start's configuration gives the registered instances, resolved against them, from
/// which the start takes each instance's record.
pub(super) struct StartInstanceSettings<'a> {
    pub(super) file_positions: BTreeMap<InstanceId, usize>,
    pub(super) startup_packages: BTreeMap<InstanceId, ContainedTaskRequest>,
    pub(super) emulator_autostart: Vec<(InstanceId, String)>,
    pub(super) stuck_recovery: BTreeMap<InstanceId, InstanceStuckRecovery>,
    pub(super) resource_packages: &'a BTreeMap<String, InstanceResourcePackage>,
    pub(super) device_keys: &'a BTreeMap<InstanceId, InstanceId>,
    pub(super) device_group_names: &'a BTreeMap<String, String>,
    pub(super) start_paused: &'a BTreeSet<InstanceId>,
}

impl StartInstanceSettings<'_> {
    /// The record of the registered `instance`.
    pub(super) fn record_of(&self, instance: &RegisteredInstance) -> InstanceRecord {
        let instance_id = instance.instance_id();
        InstanceRecord {
            instance_alias: instance.instance_alias.clone(),
            file_position: self
                .file_positions
                .get(&instance_id)
                .copied()
                .unwrap_or(usize::MAX),
            startup_package: self.startup_packages.get(&instance_id).cloned(),
            emulator_autostart: self
                .emulator_autostart
                .iter()
                .any(|(configured, _)| *configured == instance_id),
            stuck_recovery: self.stuck_recovery.get(&instance_id).copied(),
            resource_package: self
                .resource_packages
                .get(&instance.instance_alias)
                .cloned(),
            device_key: self
                .device_keys
                .get(&instance_id)
                .copied()
                .unwrap_or(instance_id),
            device_group_name: self
                .device_group_names
                .get(&instance.instance_alias)
                .cloned(),
            start_paused: self.start_paused.contains(&instance_id),
        }
    }
}

/// Each registered instance's place in the configuration file (module documentation): its place
/// in `instance_order` when the host was given one, otherwise in `emulator_autostart`; then, by
/// alias, each instance that order does not name.
pub(super) fn file_positions(
    instance_order: &[String],
    emulator_autostart: &[String],
    registered: &BTreeMap<InstanceId, RegisteredInstance>,
) -> BTreeMap<InstanceId, usize> {
    let order = if instance_order.is_empty() {
        emulator_autostart
    } else {
        instance_order
    };
    let mut positions = BTreeMap::new();
    let mut unnamed = Vec::new();
    for instance in registered.values() {
        match order
            .iter()
            .position(|alias| *alias == instance.instance_alias)
        {
            Some(position) => {
                positions.insert(instance.instance_id(), position);
            }
            None => unnamed.push((instance.instance_alias.as_str(), instance.instance_id())),
        }
    }
    unnamed.sort_unstable();
    for (rank, (_, instance_id)) in unnamed.into_iter().enumerate() {
        positions.insert(instance_id, order.len().saturating_add(rank));
    }
    positions
}

/// A second admission after the start's admission ended, or a second end of it.
fn admission_ended() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::RuntimeComponentAlreadyPrepared,
        HostLocation::PrepareRuntime,
        RuntimeErrorCode::RuntimeHalted,
    )
}

/// An instance id admitted twice, as the start's own registry refuses one.
fn duplicate_instance_id() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::DuplicateRuntimeInstanceId,
        HostLocation::InitializeRuntimeInstanceRegistry,
        RuntimeErrorCode::RuntimeHalted,
    )
}

impl HostShared {
    /// The table under its lock, held only to copy out of it (module documentation).
    fn instance_table(
        &self,
        at: impl Into<Location>,
    ) -> RuntimeHostResult<MutexGuard<'_, InstanceTable>> {
        lock(&self.instance_table, at)
    }

    /// The table for the reads that cannot fail (the device keys and members). The table is
    /// changed only by the start's admission, which moves plain values in, so a panic cannot leave
    /// a record half-written: a poisoned table is read as it is here, and the next read that can
    /// fail reports the poison.
    pub(super) fn instance_table_unfailing(&self) -> MutexGuard<'_, InstanceTable> {
        self.instance_table
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Workflow #513 B1-0 (module documentation): the start's admission of one registered
    /// instance, its record into the table and then its registration into the registered set. An
    /// id the start admitted already is `duplicate_runtime_instance_id`; an admission after the
    /// start's admission ended is `runtime_component_already_prepared`. Nothing is recorded.
    pub(super) fn admit_instance_on_start(
        &self,
        instance: RegisteredInstance,
        record: InstanceRecord,
    ) -> RuntimeHostResult<()> {
        let instance_id = instance.instance_id();
        {
            let mut table = self.instance_table(HostLocation::PrepareRegisteredInstances)?;
            if table.admitted {
                return Err(admission_ended());
            }
            if table.records.insert(instance_id, record).is_some() {
                return Err(duplicate_instance_id());
            }
        }
        if lock(
            &self.registered_instances,
            HostLocation::PrepareRegisteredInstances,
        )?
        .insert(instance_id, instance)
        .is_some()
        {
            return Err(duplicate_instance_id());
        }
        Ok(())
    }

    /// Workflow #513 B1-1b (`instance_add.rs`): the admission of one instance added while the
    /// Runtime runs, after the start's admission ended. The caller holds the policy's lock
    /// (`policy`); under it the policy inputs' and then the registered set's (lock order `policy`
    /// -> `policy_inputs` -> `registered_instances`, the instance table and the backend table's
    /// map leaves under them, all let go on return): its backend registered (`staged`, into
    /// `registry`), its record into the table and its registration into the registered set, by
    /// the start's step for one instance, and the policy inputs replaced by `policy_inputs`, the
    /// applied file's; the remedy table, with its variable table, is marked to be built again by
    /// the next evaluation over the instances those inputs name (the coordinator's ruling). An
    /// evaluation reads the inputs and the registered set under the policy's lock, so it sees both
    /// before the change or both after it. An alias or id already registered, and an admission
    /// before the start's ended, are the Runtime's own failures. Nothing is recorded.
    pub(super) fn admit_instance_live(
        &self,
        policy: &mut PolicyHost,
        instance: RegisteredInstance,
        record: InstanceRecord,
        staged: crate::StagedInstance,
        registry: &dyn crate::InstanceRegistry,
        policy_inputs: Option<PolicyInputSnapshot>,
    ) -> RuntimeHostResult<()> {
        let instance_id = instance.instance_id();
        let mut inputs = lock(
            &self.policy_inputs,
            HostLocation::PrepareRegisteredInstances,
        )?;
        let mut registered = lock(
            &self.registered_instances,
            HostLocation::PrepareRegisteredInstances,
        )?;
        if registered.contains_key(&instance_id)
            || registered
                .values()
                .any(|known| known.instance_alias == instance.instance_alias)
        {
            return Err(duplicate_instance_id());
        }
        {
            let table = self.instance_table(HostLocation::PrepareRegisteredInstances)?;
            if !table.admitted {
                return Err(RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::AccessPreparedRuntime,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            if table.records.contains_key(&instance_id) {
                return Err(duplicate_instance_id());
            }
        }
        registry.register_staged(staged)?;
        self.instance_table(HostLocation::PrepareRegisteredInstances)?
            .records
            .insert(instance_id, record);
        registered.insert(instance_id, instance);
        if let Some(applied) = &policy_inputs {
            policy.note_instances_changed(&applied.facts().instances);
        }
        *inputs = policy_inputs;
        Ok(())
    }

    /// Workflow #513 B1-3a (`instance_remove.rs`): the retirement of one instance removed while
    /// the Runtime runs, the reverse of [`Self::admit_instance_live`]. The caller holds the
    /// policy's lock (`policy`); under it the policy inputs' and then the registered set's (lock
    /// order `policy` -> `policy_inputs` -> `registered_instances`, the instance table and the
    /// backend table's map leaves under them, all let go on return): its backend entry retired
    /// from `registry`, its registration out of the registered set and its record out of the
    /// table, the place of each record left numbered again by the applied file's order
    /// (`instance_order`, `emulator_autostart`) as a start of that file numbers it (the
    /// coordinator's ruling: numbering again is no change of another instance), and the policy
    /// inputs replaced by `policy_inputs`, the applied file's; the remedy table, with its variable
    /// table, is marked to be built again by the next evaluation over the instances those inputs
    /// name. An evaluation reads the inputs and the registered set under the policy's lock, so it
    /// sees both before the change or both after it. An instance the registered set or the table
    /// does not hold, and a retirement before the start's admission ended, are the Runtime's own
    /// failures. Nothing is recorded.
    pub(super) fn retire_instance_live(
        &self,
        policy: &mut PolicyHost,
        instance_id: InstanceId,
        registry: &dyn crate::InstanceRegistry,
        order: (&[String], &[String]),
        policy_inputs: Option<PolicyInputSnapshot>,
    ) -> RuntimeHostResult<()> {
        let (instance_order, emulator_autostart) = order;
        let mut inputs = lock(
            &self.policy_inputs,
            HostLocation::PrepareRegisteredInstances,
        )?;
        let mut registered = lock(
            &self.registered_instances,
            HostLocation::PrepareRegisteredInstances,
        )?;
        let not_held = || {
            RuntimeHostError::fatal(
                HostCode::RuntimeInstanceIdentityMismatch,
                HostLocation::PrepareRegisteredInstances,
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        let alias = registered
            .get(&instance_id)
            .map(|known| known.instance_alias.clone())
            .ok_or_else(not_held)?;
        {
            let table = self.instance_table(HostLocation::PrepareRegisteredInstances)?;
            if !table.admitted || !table.records.contains_key(&instance_id) {
                return Err(not_held());
            }
        }
        registry.retire_registered(&alias, instance_id)?;
        registered.remove(&instance_id);
        {
            let positions = file_positions(instance_order, emulator_autostart, &registered);
            let mut table = self.instance_table(HostLocation::PrepareRegisteredInstances)?;
            table.records.remove(&instance_id);
            for (kept, record) in &mut table.records {
                if let Some(position) = positions.get(kept) {
                    record.file_position = *position;
                }
            }
        }
        if let Some(applied) = &policy_inputs {
            policy.note_instances_changed(&applied.facts().instances);
        }
        *inputs = policy_inputs;
        Ok(())
    }

    /// Workflow #513 B1-4 (`instance_edit.rs`): the record of one registered instance replaced by
    /// `record`, the one a start of the applied file gives it, in one move under the table's lock.
    /// Its registration, its device key and every other record stay. An instance the table does not
    /// hold under that alias and device key, and a replacement before the start's admission ended,
    /// are the Runtime's own failures. Nothing is recorded.
    pub(super) fn replace_instance_record_live(
        &self,
        instance_id: InstanceId,
        record: InstanceRecord,
    ) -> RuntimeHostResult<()> {
        let mut table = self.instance_table(HostLocation::ApplyInstanceChange)?;
        let admitted = table.admitted;
        match table.records.get_mut(&instance_id) {
            Some(held)
                if admitted
                    && held.instance_alias == record.instance_alias
                    && held.device_key == record.device_key =>
            {
                *held = record;
                Ok(())
            }
            _ => Err(RuntimeHostError::fatal(
                HostCode::RuntimeInstanceIdentityMismatch,
                HostLocation::ApplyInstanceChange,
                RuntimeErrorCode::RuntimeHalted,
            )),
        }
    }

    /// Workflow #513, an emulator renumbered (since 0.12.200; `instance_edit.rs`): the registration of an
    /// instance the Runtime holds replaced by `instance`, the one a start of the applied file gives it,
    /// in the backend table (`staged`, into `registry`) and here together, under the registered set's
    /// lock, as an observed endpoint is bound (`HostShared::bind_observed_endpoint`): a reader that
    /// checks an instance under that lock never has the one without the other. The caller holds the
    /// instance's admission guard, its session was closed before, and the registration held was sealed
    /// (since 0.12.205; `HostShared::seal_registrations`), so that no request waits on its word. An
    /// instance the registered set holds unsealed, and one it or the backend table does not hold under
    /// that alias and id, are the Runtime's own failure. Nothing is recorded or opened.
    pub(super) fn replace_instance_registration_live(
        &self,
        instance: RegisteredInstance,
        staged: crate::StagedInstance,
        registry: &dyn crate::InstanceRegistry,
    ) -> RuntimeHostResult<()> {
        let mut registered = lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?;
        let held = registered
            .get_mut(&instance.instance_id())
            .filter(|held| {
                held.instance_alias == instance.instance_alias
                    && held.window_registration.get().is_some()
            })
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::RuntimeInstanceIdentityMismatch,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        registry.replace_registered(staged)?;
        *held = instance;
        Ok(())
    }

    /// A binding-only change keeps the original instances, their positions and device keys.
    /// In particular, a group of one is distinct from an instance with no group.
    pub(super) fn binding_layout_matches(
        &self,
        candidate: &RuntimeHostConfig,
    ) -> RuntimeHostResult<bool> {
        let table = self.instance_table(HostLocation::ApplyInstanceChange)?;
        let records = table.admitted_records()?;
        Ok(records.len() == candidate.instance_order.len()
            && records.len() == candidate.device_keys.len()
            && records.iter().all(|(id, record)| {
                candidate.instance_order.get(record.file_position) == Some(&record.instance_alias)
                    && candidate.device_keys.get(id) == Some(&record.device_key)
                    && candidate.device_group_names.get(&record.instance_alias)
                        == record.device_group_name.as_ref()
            }))
    }

    /// A group keeps its scheduler keys and instance records. Hold the same registry lock as
    /// Status and the adb gate until both tables have switched to the complete replacement.
    pub(super) fn replace_phone_group(
        &self,
        registry: &dyn crate::InstanceRegistry,
        staged: &[crate::StagedInstance],
        replacements: Vec<RegisteredInstance>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        let mut registered = lock(&self.registered_instances, at)?;
        if replacements.len() != staged.len()
            || !replacements.iter().zip(staged).all(|(next, entry)| {
                next.instance_id == entry.instance_id()
                    && next.instance_alias == entry.alias()
                    && registered.get(&next.instance_id).is_some_and(|before| {
                        before.instance_alias == next.instance_alias
                            && before.window_registration.get().is_some()
                    })
            })
        {
            return Err(RuntimeHostError::fatal(
                HostCode::RuntimeInstanceIdentityMismatch,
                at,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        registry.replace_registered_group(staged, false)?;
        for next in replacements {
            registered.insert(next.instance_id, next);
        }
        Ok(())
    }

    /// Workflow #513 B1-3a: whether `instance_id` is a member of a device group: its entry names a
    /// `device_group`, its device key is another instance's id, or another instance keys its
    /// device.
    pub(super) fn in_device_group(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        let table = self.instance_table(HostLocation::ApplyInstanceChange)?;
        let named = table.records.get(&instance_id).is_some_and(|record| {
            record.device_group_name.is_some() || record.device_key != instance_id
        });
        Ok(named || table.device_members(table.device_key(instance_id)).len() > 1)
    }

    /// Workflow #513 B1-0: the end of the start's admission, once every registered instance was
    /// admitted; from here on the start's settings are read from the table.
    pub(super) fn end_instance_admission_on_start(&self) -> RuntimeHostResult<()> {
        let mut table = self.instance_table(HostLocation::PrepareRuntime)?;
        if table.admitted {
            return Err(admission_ended());
        }
        table.admitted = true;
        Ok(())
    }

    /// Slice #316-B3: the startup packages, by registered instance.
    pub(super) fn startup_packages(
        &self,
    ) -> RuntimeHostResult<BTreeMap<InstanceId, ContainedTaskRequest>> {
        Ok(self
            .instance_table(HostLocation::AccessPreparedRuntime)?
            .admitted_records()?
            .iter()
            .filter_map(|(instance_id, record)| {
                record
                    .startup_package
                    .clone()
                    .map(|request| (*instance_id, request))
            })
            .collect())
    }

    /// Workflow #513 B1-1a: the startup package of `instance_id` alone, `None` without one; before
    /// the start's admission ended `runtime_component_not_prepared`, as [`Self::startup_packages`].
    pub(super) fn startup_package(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<ContainedTaskRequest>> {
        Ok(self
            .instance_table(HostLocation::AccessPreparedRuntime)?
            .admitted_records()?
            .get(&instance_id)
            .and_then(|record| record.startup_package.clone()))
    }

    /// Workflow #513 B1-1a: whether `instance_id` has a startup package, copying nothing; before
    /// the start's admission ended `runtime_component_not_prepared`, as [`Self::startup_packages`].
    pub(super) fn has_startup_package(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(self
            .instance_table(HostLocation::AccessPreparedRuntime)?
            .admitted_records()?
            .get(&instance_id)
            .is_some_and(|record| record.startup_package.is_some()))
    }

    /// Workflow #386 SR-4a3: the response deadline of `instance_id`'s startup package; `None`
    /// without one, and before the start's admission ended, as the blackout silence read it before
    /// the start prepared the packages.
    pub(super) fn startup_package_deadline_ms(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<u64>> {
        let table = self.instance_table(HostLocation::AccessPreparedRuntime)?;
        if !table.admitted {
            return Ok(None);
        }
        Ok(table
            .records
            .get(&instance_id)
            .and_then(|record| record.startup_package.as_ref())
            .map(ContainedTaskRequest::response_deadline_ms))
    }

    /// Slice #316-B4: the stuck-recovery settings the configuration resolves, by registered
    /// instance (absent: the `recovery_ladder` section's).
    pub(super) fn stuck_recovery(
        &self,
    ) -> RuntimeHostResult<BTreeMap<InstanceId, InstanceStuckRecovery>> {
        Ok(self
            .instance_table(HostLocation::AccessPreparedRuntime)?
            .admitted_records()?
            .iter()
            .filter_map(|(instance_id, record)| {
                record
                    .stuck_recovery
                    .map(|settings| (*instance_id, settings))
            })
            .collect())
    }

    /// Workflow #369 S6c: the configured emulator starts (registered instance and alias), in
    /// configuration order.
    pub(super) fn emulator_autostart(&self) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
        let mut configured = self
            .instance_table(HostLocation::AccessPreparedRuntime)?
            .admitted_records()?
            .iter()
            .filter(|(_, record)| record.emulator_autostart)
            .map(|(instance_id, record)| {
                (
                    record.file_position,
                    *instance_id,
                    record.instance_alias.clone(),
                )
            })
            .collect::<Vec<_>>();
        configured.sort_by_key(|(file_position, _, _)| *file_position);
        Ok(configured
            .into_iter()
            .map(|(_, instance_id, instance_alias)| (instance_id, instance_alias))
            .collect())
    }

    /// Slice #324-r1: the admitted default resource packages, by instance alias (status only).
    pub(super) fn instance_resource_packages(
        &self,
    ) -> RuntimeHostResult<BTreeMap<String, InstanceResourcePackage>> {
        Ok(self
            .instance_table(HostLocation::ReadInstanceRegistry)?
            .records
            .values()
            .filter_map(|record| {
                record
                    .resource_package
                    .clone()
                    .map(|package| (record.instance_alias.clone(), package))
            })
            .collect())
    }

    /// Workflow #437 MAPP-1b: the `device_group` each entry that names one names, by alias.
    pub(super) fn device_group_names(&self) -> RuntimeHostResult<BTreeMap<String, String>> {
        Ok(self
            .instance_table(HostLocation::ReadInstanceRegistry)?
            .records
            .values()
            .filter_map(|record| {
                record
                    .device_group_name
                    .clone()
                    .map(|group| (record.instance_alias.clone(), group))
            })
            .collect())
    }

    /// Workflow #453 S2: the instances whose entry declares `start_paused`.
    pub(super) fn start_paused_instances(&self) -> RuntimeHostResult<BTreeSet<InstanceId>> {
        Ok(self
            .instance_table(HostLocation::ReadInstanceRegistry)?
            .records
            .iter()
            .filter(|(_, record)| record.start_paused)
            .map(|(instance_id, _)| *instance_id)
            .collect())
    }

    /// Workflow #513 B1-0, tests only: the instance state summary ([`InstanceStateSummary`]).
    #[cfg(test)]
    pub(super) fn instance_state_summary(&self) -> RuntimeHostResult<InstanceStateSummary> {
        use crate::codes::test_spellings::TestLocation;
        use actingcommand_contract::{
            CONFIG_PARAMETERS_FACT_PREFIX, CONFIG_SELECTION_FACT_KEY, CONFIG_SUBSYSTEMS_FACT_KEY,
        };
        const AT: TestLocation = TestLocation::ReadInstanceStateSummaryForTest;
        let registered: BTreeMap<String, (InstanceId, ExecutionBackendProvenance, String)> =
            lock(&self.registered_instances, AT)?
                .values()
                .map(|instance| {
                    (
                        instance.instance_alias.clone(),
                        (
                            instance.instance_id(),
                            instance.provenance(),
                            instance.audit_endpoint().to_owned(),
                        ),
                    )
                })
                .collect();
        // Workflow #513, an emulator renumbered: which emulator each entry bound by discovery is on.
        let emulators = lock(&self.registered_instances, AT)?
            .values()
            .filter_map(|instance| {
                let binding = instance
                    .adb_endpoint
                    .as_ref()
                    .and_then(ResolvedInstanceEndpoint::discovered_binding)?;
                Some((
                    instance.instance_alias.clone(),
                    (
                        binding.instance_index(),
                        binding.instance_name().to_owned(),
                        instance.bound_adb_endpoint().map(ResolvedAdbEndpoint::port),
                    ),
                ))
            })
            .collect();
        let pauses = lock(&self.scheduling_pause, AT)?.clone();
        let global_pause = pauses
            .global_state()
            .map(|pause| (pause.pause_reason.as_str().to_owned(), pause.revision));
        let instance_pauses = pauses
            .instance_states()
            .into_iter()
            .map(|(alias, pause)| {
                (
                    alias,
                    (
                        pause.pause_reason.as_str().to_owned(),
                        pause.stage,
                        pause.revision,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let (start_pause_applied, config_facts) = {
            let facts = lock(&self.runtime_facts, AT)?;
            let applied: BTreeSet<String> = match facts
                .get(
                    &RuntimeFactScope::Runtime,
                    super::start_pause::START_PAUSE_APPLIED_FACT_KEY,
                )
                .map(|record| &record.value)
            {
                Some(ContractFactValue::RecordList(rows)) => rows
                    .iter()
                    .filter_map(|row| match row.get("instance_id") {
                        Some(FactScalar::String(instance_id)) => Some(instance_id.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => BTreeSet::new(),
            };
            let config = facts
                .records()
                .filter(|record| {
                    record.scope == RuntimeFactScope::Runtime
                        && (record.key.starts_with(CONFIG_PARAMETERS_FACT_PREFIX)
                            || record.key == CONFIG_SELECTION_FACT_KEY
                            || record.key == CONFIG_SUBSYSTEMS_FACT_KEY)
                })
                .map(|record| (record.key.clone(), record.value.clone()))
                .collect::<BTreeMap<_, _>>();
            (applied, config)
        };
        let config_version = lock(&self.runtime_config, AT)?.version();
        let policy_identities: Vec<[String; 4]> = lock(&self.policy_inputs, AT)?
            .as_ref()
            .map(|inputs| {
                inputs
                    .instance_identities()
                    .map(|identity| {
                        [
                            identity.instance_id.to_owned(),
                            identity.host_id.to_owned(),
                            identity.server_id.to_owned(),
                            identity.game_id.to_owned(),
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (monitor_aliases, monitored_aliases) = {
            let registry = lock(self.monitor_registry()?, AT)?;
            (registry.aliases_for_test(), registry.monitored_for_test())
        };
        let worker_names = lock(&self.instance_workers, AT)?.names_for_test();
        let (idle_emulators_held_stopped, idle_applications_held_closed, idle_startup_queued) = {
            let idle = lock(&self.idle, AT)?;
            (
                idle.emulators_held_stopped(),
                idle.applications_held_closed(),
                idle.startup_queued(),
            )
        };
        let emulator_autostart = self
            .emulator_autostart()?
            .into_iter()
            .map(|(_, instance_alias)| instance_alias)
            .collect();
        let instance_table = self.instance_table(AT)?.records.clone();
        // Workflow #513 B1-1b: the recognition bindings, the persons' waits, and each configured
        // policy instance's seeded facts (availability, capabilities, preferred tasks, application
        // update): each active record by its content, detector and snapshot, never its time.
        let fact_refresh_bindings = self.fact_refresh_bindings(AT)?.as_ref().clone();
        let person_waits = lock(&self.person_waits, AT)?.clone();
        let seeded_facts = {
            let store = lock(&self.facts, AT)?;
            policy_identities
                .iter()
                .flat_map(|[alias, ..]| {
                    [
                        POLICY_INSTANCE_AVAILABLE_KEY,
                        POLICY_INSTANCE_CAPABILITIES_KEY,
                        POLICY_INSTANCE_PREFERRED_TASKS_KEY,
                        crate::application_update::APPLICATION_UPDATE_FACT_KEY,
                    ]
                    .map(|key| (alias.clone(), key.to_owned()))
                })
                .filter_map(|(alias, key)| {
                    let scope = FactScope::Instance {
                        instance_id: alias.clone(),
                    };
                    let record = store.active_record(&scope, &key)?;
                    Some((
                        (alias, key),
                        (
                            record.content.clone(),
                            record.source_detector.clone(),
                            record.source_snapshot_id.clone(),
                        ),
                    ))
                })
                .collect::<BTreeMap<_, _>>()
        };
        // Workflow #513 B1-H1 (the coordinator's ruling 49): the members of the device-link
        // watch's machine and of the device-state machine, not their link states or holds.
        let link_handsets = lock(&self.device_links, AT)?.handset_aliases();
        let state_handsets = lock(&self.device_states, AT)?.handset_aliases();
        // Workflow #513: the scheduler's own map of who shares a device, beside the table's keys.
        let scheduler_shared_devices = lock(&self.scheduler, AT)?.shared_devices();
        // Workflow #513 B1-3a (the coordinator's ruling 78): the suspended task packages.
        let suspended_packages = self.pack_admission.suspended_ids_for_test()?;
        Ok(InstanceStateSummary {
            registered,
            emulators,
            global_pause,
            instance_pauses,
            start_pause_applied,
            config_version,
            config_facts,
            policy_identities,
            monitor_aliases,
            monitored_aliases,
            worker_names,
            idle_emulators_held_stopped,
            idle_applications_held_closed,
            idle_startup_queued,
            emulator_autostart,
            instance_table,
            fact_refresh_bindings,
            person_waits,
            seeded_facts,
            link_handsets,
            state_handsets,
            scheduler_shared_devices,
            suspended_packages,
        })
    }
}

/// Workflow #513 B1-0, tests only: what a start leaves of the instances' state, which two starts
/// of one state root with one configuration leave alike (and, in the slices after this one, a
/// change of an instance while the Runtime runs and a restart after it): the registered instances
/// (alias, id, provenance, endpoint) and which emulator each bound by discovery is on (index, name,
/// port); the scheduling pauses (scope, alias, reason, stage and
/// revision; Workflow #513 B1-1a: a restart restores a pause at revision 1, the revision of a
/// scope's first pause, so a start that applies a pause a second time shows; never the time); the
/// instance ids `host.start_pause_applied` names; the configuration's version token; the
/// configuration facts `config.parameters.*` and `config.selection`; the configured policy
/// identities; the aliases the monitor registry admits; the instance workers' names; what the idle
/// planner holds stopped, closed and queued; the configured emulator starts in configuration order
/// (B1-1a); the instance table; (Workflow #513 B1-1b) `config.subsystems` with the
/// configuration facts, the recognition bindings, the persons' waits and the seeded facts of each
/// configured policy instance; (Workflow #513 B1-H1) the handsets of the device-link watch's
/// machine and of the device-state machine; (Workflow #513) who shares a device by the scheduler's own
/// map; and (Workflow #513 B1-3a, the coordinator's rulings
/// 78 and 84) the suspended task packages, by `package_id`, and the aliases whose monitor is
/// configured.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InstanceStateSummary {
    pub(crate) registered: BTreeMap<String, (InstanceId, ExecutionBackendProvenance, String)>,
    /// Workflow #513, an emulator renumbered (0.12.200): each instance bound by discovery, by alias:
    /// the index and the name of its emulator and the port it is bound to (none while pending).
    pub(crate) emulators: BTreeMap<String, SummarizedEmulator>,
    /// The global pause's reason and revision.
    pub(crate) global_pause: Option<(String, u64)>,
    /// Each instance pause's reason, stage and revision, by alias.
    pub(crate) instance_pauses:
        BTreeMap<String, (String, actingcommand_contract::InstancePauseStage, u64)>,
    pub(crate) start_pause_applied: BTreeSet<String>,
    pub(crate) config_version: u64,
    pub(crate) config_facts: BTreeMap<String, ContractFactValue>,
    pub(crate) policy_identities: Vec<[String; 4]>,
    pub(crate) monitor_aliases: Vec<String>,
    /// Workflow #513 B1-3a (the coordinator's ruling 84): the aliases whose monitor is configured.
    pub(crate) monitored_aliases: BTreeSet<String>,
    pub(crate) worker_names: BTreeSet<String>,
    pub(crate) idle_emulators_held_stopped: BTreeSet<String>,
    pub(crate) idle_applications_held_closed: BTreeSet<String>,
    pub(crate) idle_startup_queued: Vec<String>,
    /// Workflow #513 B1-1a: the aliases whose emulator the daemon starts, in configuration order.
    pub(crate) emulator_autostart: Vec<String>,
    pub(crate) instance_table: BTreeMap<InstanceId, InstanceRecord>,
    /// Workflow #513 B1-1b: the recognition bindings by alias, with their marks as last read.
    pub(crate) fact_refresh_bindings: crate::fact_refresh::FactRefreshBindings,
    /// Workflow #513 B1-1b: each instance a person's wait holds, with since when.
    pub(crate) person_waits: BTreeMap<InstanceId, u64>,
    /// Workflow #513 B1-1b: each configured policy instance's seeded facts by alias and key: the
    /// active record's content, detector and snapshot.
    pub(crate) seeded_facts: BTreeMap<(String, String), SeededFact>,
    /// Workflow #513 B1-H1: the aliases of the handsets the device-link watch's machine has.
    pub(crate) link_handsets: BTreeSet<String>,
    /// Workflow #513 B1-H1: the aliases of the handsets the device-state machine has.
    pub(crate) state_handsets: BTreeSet<String>,
    /// Workflow #513 (0.12.197): each instance the scheduler keys to another member's device, with that
    /// key.
    pub(crate) scheduler_shared_devices: BTreeMap<InstanceId, InstanceId>,
    /// Workflow #513 B1-3a (the coordinator's ruling 78): the suspended task packages, by
    /// `package_id`.
    pub(crate) suspended_packages: BTreeSet<String>,
}

/// Tests only: an emulator as the summary names it: its index, its name and the port bound to.
#[cfg(test)]
pub(crate) type SummarizedEmulator = (u16, String, Option<u16>);

/// Workflow #513 B1-1b, tests only: an active record of the summary's seeded facts: its content,
/// its detector and its snapshot.
#[cfg(test)]
pub(crate) type SeededFact = (actingcommand_contract::FactContent, String, String);

#[cfg(test)]
impl InstanceStateSummary {
    /// Workflow #513 B1-1b (the coordinator's shape): the summary with every pause's
    /// revision left out (0), as a change applied while the Runtime runs and a restart after it
    /// are compared: a restart numbers the pauses it restores again; their scope, alias, reason
    /// and stage are compared.
    pub(crate) fn without_pause_revisions(mut self) -> Self {
        if let Some((_, revision)) = self.global_pause.as_mut() {
            *revision = 0;
        }
        for (_, _, revision) in self.instance_pauses.values_mut() {
            *revision = 0;
        }
        self
    }
}
