// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-4 (`contracts/runtime-interface.md`, "A change of an entry"): the apply of an
//! `ApplyInstanceChange` (`dry_run` false) whose file changes one instance's `instances[]` entry,
//! its alias and id as they were, in members a running Runtime takes
//! ([`actingcommand_contract::instance_member_change`]). The instance stays registered; no other
//! instance is paused, stopped or touched, and nothing is paused globally. The standard is a start of
//! the applied file: what the Runtime holds of the instance afterwards is what such a start would
//! hold of it.
//!
//! - **The command** is the add's (`instance_add.rs`): the client's command record and
//!   `command.received` first, a refusal `command.rejected` alone, a completed apply ended by
//!   `command.validated`. The file is read by the add's own read; a change goes on here.
//! - **What only a restart takes** (`HostShared::edit_refusal`, a dry run's check too), each
//!   `unsupported_change` naming the instance and its members by path: a member that is not one of
//!   those above (of an instance moved between an emulator and a phone, [`swap_member_change`]); any
//!   change of an instance the Runtime does not hold; of a handset (since 0.12.196
//!   the coordinator's ruling of 12-27, in place of his ruling 40) its application
//!   ([`actingcommand_contract::handset_member_change`]), and any change of one the private binding file
//!   binds no device to; the application of a member of a device group (its session closes under
//!   the key of a device others share) or of an entry that has none; `start_paused` named `true`
//!   while the first-start rule was not applied to the instance, since a start of that file would
//!   pause it. And, once the instruction values are restored over the file ([`moved_backends`]), a
//!   file that leaves the instance's two backends as they are but over which one in effect is another.
//! - **Quiet** (`HostShared::instance_quiet`). A change of `application_id`, `recognition_package`,
//!   `startup_package`, since hot slice 4 a backend or, since 0.12.200, which emulator the instance is
//!   ("The emulator" below) is applied only on a quiet instance: paused at
//!   `released`, no client's reset owed, no contained run, no policy run registered, and nothing of it
//!   holding its device or
//!   waiting for it but the Runtime's own routine entries its pause holds back (a ladder, a startup
//!   package). Fix round 1 (the coordinator's ruling): a removal's quiet, one definition: such an
//!   entry is granted only once the pause ends, so an instance paused with one waiting would
//!   otherwise never be quiet. A removal ends those entries. A change leaves a waiting startup claim
//!   in its place, which runs the startup package the configuration names when it is granted
//!   (`HostShared::run_startup_claim`; an entry that names none any more has its waiting claims
//!   cancelled). A waiting ladder keeps its place only while the application stays (fix round 2):
//!   its return-home rung is bound when it is admitted, to the failed run's own recovery package or
//!   to the one of that run's game, so a changed application cancels every ladder of the instance
//!   still to come, queued or held for later (`HostShared::drop_ladders_of_changed_entry`); so does,
//!   since 0.12.200, another emulator ("The emulator" below).
//!   With both as they were, that package is still the application's, a ladder with no
//!   failed run takes its own from the startup package named when it climbs, the rungs that restart
//!   the application or the emulator read the startup package named then, and no rung reads the
//!   recognition package. Otherwise `instance_not_quiet`, nothing waited for and nothing changed. A
//!   dry run never judges it; its answer's members say it (`InstanceChange::needs_quiet`). Every
//!   other member is taken whatever the instance does: a run reads it at its next use of it, as
//!   after an instruction. What the value of before settled stays settled, as after an instruction,
//!   where a restart would settle it anew: a random delay already drawn for a due time (unless the
//!   change turns the delay off), a stuck-recovery cool-down already running, the settings and the
//!   profile of a ladder already admitted, the cooldown a failed switch before a run started
//!   (`switch.rs`).
//! - **A realtime takeover** (fix round 1; [`REALTIME_MEMBERS`]). A takeover declared realtime loads
//!   its package once, with the template settings and the display rule of that moment, and judges by
//!   it until it ends (`realtime.rs`, "The package in memory"), so a change of `execution`,
//!   `display_layout` or `display_safe_area` meanwhile would not reach it. While the instance's
//!   takeover is realtime ([`HostShared::realtime_takeover`]) such a change is `instance_not_quiet`,
//!   `keys` those members and `hold_reason` the takeover's hold, nothing changed and the package it
//!   judges by left alone; under a normal takeover, and once it was handed back or ended, they are
//!   taken in place as ever.
//! - **The application.** Its change takes the instance's admission guard, waiting at most
//!   [`EDIT_ADMISSION_WAIT`] for it (hot slice 4 fix round 1; `instance_not_quiet` when it is held
//!   longer), and keeps it to the end, so nothing opens a session of
//!   the instance meanwhile. After every other refusal the session it still holds is closed by the
//!   close a pause's hand-back takes, on a dedicated lease, which passes the instance's own entries
//!   that pause holds back; this is the one step that reaches the device. A close lease refused
//!   (nothing closed, no fence), and a close that leaves its resources unconfirmed (recorded, and
//!   the instance fenced, as the current rules say: the fence ends as any does, `resource_fence.rs`,
//!   by a preparation whose self-check passes, a resume's reconnect or its own periodic recheck
//!   among them, or with the process), refuse the change `instance_not_quiet` with that failure as
//!   its cause; a close that failed with its resources confirmed released is recorded and the change
//!   goes on. The backend table's entry then takes the new application
//!   (`InstanceRegistry::set_application`), and the next session, a person's resume's reconnect
//!   first, opens with it. The application itself is neither stopped nor started.
//! - **The two backends** (hot slice 4, since 0.12.197; the coordinator's ruling of 12-27:
//!   [`BACKEND_MEMBERS`]). As the application's: the admission guard to the end, the session closed on
//!   the same dedicated lease, then the backend table's entry takes the backends in effect over the file
//!   by the start's step for one instance (`HostShared::take_backends_in_effect`). Fix round 1: the
//!   last question before anything is recorded is whether a session is still open though the
//!   registration is about to change ([`HostShared::session_left_open`]): that is `instance_not_quiet`,
//!   never the kernel's refusal after the records, which would stop the Runtime. Nothing is opened or
//!   self-checked here, unlike an instruction's switch (`backend_switch.rs`), which needs the emulator
//!   running: the emulator of a file being changed is often stopped. So whether the new backends open is
//!   first known at the instance's next preparation (the reconnect of its pause's end or, its emulator
//!   stopped then, that of its next start), the file in place since: one that fails leaves the instance
//!   unavailable, as every failed preparation does, until another change. Fix round 1 (the coordinator's
//!   ruling): it starts no recovery ladder, as a switch's candidate that fails starts none, until the new
//!   backends opened once, in a preparation that passed or in another use of the instance; fix round 2:
//!   nor do failures within a window, those before the change among them
//!   (`HostShared::await_first_backend_open`). The facts of the self-check of
//!   the backends before are dropped, so none that passed stands for the new ones. A fence other
//!   backends do not remedy (`HostShared::fence_kept_from_other_backends`) refuses the change
//!   `instance_not_quiet`, that fence its cause, as it refuses the switch; when the backends in use
//!   cannot pass a self-check either, only a restart on another file ends it. A file that changes a backend
//!   to the one in effect already closes nothing. On a device of several only this member's session and
//!   entry are touched. Its session is closed at every lease end there, so there is one to close only
//!   when such a close was refused; another member that holds the device, or waits for it first, then
//!   refuses the close lease too, and with it the change. Without one the change is taken while another
//!   member runs, between two of its device steps (the guard is the device's).
//! - **The emulator** (since 0.12.200; the coordinator's rulings of 12-28 on an emulator renumbered;
//!   [`actingcommand_contract::EMULATOR_MEMBERS`]). A person gave an emulator another number in the
//!   vendor's tool and the file says so: the Runtime follows the file alone, never the emulator. The
//!   daemon's reader hands the entry's registration over ([`AppliedConfiguration`]'s `added`), which is
//!   completed, for an entry bound by discovery, from one discovery as a start completes it: an emulator
//!   that is stopped is taken, bound pending, as a start takes it; a number the discovery does not find, a
//!   name it finds twice and a tool that does not answer are `discovery_failed`, the emulator of another
//!   entry `candidate_invalid`. Nobody may have the instance in hand (`HostShared::device_in_use`): a
//!   realtime takeover, or a battle that runs out after one, is `instance_not_quiet` with its hold and its
//!   deadline. A fence other backends do not remedy refuses it as it refuses a changed backend: a close
//!   not confirmed on the emulator before ends only by a self-check there that passes, or with the
//!   process, so when that emulator is gone a restart is the way out. Then, in this order: the stream kept
//!   of the emulator before for the live views is taken down and none is opened until the change is over,
//!   the session is closed as a changed backend's is, the quiet of the queue is judged once more and the
//!   registration of the emulator before sealed with it (since 0.12.205;
//!   `HostShared::seal_registrations`: a request that came during the close refuses the change and is
//!   served on that emulator, one that comes later on the word of that registration is denied), the
//!   records are written, and in memory the whole
//!   registration is replaced (`HostShared::replace_instance_registration_live`), over which the backends
//!   in effect are taken again, since the registration is built of the file's; what an instruction set
//!   would be lost otherwise. Of the emulator before nothing is kept: the self-check, the connection, the
//!   foreground and the task facts are dropped, the emulator watch's counts, the observe marks, the touch
//!   history and the performance measurement forgotten, the process images handed over again. No
//!   ladder starts before the new one opened once, and every ladder still to come, which a failure on the
//!   emulator before raised, is dropped as a changed application's is: a restart keeps none, and it would
//!   restart the new emulator for the one before. The waits of its tasks whose runs kept failing there and
//!   their being set aside go too, as of a handset bound anew (`instance_rebind.rs`): they are in memory
//!   alone, a restart keeps none, and the runs may have failed for that emulator. What is of the instance
//!   and not of its device stays: its pause, the idle planner and a startup package its pause holds back
//!   in the queue. The answer names both emulators when it is asked to (`with_device`, `runtime-client`
//!   46). An instance whose emulator the start's discovery did not resolve
//!   (`contracts/provider-startup.md`, "An entry the discovery does not resolve") is given one so too:
//!   there is no emulator before, and once the registration is replaced the start's withdrawal of its
//!   availability gives way to that of an instance not checked yet.
//! - **An emulator and a phone** (since 0.12.201). An entry that gives up its emulator for a phone it has to
//!   itself, or that phone for an emulator, goes the changed emulator's way in every step: its registration
//!   handed over by the reader and replaced whole, its quiet, its fence, its session, its records. A
//!   pause with a deadline never permits a swap, even under a normal takeover. Every other member of
//!   the entry may change with it, but its id and its group. What it does beside, for the phone, is
//!   `instance_swap.rs`.
//! - **The records**, those a start of the file writes: for a changed application or emulator the
//!   instance's `runtime.instance_bound` (none for a changed application of an instance without an
//!   emulator), then the configuration facts (`config.subsystems`,
//!   `config.selection`, the notes of its restored instruction values, `host.config_overrides` when
//!   its rows changed, each `config.parameters.<fact section>` that changed). No record kind is new.
//!   Then memory, each by its own lock: the configuration over the file in effect, for a changed emulator
//!   the registration, the instance table's record, the startup claims still queued cancelled when the entry names no startup
//!   package any more (what `host.idle_state` keeps of them with them, as a start keeps none), the
//!   first-start rule's wait for it when the entry no longer declares `start_paused`, its
//!   recognition binding, for a changed application or emulator the instance's ladders cancelled, for a
//!   changed emulator what its tasks' failed runs left forgotten, and
//!   then the application itself; then the daemon's reader takes the file as the
//!   configuration in use. From the first record on a failure is the Runtime's own
//!   (fatal): it stops, and its next start reads the same file, which was in place before the apply
//!   was asked, and reaches the state the apply would have left.
//! - **Lock order**: `instance_change_gate` -> (for an application, a backend or an emulator, the
//!   admission guard)
//!   -> the configuration's gate -> the device's queue-order lock (the quiet, let go before anything
//!   else) -> the close's own locks -> each lock of the records and of memory, one after the other.
//!   Never the policy's lock: no evaluation reads its inputs from what changes here in one piece.
//! - **A handset** (since 0.12.196). Its entry's members are taken as any entry's: its registration, its
//!   binding, the device-link watch, the device-state machine and its session are not touched, since a
//!   start reads none of the members taken for them, but the two backends (above), which its
//!   registration and its session are of; and when the entry gives the phone up ("An emulator and a
//!   phone"). Quiet is the instance's own, on a device of several
//!   too: another member's lease, run or waiting claim does not count, and nothing here reaches another
//!   member.

use super::device_membership::LastLook;
use super::display_stream::DisplayHold;
use super::failure_scope::Contained;
use super::instance_add::resolved_registration;
use super::instance_change::{CheckedCandidate, instance_change};
use super::instance_remove::not_quiet;
use super::instance_swap::{DeviceSwap, off_the_other_kind};
use super::resource_close::RetainedClose;
use super::runtime_config::{AppliedConfigFacts, backends_named};
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::{
    APPLICATION_ID_MEMBER, BACKEND_MEMBERS, DEVICE_MEMBER, EMULATOR_MEMBERS,
    EmulatorInstanceAction, EmulatorRunningState, InstanceChange, InstanceChangeKind,
    InstanceDeviceChange, InstanceDeviceKind, InstanceDeviceView, InstanceMemberChange,
    handset_member_change, instance_member_change, swap_member_change,
};
use actingcommand_execution_kernel::ExecutionKernelCode;
use actingcommand_runtime_config::{RECOGNITION_PACKAGE, START_PAUSED, instance_key};

/// Module documentation ("A realtime takeover"): the members a takeover declared realtime reads once,
/// as it loads its package, each taken in place otherwise.
const REALTIME_MEMBERS: [&str; 3] = ["display_layout", "display_safe_area", "execution"];

/// The member of an entry that names its startup package.
const STARTUP_PACKAGE_MEMBER: &str = "startup_package";

/// Hot slice 4 fix round 1 (the coordinator's ruling: a few tries, two or three seconds at most): how
/// long a changed application or backend waits for the device's admission guard. Another member of the
/// device holds it for one step at a time, a capture or an input, and lets it go between two; a wait
/// for the device's queue, which a whole trip of that member may hold, has 3 s
/// (`CONNECTION_PREPARATION_CLAIM_WAIT_MS`), and this one, for a step alone, less. Hot slice 6: a
/// handset bound anew waits as long.
pub(super) const EDIT_ADMISSION_WAIT: Duration = Duration::from_secs(2);

/// What a change does to the instance's recognition binding.
enum RecognitionEdit {
    /// Its `recognition_package` does not differ.
    Kept,
    /// A start of the file keeps this binding, its marks read.
    Bound(crate::fact_refresh::FactRefreshBinding),
    /// A start of the file keeps none.
    Unbound,
}

/// Module documentation ("The emulator"): the instance's registration as a start of the file gives it:
/// the backend table's entry, not in use yet, and the host's copy of it.
struct NewRegistration {
    staged: crate::StagedInstance,
    registered: RegisteredInstance,
}

/// What an apply took before it closed or recorded anything (module documentation).
struct EditPlan {
    candidate: ReassembledCandidate,
    host: RuntimeHostConfig,
    alias: String,
    instance_id: InstanceId,
    registry: Arc<dyn crate::InstanceRegistry>,
    record: instance_table::InstanceRecord,
    recognition: RecognitionEdit,
    /// The new application, when it changes.
    application_id: Option<String>,
    /// The new registration, when a changed member says which emulator the instance is.
    registration: Option<NewRegistration>,
    /// Since 0.12.201: between an emulator and a phone, with that registration (`instance_swap.rs`).
    swap: Option<DeviceSwap>,
    /// Whether a changed member is taken only while the instance is quiet.
    quiet: bool,
}

impl EditPlan {
    /// Whether the change may close the instance's session (module documentation, "The application",
    /// "The two backends" and "The emulator"), so that its admission guard is held to the end.
    fn reaches_session(&self) -> bool {
        self.application_id.is_some()
            || self.registration.is_some()
            || changes_a_backend(&self.candidate)
    }
}

/// The refusal or the plan of a change; the outer error is the Runtime's own failure.
type EditPlanned = Result<Result<EditPlan, InstanceChangeRefusal>, RequestFailure>;

/// The refusal or the new registration of a changed emulator; the outer error is the Runtime's own
/// failure.
type RegistrationPlanned = Result<Result<NewRegistration, InstanceChangeRefusal>, RequestFailure>;

/// A change that passed every check, its session closed.
struct PassedEdit {
    checked: CheckedCandidate,
    facts: AppliedConfigFacts,
    /// Of a changed emulator: while it is held, no stream of the device is opened for the live views.
    withheld: Option<DisplayHold>,
}

/// What the checks under the configuration's gate found, or the refusal; the outer error is the
/// Runtime's own failure.
type EditChecked = Result<Result<PassedEdit, InstanceChangeRefusal>, RequestFailure>;

/// The path of `member`, a changed member of `alias`'s part of the file, as a refusal names it.
fn member_path(alias: &str, member: &str) -> String {
    if member.contains('.') {
        // The row of the policy's instances, which the reader names by its own path.
        member.to_owned()
    } else {
        format!("instances[{alias}].{member}")
    }
}

/// `unsupported_change` naming `alias` and `members` of its part of the file.
fn unsupported(alias: &str, members: &[&str]) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange)
        .with_alias(alias)
        .with_keys(members.iter().map(|member| member_path(alias, member)))
}

/// Whether the file changes one of the instance's two backends.
fn changes_a_backend(candidate: &ReassembledCandidate) -> bool {
    BACKEND_MEMBERS
        .iter()
        .any(|member| candidate.changes(member))
}

/// Whether the file changes a member that says which emulator the instance is.
fn changes_the_emulator(candidate: &ReassembledCandidate) -> bool {
    EMULATOR_MEMBERS
        .iter()
        .any(|member| candidate.changes(member))
}

/// The device of `instance` as an answer names it (`runtime-client` 46).
fn device_view(instance: &RegisteredInstance) -> InstanceDeviceView {
    let system = instance.handset_system();
    let discovered = instance
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::discovered_binding);
    InstanceDeviceView {
        kind: if system.is_some() {
            InstanceDeviceKind::Handset
        } else {
            InstanceDeviceKind::Emulator
        },
        system,
        instance_index: discovered.map(DiscoveredInstanceBinding::instance_index),
        instance_name: discovered.map(|binding| binding.instance_name().to_owned()),
        running: match instance.emulator_state {
            EmulatorRunningState::On { .. } => Some(true),
            EmulatorRunningState::Off { .. } => Some(false),
            EmulatorRunningState::Unknown => None,
        },
    }
}

/// The backends of `instance_id` in effect over the file that are not those in effect now.
fn backends_moved(instance_id: InstanceId, checked: &CheckedCandidate) -> Vec<&'static str> {
    let instance = crate::failure_identity::identifier_text(&instance_id);
    BACKEND_MEMBERS
        .into_iter()
        .filter(|member| {
            let key = instance_key(&instance, member);
            checked.current.value(&key) != checked.over.value(&key)
        })
        .collect()
}

/// Module documentation: the refusal of a changed instance whose touch or capture backend in effect
/// over the file is not the one in effect now though the file leaves both as they are, naming each: the
/// members that differ would not say that the instance must be quiet. `None` for any other candidate,
/// one that changes a backend (hot slice 4) among them.
pub(super) fn moved_backends(
    candidate: &ReassembledCandidate,
    checked: &CheckedCandidate,
) -> Option<InstanceChangeRefusal> {
    let (InstanceChangeKind::Change, Some((alias, instance_id))) =
        (candidate.kind, &candidate.instance)
    else {
        return None;
    };
    // Since 0.12.201: an instance moved between an emulator and a phone is quiet, its session closed and
    // its registration taken anew, whatever the two backends in effect are.
    if changes_a_backend(candidate) || candidate.changes(DEVICE_MEMBER) {
        return None;
    }
    let moved = backends_moved(*instance_id, checked);
    (!moved.is_empty()).then(|| unsupported(alias, &moved))
}

impl HostShared {
    /// Module documentation: the change of `alias`'s entry a dry run answers and an apply makes
    /// only in the members, and of the instances, this Runtime takes without a restart; `None` when
    /// it takes `candidate`.
    pub(super) fn edit_refusal(
        &self,
        candidate: &ReassembledCandidate,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        let members = candidate
            .changed_members
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        // Whether the Runtime holds the instance under that alias and, of a handset, whether the
        // private binding file binds a device to it.
        let (held, bound_handset) = {
            let registered = lock(
                &self.registered_instances,
                HostLocation::ApplyInstanceChange,
            )?;
            let held = registered
                .get(&instance_id)
                .filter(|instance| instance.instance_alias == alias);
            let handset = held
                .and_then(RegisteredInstance::bound_adb_endpoint)
                .and_then(ResolvedAdbEndpoint::handset);
            (
                held.is_some(),
                handset.map(actingcommand_execution_kernel::HandsetEndpoint::is_bound),
            )
        };
        let swap = self.device_swap(candidate, alias, instance_id)?;
        let member_change = match bound_handset {
            _ if swap.is_some() => swap_member_change,
            Some(_) => handset_member_change,
            None => instance_member_change,
        };
        let restart = members
            .iter()
            .copied()
            .filter(|member| member_change(member).is_none())
            .collect::<Vec<_>>();
        if members.is_empty() || !restart.is_empty() {
            return Ok(Some(unsupported(alias, &restart)));
        }
        if !held || bound_handset == Some(false) {
            return Ok(Some(unsupported(alias, &members)));
        }
        if swap.is_some() {
            // The registration is replaced whole, the application with it.
            if self.in_device_group(instance_id)? {
                return Ok(Some(unsupported(alias, &[DEVICE_MEMBER])));
            }
        } else if candidate.changes(APPLICATION_ID_MEMBER)
            && (self.in_device_group(instance_id)?
                || self.execution()?.assigned_application_id(alias).is_none())
        {
            return Ok(Some(unsupported(alias, &[APPLICATION_ID_MEMBER])));
        }
        if candidate.changes(START_PAUSED)
            && declares_start_paused(&candidate.manifest, instance_id)
            && !self.start_pause_applied_names(instance_id)?
        {
            return Ok(Some(unsupported(alias, &[START_PAUSED])));
        }
        Ok(None)
    }

    /// Workflow #513 B1-4 (module documentation): the apply of a change of one instance's entry, on
    /// the file the apply read (`applied`) and the backend table that takes the change (`registry`),
    /// under the command's `links` and the instance change gate the caller holds. A refusal is
    /// Denied `instance_change_refused` with its `command.rejected` and records and changes nothing
    /// else; a completed apply answers the change (`dry_run` false) with `command.validated` as its
    /// terminal, and of a changed emulator, when it is asked to (`with_device`), both emulators, or the
    /// emulator and the phone.
    pub(super) fn apply_changed_instance(
        &self,
        links: EventLinksDraft,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
        config_sha256: &str,
        with_device: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let plan = match self.plan_changed_instance(applied, registry)? {
            Ok(plan) => plan,
            Err(refused) => return Err(self.refuse_instance_change(links, refused)),
        };
        // Only a changed application, backend or emulator takes the guard, which another member's
        // device step may hold: waited for a moment, and before any other lock but the change gate.
        let instance_guard = if plan.reaches_session() {
            Some(self.instance_guard(plan.instance_id)?)
        } else {
            None
        };
        let admission = match &instance_guard {
            None => None,
            Some(guard) => {
                let until = Instant::now() + EDIT_ADMISSION_WAIT;
                let taken = self
                    .admission_within(guard, until, None)
                    .map_err(RequestFailure::poison_without_terminal)?;
                if taken.is_none() {
                    return Err(self.refuse_instance_change(links, not_quiet(&plan.alias)));
                }
                taken
            }
        };
        // Held to the end: no instruction commits between the checks and the configuration in
        // effect over the file.
        let config_gate = lock(
            &self.config_override_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let PassedEdit {
            checked,
            facts,
            withheld,
        } = match self.check_changed_instance(&plan, admission.as_ref(), &links)? {
            Ok(passed) => passed,
            Err(refused) => {
                drop(config_gate);
                drop(admission);
                return Err(self.refuse_instance_change(links, refused));
            }
        };
        // From here on every failure is the Runtime's own.
        // Fix round 2: as it is registered now: a self-check of the instance that held the guard
        // while the change waited for it may have bound another port.
        let before = self.registered_now(plan.instance_id)?;
        let left_out = before.unresolved_emulator().is_some();
        let swapped = plan
            .swap
            .map(|swap| (swap, plan.instance_id, plan.alias.clone()));
        let bound = match &plan.registration {
            Some(registration) => Some(&registration.registered),
            // An instance the start left without an emulator is bound to nothing: no record of it.
            None => (plan.application_id.is_some() && !left_out).then_some(&before),
        };
        if let Some(bound) = bound {
            super::lifecycle::append_instance_binding_event(&self.ledger, &self.events, bound)?;
            #[cfg(test)]
            self.stop_apply_after_for_test(ApplyStep::Bound)?;
        }
        // Before the configuration facts say the device it has now: a start that finds those as they were
        // drops these itself (`instance_swap.rs`).
        if plan.swap.is_some() {
            self.invalidate_facts_of_device_before(plan.instance_id)?;
        }
        self.record_applied_config(facts, &checked.notes)?;
        // Hot slice 4: what the closed session's self-check said is of the backends before, and so (fix
        // round 2) is every failure counted until now; fix round 1: none of the new ones starts a ladder
        // until they opened once. The same of the emulator before.
        if plan.registration.is_some() || !backends_moved(plan.instance_id, &checked).is_empty() {
            self.invalidate_backend_selfcheck_facts(plan.instance_id)?;
            self.await_first_backend_open(plan.instance_id)?;
        }
        let device = plan.registration.as_ref().map(|registration| {
            Box::new(InstanceDeviceChange::between(
                device_view(&before),
                device_view(&registration.registered),
            ))
        });
        if device.is_some() {
            self.invalidate_stopped_facts(plan.instance_id)?;
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        let change = InstanceChange {
            device: device.filter(|_| with_device),
            ..instance_change(plan.candidate.clone(), false)
        };
        // Its emulator found, the start's withdrawal of it gives way to that of an instance not checked
        // yet, as at a start of the file; the registration decides which of the two stands.
        let found = (left_out && plan.registration.is_some()).then_some(plan.instance_id);
        self.edit_instance_memory(plan, checked)?;
        if let Some(instance_id) = found {
            self.withhold_policy_instance_availability(instance_id)?;
        }
        if let Some((swap, instance_id, alias)) = &swapped {
            self.settle_on_other_device(*swap, *instance_id, alias)?;
        }
        if let Some(display) = &withheld {
            display.registration_changed();
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::InEffect)?;
        let adopted = self
            .instance_reassembler
            .as_ref()
            .is_some_and(|reassembler| reassembler.adopt(config_sha256));
        if !adopted {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Adopted)?;
        drop(withheld);
        drop(config_gate);
        drop(admission);
        // The watch's reader may have waited for either gate.
        if let Some((swap, instance_id, alias)) = &swapped {
            self.join_or_end_device_watch(*swap, *instance_id, alias)?;
            #[cfg(test)]
            self.stop_apply_after_for_test(ApplyStep::Joined)?;
        }
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated(
                EventAction::RuntimeAction,
                EffectDisposition::Performed,
                AuditInput::new(),
            ),
        )?;
        // A setting or a package of the instance changed: the policy driver evaluates again.
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::InstanceChangeApplied { change },
            failure_outcome: None,
        })
    }

    /// The refusals of a change that need no guard, and what its records and memory take: the
    /// change this Runtime makes, the dry run's checks, of a changed emulator its registration
    /// ([`Self::plan_registration`]), the start's settings of the instance
    /// resolved against its registration (a start's refusal of one is `candidate_invalid`) and its
    /// changed recognition binding's marks read. Nothing is written.
    fn plan_changed_instance(
        &self,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
    ) -> EditPlanned {
        let AppliedConfiguration {
            candidate,
            host,
            added,
            application_id,
        } = applied;
        let Some((alias, instance_id)) = candidate.instance.clone() else {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::UnsupportedChange,
            )));
        };
        if let Some(refused) = self.edit_refusal(&candidate, &alias, instance_id)? {
            return Ok(Err(refused));
        }
        let swap = self.device_swap(&candidate, &alias, instance_id)?;
        // The reader hands a registration over exactly for a changed emulator, one given up for a phone or
        // taken for one among them.
        if changes_the_emulator(&candidate) != added.is_some()
            || (swap.is_some() && added.is_none())
        {
            return Ok(Err(unsupported(&alias, &[])));
        }
        let invalid = |cause: Option<Outcome>| {
            let refused = InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                .with_alias(&alias);
            Ok(Err(match cause {
                Some(cause) => refused.caused_by(cause),
                None => refused,
            }))
        };
        // The reader names the application exactly when it is among the members that differ.
        if candidate.changes(APPLICATION_ID_MEMBER) != application_id.is_some() {
            return invalid(None);
        }
        // The dry run's checks; they are made again under the configuration's gate.
        let target = crate::failure_identity::identifier_text(&instance_id);
        if let Err(refused) = self.check_over_candidate(&candidate, Some(target.as_str()))? {
            return Ok(Err(refused));
        }
        let registration = match added {
            None => None,
            Some(added) => {
                match self.plan_registration(registry.as_ref(), &alias, instance_id, added)? {
                    Ok(registration) => Some(registration),
                    Err(refused) => return Ok(Err(refused)),
                }
            }
        };
        if let (Some(swap), Some(registration)) = (swap, &registration)
            && let Some(refused) = off_the_other_kind(swap, &alias, &registration.registered)
        {
            return Ok(Err(refused));
        }
        let registered = match &registration {
            Some(registration) => registration.registered.clone(),
            None => self.registered_now(instance_id)?,
        };
        let record = match super::instance_add::added_instance_record(&host, &registered) {
            Ok(record) => record,
            Err(error) => return invalid(Some(error.outcome())),
        };
        let recognition = if candidate.changes(RECOGNITION_PACKAGE) {
            match host.recognition_packages.get(&alias) {
                Some(path) => {
                    RecognitionEdit::Bound(crate::fact_refresh::read_binding(&alias, path))
                }
                None => RecognitionEdit::Unbound,
            }
        } else {
            RecognitionEdit::Kept
        };
        let quiet = swap.is_some()
            || candidate
                .changed_members
                .iter()
                .any(|member| instance_member_change(member) == Some(InstanceMemberChange::Quiet));
        Ok(Ok(EditPlan {
            candidate,
            host,
            alias,
            instance_id,
            registry,
            record,
            recognition,
            application_id,
            registration,
            swap,
            quiet,
        }))
    }

    /// Module documentation ("The emulator"): the registration the file gives the instance, from one
    /// discovery for an entry bound by one, and its refusals: what a start refuses of the entry, and a
    /// `runtime.instance_bound` the ledger would not take. Nothing is written and the registration held
    /// stays the one in use.
    fn plan_registration(
        &self,
        registry: &dyn crate::InstanceRegistry,
        alias: &str,
        instance_id: InstanceId,
        added: AddedInstance,
    ) -> RegistrationPlanned {
        let spec = match resolved_registration(registry, alias, instance_id, added) {
            Ok(spec) => spec,
            Err(refused) => return Ok(Err(refused)),
        };
        let discovered_at_unix_ms = self.clock.sample()?.unix_ms;
        let staged = match registry.stage_replacement(spec) {
            Ok(staged) => staged,
            Err(error) => {
                return Ok(Err(InstanceChangeRefusal::new(
                    InstanceChangeProblem::CandidateInvalid,
                )
                .with_alias(alias)
                .caused_by(error.outcome())));
            }
        };
        let registered =
            registered_instance_of(alias.to_owned(), staged.resolved(), discovered_at_unix_ms);
        if let Some(refused) = self.refused_binding_record(&registered)? {
            return Ok(Err(refused));
        }
        Ok(Ok(NewRegistration { staged, registered }))
    }

    /// `instance_id` as it is registered now; one that is not is the Runtime's own failure.
    fn registered_now(&self, instance_id: InstanceId) -> RuntimeHostResult<RegisteredInstance> {
        lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .get(&instance_id)
        .cloned()
        .ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeInstanceIdentityMismatch,
                HostLocation::ApplyInstanceChange,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
    }

    /// The refusals of a change under the configuration's gate, which the caller holds with (for a
    /// changed application, backend or emulator) the instance's guard (`admission`): the dry run's checks
    /// once more, the backends in effect, every configuration fact the apply records as the ledger takes
    /// it (`candidate_invalid`, the record's refusal its cause), for a changed emulator that nobody has
    /// the instance in hand, the instance's quiet when a changed
    /// member needs it, for backends that move or another emulator a fence they do not remedy, for a
    /// changed application, backends that move or another emulator its session closed (of the emulator
    /// before, the views' stream first), and (hot slice 4 fix round 1) that none is open. On a swap
    /// away from a phone its sampler and link must be quiet before the close and at the final exit.
    fn check_changed_instance(
        &self,
        plan: &EditPlan,
        admission: Option<&MutexGuard<'_, ()>>,
        links: &EventLinksDraft,
    ) -> EditChecked {
        let target = crate::failure_identity::identifier_text(&plan.instance_id);
        let checked = match self.check_over_candidate(&plan.candidate, Some(target.as_str()))? {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        if let Some(refused) = moved_backends(&plan.candidate, &checked) {
            return Ok(Err(refused));
        }
        let facts = Self::applied_config_facts(
            &plan.candidate.manifest,
            plan.host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Some(cause) = facts.refusal() {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::CandidateInvalid,
            )
            .with_alias(&plan.alias)
            .caused_by(cause)));
        }
        if let Some(refused) = self.takeover_refusal(plan)? {
            return Ok(Err(refused));
        }
        if let Some(registration) = &plan.registration
            && let Some(admission) = admission
        {
            let members = self.members_on_device(plan.instance_id)?;
            if let Some(refused) = self.device_in_use(&plan.alias, &members, admission)? {
                return Ok(Err(refused));
            }
            if let Some(refusal) = self
                .registered_now(plan.instance_id)?
                .same_number_refusal(&registration.registered)
            {
                return Ok(Err(InstanceChangeRefusal::new(
                    InstanceChangeProblem::CandidateInvalid,
                )
                .with_alias(&plan.alias)
                .caused_by(refusal)));
            }
        }
        if plan.quiet && !self.instance_quiet(&plan.alias, plan.instance_id)? {
            return Ok(Err(not_quiet(&plan.alias)));
        }
        let reopens =
            plan.registration.is_some() || !backends_moved(plan.instance_id, &checked).is_empty();
        if reopens && let Some(fence) = self.fence_kept_from_other_backends(plan.instance_id)? {
            return Ok(Err(not_quiet(&plan.alias).caused_by(fence.outcome())));
        }
        let leaves_phone = matches!(plan.swap, Some(DeviceSwap::FromPhone(_)));
        if leaves_phone && !self.phone_free_to_leave(plan.instance_id)? {
            return Ok(Err(not_quiet(&plan.alias)));
        }
        // The views' stream of the emulator before is no session of the instance: it is taken down here
        // and, until the hold is let go, none is opened again.
        let withheld = plan
            .registration
            .is_some()
            .then(|| self.withhold_display(plan.instance_id, EmulatorInstanceAction::Stop));
        if plan.swap.is_some()
            && (!withheld.as_ref().is_some_and(DisplayHold::closed)
                || self.execution()?.display_stream_left(&plan.alias) != 0)
        {
            return Ok(Err(not_quiet(&plan.alias)));
        }
        if (plan.application_id.is_some() || reopens)
            && let Some(admission) = admission
            && let Some(refused) = self.close_before_application(
                (plan.instance_id, &plan.alias),
                links.clone(),
                LeaseReleaseReason::InstancePaused,
                admission,
            )?
        {
            return Ok(Err(refused));
        }
        if self.session_left_open(plan, &checked)? {
            return Ok(Err(not_quiet(&plan.alias).caused_by(Outcome::new(
                ExecutionKernelCode::ExecutionEndpointRebindSessionOpen,
            ))));
        }
        // A request could join the queue, and a background step of the phone start, during the close.
        // The registration before is sealed, and a phone's two memberships are removed, only with
        // the final check: no other refusal can follow and the first binding is still ahead.
        if plan.registration.is_some() {
            let look = if leaves_phone {
                LastLook::LeavesPhone
            } else {
                LastLook::Registration
            };
            if let Some(refused) = self.seal_registrations(
                self.device_key(plan.instance_id),
                &plan.alias,
                &[plan.instance_id],
                look,
                false,
            )? {
                return Ok(Err(refused));
            }
        }
        Ok(Ok(PassedEdit {
            checked,
            facts,
            withheld,
        }))
    }

    /// Hot slice 4 fix round 1 (the coordinator's ruling: the last guard against a stop of the whole
    /// Runtime): whether the instance still has a session though the change is about to give its
    /// registration another application, other backends or another emulator, which the kernel refuses
    /// while one is open, after the records, as the Runtime's own failure (another emulator's
    /// registration would leave the session on the one before). The close before leaves none, but whether
    /// there is one to close is judged by the two configurations ([`backends_moved`]) and what is
    /// registered anew by the registration itself, so it is asked here of the registration.
    fn session_left_open(
        &self,
        plan: &EditPlan,
        checked: &CheckedCandidate,
    ) -> Result<bool, RequestFailure> {
        let registers = plan.application_id.is_some()
            || plan.registration.is_some()
            || (changes_a_backend(&plan.candidate)
                && match backends_named(&checked.over, plan.instance_id)? {
                    Some(backends) => self.registers_other_backends(&plan.alias, &backends)?,
                    None => false,
                });
        Ok(registers
            && self
                .execution()?
                .has_session(plan.instance_id)
                .map_err(|error| {
                    RuntimeHostError::execution(HostLocation::ApplyInstanceChange, &error)
                })?)
    }

    /// A swap must not borrow a pause that ends by itself. Other changes refuse [`REALTIME_MEMBERS`]
    /// only while the instance's takeover is realtime.
    fn takeover_refusal(
        &self,
        plan: &EditPlan,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let kept = plan
            .candidate
            .changed_members
            .iter()
            .filter(|member| REALTIME_MEMBERS.contains(&member.as_str()))
            .map(|member| member_path(&plan.alias, member))
            .collect::<Vec<_>>();
        if plan.swap.is_some() {
            // A swap is exclusive. Read the holder and its deadline together under the admission guard.
            let pauses = lock(&self.scheduling_pause, HostLocation::ApplyInstanceChange)?;
            if let Some(due) = pauses.expiry_of(&plan.alias)
                && let Some(pause) = pauses.instance_state(&plan.alias)
            {
                return Ok(Some(
                    not_quiet(&plan.alias)
                        .with_keys(kept)
                        .held_until(pause.pause_reason, due),
                ));
            }
        }
        if kept.is_empty() {
            return Ok(None);
        }
        Ok(self
            .realtime_takeover(&plan.alias)?
            .map(|hold| not_quiet(&plan.alias).with_keys(kept).held_by(hold)))
    }

    /// Module documentation ("Quiet"): whether nothing of `instance_id` (`alias`) runs, holds its
    /// device or waits for it but what its pause holds back, judged in one step under the
    /// queue-order lock of its device, which every request takes as it queues or is granted there.
    /// Nothing is waited for or changed.
    fn instance_quiet(&self, alias: &str, instance_id: InstanceId) -> Result<bool, RequestFailure> {
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        Ok(self.released_with_no_run(alias, instance_id)?
            && lock(&self.scheduler, HostLocation::ApplyInstanceChange)?
                .instance_is_quiet(instance_id))
    }

    /// Module documentation ("The application", "The two backends", "The emulator"): the session the quiet
    /// instance `instance_id` (`alias`) still holds closed under its admission guard (`admission`),
    /// nothing when it holds none. Fix round 1: as a
    /// pause's hand-back closes it, so the entries of the instance its pause holds back, which its
    /// quiet lets wait, are not ahead of the close lease. `Some`: the refusal of the change, nothing
    /// of it recorded. Hot slice 6 (`instance_rebind.rs`): of a handset about to be bound anew too, its
    /// lease released with `release_reason`; without a pause nothing is passed over.
    pub(super) fn close_before_application(
        &self,
        (instance_id, alias): (InstanceId, &str),
        links: EventLinksDraft,
        release_reason: LeaseReleaseReason,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let closed = self.close_retained_instance_with(
            instance_id,
            links.clone(),
            false,
            release_reason,
            true,
            admission,
        )?;
        let close_error = match closed {
            RetainedClose::Ran(Ok(())) => return Ok(None),
            RetainedClose::Ran(Err(close_error)) => close_error,
            RetainedClose::LeaseRefused(error) => {
                return Ok(Some(not_quiet(alias).caused_by(error.outcome())));
            }
        };
        let Some(unconfirmed) = self.settle_retained_close_failure(
            HostLocation::ApplyInstanceChange,
            instance_id,
            &close_error,
        )?
        else {
            return Ok(None);
        };
        match self.contain_failure(unconfirmed, Some(instance_id), links)? {
            Contained::Latched(error) => Err(RequestFailure::poison_without_terminal(error)),
            Contained::Fenced(error) | Contained::Failed(error) => {
                Ok(Some(not_quiet(alias).caused_by(error.outcome())))
            }
        }
    }

    /// The memory of a change (module documentation), each by its own lock; every failure is the
    /// Runtime's own.
    fn edit_instance_memory(
        &self,
        plan: EditPlan,
        checked: CheckedCandidate,
    ) -> RuntimeHostResult<()> {
        let startup_taken_away =
            plan.candidate.changes(STARTUP_PACKAGE_MEMBER) && plan.record.startup_package.is_none();
        // A new registration is built of the file's backends, not of those an instruction set over it.
        let takes_backends = changes_a_backend(&plan.candidate) || plan.registration.is_some();
        let EditPlan {
            host,
            alias,
            instance_id,
            registry,
            record,
            recognition,
            application_id,
            registration,
            swap,
            ..
        } = plan;
        self.take_applied_config_of_change(checked.over)?;
        let changes_device = registration.is_some();
        if let Some(NewRegistration { staged, registered }) = registration {
            self.replace_instance_registration_live(registered, staged, registry.as_ref())?;
        }
        // Hot slice 4: its session was closed before, under the guard still held, if they move.
        if takes_backends {
            self.take_backends_in_effect(&alias)?;
        }
        self.replace_instance_record_live(instance_id, record)?;
        if changes_device {
            self.forget_device_before(&alias, instance_id)?;
        }
        // Fix round 1: a claim that waited behind the pause has nothing to run any more; one the
        // entry still names a package for runs that package when it is granted
        // (`run_startup_claim`).
        if startup_taken_away {
            self.cancel_queued_startup_claims(instance_id)
                .map_err(|failure| *failure.error)?;
        }
        // A start of an entry that does not declare the member leaves nothing to apply at the
        // release of its pause.
        if !host.start_paused.contains(&instance_id) {
            lock(
                &self.start_pause_unapplied,
                HostLocation::ApplyInstanceChange,
            )?
            .remove(&instance_id);
        }
        match recognition {
            RecognitionEdit::Kept => {}
            RecognitionEdit::Bound(binding) => {
                self.insert_fact_refresh_binding(alias.clone(), binding)?;
            }
            RecognitionEdit::Unbound => self.remove_fact_refresh_binding(&alias)?,
        }
        // Since 0.12.201: a fence other backends may mend was the device's before; gone before the ladders,
        // whose end would hand it to a person.
        if swap.is_some() {
            lock(&self.resource_fences, HostLocation::ApplyInstanceChange)?.remove(&instance_id);
        }
        // Fix round 2: a ladder that waited behind the pause may be bound to a return-home package
        // of the application before; since 0.12.200: or was raised by a failure on the emulator before.
        if changes_device || application_id.is_some() {
            self.drop_ladders_of_changed_entry(instance_id)?;
        }
        // After its block ended there with its records: what is left of its tasks whose runs failed on the
        // emulator before, their waits and their being set aside among it. No run of it is still to settle.
        if changes_device {
            let at = HostLocation::ApplyInstanceChange;
            lock(&self.entry_blocks, at)?.forget_instance(instance_id);
            lock(&self.failure_pairs, at)?.forget_instance(instance_id);
        }
        match application_id {
            Some(application_id) => registry.set_application(&alias, instance_id, &application_id),
            None => Ok(()),
        }
    }

    /// Module documentation ("The emulator"): what the Runtime measured or counted of the emulator
    /// `instance_id` (`alias`) was on, each by its own lock, as a start holds none of it; and the process
    /// images handed over again, the new registration's program among them.
    fn forget_device_before(&self, alias: &str, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        lock(&self.emulator_watch, at)?.forget_instance(instance_id);
        lock(&self.observe_marks, at)?.forget_instance(instance_id);
        lock(&self.touch_history, at)?.forget_instance(alias);
        lock(&self.performance, at)?.forget_instance(alias);
        self.hand_over_owned_images_of_registered()
    }
}

/// Whether the file's entry of `instance_id` declares `start_paused` `true`, as its manifest's row
/// says.
fn declares_start_paused(manifest: &RuntimeConfigManifest, instance_id: InstanceId) -> bool {
    let key = instance_key(
        &crate::failure_identity::identifier_text(&instance_id),
        START_PAUSED,
    );
    manifest
        .parameters
        .iter()
        .any(|row| row.key == key && row.value == FactScalar::Boolean(true))
}
