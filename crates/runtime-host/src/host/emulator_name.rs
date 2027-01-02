// SPDX-License-Identifier: AGPL-3.0-only

//! The emulator under a number (since 0.12.200; `contracts/provider-startup.md`, "The emulator under
//! a number"; the coordinator's rulings of 12-28).
//!
//! An entry names its emulator by its number, and the vendor's tool may give that number to another
//! emulator: one deleted and another made in its place, two put in another order. Everything the
//! Runtime does to an emulator goes by the number, so it would start, watch and drive the other one,
//! which is another account: what a task spends there does not come back. The name tells the two
//! apart, and the tool gives it with every status it answers.
//!
//! - **The name an emulator is to have** is the one of the instance's discovery binding here
//!   ([`DiscoveredInstanceBinding::instance_name`] of the registered instance), which every rebinding
//!   keeps. A start takes it from the instance's latest `runtime.instance_bound`
//!   ([`HostShared::compare_emulator_names_on_start`]): of the same number and another name than the
//!   discovery's, the instance is held; of another number, the file was changed since, and the file is
//!   a person's word: taken, with a warning when the name changed too; without such a record, or with
//!   one that is no discovery's, the emulator is seen for the first time and taken. An entry that
//!   names its emulator by `instance_name` is compared at no start: the name is what the file says.
//!   A held instance records no `runtime.instance_bound`, so the name it was bound with stays the
//!   latest whatever number of starts later.
//! - **Held** ([`OtherEmulator`]): the instance counts as one without an emulator, as an entry the
//!   start's discovery did not resolve does ([`RegisteredInstance::unresolved_emulator`], which every
//!   gate asks), but it keeps its binding, so the emulator watch goes on reading the number and the
//!   hold ends by itself. No emulator is started or stopped for it, no run begins, a run under way
//!   fails at its next capture or input, no ladder climbs and no probe runs; the watch closes its
//!   session and returns its endpoint to pending once no lease holds it
//!   ([`HostShared::settle_other_emulator`]). Its pauses, its goals and every reading of its account
//!   stay, and no other instance is touched.
//! - **Judged** ([`HostShared::judge_emulator_name`]) at each status read the Runtime made before
//!   (the watch, a self-check, a watch claim before its Start, after a failed control, the wait for an
//!   old emulator to exit), and read for it alone just before each start or stop of an emulator and
//!   before each run, ahead of the switch of its application, and before an application command
//!   outside a run
//!   ([`HostShared::check_emulator_name`]). Another name holds only when a second read at once gives
//!   the same one.
//! - **Not known.** No answer, an answer without a name and two answers that disagree say nothing:
//!   what was concluded last stands, held or not, and one warning per streak says so
//!   (`emulator_state_read_failed`). An unconfirmed different name refuses this attempt only.
//!   A watch claim needs a name even when the tool otherwise answered, and (since 0.12.205) so does a
//!   start that came up late under the tool's launch error: without one it is refused, bound to nothing.
//! - **Ended** by the name coming back, at any of those reads; by a change of the entry's emulator,
//!   whose registration replaces this one whole; or by a person who says that this emulator is the one
//!   under its new name ([`HostShared::accept_emulator_name`], `emu selfcheck --accept-name`), which
//!   records the new name as bound. The watch then recognizes the emulator, or starts it, as any.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::{ContractLocation, RuntimeErrorCode};
use actingcommand_contract::outcome::{Outcome, Record};
use actingcommand_contract::{
    EmulatorRunningState, EventPayload, EventType, InstanceBindingSource, RuntimePayload,
};

/// Where the names are compared, read and taken.
const AT: HostLocation = HostLocation::CheckEmulatorName;

/// A status read and, only when the name differs, one confirming read.
pub(super) const NAME_CHECK_MS: u64 =
    2 * actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT.as_secs() * 1_000;

/// What an answer that names no emulator tells, and one whose second read disagreed with it.
const UNNAMED: &str = "the answer for the instance's number names no emulator";
const UNSETTLED: &str = "two answers for the instance's number give two different names";

/// Why an instance is held: another emulator is under its number.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct OtherEmulator {
    /// `emulator_name_mismatch`, as every gate answers it.
    refusal: Outcome,
    /// The name read under the number.
    read_name: String,
    since_unix_ms: u64,
}

impl OtherEmulator {
    pub(super) const fn refusal(&self) -> &Outcome {
        &self.refusal
    }

    /// When the hold began: its revision for a record made once per hold (`AutomaticStartHold`).
    pub(super) const fn since_unix_ms(&self) -> u64 {
        self.since_unix_ms
    }
}

/// What a read of the number says of the instance's emulator.
pub(super) enum EmulatorNameVerdict {
    /// It is the instance's, or nothing says that it is not.
    Its,
    /// It is another one, or was when last known: the instance is held, for this refusal.
    Other(Box<Outcome>),
    /// Nothing can be concluded from this read, and the instance is not held: why.
    Unread(String),
    /// The first name was different and the next read confirmed neither name. No hold, but do
    /// not act on this reading.
    Unsettled(String),
}

/// A warning of the start's comparison, recorded once the start itself is.
pub(super) struct StartNameWarning {
    /// The instance it is of; none for one of several.
    instance_id: Option<InstanceId>,
    outcome: Outcome,
}

/// One instance bound by discovery whose entry names its emulator by number.
struct Numbered {
    instance_id: InstanceId,
    alias: String,
    index: u16,
    name: String,
}

impl RegisteredInstance {
    fn discovered_binding(&self) -> Option<&DiscoveredInstanceBinding> {
        self.adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
    }

    /// A fresh registration for the same numbered emulator (e.g. a change of nemu_app_index)
    /// cannot take another name or end a hold. Only an actual change of emulator supersedes it.
    pub(super) fn same_number_refusal(&self, replacement: &Self) -> Option<Outcome> {
        let before = self.discovered_binding()?;
        let after = replacement.discovered_binding()?;
        if before.is_declared_by_name()
            || after.is_declared_by_name()
            || before.instance_index() != after.instance_index()
        {
            return None;
        }
        if let Some(held) = &self.other_emulator {
            return Some(held.refusal.clone());
        }
        (before.instance_name() != after.instance_name()).then(|| {
            name_mismatch(
                &self.instance_alias,
                before.instance_index(),
                before.instance_name(),
                after.instance_name(),
            )
        })
    }

    /// The instance from now on held for `other`: nothing is known of its own emulator.
    fn hold_for(&mut self, other: OtherEmulator) {
        self.other_emulator = Some(other);
        self.emulator_state = EmulatorRunningState::Unknown;
    }
}

/// `emulator_name_mismatch` of `alias`: the number, the name its emulator is to have and, as
/// `instances`, what is under the number now.
fn name_mismatch(alias: &str, index: u16, expected: &str, read_name: &str) -> Outcome {
    Outcome::new(HostCode::EmulatorNameMismatch)
        .alias(alias)
        .instance_index(index)
        .instance_name(expected)
        .instances([Record::new().instance_index(index).instance_name(read_name)])
}

/// A different name without confirmation is a refusal of this attempt only.
pub(super) fn name_read_refusal(
    instance_id: InstanceId,
    alias: &str,
    detail: String,
) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(
        HostCode::EmulatorStateReadFailed,
        AT,
        RuntimeErrorCode::BackendOperationFailed,
    )
    .with_outcome_values(|outcome| outcome.alias(alias))
    .with_native_detail(detail);
    error.lifecycle.instance_id = Some(instance_id);
    error
}

/// One `emulator_names_shared` per name that several emulators of `numbered` have: exchanged, they
/// could not be told apart.
fn shared_names(numbered: &[Numbered]) -> Vec<StartNameWarning> {
    let mut names = BTreeMap::<&str, BTreeMap<u16, Vec<&str>>>::new();
    for instance in numbered {
        names
            .entry(instance.name.as_str())
            .or_default()
            .entry(instance.index)
            .or_default()
            .push(instance.alias.as_str());
    }
    names
        .into_iter()
        .filter(|(_, emulators)| emulators.len() > 1)
        .map(|(name, emulators)| {
            let aliases = emulators
                .into_values()
                .flatten()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            StartNameWarning {
                instance_id: None,
                outcome: Outcome::new(HostCode::EmulatorNamesShared)
                    .aliases(&aliases)
                    .instance_name(name),
            }
        })
        .collect()
}

impl HostShared {
    /// Module documentation: the start's comparison of each emulator its discovery found under an
    /// entry's number with the one the instance was last bound to, before this start records its own
    /// bindings; `instances` are the start's registrations, not in use yet. A held one has the name it
    /// is to have, an endpoint returned to pending and no reading of its emulator; the start then
    /// treats it as an instance without an emulator, whose record is its hold
    /// (`prepare_physical_instances_on_start`). Answers the warnings, which
    /// [`Self::record_start_name_warnings`] records.
    pub(super) fn compare_emulator_names_on_start(
        &self,
        instances: &mut BTreeMap<InstanceId, RegisteredInstance>,
    ) -> RuntimeHostResult<Vec<StartNameWarning>> {
        let numbered = instances
            .values()
            .filter_map(|instance| {
                let binding = instance.discovered_binding()?;
                (!binding.is_declared_by_name()).then(|| Numbered {
                    instance_id: instance.instance_id,
                    alias: instance.instance_alias.clone(),
                    index: binding.instance_index(),
                    name: binding.instance_name().to_owned(),
                })
            })
            .collect::<Vec<_>>();
        if numbered.is_empty() {
            return Ok(Vec::new());
        }
        let mut warnings = shared_names(&numbered);
        let before = self.latest_discovered_bindings(&numbered)?;
        for found in &numbered {
            let Some((index, name)) = before.get(&found.instance_id) else {
                continue;
            };
            if *name == found.name {
                continue;
            }
            if *index != found.index {
                warnings.push(StartNameWarning {
                    instance_id: Some(found.instance_id),
                    outcome: Outcome::new(HostCode::EmulatorNameChangedWithNumber)
                        .alias(found.alias.as_str())
                        .instance_index(found.index)
                        .instance_name(found.name.as_str())
                        .instances([Record::new()
                            .instance_index(*index)
                            .instance_name(name.as_str())]),
                });
                continue;
            }
            if let Some(instance) = instances.get_mut(&found.instance_id) {
                self.hold_on_start(instance, found, name)?;
            }
        }
        Ok(warnings)
    }

    /// The start's hold of `instance`, bound to the emulator `found`, which is to be the one named
    /// `expected`.
    fn hold_on_start(
        &self,
        instance: &mut RegisteredInstance,
        found: &Numbered,
        expected: &str,
    ) -> RuntimeHostResult<()> {
        if instance.bound_adb_endpoint().is_some() {
            let execution = self.execution()?;
            let failed = |error| {
                let mut error =
                    RuntimeHostError::execution(HostLocation::RebindInstanceEndpoint, &error);
                error.lifecycle.instance_id = Some(found.instance_id);
                error
            };
            execution
                .rebind_discovered_endpoint(&found.alias, None)
                .map_err(failed)?;
            let pending = execution.resolve(&found.alias).map_err(failed)?;
            instance.audit_endpoint = pending.audit_endpoint().to_owned();
            instance.adb_endpoint = pending.adb_endpoint().cloned();
        }
        instance.adb_endpoint = instance
            .adb_endpoint
            .take()
            .map(|endpoint| endpoint.with_instance_name(expected));
        instance.hold_for(OtherEmulator {
            refusal: name_mismatch(&found.alias, found.index, expected, &found.name),
            read_name: found.name.clone(),
            since_unix_ms: self.clock.sample()?.unix_ms,
        });
        Ok(())
    }

    /// The number and the name of the latest `runtime.instance_bound` of each instance of `wanted`
    /// whose latest one is a discovery's: of the records since the latest start, which bound every
    /// instance that had an emulator, and, for one they do not name, of those before it. A ledger that
    /// cannot be read is the Runtime's own failure.
    fn latest_discovered_bindings(
        &self,
        wanted: &[Numbered],
    ) -> RuntimeHostResult<BTreeMap<InstanceId, (u16, String)>> {
        let failed = |error| ledger_error_caused_by(AT, &error);
        let head = self.ledger.latest_sequence().map_err(failed)?;
        let last_start = crate::tagged_state::last_start_sequence(&self.ledger)?
            .unwrap_or_default()
            .min(head);
        let bindings = |after, through| {
            crate::recovery_read::LedgerPages::new(
                &self.ledger,
                EventQuery {
                    event_type: Some(EventType::RuntimeInstanceBound),
                    to_sequence: Some(through),
                    ..EventQuery::default()
                },
                after,
                through,
                self.ledger.history_page_events(),
            )
        };
        let mut latest = BTreeMap::new();
        let mut recent = bindings(last_start, head);
        while let Some(page) = recent.next_page().map_err(failed)? {
            note_bindings(&mut latest, page);
        }
        if last_start > 0
            && wanted
                .iter()
                .any(|instance| !latest.contains_key(&instance.instance_id))
        {
            let mut earlier = BTreeMap::new();
            let mut old = bindings(0, last_start);
            while let Some(page) = old.next_page().map_err(failed)? {
                note_bindings(&mut earlier, page);
            }
            earlier.append(&mut latest);
            latest = earlier;
        }
        Ok(latest
            .into_iter()
            .filter_map(|(instance_id, bound)| Some((instance_id, bound?)))
            .collect())
    }

    /// The warnings of the start's comparison: each one Warning `runtime.failed`, under its instance
    /// when it is of one, and a daemon line.
    pub(super) fn record_start_name_warnings(
        &self,
        warnings: Vec<StartNameWarning>,
    ) -> RuntimeHostResult<()> {
        for warning in warnings {
            self.record_emulator_name(
                EventSeverity::Warning,
                warning.instance_id,
                &warning.outcome,
            )?;
        }
        Ok(())
    }

    /// One `runtime.failed` record of `outcome`, under `instance_id` when it is of one instance, and
    /// the same outcome to the daemon's log. The envelope derives its severity from the outcome's
    /// category.
    fn record_emulator_name(
        &self,
        severity: EventSeverity,
        instance_id: Option<InstanceId>,
        outcome: &Outcome,
    ) -> RuntimeHostResult<()> {
        let links = self.events.system_links()?;
        let links = match instance_id {
            Some(instance_id) => {
                links.with_instance_id(self.events.issuer().issue_registered_instance(instance_id))
            }
            None => links,
        };
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "emulator_control",
                    AT,
                    "mumu_manager",
                    ContractLocation::ReadInstanceState.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(outcome);
        Ok(())
    }

    /// The name the emulator of `instance_id` is to have, and the hold of the instance; `None` for an
    /// instance without a discovery binding, or not held here any more.
    fn expected_emulator(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<(String, Option<OtherEmulator>)>> {
        Ok(lock(&self.registered_instances, AT)?
            .get(&instance_id)
            .and_then(|instance| {
                Some((
                    instance.discovered_binding()?.instance_name().to_owned(),
                    instance.other_emulator.clone(),
                ))
            }))
    }

    /// Whether another emulator is under the number of `instance_id`: what the ladder, the probes and
    /// whatever else leaves a person's instance alone asks.
    pub(super) fn other_emulator_holds(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(&self.registered_instances, AT)?
            .get(&instance_id)
            .is_some_and(|instance| instance.other_emulator.is_some()))
    }

    /// Check the live registration after an earlier name check and before acting: a hold
    /// stops a prepared package or an external runner even while its key is valid.
    pub(super) fn check_held_emulator(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let registry = lock(&self.registered_instances, AT)?;
        if let Some(instance) = registry.get(&instance_id)
            && instance.other_emulator.is_some()
        {
            return instance_not_running(instance);
        }
        Ok(())
    }

    /// Since when the instance `alias` is held for another emulator under its number.
    pub(super) fn other_emulator_holding_alias(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        Ok(lock(&self.registered_instances, AT)?
            .values()
            .find(|instance| instance.instance_alias == alias)
            .and_then(|instance| instance.other_emulator.as_ref())
            .map(OtherEmulator::since_unix_ms))
    }

    /// Module documentation ("Judged", "Not known"): what `read_name`, the name an answered read of
    /// the number of `instance_id` (`alias`) gave, says of its emulator; a hold it calls for begins and
    /// one it ends is over when this returns. An instance without a discovery binding has no number,
    /// and nothing is read for it. The caller holds the instance's admission guard or its key.
    fn judge_emulator_name(
        &self,
        instance_id: InstanceId,
        alias: &str,
        read_name: Option<&str>,
        confirm: impl FnOnce() -> actingcommand_device::DeviceResult<Option<String>>,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        let Some((expected, held)) = self.expected_emulator(instance_id)? else {
            return Ok(EmulatorNameVerdict::Its);
        };
        let Some(read_name) = read_name else {
            self.note_emulator_unnamed(instance_id, alias, UNNAMED)?;
            return Ok(match held {
                Some(held) => EmulatorNameVerdict::Other(Box::new(held.refusal)),
                None => EmulatorNameVerdict::Unread(UNNAMED.to_owned()),
            });
        };
        if read_name == expected {
            return self.take_emulator_for_its(instance_id);
        }
        if let Some(held) = &held
            && held.read_name == read_name
        {
            self.note_emulator_named(instance_id)?;
            return Ok(EmulatorNameVerdict::Other(Box::new(held.refusal.clone())));
        }
        let unsettled = match confirm() {
            Ok(Some(again)) if again == read_name => {
                self.note_emulator_named(instance_id)?;
                return self.hold_other_emulator(instance_id, alias, read_name);
            }
            Ok(Some(again)) if again == expected => {
                return self.take_emulator_for_its(instance_id);
            }
            Ok(Some(_)) => UNSETTLED.to_owned(),
            Ok(None) => UNNAMED.to_owned(),
            Err(error) => error.to_string(),
        };
        self.note_emulator_unnamed(instance_id, alias, &unsettled)?;
        Ok(match held {
            Some(held) => EmulatorNameVerdict::Other(Box::new(held.refusal)),
            None => EmulatorNameVerdict::Unsettled(unsettled),
        })
    }

    /// Status and identity are one observation. If the first name differs, the confirming
    /// read replaces the entire state, never just the name over the first emulator's port.
    pub(super) fn judge_emulator_state(
        &self,
        instance_id: InstanceId,
        alias: &str,
        state: &mut crate::InstanceState,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        let first = state.instance_name.clone();
        let execution = self.execution()?;
        self.judge_emulator_name(instance_id, alias, first.as_deref(), || {
            *state = execution.read_emulator_instance_state(alias)?;
            Ok(state.instance_name.clone())
        })
    }

    /// A control's readiness result has the same identity requirement as a status. Keep its
    /// exit and elapsed time, but take a corrected endpoint only from a ready confirmation.
    pub(super) fn judge_emulator_ready(
        &self,
        instance_id: InstanceId,
        alias: &str,
        outcome: &mut crate::EmulatorControlOutcome,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        let mut confirmation = None;
        let execution = self.execution()?;
        let verdict =
            self.judge_emulator_name(instance_id, alias, outcome.instance_name.as_deref(), || {
                let read = execution.read_emulator_instance_state(alias)?;
                let name = read.instance_name.clone();
                confirmation = Some(read);
                Ok(name)
            })?;
        if matches!(verdict, EmulatorNameVerdict::Its)
            && let Some(read) = confirmation
        {
            // Since 0.12.205 (`emulator_status.rs`): up despite a launch error is ready as the
            // control's own wait takes it, and ADB is asked next.
            let started_late = read.started_despite_launch_error();
            if !started_late
                && !read.satisfies(actingcommand_contract::EmulatorInstanceAction::Start)
            {
                let detail = "the named emulator is not ready on the confirming read";
                self.note_emulator_unnamed(instance_id, alias, detail)?;
                return Ok(EmulatorNameVerdict::Unsettled(detail.to_owned()));
            }
            outcome.process_started = read.process_started;
            outcome.running = started_late || read.running();
            outcome.launch_err_code = if started_late {
                read.launch_err_code
            } else {
                0
            };
            outcome.adb_port = read.adb_port;
            outcome.player_state = read.player_state;
            outcome.instance_name = read.instance_name;
        }
        Ok(verdict)
    }

    /// Module documentation ("Judged"): one read of the number of `instance_id` (`alias`) for the name
    /// alone, judged. A read that fails is the streak's one `emulator_state_read_failed`, as the
    /// watch's is. The caller holds the instance's admission guard.
    pub(super) fn check_emulator_name(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        self.check_emulator_identity(instance_id, alias)
            .map(|(verdict, _)| verdict)
    }

    /// [`Self::check_emulator_name`], and the answer its verdict is of (since 0.12.205), which a start
    /// asks whether that emulator is up; none when the tool gave none.
    pub(super) fn check_emulator_identity(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<(EmulatorNameVerdict, Option<crate::InstanceState>)> {
        let Some((_, held)) = self.expected_emulator(instance_id)? else {
            return Ok((EmulatorNameVerdict::Its, None));
        };
        let execution = self.execution()?;
        match execution.read_emulator_instance_identity(alias) {
            Ok(mut state) => {
                lock(&self.emulator_watch, AT)?.note_read(instance_id);
                let first = state.instance_name.clone();
                let verdict =
                    self.judge_emulator_name(instance_id, alias, first.as_deref(), || {
                        state = execution.read_emulator_instance_identity(alias)?;
                        Ok(state.instance_name.clone())
                    })?;
                Ok((verdict, Some(state)))
            }
            Err(error) => {
                let detail = error.to_string();
                if lock(&self.emulator_watch, AT)?.note_unread(instance_id) {
                    self.record_emulator_watch(
                        instance_id,
                        self.emulator_watch_read_failure(alias, AT, detail.clone()),
                    )?;
                }
                let verdict = match held {
                    Some(held) => EmulatorNameVerdict::Other(Box::new(held.refusal)),
                    None => EmulatorNameVerdict::Unread(detail),
                };
                Ok((verdict, None))
            }
        }
    }

    /// An unknown reading alone permits a run or an application command. A different name
    /// whose confirmation failed refuses it without holding the instance. The caller holds the
    /// admission guard.
    pub(super) fn emulator_action_refusal(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<Option<RuntimeHostError>> {
        let mut error = match self.check_emulator_name(instance_id, alias)? {
            EmulatorNameVerdict::Its | EmulatorNameVerdict::Unread(_) => return Ok(None),
            EmulatorNameVerdict::Unsettled(detail) => {
                return Ok(Some(name_read_refusal(instance_id, alias, detail)));
            }
            EmulatorNameVerdict::Other(refusal) => RuntimeHostError::request(
                HostCode::InstanceNotRunning,
                HostLocation::RequireBoundAdbEndpoint,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_caused_by(*refusal),
        };
        error.lifecycle.instance_id = Some(instance_id);
        Ok(Some(error))
    }

    /// Module documentation ("Judged"): the read on the key before the first endpoint access,
    /// including the switch, a foreground read or an ADB probe. Nothing touches a device
    /// whose number belongs to another emulator. Refused, the run ends as one whose instance has no emulator does
    /// (`instance_not_running`, the hold its cause). A read that tells nothing lets it go on: the
    /// vendor's tool being stuck says nothing of the emulators, which run without it.
    pub(super) fn confirm_emulator_before_access(
        &self,
        instance_id: InstanceId,
    ) -> Result<(), RequestFailure> {
        let Some(alias) = lock(&self.registered_instances, AT)?
            .get(&instance_id)
            .filter(|instance| instance.discovered_binding().is_some())
            .map(|instance| instance.instance_alias.clone())
        else {
            return Ok(());
        };
        let instance_guard = self.instance_guard(instance_id)?;
        let _admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        match self.emulator_action_refusal(instance_id, &alias)? {
            Some(refused) => Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Failed,
                None,
            )),
            None => Ok(()),
        }
    }

    /// The hold of `instance_id` for the emulator named `read_name` under its number: the gates answer
    /// it from here on, its self-check, connection, foreground and task facts, which are of the
    /// emulator before, are dropped, its availability is withdrawn, and one error under the instance
    /// says it, once per name.
    fn hold_other_emulator(
        &self,
        instance_id: InstanceId,
        alias: &str,
        read_name: &str,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        let since_unix_ms = self.clock.sample()?.unix_ms;
        let refusal = {
            let mut registry = lock(&self.registered_instances, AT)?;
            let Some(instance) = registry.get_mut(&instance_id) else {
                return Ok(EmulatorNameVerdict::Its);
            };
            let Some((index, expected)) = instance
                .discovered_binding()
                .map(|binding| (binding.instance_index(), binding.instance_name().to_owned()))
            else {
                return Ok(EmulatorNameVerdict::Its);
            };
            let refusal = name_mismatch(alias, index, &expected, read_name);
            self.invalidate_display_binding(instance_id);
            instance.hold_for(OtherEmulator {
                refusal: refusal.clone(),
                read_name: read_name.to_owned(),
                since_unix_ms,
            });
            refusal
        };
        // The gates refuse from here on, whatever comes of the rest.
        self.record_emulator_name(EventSeverity::Error, Some(instance_id), &refusal)?;
        self.invalidate_backend_selfcheck_facts(instance_id)?;
        self.invalidate_stopped_facts(instance_id)?;
        Ok(EmulatorNameVerdict::Other(Box::new(refusal)))
    }

    /// The emulator under the number of `instance_id` is its own: a hold of the instance is over, its
    /// withdrawal giving way to that of an instance not checked yet.
    fn take_emulator_for_its(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<EmulatorNameVerdict> {
        self.note_emulator_named(instance_id)?;
        let ended = lock(&self.registered_instances, AT)?
            .get_mut(&instance_id)
            .is_some_and(|instance| instance.other_emulator.take().is_some());
        if ended {
            self.withhold_policy_instance_availability(instance_id)?;
        }
        Ok(EmulatorNameVerdict::Its)
    }

    /// The watch's step for a held instance: its retained session, which was opened on whatever is
    /// under the number, is closed and its endpoint returned to pending, once no lease holds the
    /// instance (a run under way fails at its next step and ends its own); left to a later poll until
    /// then, and while the session does not close. The caller holds the instance's admission guard
    /// (`admission`).
    pub(super) fn settle_other_emulator(
        &self,
        instance_id: InstanceId,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        let bound = lock(&self.registered_instances, AT)?
            .get(&instance_id)
            .is_some_and(|instance| {
                instance.other_emulator.is_some() && instance.bound_adb_endpoint().is_some()
            });
        if !bound
            || lock(&self.scheduler, AT)?
                .active_lease(instance_id)
                .is_some()
        {
            return Ok(());
        }
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        // A close that failed is recorded, and settled, by the close path itself.
        if self
            .close_session_ahead_while_guarded(instance_id, links, admission)?
            .is_err()
        {
            return Ok(());
        }
        self.bind_observed_endpoint(instance_id, None)?;
        if let Some(instance) = lock(&self.registered_instances, AT)?.get_mut(&instance_id) {
            instance.emulator_state = EmulatorRunningState::Unknown;
        }
        Ok(())
    }

    /// The first of a streak of reads of `instance_id` that name no emulator, or not twice the same:
    /// `emulator_state_read_failed` with `detail` as its foreign cause.
    fn note_emulator_unnamed(
        &self,
        instance_id: InstanceId,
        alias: &str,
        detail: &str,
    ) -> RuntimeHostResult<()> {
        if !lock(&self.emulator_watch, AT)?.note_unnamed(instance_id) {
            return Ok(());
        }
        self.record_emulator_watch(
            instance_id,
            self.emulator_watch_read_failure(alias, AT, detail.to_owned()),
        )
    }

    fn note_emulator_named(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        lock(&self.emulator_watch, AT)?.note_named(instance_id);
        Ok(())
    }

    /// Module documentation ("Ended"): a person says that the emulator under the number of
    /// `instance_id` (`alias`) is the instance's under the name `accepted`, on the key of the
    /// self-check that carries it, before its preparation. Taken only when that is, to the letter, the
    /// name the vendor's tool gives at this moment: then `runtime.instance_bound` is recorded with it,
    /// which later starts compare with, the binding has it and a hold is over. Otherwise
    /// `emulator_name_not_accepted`, with the name read, or caused by the read that gave none, and
    /// nothing changes. The name the emulator is to have already changes nothing but a hold.
    pub(super) fn accept_emulator_name(
        &self,
        instance_id: InstanceId,
        alias: &str,
        accepted: &str,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        let refused = |index: Option<u16>, read_name: Option<&str>, cause: Option<Outcome>| {
            let mut error = RuntimeHostError::request(
                HostCode::EmulatorNameNotAccepted,
                AT,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_outcome_values(|outcome| {
                let outcome = outcome.alias(alias).instance_name(accepted);
                let Some(index) = index else {
                    return outcome;
                };
                let outcome = outcome.instance_index(index);
                match read_name {
                    Some(read_name) => outcome
                        .instances([Record::new().instance_index(index).instance_name(read_name)]),
                    None => outcome,
                }
            });
            if let Some(cause) = cause {
                error = error.with_caused_by(cause);
            }
            error.lifecycle.instance_id = Some(instance_id);
            RequestFailure::request(error, RuntimeReceiptState::Denied, None)
        };
        let instance_guard = self.instance_guard(instance_id)?;
        let _admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        let registered = lock(&self.registered_instances, AT)?
            .get(&instance_id)
            .cloned();
        let Some((mut registered, index, expected)) = registered.and_then(|instance| {
            let binding = instance.discovered_binding()?;
            let (index, name) = (binding.instance_index(), binding.instance_name().to_owned());
            Some((instance, index, name))
        }) else {
            // A phone and an entry that gives its address have no number to take a name under.
            return Err(refused(
                None,
                None,
                Some(Outcome::new(HostCode::EmulatorControlUnavailable)),
            ));
        };
        let read = match self.execution()?.read_emulator_instance_identity(alias) {
            Ok(state) => state.instance_name.ok_or_else(|| UNNAMED.to_owned()),
            Err(error) => Err(error.to_string()),
        };
        let read_name = match read {
            Ok(read_name) => read_name,
            Err(detail) => {
                let cause = self.emulator_watch_read_failure(alias, AT, detail);
                return Err(refused(Some(index), None, Some(cause)));
            }
        };
        if read_name != accepted {
            return Err(refused(Some(index), Some(read_name.as_str()), None));
        }
        if read_name != expected {
            registered.adb_endpoint = registered
                .adb_endpoint
                .take()
                .map(|endpoint| endpoint.with_instance_name(accepted));
            self.append_event(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                instance_bound_payload(&registered),
            )?;
            if let Some(instance) = lock(&self.registered_instances, AT)?.get_mut(&instance_id) {
                self.invalidate_display_binding(instance_id);
                instance.adb_endpoint = registered.adb_endpoint;
            }
        }
        self.take_emulator_for_its(instance_id)?;
        Ok(())
    }
}

/// Notes in `latest`, over what it holds, the binding each of `events` records, in ledger order: the
/// number and the name of a discovery's, `None` for any other.
fn note_bindings(
    latest: &mut BTreeMap<InstanceId, Option<(u16, String)>>,
    events: Vec<PersistedEvent>,
) {
    for event in events {
        let EventPayload::Runtime(RuntimePayload::InstanceBound(binding)) = event.payload() else {
            continue;
        };
        let Some(instance_id) = event.links().instance_id().copied() else {
            continue;
        };
        let bound = (binding.binding_source() == InstanceBindingSource::Discovered)
            .then(|| {
                Some((
                    binding.discovered_instance_index()?,
                    binding.discovered_instance_name()?.to_owned(),
                ))
            })
            .flatten();
        latest.insert(instance_id, bound);
    }
}
