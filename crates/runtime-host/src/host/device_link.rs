// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #398 RD-2 (model-398 v1.1 §4; board #387 ruling A9): the wired device link of the
//! handsets, and its wait and restore.
//!
//! - **Watch.** One `adb track-devices` process per Runtime (the provider's
//!   `open_device_link_watch`), started after the daemon-start preparation and only when a bound
//!   handset is registered; nothing polls. Its reader thread hands every event to
//!   [`HostShared::device_link_event`]; the lease sweep's tick runs the timers
//!   ([`tick`]): the settle wait, the restore retries and the watch's restarts, all measured on
//!   the host clock.
//! - **States.** [`LinkMachine`] keeps each bound handset's link state as adb reports it
//!   (`device`, `absent`, `offline`, `unauthorized`, `no_permissions`, `other`) and the Runtime's
//!   own `unwatched`; an unbound handset stays `unbound` (RD-1b). There is no "disconnected"
//!   status of its own: leaving `device` withdraws the policy availability through the one
//!   self-check gate, under the source `device_link:<state>`, records `device_link_waiting`
//!   once per state, writes `device.link` and `device.connected = false`, closes the retained
//!   session and drops the self-check facts, so the instance is available again only after a
//!   preparation passes (§4.2).
//! - **Window control.** Leaving `device` revokes the physical device's old control before the
//!   transition leaves the links lock. Seeing `device` again does not restore that permission.
//!   A complete preparation belongs to the generation in which its backends opened. A settled
//!   member left unprepared only by its own released pause may instead use the window's private
//!   first capture and touch handshake. That exception never settles a restore or a policy gate.
//! - **Restore.** Back at `device`, after `device_link.settle_ms` the handset's preparation runs
//!   on a self-check claim of its queue (`HostClaimWork::LinkRestore`, today's connection
//!   preparation; no new claim kind). Passed: `device_link_restored` and
//!   `device.connected = true`, the gate restores the availability. Failed: today's preparation
//!   failure (its backend codes start the ladder by `preparation_backend`), then the next try
//!   after each wait of `device_link.restore_retry_ms`; used up, the Runtime waits for the next
//!   link change or a person's self-check (§4.3).
//! - **Every application of a phone comes back** (since 0.12.198). The restore is each handset's own,
//!   the members of one device's too, whose preparations take turns in the device's queue. The first
//!   list takes a handset for prepared, and queues nothing for it, only while nothing withholds it: one
//!   the start passed over is withheld, whatever a self-check stored before a clean restart says. While
//!   the device is held for another member's unconfirmed close (Workflow #437 G1), which would refuse
//!   the preparation's claim, the preparation stays owed ([`Owed::DeviceHeld`]), told once, and no try
//!   is spent. A handset's availability follows its link into each state it is in, `device` and "not
//!   yet listed" too ([`HostShared::follow_device_link`]), so no withdrawal names a state the handset
//!   left, and a self-check that fails is the reason itself.
//! - **A handset an instance pause holds is left alone** (since 0.12.198; `contracts/scheduling-pause.md`,
//!   "Restore at start"): a person or an agent may have the phone in hand. As the start passes it over,
//!   its link's restore queues no claim and opens nothing while the pause stands, in any stage
//!   ([`Owed::Paused`]; the global pause is none); it stays withheld, and the phone's other applications
//!   come back without it. When the pause ends, the resume's own reconnect (`resume_reconnect`: a
//!   resume's, a deferred one's, a deadline's) prepares it, and once that passed the restore has nothing
//!   left to do; a pause that ends without one, or whose reconnect failed, leaves the preparation to the
//!   restore ([`HostShared::look_at_restore`]).
//! - **Offline.** `device_link.offline_action = kick_once` sends one `adb -s <serial> reconnect`
//!   per `offline` episode; `wait` sends nothing. `unauthorized` only waits. Nothing here runs
//!   `kill-server`, `reboot`, `usb` or `tcpip`. Workflow #437 AG-1 (the coordinator's rulings of
//!   12-05, 5): the members of a device group of several bound to one device share their device's
//!   one reconnect per episode: the first of them in id order to go `offline` sends it and every
//!   other member counts it as its own ([`LinkMachine::with_devices`]); each member still waits,
//!   records and restores as its own handset.
//! - **Watch failures.** A watch that ends is started again after each wait of
//!   `device_link.watch.restart_backoff_ms` (`device_watch_restarted`); one that cannot start,
//!   reads an output of unknown shape, or ends more than `watch.restart_limit` times within
//!   `watch.restart_window_ms` is failed (`device_watch_failed`): every handset is `unwatched`
//!   and unavailable, emulators go on, and a person's self-check of a handset starts it again.
//!   Since 0.12.197 each `device_watch_failed` record is also a line of the daemon's log, an
//!   error ([`HostShared::record_watch_failure`]).
//! - **A first list that does not come** (since 0.12.198). adb writes the device list as soon as it is
//!   asked, so an opened watch has the time adb has for one command
//!   (`DeviceLinkWatch::first_list_within`) to give its first. One that has not is told as a failed
//!   watch, once (`device_watch_failed`, `first_list_overdue`), and every handset is `unwatched`;
//!   but its process runs, so it is left reading: a first list that comes after all is
//!   `device_watch_recovered`, and each handset goes on by its state in it, one at `device` through
//!   its settle wait and its restore. Its end is any watch's (it is started again), and a person's
//!   self-check of a handset meanwhile starts another in its place.
//! - **Lines no device is read from** (since 0.12.198). They are left out of their list, and the other
//!   lines are read; a list with more of them than the one before it is `device_watch_lines_skipped`.
//! - **In flight.** A run whose device failed while the watch sees its handset at another state
//!   than `device` ends with `device_link_lost` (the device failure its cause,
//!   [`HostShared::device_link_lost`]); since 0.12.197 one that failed while its handset is
//!   `unwatched`, and one whose display map or task geometry failed, keeps its own code; since
//!   0.12.198 so does one that its navigation, or a page or a dialog it met, ended. A
//!   climbing ladder is interrupted (A9, `device_link_hold`).
//! - **A handset added while the Runtime runs** (Workflow #513 B1-H1, the coordinator's rulings of
//!   12-05; [`add_handset`]). A bound Android handset an `ApplyInstanceChange` adds joins the
//!   machine as a start's handsets do, not yet listed, held by its first-start pause like a handset
//!   paused at a start (its link's restore leaves it alone until its resume). No watch runs (the first
//!   handset): one is opened as the start opens it. One runs: its process lists the handsets
//!   registered when it started, so a watch that lists the new one is started first and the running
//!   one is stopped only once the new one runs; a new one that cannot start (or that the provider
//!   does not open, fix round 1) leaves the running one as it is and only the new handset
//!   `unwatched` (`device_watch_failed` naming it), until a person's self-check of it asks again at
//!   the next tick; no other handset changes. The watch
//!   restarting: its restart lists the handset. The watch failed: the handset is `unwatched` with
//!   the others, until a person's self-check. A running watch whose stop cannot be confirmed, and a
//!   reader that cannot start, are fatal, as at a tick. One gate orders every opening of a watch.
//!   Since 0.12.197 a handset that joins others on their device is keyed to it, so an `offline` episode
//!   whose reconnect another member sent sends none for it.
//! - **A handset removed while the Runtime runs** (since 0.12.197; [`forget_handset`]). It leaves the
//!   machine as soon as its removal's door closed: from then on nothing the watch reports of it is
//!   read, no restore of it is asked, and of a step already under way for it a failure for want of its
//!   instance is observed (`device_link_observed` with that failure's code) and is no failure, while any
//!   other failure goes its usual way. The watch is one process that reads the adb server's whole
//!   device list, and the machine is the list of whose states are read from it, so the running watch
//!   goes on untouched for the other handsets, another application of the same phone among them: no
//!   process is stopped or started, and no link of theirs moves. Its next opening lists the handsets
//!   registered then. The last handset removed ends the watch, as a start without one opens none
//!   ([`end_watch_without_handsets`]); the next one added opens it again. A running watch still names a
//!   handset removed by the serial it had, so of an alias added again it is not read until a watch that
//!   lists it runs ([`LinkMachine::on_links`]).
//! - **A handset bound anew while the Runtime runs** (since 0.12.200; `instance_rebind.rs`). It leaves
//!   the machine and, bound to a phone, joins it again, each as above: the running watch names it by the
//!   phone before, so it is read once a watch that lists the phone it has now runs. It is under no
//!   first-start pause: at `device`, and after its settle wait, its restore prepares it.
//! - **An application moved between an emulator and a phone** (since 0.12.201; `instance_swap.rs`). One that
//!   gives its phone up leaves as a removed handset does, one that takes a phone joins as an added one
//!   does, held by the pause its change needs as by a first-start one. A step belongs to the membership
//!   that decided it. Its work pins that membership through its last record, including a preparation's
//!   report after it released its key. A swap refuses a pinned member instead of waiting for the reader.
//!
//! No record names a device serial: a handset is its label `handset:<alias>`.

use super::emulator_instance::DEVICE_CONNECTED_FACT_KEY;
use super::failure_scope::Contained;
use super::host_claims::{HostClaimWork, HostKey};
use super::lease::HostClaim;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::RawSource;
// The runtime fact of a handset's link state (instance scope, string, model-398 §4.7): the
// contract's key, which the Lab reads too (Workflow #513 B1-H2 fix round 1).
use actingcommand_contract::{
    DEVICE_LINK_FACT_KEY, DeviceLinkState, DeviceWatchProblem, FactValue as RuntimeFactValue,
    LeasePriority,
};
use actingcommand_device::handset_label;
use actingcommand_execution_kernel::{DeviceLinkWatch, DeviceLinkWatchEvent, DeviceLinkWatchStop};
use actingcommand_runtime_config::{DeviceLinkConfig, OfflineAction};

/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): the runtime fact of an
/// iOS handset's device system (instance scope, string `ios`), recorded at the start; an Android
/// handset and an emulator have none.
pub(super) const DEVICE_SYSTEM_FACT_KEY: &str = "device.system";
/// Workflow #479 F-2: the runtime fact of whether the private binding file binds a phone to an iOS
/// handset (instance scope, boolean), recorded at the start beside [`DEVICE_SYSTEM_FACT_KEY`].
pub(super) const DEVICE_BOUND_FACT_KEY: &str = "device.bound";

/// Evidence for a window only. Neither an exhausted restore nor a failure is a pause.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ControlPreparation {
    #[default]
    Missing,
    PausedAtStart,
    Passed,
    Failed,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct ControlLink {
    // The marker changes even on two link edges within one clock tick.
    epoch: Arc<()>,
    listed: bool,
    stable_at_ms: Option<u64>,
    preparation: ControlPreparation,
}

pub(super) enum ControlCheck {
    Startup,
    Link { generation: u64, epoch: Arc<()> },
}

pub(super) enum ControlReadiness {
    Blocked,
    Prepared,
    PausedOnly,
}

/// What the Runtime knows about one bound handset's link.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HandsetLink {
    alias: String,
    /// The machine's addition that brought this member in (0 for a member at startup).
    joined: u64,
    /// The last state the watch reported (or `unwatched`); `None` before its first list.
    state: Option<DeviceLinkState>,
    /// The state `device_link_waiting` was last recorded for, until the link is restored.
    waiting: Option<DeviceLinkState>,
    restore: Restore,
    control: ControlLink,
    /// Since 0.12.198: why the preparation the restore waits for is not asked for, as the last tick
    /// found it.
    owed: Option<Owed>,
    /// Whether this `offline` episode's one reconnect was sent (`kick_once`).
    kicked: bool,
}

impl HandsetLink {
    /// The handset `alias`, not yet listed.
    fn new(alias: String) -> Self {
        Self {
            alias,
            joined: 0,
            state: None,
            waiting: None,
            restore: Restore::Idle,
            control: ControlLink::default(),
            owed: None,
            kicked: false,
        }
    }

    /// The handset is back: the one action of a restore that ended well.
    fn restored(&mut self, instance_id: InstanceId) -> LinkAction {
        self.restore = Restore::Idle;
        self.owed = None;
        self.waiting = None;
        LinkAction::Restored { instance_id }
    }
}

/// Since 0.12.198: why a handset's preparation stays owed, however long its time has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owed {
    /// An instance pause holds the handset, or held it until a reconnect of its end, which prepares
    /// the handset itself.
    Paused,
    /// Its device is held for another member's unconfirmed close (Workflow #437 G1).
    DeviceHeld,
}

/// Since 0.12.198: a handset whose restore waits to ask for a preparation, as a tick looks at it.
struct WaitingRestore {
    instance_id: InstanceId,
    alias: String,
    owed: Option<Owed>,
    /// Whether the time of the preparation has come.
    due: bool,
}

/// Since 0.12.198: what a tick found of a [`WaitingRestore`].
enum RestoreFound {
    /// Nothing keeps the preparation back: it is asked for at its time.
    Free,
    /// It stays owed.
    Owed(Owed),
    /// The reconnect at the end of its pause prepared the handset: nothing is owed any more.
    Prepared,
}

/// Where a handset's restore stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restore {
    Idle,
    /// `device` since `since_ms`: the preparation is queued once `settle_ms` passed.
    Settling {
        since_ms: u64,
    },
    /// A preparation is queued or running; `attempt` failed ones came before it.
    Preparing {
        attempt: usize,
    },
    /// `attempt` preparations failed; the next is queued at `due_ms`.
    Retrying {
        attempt: usize,
        due_ms: u64,
    },
}

impl Restore {
    /// Whether the next preparation still has to be asked for.
    const fn waits(self) -> bool {
        matches!(self, Self::Settling { .. } | Self::Retrying { .. })
    }

    /// How many preparations failed before the one whose time has come at `now_ms`; `None` when none
    /// has.
    fn due(self, now_ms: u64, config: &DeviceLinkConfig) -> Option<usize> {
        match self {
            Self::Settling { since_ms } if now_ms.saturating_sub(since_ms) >= config.settle_ms => {
                Some(0)
            }
            Self::Retrying { attempt, due_ms } if now_ms >= due_ms => Some(attempt),
            Self::Idle | Self::Settling { .. } | Self::Preparing { .. } | Self::Retrying { .. } => {
                None
            }
        }
    }
}

/// Where the watch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchState {
    /// No watch runs: no bound handset, or before the start opened it.
    Idle,
    Running,
    /// The watch ended with `problem`; it starts again at `due_ms`.
    Restarting {
        due_ms: u64,
        problem: DeviceWatchProblem,
    },
    /// The watch failed; a person's self-check of a handset starts it again.
    Failed,
}

/// Since 0.12.198: where the running watch's first list stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum FirstList {
    /// It came, or no watch runs.
    #[default]
    Settled,
    /// It has until `due_ms`.
    Awaited { due_ms: u64 },
    /// It did not come in time and that was told; the watch still runs.
    Overdue,
}

/// What a handset's link change asks the host to do (model-398 §4.2, §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkAction {
    /// The handset left `device` for `state`, or changed state while away: `device.link`,
    /// `device.connected = false` for a state adb reports, the availability withdrawn under
    /// `device_link:<state>`, `device_link_waiting`, and for a state adb reports the retained
    /// session closed and the self-check facts dropped.
    Waiting {
        instance_id: InstanceId,
        state: DeviceLinkState,
    },
    /// Only `device.link` (and `device.connected = false` for a state adb reports) changes, and the
    /// availability follows it.
    LinkState {
        instance_id: InstanceId,
        state: DeviceLinkState,
    },
    /// The first list found a prepared handset at `device`: `device.link` and
    /// `device.connected = true`.
    Linked { instance_id: InstanceId },
    /// Queue the handset's preparation on a self-check claim.
    Prepare { instance_id: InstanceId },
    /// One `adb -s <serial> reconnect` of the handset's transport.
    Reconnect { instance_id: InstanceId },
    /// The preparation passed: `device_link_restored` and `device.connected = true`.
    Restored { instance_id: InstanceId },
    /// Since 0.12.198: the handset's preparation begins to be owed for its device's hold for another
    /// member: one `device_held_for_member_close` record naming that member.
    DeviceHeld { instance_id: InstanceId },
}

/// What the watch's own state asks the host to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WatchAction {
    /// Start the watch again; `device_watch_restarted` with the problem that ended it.
    Restart { problem: DeviceWatchProblem },
    /// `device_watch_failed`; every handset is then `unwatched` (its own `Waiting`).
    Failed { problem: DeviceWatchProblem },
    /// `device_watch_recovered`: the first list of a watch told `first_list_overdue`.
    Recovered,
    /// Workflow #513 B1-H1: a person's self-check of a handset the running watch does not list:
    /// start a watch that lists it, and stop the running one once the new one runs.
    Relist,
}

/// Workflow #513 B1-H1: what the host does for a handset added while the Runtime runs, by where
/// the watch stood ([`LinkMachine::add`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Joined {
    /// No watch runs: open one, as the start does.
    Open,
    /// A watch runs that does not list the handset: start one that does, then stop the running
    /// one.
    Relist,
    /// The watch restarts at its time and lists the handset then.
    Waits,
    /// The watch failed: the handset is `unwatched` (its own `Waiting`).
    Unwatched(LinkActions),
}

/// The actions of one step of [`LinkMachine`], the watch's first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct LinkActions {
    pub(super) watch: Option<WatchAction>,
    pub(super) links: Vec<LinkAction>,
}

/// Whether adb reports `state` itself (the others are the Runtime's own).
const fn reported_by_adb(state: DeviceLinkState) -> bool {
    !matches!(
        state,
        DeviceLinkState::Unwatched | DeviceLinkState::Unbound | DeviceLinkState::Device
    )
}

/// Whether a lost device link can be why a run failed with `error`
/// ([`HostShared::device_link_lost`]): a failure of the device itself, told by its projection. A
/// failure of the run's display map or task geometry has that projection too and is none
/// ([`RuntimeHostError::into_display_failure`]): the device delivered its frame. Nor is a verdict of
/// the run itself ([`RuntimeHostError::into_run_verdict`]): the page it met, or missed, ended it.
fn lost_link_explains(error: &RuntimeHostError) -> bool {
    error.lifecycle.resource_quiescence != Some(ResourceQuiescence::Unconfirmed)
        && error.code() != HostCode::ExternalAdbServerChanged.as_str()
        && !error.is_display_failure()
        && !error.is_run_verdict()
        && matches!(
            error.projection().code,
            RuntimeErrorCode::BackendOperationFailed
                | RuntimeErrorCode::BackendOpenFailed
                | RuntimeErrorCode::CaptureFailed
        )
}

/// The link state machine of the bound handsets and their watch (model-398 §4.2, §4.3). Pure:
/// the host gives it the time and the configuration in effect and carries out its actions.
#[derive(Debug, Default)]
pub(super) struct LinkMachine {
    handsets: BTreeMap<InstanceId, HandsetLink>,
    /// A batch of actions can reach only memberships present when the batch was made.
    additions: u64,
    watch: Option<WatchState>,
    first_list: FirstList,
    /// The monotonic times of the watch's restarts that are still within the window.
    restarts: VecDeque<u64>,
    /// Workflow #513 B1-H1: the handsets added while the watch ran, which its process does not list
    /// (it lists the handsets registered when it started), until a watch that lists them runs.
    unlisted: BTreeSet<InstanceId>,
    /// Workflow #513 B1-H1: a person's self-check of an unlisted handset asked for a watch that
    /// lists it at the next tick.
    relist_due: bool,
    /// Workflow #437 AG-1: each handset's device key, by instance id, as the start's member →
    /// device key map gives it; a handset it does not name is alone on its device.
    devices: BTreeMap<InstanceId, InstanceId>,
}

impl LinkMachine {
    /// The machine of `handsets` (instance id, alias), every link not yet listed.
    pub(super) fn new(handsets: impl IntoIterator<Item = (InstanceId, String)>) -> Self {
        Self {
            handsets: handsets
                .into_iter()
                .map(|(instance_id, alias)| (instance_id, HandsetLink::new(alias)))
                .collect(),
            additions: 0,
            watch: Some(WatchState::Idle),
            first_list: FirstList::Settled,
            restarts: VecDeque::new(),
            unlisted: BTreeSet::new(),
            relist_due: false,
            devices: BTreeMap::new(),
        }
    }

    /// Workflow #437 AG-1 (the coordinator's ruling 5): the machine whose handsets are keyed to
    /// their devices by `devices` (instance id → device key), so that one `offline` episode of a
    /// device sends one reconnect whichever of its members report it.
    pub(super) fn with_devices(mut self, devices: BTreeMap<InstanceId, InstanceId>) -> Self {
        self.devices = devices;
        self
    }

    /// Whether the machine watches any handset.
    pub(super) fn watches_handsets(&self) -> bool {
        !self.handsets.is_empty()
    }

    /// Workflow #513 B1-H1 (the coordinator's rulings 45, 46): the bound handset `instance_id`
    /// (`alias`), added while the Runtime runs, joins the machine not yet listed, as a start's
    /// handsets do; what the host does for it by where the watch stands ([`Joined`]). A running
    /// watch does not list it until one that does runs.
    pub(super) fn add(&mut self, instance_id: InstanceId, alias: String) -> Joined {
        let mut handset = HandsetLink::new(alias);
        self.additions = self.additions.saturating_add(1);
        handset.joined = self.additions;
        let joined = match self.watch {
            None | Some(WatchState::Idle) => Joined::Open,
            Some(WatchState::Running) => {
                self.unlisted.insert(instance_id);
                Joined::Relist
            }
            Some(WatchState::Restarting { .. }) => Joined::Waits,
            Some(WatchState::Failed) => {
                let mut links = Vec::new();
                unwatch(instance_id, &mut handset, &mut links);
                Joined::Unwatched(LinkActions { watch: None, links })
            }
        };
        self.handsets.insert(instance_id, handset);
        joined
    }

    /// Workflow #437 AG-1: the handset `instance_id`, added while the Runtime runs, is on the device
    /// `device` ([`Self::with_devices`]).
    pub(super) fn on_device(&mut self, instance_id: InstanceId, device: InstanceId) {
        self.devices.insert(instance_id, device);
    }

    /// The handset `instance_id`, removed while the Runtime runs, leaves the machine: a start of a
    /// configuration without it never had it. The watch and every other handset stay as they are.
    /// Nothing for an instance the machine does not have.
    pub(super) fn forget(&mut self, instance_id: InstanceId) {
        self.handsets.remove(&instance_id);
        self.unlisted.remove(&instance_id);
        self.devices.remove(&instance_id);
    }

    /// The watch ended with the last handset: as before the first one.
    fn watch_closed(&mut self) {
        self.watch = Some(WatchState::Idle);
        self.first_list = FirstList::Settled;
        self.restarts.clear();
        self.unlisted.clear();
        self.relist_due = false;
    }

    /// Workflow #513 B1-H1: whether a watch runs that does not list a handset the machine has.
    pub(super) fn relists(&self) -> bool {
        self.watch == Some(WatchState::Running) && !self.unlisted.is_empty()
    }

    /// Workflow #513 B1-H1 (the coordinator's ruling 45): a watch that would list the unlisted
    /// handsets could not start. The running watch goes on; each unlisted handset is `unwatched`
    /// (its own `Waiting`) until a person's self-check of it. Those handsets (id, alias), for the
    /// failure's records.
    pub(super) fn relist_failed(&mut self) -> (LinkActions, Vec<(InstanceId, String)>) {
        let mut actions = LinkActions::default();
        let mut unwatched = Vec::new();
        for instance_id in &self.unlisted {
            if let Some(handset) = self.handsets.get_mut(instance_id) {
                unwatched.push((*instance_id, handset.alias.clone()));
                unwatch(*instance_id, handset, &mut actions.links);
            }
        }
        (actions, unwatched)
    }

    /// Workflow #513 B1-H1 (the coordinator's ruling 45): a person's self-check of a handset the
    /// running watch does not list asks for a watch that lists it at the next tick.
    pub(super) fn relist(&mut self, instance_id: InstanceId) {
        if self.watch == Some(WatchState::Running) && self.unlisted.contains(&instance_id) {
            self.relist_due = true;
        }
    }

    /// Workflow #513 B1-H1, tests only: the aliases of the handsets the machine has.
    #[cfg(test)]
    pub(super) fn aliases(&self) -> BTreeSet<String> {
        self.handsets
            .values()
            .map(|handset| handset.alias.clone())
            .collect()
    }

    /// The alias of a watched handset.
    pub(super) fn alias(&self, instance_id: InstanceId) -> Option<&str> {
        self.handsets
            .get(&instance_id)
            .map(|handset| handset.alias.as_str())
    }

    /// The alias of the watched handset `instance_id` when its step `action` still stands: `None`
    /// for a step to a link state the handset is no longer in.
    fn alias_for(&self, instance_id: InstanceId, action: &LinkAction) -> Option<&str> {
        let handset = self.handsets.get(&instance_id)?;
        let stands = match *action {
            LinkAction::Waiting { state, .. } | LinkAction::LinkState { state, .. } => {
                handset.state == Some(state)
            }
            LinkAction::Linked { .. }
            | LinkAction::Prepare { .. }
            | LinkAction::Reconnect { .. }
            | LinkAction::Restored { .. }
            | LinkAction::DeviceHeld { .. } => true,
        };
        stands.then_some(handset.alias.as_str())
    }

    /// The link state that holds a watched handset: its last known state when that is not
    /// `device`; `None` for a handset at `device` or not yet listed, and for any other
    /// instance.
    pub(super) fn hold(&self, instance_id: InstanceId) -> Option<DeviceLinkState> {
        self.handsets
            .get(&instance_id)
            .and_then(|handset| handset.state)
            .filter(|state| *state != DeviceLinkState::Device)
    }

    /// The watch opened. Workflow #513 B1-H1: its process lists every handset registered, so none
    /// is unlisted.
    pub(super) fn watch_opened(&mut self) {
        self.watch = Some(WatchState::Running);
        self.first_list = FirstList::Settled;
        for handset in self.handsets.values_mut() {
            handset.control.listed = false;
        }
        self.unlisted.clear();
        self.relist_due = false;
    }

    /// The watch that opened has until `due_ms` to give its first list ([`Self::on_tick`]).
    pub(super) fn await_first_list(&mut self, due_ms: u64) {
        self.first_list = FirstList::Awaited { due_ms };
    }

    /// The watch could not be started, at the start or at a restart (`spawn_failed`): it is
    /// failed (§4.3).
    pub(super) fn watch_spawn_failed(&mut self) -> LinkActions {
        self.fail_watch(DeviceWatchProblem::SpawnFailed)
    }

    /// One list of the watch: each handset's link state by its alias. `prepared` names the
    /// handsets whose stored self-check passes and that nothing withholds until a preparation, read
    /// for a handset's first list only. Workflow
    /// #437 AG-1 (the coordinator's ruling 5): a reconnect is sent once per device and `offline`
    /// episode; a member whose device's reconnect another member sent counts it as its own. A handset
    /// the running watch does not list (added since it opened) is not read from its list, which may
    /// name the alias by the phone a handset removed before had. The first list of a watch told
    /// `first_list_overdue` is its recovery.
    pub(super) fn on_links(
        &mut self,
        now_ms: u64,
        config: &DeviceLinkConfig,
        links: &BTreeMap<String, DeviceLinkState>,
        prepared: &BTreeSet<InstanceId>,
    ) -> LinkActions {
        let mut actions = LinkActions::default();
        if std::mem::take(&mut self.first_list) == FirstList::Overdue {
            actions.watch = Some(WatchAction::Recovered);
        }
        let devices = &self.devices;
        let device_of =
            |instance_id: InstanceId| devices.get(&instance_id).copied().unwrap_or(instance_id);
        let mut kicked_devices = self
            .handsets
            .iter()
            .filter(|(_, handset)| handset.kicked)
            .map(|(instance_id, _)| device_of(*instance_id))
            .collect::<BTreeSet<_>>();
        for (instance_id, handset) in &mut self.handsets {
            if self.unlisted.contains(instance_id) {
                continue;
            }
            let Some(state) = links.get(&handset.alias).copied() else {
                continue;
            };
            let previous = handset.state.replace(state);
            if state == DeviceLinkState::Device {
                handset.control.listed = true;
                // The start's own double success, corroborated by its first list, needs
                // no reconnect. A restored self-check fact alone cannot establish it.
                let at_start = previous.is_none()
                    && handset.control.preparation == ControlPreparation::Passed
                    && prepared.contains(instance_id);
                handset.control.stable_at_ms.get_or_insert(if at_start {
                    now_ms
                } else {
                    now_ms.saturating_add(config.settle_ms)
                });
            } else if previous != Some(state) {
                handset.control = ControlLink::default();
            }
            if previous == Some(state) {
                continue;
            }
            handset.owed = None;
            if state == DeviceLinkState::Device {
                handset.kicked = false;
                if previous.is_none() && handset.waiting.is_none() && prepared.contains(instance_id)
                {
                    handset.restore = Restore::Idle;
                    actions.links.push(LinkAction::Linked {
                        instance_id: *instance_id,
                    });
                } else {
                    handset.restore = Restore::Settling { since_ms: now_ms };
                    actions.links.push(LinkAction::LinkState {
                        instance_id: *instance_id,
                        state,
                    });
                }
                continue;
            }
            handset.restore = Restore::Idle;
            if state != DeviceLinkState::Offline {
                handset.kicked = false;
            }
            if handset.waiting == Some(state) {
                actions.links.push(LinkAction::LinkState {
                    instance_id: *instance_id,
                    state,
                });
            } else {
                handset.waiting = Some(state);
                actions.links.push(LinkAction::Waiting {
                    instance_id: *instance_id,
                    state,
                });
            }
            if state == DeviceLinkState::Offline
                && config.offline_action == OfflineAction::KickOnce
                && !handset.kicked
            {
                handset.kicked = true;
                if kicked_devices.insert(device_of(*instance_id)) {
                    actions.links.push(LinkAction::Reconnect {
                        instance_id: *instance_id,
                    });
                }
            }
        }
        actions
    }

    /// The timers due at `now_ms`: a handset settled at `device` for `settle_ms`, a restore
    /// retry, a watch restart, a first list that did not come: the watch goes on, told as a failed
    /// one, and every handset is `unwatched` until its first list or a person's self-check.
    pub(super) fn on_tick(&mut self, now_ms: u64, config: &DeviceLinkConfig) -> LinkActions {
        let mut actions = LinkActions::default();
        if let Some(WatchState::Restarting { due_ms, problem }) = self.watch
            && now_ms >= due_ms
        {
            self.restarts.push_back(now_ms);
            self.watch = Some(WatchState::Running);
            actions.watch = Some(WatchAction::Restart { problem });
        }
        // Workflow #513 B1-H1: a restart lists every handset; otherwise a self-check's relist.
        if std::mem::take(&mut self.relist_due) && actions.watch.is_none() && self.relists() {
            actions.watch = Some(WatchAction::Relist);
        }
        if let FirstList::Awaited { due_ms } = self.first_list
            && now_ms >= due_ms
            && actions.watch.is_none()
        {
            self.first_list = FirstList::Overdue;
            actions.watch = Some(WatchAction::Failed {
                problem: DeviceWatchProblem::FirstListOverdue,
            });
            for (instance_id, handset) in &mut self.handsets {
                unwatch(*instance_id, handset, &mut actions.links);
            }
        }
        for (instance_id, handset) in &mut self.handsets {
            let Some(attempt) = handset
                .restore
                .due(now_ms, config)
                .filter(|_| handset.owed.is_none())
            else {
                continue;
            };
            handset.restore = Restore::Preparing { attempt };
            actions.links.push(LinkAction::Prepare {
                instance_id: *instance_id,
            });
        }
        actions
    }

    /// The handset's restore preparation ended, `passed` or not. A result the link no longer
    /// waits for (it left `device`, or no preparation was asked) changes nothing.
    pub(super) fn on_prepared(
        &mut self,
        now_ms: u64,
        config: &DeviceLinkConfig,
        instance_id: InstanceId,
        passed: bool,
    ) -> LinkActions {
        let mut actions = LinkActions::default();
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return actions;
        };
        let Restore::Preparing { attempt } = handset.restore else {
            return actions;
        };
        if handset.state != Some(DeviceLinkState::Device) {
            handset.restore = Restore::Idle;
            return actions;
        }
        if passed {
            actions.links.push(handset.restored(instance_id));
            return actions;
        }
        // Even a restore whose claim failed before opening a backend is not
        // an omitted preparation. A completed fresh check has its own evidence.
        if handset.control.preparation != ControlPreparation::Passed {
            handset.control.preparation = ControlPreparation::Failed;
        }
        handset.restore = match config.restore_retry_ms.get(attempt) {
            Some(wait_ms) => Restore::Retrying {
                attempt: attempt.saturating_add(1),
                due_ms: now_ms.saturating_add(*wait_ms),
            },
            None => Restore::Idle,
        };
        actions
    }

    /// Since 0.12.198: the handsets whose restore waits to ask for a preparation, for a tick to look
    /// at each before its timers run ([`Self::on_restore_found`]).
    fn waiting_restores(&self, now_ms: u64, config: &DeviceLinkConfig) -> Vec<WaitingRestore> {
        self.handsets
            .iter()
            .filter(|(_, handset)| handset.restore.waits())
            .map(|(instance_id, handset)| WaitingRestore {
                instance_id: *instance_id,
                alias: handset.alias.clone(),
                owed: handset.owed,
                due: handset.restore.due(now_ms, config).is_some(),
            })
            .collect()
    }

    /// Since 0.12.198: what a tick found of the handset's waiting restore. What keeps it owed keeps
    /// its preparation from the timers, whose times it leaves as they are, so no wait of
    /// `restore_retry_ms` is spent; a device's hold is told when it begins to.
    fn on_restore_found(
        &mut self,
        instance_id: InstanceId,
        found: &RestoreFound,
    ) -> Option<LinkAction> {
        let handset = self
            .handsets
            .get_mut(&instance_id)
            .filter(|handset| handset.restore.waits())?;
        let owed = match found {
            RestoreFound::Prepared => return Some(handset.restored(instance_id)),
            RestoreFound::Free => None,
            RestoreFound::Owed(owed) => Some(*owed),
        };
        let before = std::mem::replace(&mut handset.owed, owed);
        (owed == Some(Owed::DeviceHeld) && before != owed)
            .then_some(LinkAction::DeviceHeld { instance_id })
    }

    /// Since 0.12.198: the preparation asked for was not made, for no failure of the handset's (a
    /// pause or a device's hold came meanwhile): it is due again at once, no try spent, and the next
    /// tick looks at it as at any.
    fn on_not_made(&mut self, now_ms: u64, instance_id: InstanceId) {
        if let Some(handset) = self.handsets.get_mut(&instance_id)
            && let Restore::Preparing { attempt } = handset.restore
        {
            handset.restore = Restore::Retrying {
                attempt,
                due_ms: now_ms,
            };
        }
    }

    /// The watch ended with `problem` at `now_ms`: started again after its wait while the
    /// restarts within the window stay within the limit; failed otherwise, and at once for an
    /// output of unknown shape (§4.1, §4.3).
    pub(super) fn on_watch_ended(
        &mut self,
        now_ms: u64,
        config: &DeviceLinkConfig,
        problem: DeviceWatchProblem,
    ) -> LinkActions {
        if self.watch != Some(WatchState::Running) {
            return LinkActions::default();
        }
        self.first_list = FirstList::Settled;
        if problem == DeviceWatchProblem::ProtocolInvalid {
            return self.fail_watch(problem);
        }
        let window_start = now_ms.saturating_sub(config.watch_restart_window_ms);
        while self
            .restarts
            .front()
            .is_some_and(|restart| *restart < window_start)
        {
            self.restarts.pop_front();
        }
        let limit = usize::try_from(config.watch_restart_limit).unwrap_or(usize::MAX);
        if self.restarts.len() >= limit {
            return self.fail_watch(DeviceWatchProblem::RestartBudgetSpent);
        }
        self.watch = Some(WatchState::Restarting {
            due_ms: now_ms.saturating_add(config.restart_backoff_ms(self.restarts.len())),
            problem,
        });
        LinkActions::default()
    }

    /// A person's self-check of a handset (§4.3 end): a failed watch, or one whose first list is
    /// overdue, is started again at the next tick with a fresh restart budget, and every
    /// `unwatched` handset waits for the watch's first list: those handsets, whose availability
    /// names that state no more; none when the watch goes on as it is.
    pub(super) fn rewatch(&mut self, now_ms: u64) -> Vec<InstanceId> {
        let mut awaiting = Vec::new();
        if self.watch != Some(WatchState::Failed) && self.first_list != FirstList::Overdue {
            return awaiting;
        }
        self.first_list = FirstList::Settled;
        self.restarts.clear();
        self.watch = Some(WatchState::Restarting {
            due_ms: now_ms,
            problem: DeviceWatchProblem::RestartBudgetSpent,
        });
        for (instance_id, handset) in &mut self.handsets {
            if handset.state == Some(DeviceLinkState::Unwatched) {
                handset.state = None;
                awaiting.push(*instance_id);
            }
        }
        awaiting
    }

    /// The watch is failed: `device_watch_failed`, then every handset `unwatched`. Workflow #513
    /// B1-H1: no process runs, so none is unlisted; a person's self-check restarts it.
    fn fail_watch(&mut self, problem: DeviceWatchProblem) -> LinkActions {
        self.watch = Some(WatchState::Failed);
        self.first_list = FirstList::Settled;
        self.unlisted.clear();
        self.relist_due = false;
        let mut actions = LinkActions {
            watch: Some(WatchAction::Failed { problem }),
            links: Vec::new(),
        };
        for (instance_id, handset) in &mut self.handsets {
            unwatch(*instance_id, handset, &mut actions.links);
        }
        actions
    }
}

/// The handset is `unwatched`: its restore and its kick forgotten, and its `Waiting` once; again
/// after a person's self-check took that state back ([`LinkMachine::rewatch`]), whose preparation may
/// have made the handset available since.
fn unwatch(instance_id: InstanceId, handset: &mut HandsetLink, links: &mut Vec<LinkAction>) {
    let was = handset.state.replace(DeviceLinkState::Unwatched);
    handset.control = ControlLink::default();
    handset.restore = Restore::Idle;
    handset.owed = None;
    handset.kicked = false;
    if was != Some(DeviceLinkState::Unwatched) {
        handset.waiting = Some(DeviceLinkState::Unwatched);
        links.push(LinkAction::Waiting {
            instance_id,
            state: DeviceLinkState::Unwatched,
        });
    }
}

/// The host's device-link state: the machine and the running watch.
#[derive(Default)]
pub(super) struct DeviceLinks {
    machine: LinkMachine,
    /// The startup checks precede construction of the watch. Drained at its start.
    startup_checks: BTreeMap<InstanceId, ControlPreparation>,
    pub(super) working: super::instance_swap::PhoneWork,
    /// The generation of the running watch; events of an older one are dropped.
    generation: u64,
    stopper: Option<Arc<dyn DeviceLinkWatchStop>>,
    reader: Option<JoinHandle<RuntimeHostResult<()>>>,
    /// Workflow #513 B1-H1: held by whoever opens a watch (the start, a tick's restart or relist,
    /// an apply that adds a handset) from its first step to its last, so two never interleave; a
    /// reader never takes it.
    gate: Arc<Mutex<()>>,
}

impl DeviceLinks {
    pub(super) fn leave_for_swap(&mut self, instance_id: InstanceId) {
        self.machine.forget(instance_id);
    }

    /// Workflow #513 B1-H1, tests only: the aliases of the handsets the machine has (the
    /// coordinator's ruling 49: the members, not their link states, which are observed).
    #[cfg(test)]
    pub(super) fn handset_aliases(&self) -> BTreeSet<String> {
        self.machine.aliases()
    }
}

/// One restore preparation queued on a self-check claim (model-398 §4.3).
pub(super) struct PendingLinkRestore {
    pub(super) instance_alias: String,
    pub(super) instance_id: InstanceId,
    /// Keep the membership pinned through the callback after release, not just through enqueue.
    _working: Arc<()>,
    /// The instance and the restore's causation: what a worker failure is recorded under.
    pub(super) links: EventLinksDraft,
}

/// The device-link watch's start, after the daemon-start preparation: the machine of every
/// bound handset, then the watch when there is one (§4.1). A watch that cannot start is
/// `device_watch_failed` and leaves the handsets `unwatched`; the Runtime goes on.
pub(super) fn start(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    record_ios_handsets(shared)?;
    let handsets = lock(&shared.registered_instances, HostLocation::DeviceLinkWatch)?
        .values()
        .filter(|instance| {
            instance
                .bound_adb_endpoint()
                .and_then(ResolvedAdbEndpoint::handset)
                .and_then(actingcommand_execution_kernel::HandsetEndpoint::binding)
                .is_some()
        })
        .map(|instance| (instance.instance_id(), instance.instance_alias.clone()))
        .collect::<Vec<_>>();
    // Workflow #437 AG-1: each handset's device, so that a device's members send one reconnect.
    let devices = handsets
        .iter()
        .map(|(instance_id, _)| (*instance_id, shared.device_key(*instance_id)))
        .collect::<BTreeMap<_, _>>();
    let mut machine = LinkMachine::new(handsets).with_devices(devices);
    let watches = machine.watches_handsets();
    {
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
        for (member, result) in std::mem::take(&mut links.startup_checks) {
            if let Some(handset) = machine.handsets.get_mut(&member) {
                handset.control.preparation = result;
            }
        }
        links.machine = machine;
    }
    if !watches {
        return Ok(());
    }
    open_watch(shared, None)
}

/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): each registered iOS
/// handset's device system and whether the private binding file binds a phone to it, as the
/// program facts [`DEVICE_SYSTEM_FACT_KEY`] and [`DEVICE_BOUND_FACT_KEY`], which the Lab's status
/// shows on its row. No watch sees an iOS handset's link in this build, and nothing here names its
/// phone. Nothing is recorded for an Android handset or an emulator. Since 0.12.197: of one added while
/// the Runtime runs too, by its apply; a fact that stands is not recorded again.
pub(super) fn record_ios_handsets(shared: &HostShared) -> RuntimeHostResult<()> {
    let handsets = lock(&shared.registered_instances, HostLocation::DeviceLinkWatch)?
        .values()
        .filter_map(|instance| {
            let handset = instance
                .bound_adb_endpoint()
                .and_then(ResolvedAdbEndpoint::handset)?;
            (handset.system() == actingcommand_contract::DeviceSystem::Ios)
                .then_some((instance.instance_id(), handset.is_bound()))
        })
        .collect::<Vec<_>>();
    record_ios_bindings(shared, handsets)
}

/// After a binding change only its applications need their facts refreshed.
pub(super) fn record_ios_bindings(
    shared: &HostShared,
    handsets: impl IntoIterator<Item = (InstanceId, bool)>,
) -> RuntimeHostResult<()> {
    for (instance_id, bound) in handsets {
        shared.record_device_link_fact(
            instance_id,
            DEVICE_SYSTEM_FACT_KEY,
            RuntimeFactValue::String(
                actingcommand_contract::DeviceSystem::Ios
                    .as_str()
                    .to_owned(),
            ),
        )?;
        shared.record_device_link_fact(
            instance_id,
            DEVICE_BOUND_FACT_KEY,
            RuntimeFactValue::Boolean(bound),
        )?;
    }
    Ok(())
}

/// Workflow #513 B1-H1 (module documentation, the coordinator's rulings 45 to 48): the bound
/// Android handset `instance_id` (`alias`), added while the Runtime runs, joins the machine, under
/// the watch's gate; then, by where the watch stands, a watch is opened (none ran), one that lists
/// it relists it ([`relist_held`]), or nothing (restarting), or the handset is `unwatched` (failed).
/// Only a fatal failure is returned.
pub(super) fn add_handset(
    shared: &Arc<HostShared>,
    instance_id: InstanceId,
    alias: &str,
) -> RuntimeHostResult<()> {
    add_handsets(
        shared,
        shared.device_key(instance_id),
        [(instance_id, alias)],
    )
}

/// The watch sees all applications of the new phone together. One open or relist suffices;
/// if the watch is down each member still gets its own waiting fact.
pub(super) fn add_handsets<'a>(
    shared: &Arc<HostShared>,
    device: InstanceId,
    members: impl IntoIterator<Item = (InstanceId, &'a str)>,
) -> RuntimeHostResult<()> {
    let gate = watch_gate(shared)?;
    let _held = lock(&gate, HostLocation::DeviceLinkWatch)?;
    let (joined, listed) = {
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
        let mut joined = None;
        for (instance_id, alias) in members {
            links.machine.on_device(instance_id, device);
            // The watch state cannot change during this loop.
            let next = links.machine.add(instance_id, alias.to_owned());
            match (&mut joined, next) {
                (Some(Joined::Unwatched(all)), Joined::Unwatched(more)) => {
                    all.links.extend(more.links);
                }
                (slot, action) => *slot = Some(action),
            }
        }
        let joined = joined.ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeInstanceRegistryIncomplete,
                HostLocation::DeviceLinkWatch,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        (joined, links.machine.additions)
    };
    match joined {
        Joined::Open => open_watch_held(shared, None),
        Joined::Relist => relist_held(shared),
        Joined::Waits => Ok(()),
        Joined::Unwatched(actions) => shared.apply_link_actions(&actions.links, listed),
    }
}

/// Module documentation ("A handset removed while the Runtime runs"): the handset `instance_id` leaves
/// the machine; nothing for any other instance. It takes the links' lock alone: the watch's reader may
/// be waiting for what the caller holds, so the watch itself is ended later, once the caller let that
/// go ([`end_watch_without_handsets`]).
pub(super) fn forget_handset(
    shared: &HostShared,
    instance_id: InstanceId,
) -> RuntimeHostResult<()> {
    lock(&shared.device_links, HostLocation::DeviceLinkApply)?
        .machine
        .forget(instance_id);
    Ok(())
}

/// Module documentation ("A handset removed while the Runtime runs"): once no handset is left, the
/// watch that runs is stopped and its reader joined, under the watch's gate; nothing while there is
/// one. The caller holds nothing the reader may wait for (no admission guard, not the configuration's
/// gate). A watch whose stop cannot be confirmed is fatal, as at a tick.
pub(super) fn end_watch_without_handsets(shared: &HostShared) -> RuntimeHostResult<()> {
    let gate = watch_gate(shared)?;
    let _held = lock(&gate, HostLocation::DeviceLinkWatch)?;
    if lock(&shared.device_links, HostLocation::DeviceLinkWatch)?
        .machine
        .watches_handsets()
    {
        return Ok(());
    }
    stop_watch(shared).map_err(RuntimeHostError::into_fatal)?;
    lock(&shared.device_links, HostLocation::DeviceLinkWatch)?
        .machine
        .watch_closed();
    Ok(())
}

/// Workflow #513 B1-H1: the gate every opening of a watch holds.
fn watch_gate(shared: &HostShared) -> RuntimeHostResult<Arc<Mutex<()>>> {
    Ok(Arc::clone(
        &lock(&shared.device_links, HostLocation::DeviceLinkWatch)?.gate,
    ))
}

/// The OS text of a watch that could not be started, as the cause of its record.
fn spawn_cause(error: &actingcommand_device::DeviceError) -> Outcome {
    Outcome::new(ContractCode::ForeignOsError)
        .raw_source(RawSource::Os)
        .raw_text(error.to_string())
}

/// Opens the watch and starts its reader (`restart` names the problem a restart follows;
/// `None` at the start). A watch that cannot be started is `device_watch_failed`
/// (`spawn_failed`), its OS text the cause, and every handset `unwatched`.
fn open_watch(
    shared: &Arc<HostShared>,
    restart: Option<DeviceWatchProblem>,
) -> RuntimeHostResult<()> {
    let gate = watch_gate(shared)?;
    let _held = lock(&gate, HostLocation::DeviceLinkWatch)?;
    open_watch_held(shared, restart)
}

/// [`open_watch`], the watch's gate held.
fn open_watch_held(
    shared: &Arc<HostShared>,
    restart: Option<DeviceWatchProblem>,
) -> RuntimeHostResult<()> {
    stop_watch(shared)?;
    let opened_ms = shared.monotonic_ms()?;
    let opened = shared.execution()?.open_device_link_watch();
    let watch = match opened {
        Ok(Some(watch)) => watch,
        // The provider has no bound handset after all: nothing to watch.
        Ok(None) => return Ok(()),
        Err(error) => {
            let (actions, listed) = {
                let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
                (links.machine.watch_spawn_failed(), links.machine.additions)
            };
            shared.record_device_watch_failed(
                DeviceWatchProblem::SpawnFailed,
                Some(spawn_cause(&error)),
            )?;
            return shared.apply_link_actions(&actions.links, listed);
        }
    };
    run_watch(shared, watch, opened_ms, restart)
}

/// Workflow #513 B1-H1 (the coordinator's rulings 45 and 47): a watch that lists the handsets the
/// running one does not, under the watch's gate: the new watch is started first, and the running
/// one is stopped only once the new one runs. A new one that cannot start leaves the running one
/// as it is and only the unlisted handsets `unwatched`, each with `device_watch_failed`
/// (`spawn_failed`, its `device_label`, the OS text the cause); so does a provider that opens no
/// watch (fix round 1, the coordinator's ruling 58; no cause). A running one whose stop cannot be
/// confirmed is fatal, as at a tick, the new one stopped first; so is a reader that cannot start.
/// Nothing when no watch runs or every handset is listed (a restart listed them meanwhile).
fn relist_watch(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    let gate = watch_gate(shared)?;
    let _held = lock(&gate, HostLocation::DeviceLinkWatch)?;
    relist_held(shared)
}

/// [`relist_watch`], the watch's gate held.
fn relist_held(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    if !lock(&shared.device_links, HostLocation::DeviceLinkWatch)?
        .machine
        .relists()
    {
        return Ok(());
    }
    let opened_ms = shared.monotonic_ms()?;
    let watch = match shared.execution()?.open_device_link_watch() {
        Ok(Some(watch)) => watch,
        // Fix round 1 (the coordinator's ruling 58): a provider that opens no watch, while the
        // machine has a handset the running one does not list, fails as one that cannot start.
        opened => {
            let error = opened.err();
            let ((actions, unwatched), listed) = {
                let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
                (links.machine.relist_failed(), links.machine.additions)
            };
            for (instance_id, alias) in &unwatched {
                shared.record_relist_failed(
                    *instance_id,
                    alias,
                    error.as_ref().map(spawn_cause),
                )?;
            }
            return shared.apply_link_actions(&actions.links, listed);
        }
    };
    if let Err(error) = stop_watch(shared) {
        // The running watch may still run: the Runtime stops, and the new one is not left
        // running unread.
        let error = error.into_fatal();
        return Err(match watch.stopper().stop() {
            Ok(()) => error,
            Err(stop) => error.with_related_failure(
                "device_link_watch_stop",
                &RuntimeHostError::request(
                    HostCode::DeviceWatchFailed,
                    HostLocation::DeviceLinkWatch,
                    RuntimeErrorCode::BackendOperationFailed,
                )
                .with_native_detail(stop.to_string()),
            ),
        });
    }
    run_watch(shared, watch, opened_ms, None)
}

/// The `watch` opened at `opened_ms` runs: the machine's watch is running, its first list awaited
/// from then, its stopper kept and its reader started under the current generation (`restart` names
/// the problem a restart follows). A reader that cannot start stops the process and is fatal.
fn run_watch(
    shared: &Arc<HostShared>,
    watch: Box<dyn DeviceLinkWatch>,
    opened_ms: u64,
    restart: Option<DeviceWatchProblem>,
) -> RuntimeHostResult<()> {
    let stopper = watch.stopper();
    let within_ms = u64::try_from(watch.first_list_within().as_millis()).unwrap_or(u64::MAX);
    let first_list_due_ms = opened_ms.saturating_add(within_ms);
    let generation = {
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
        links.machine.watch_opened();
        links.machine.await_first_list(first_list_due_ms);
        links.stopper = Some(Arc::clone(&stopper));
        links.generation
    };
    let reader_shared = Arc::clone(shared);
    let reader = thread::Builder::new()
        .name("actingcommand-runtime-device-link".to_string())
        .spawn(move || read_watch(&reader_shared, watch, generation))
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::DeviceWatchFailed,
                HostLocation::DeviceLinkWatch,
                RuntimeErrorCode::RuntimeHalted,
            )
        });
    let reader = match reader {
        Ok(reader) => reader,
        Err(error) => {
            // The process runs but nothing reads it: stop it before the error ends the Runtime.
            if let Err(stop) = stopper.stop() {
                return Err(error.with_related_failure(
                    "device_link_watch_stop",
                    &RuntimeHostError::request(
                        HostCode::DeviceWatchFailed,
                        HostLocation::DeviceLinkWatch,
                        RuntimeErrorCode::BackendOperationFailed,
                    )
                    .with_native_detail(stop.to_string()),
                ));
            }
            return Err(error);
        }
    };
    lock(&shared.device_links, HostLocation::DeviceLinkWatch)?.reader = Some(reader);
    if let Some(problem) = restart {
        shared.record_device_link_observed(
            shared.events.system_links()?,
            Outcome::new(HostCode::DeviceWatchRestarted).device_watch_problem(problem),
        )?;
    }
    Ok(())
}

/// The reader of one watch: every event to the host until the watch is over or the Runtime
/// stops. Only a fatal failure ends it early, and marks the Runtime.
fn read_watch(
    shared: &HostShared,
    mut watch: Box<dyn DeviceLinkWatch>,
    generation: u64,
) -> RuntimeHostResult<()> {
    loop {
        let event = watch.next_event();
        if shared.fatal.is_shutdown_requested() {
            return Ok(());
        }
        let over = matches!(
            event,
            DeviceLinkWatchEvent::Ended | DeviceLinkWatchEvent::ProtocolInvalid
        );
        if let Err(error) = shared.device_link_event(generation, event) {
            shared.fatal.mark(error.clone())?;
            return Err(error);
        }
        if over {
            return Ok(());
        }
    }
}

/// Stops the running watch, if any, and joins its reader. A new generation starts first, so
/// nothing the stopped watch still reports is applied. A stop that cannot be confirmed is
/// returned as a request error after the reader was joined.
pub(super) fn stop_watch(shared: &HostShared) -> RuntimeHostResult<()> {
    let (stopper, reader) = {
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkWatch)?;
        links.generation = links.generation.saturating_add(1);
        (links.stopper.take(), links.reader.take())
    };
    let stopped = stopper.map_or(Ok(()), |stopper| {
        stopper.stop().map_err(|error| {
            RuntimeHostError::request(
                HostCode::DeviceWatchFailed,
                HostLocation::DeviceLinkWatch,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_native_detail(error.to_string())
        })
    });
    let joined = join_runtime_thread(reader, HostLocation::DeviceLinkWatch);
    joined.and(stopped)
}

/// The lease sweep's tick: the timers due now (settle, restore retries, the watch's restart).
pub(super) fn tick(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    if !lock(&shared.device_links, HostLocation::DeviceLinkApply)?
        .machine
        .watches_handsets()
    {
        return Ok(());
    }
    let now_ms = shared.monotonic_ms()?;
    let config = shared.device_link_config()?;
    // Since 0.12.198: what keeps a restore's preparation back, or already made it, before its timer.
    let (waiting, listed) = {
        let links = lock(&shared.device_links, HostLocation::DeviceLinkApply)?;
        (
            links.machine.waiting_restores(now_ms, &config),
            links.machine.additions,
        )
    };
    let mut found = Vec::new();
    for restore in waiting {
        let looked = shared.look_at_restore(&restore)?;
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkApply)?;
        if links
            .machine
            .handsets
            .get(&restore.instance_id)
            .is_some_and(|member| member.joined <= listed)
        {
            found.extend(links.machine.on_restore_found(restore.instance_id, &looked));
        }
    }
    shared.apply_link_actions(&found, listed)?;
    let (actions, listed) = {
        let mut links = lock(&shared.device_links, HostLocation::DeviceLinkApply)?;
        let actions = links.machine.on_tick(now_ms, &config);
        if matches!(actions.watch, Some(WatchAction::Failed { .. })) {
            for member in links.machine.handsets.keys() {
                shared.revoke_live_control_member(*member)?;
            }
        }
        (actions, links.machine.additions)
    };
    apply(shared, actions, listed)
}

/// Carries out one step's actions: the watch's first (a restart opens it again), then each
/// handset's.
fn apply(shared: &Arc<HostShared>, actions: LinkActions, listed: u64) -> RuntimeHostResult<()> {
    match actions.watch {
        Some(WatchAction::Restart { problem }) => open_watch(shared, Some(problem))?,
        Some(WatchAction::Relist) => relist_watch(shared)?,
        Some(told @ (WatchAction::Failed { .. } | WatchAction::Recovered)) => {
            shared.record_watch_action(told)?;
        }
        None => {}
    }
    shared.apply_link_actions(&actions.links, listed)
}

impl HostShared {
    /// One event of the watch of `generation`; an older watch's event changes nothing. A
    /// list moves the handsets' states; an end or an unknown output ends the watch; the lines a
    /// list leaves out are only recorded. Only a fatal failure is returned.
    pub(super) fn device_link_event(
        &self,
        generation: u64,
        event: DeviceLinkWatchEvent,
    ) -> RuntimeHostResult<()> {
        let now_ms = self.monotonic_ms()?;
        let config = self.device_link_config()?;
        let handsets = {
            let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
            if links.generation != generation {
                return Ok(());
            }
            // Revoke on the first accepted read, before the potentially slow self-check
            // fact lookup. A relisted alias may refer to a new
            // phone, so ignore the old watch's unlisted entries just as on_links does. The
            // control registry is a leaf here: revoke the frozen group atomically, without
            // entering a scheduler, a session, or the code that returns the claim.
            let mut lost_devices = BTreeSet::new();
            for (member, handset) in &links.machine.handsets {
                if handset.state != Some(DeviceLinkState::Device)
                    || links.machine.unlisted.contains(member)
                {
                    continue;
                }
                let lost = match &event {
                    DeviceLinkWatchEvent::Links(states) => states
                        .get(&handset.alias)
                        .is_none_or(|state| *state != DeviceLinkState::Device),
                    DeviceLinkWatchEvent::Ended | DeviceLinkWatchEvent::ProtocolInvalid => true,
                    DeviceLinkWatchEvent::LinesSkipped(_) => false,
                };
                if lost {
                    self.revoke_live_control_member(*member)?;
                    lost_devices.insert(
                        links
                            .machine
                            .devices
                            .get(member)
                            .copied()
                            .unwrap_or(*member),
                    );
                }
            }
            if !lost_devices.is_empty() {
                let machine = &mut links.machine;
                for (member, handset) in &mut machine.handsets {
                    let device = machine.devices.get(member).unwrap_or(member);
                    if lost_devices.contains(device) {
                        handset.control = ControlLink::default();
                    }
                }
            }
            links.machine.handsets.keys().copied().collect::<Vec<_>>()
        };
        let mut prepared = BTreeSet::new();
        if matches!(event, DeviceLinkWatchEvent::Links(_)) {
            for instance_id in handsets {
                if self.link_prepared(instance_id)? {
                    prepared.insert(instance_id);
                }
            }
        }
        let (actions, listed) = {
            let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
            if links.generation != generation {
                return Ok(());
            }
            let actions = match &event {
                DeviceLinkWatchEvent::Links(states) => {
                    links.machine.on_links(now_ms, &config, states, &prepared)
                }
                DeviceLinkWatchEvent::LinesSkipped(_) => LinkActions::default(),
                DeviceLinkWatchEvent::Ended => {
                    links
                        .machine
                        .on_watch_ended(now_ms, &config, DeviceWatchProblem::Exited)
                }
                DeviceLinkWatchEvent::ProtocolInvalid => links.machine.on_watch_ended(
                    now_ms,
                    &config,
                    DeviceWatchProblem::ProtocolInvalid,
                ),
            };
            (actions, links.machine.additions)
        };
        if let DeviceLinkWatchEvent::LinesSkipped(lines) = event {
            self.record_device_link_observed(
                self.events.system_links()?,
                Outcome::new(HostCode::DeviceWatchLinesSkipped).count(lines),
            )?;
        }
        // A list or an end never restarts the watch at once: the restart waits for its tick.
        if let Some(told) = actions.watch {
            self.record_watch_action(told)?;
        }
        #[cfg(test)]
        if !actions.links.is_empty() {
            self.run_membership_hook_for_test(
                super::device_membership::MembershipPoint::LinksListed,
            )?;
        }
        self.apply_link_actions(&actions.links, listed)
    }

    /// The record of a watch that failed or whose overdue first list came. A restart and a relist
    /// have theirs where they open a watch.
    fn record_watch_action(&self, action: WatchAction) -> RuntimeHostResult<()> {
        match action {
            WatchAction::Failed { problem } => self.record_device_watch_failed(problem, None),
            WatchAction::Recovered => self.record_device_link_observed(
                self.events.system_links()?,
                Outcome::new(HostCode::DeviceWatchRecovered)
                    .device_watch_problem(DeviceWatchProblem::FirstListOverdue),
            ),
            WatchAction::Restart { .. } | WatchAction::Relist => Ok(()),
        }
    }

    /// Whether `instance_id` is a handset the machine has: not any more once its removal's door closed.
    fn device_link_watches(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(&self.device_links, HostLocation::DeviceLinkRead)?
            .machine
            .alias(instance_id)
            .is_some())
    }

    /// The generation of the running watch (a test hands its own events in under it).
    #[cfg(test)]
    pub(super) fn device_link_generation(&self) -> RuntimeHostResult<u64> {
        Ok(lock(&self.device_links, HostLocation::DeviceLinkRead)?.generation)
    }

    /// A paused instance can still have old self-check facts, so its first link
    /// list alone cannot tell whether the current start made a preparation.
    pub(super) fn control_check_skipped_at_start(
        &self,
        member: InstanceId,
    ) -> RuntimeHostResult<()> {
        lock(&self.device_links, HostLocation::DeviceLinkApply)?
            .startup_checks
            .insert(member, ControlPreparation::PausedAtStart);
        Ok(())
    }

    /// A preparation has its member's admission guard. Pin only the current link;
    /// no link lock is carried through an open. Until both sides pass, a failed
    /// or interrupted attempt must not become the unprepared-pause exception.
    pub(super) fn begin_control_check(
        &self,
        member: InstanceId,
        startup: bool,
    ) -> RuntimeHostResult<Option<ControlCheck>> {
        let mut links = lock(&self.device_links, HostLocation::DeviceLinkRead)?;
        if startup && links.machine.watch.is_none() {
            links
                .startup_checks
                .insert(member, ControlPreparation::Failed);
            return Ok(Some(ControlCheck::Startup));
        }
        let generation = links.generation;
        let watching = links.stopper.is_some()
            && links.machine.watch == Some(WatchState::Running)
            && links.machine.first_list == FirstList::Settled
            && !links.machine.unlisted.contains(&member);
        let Some(handset) = links.machine.handsets.get_mut(&member) else {
            return Ok(None);
        };
        handset.control.preparation = ControlPreparation::Failed;
        if !watching || !handset.control.listed || handset.state != Some(DeviceLinkState::Device) {
            return Ok(None);
        }
        Ok(Some(ControlCheck::Link {
            generation,
            epoch: Arc::clone(&handset.control.epoch),
        }))
    }

    /// This is private evidence, not a restore callback. A self-check spanning
    /// a disconnect, even within one watch generation, proves nothing for its successor.
    pub(super) fn confirm_control_check(
        &self,
        member: InstanceId,
        check: ControlCheck,
    ) -> RuntimeHostResult<()> {
        let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
        match check {
            ControlCheck::Startup => {
                links
                    .startup_checks
                    .insert(member, ControlPreparation::Passed);
            }
            ControlCheck::Link { generation, epoch } => {
                if links.generation == generation
                    && let Some(handset) = links.machine.handsets.get_mut(&member)
                    && handset.control.listed
                    && handset.state == Some(DeviceLinkState::Device)
                    && Arc::ptr_eq(&epoch, &handset.control.epoch)
                {
                    handset.control.preparation = ControlPreparation::Passed;
                }
            }
        }
        Ok(())
    }

    /// Also read by the worker immediately before first contact. Read the
    /// pause table or registry only after releasing the link lock.
    pub(super) fn control_readiness(
        &self,
        member: InstanceId,
    ) -> RuntimeHostResult<ControlReadiness> {
        let now_ms = self.monotonic_ms()?;
        let paused = {
            let links = lock(&self.device_links, HostLocation::DeviceLinkRead)?;
            let machine = &links.machine;
            if let Some(handset) = machine.handsets.get(&member) {
                if links.stopper.is_none()
                    || machine.watch != Some(WatchState::Running)
                    || machine.first_list != FirstList::Settled
                    || machine.unlisted.contains(&member)
                    || handset.state != Some(DeviceLinkState::Device)
                    || !handset.control.listed
                    || handset.control.stable_at_ms.is_none_or(|at| now_ms < at)
                    || matches!(handset.restore, Restore::Preparing { .. })
                    || handset.owed == Some(Owed::DeviceHeld)
                {
                    return Ok(ControlReadiness::Blocked);
                }
                match handset.control.preparation {
                    ControlPreparation::Passed => return Ok(ControlReadiness::Prepared),
                    ControlPreparation::PausedAtStart
                        if handset.restore == Restore::Idle && handset.waiting.is_none() =>
                    {
                        Some(handset.alias.clone())
                    }
                    ControlPreparation::Missing | ControlPreparation::PausedAtStart
                        if handset.owed == Some(Owed::Paused)
                            && matches!(
                                handset.restore,
                                Restore::Settling { .. } | Restore::Retrying { attempt: 0, .. }
                            ) =>
                    {
                        Some(handset.alias.clone())
                    }
                    _ => return Ok(ControlReadiness::Blocked),
                }
            } else {
                None
            }
        };
        if let Some(alias) = paused {
            let pauses = lock(&self.scheduling_pause, HostLocation::DeviceLinkRead)?;
            let released = pauses.expiry_of(&alias).is_none()
                && pauses.instance_state(&alias).is_some_and(|state| {
                    state.stage == actingcommand_contract::InstancePauseStage::Released
                });
            return Ok(if released {
                ControlReadiness::PausedOnly
            } else {
                ControlReadiness::Blocked
            });
        }
        // Only an emulator with a real endpoint has no handset watch. In particular the
        // gap while replacing a phone's registration does not make it an emulator. No watch
        // follows a bound iPhone either: its window looks for the phone before each action, whose
        // programs keep nothing open between them (`ios_window.rs`).
        let unwatched = lock(&self.registered_instances, HostLocation::DeviceLinkRead)?
            .get(&member)
            .and_then(RegisteredInstance::bound_adb_endpoint)
            .is_some_and(|endpoint| {
                endpoint
                    .handset()
                    .is_none_or(|phone| phone.keyed_binding().is_some())
            });
        Ok(if unwatched {
            ControlReadiness::Prepared
        } else {
            ControlReadiness::Blocked
        })
    }

    pub(super) fn control_link_ready(&self, member: InstanceId) -> RuntimeHostResult<bool> {
        Ok(!matches!(
            self.control_readiness(member)?,
            ControlReadiness::Blocked
        ))
    }

    /// The link state that holds the instance (A9, the availability gate): a watched handset's
    /// last known state when it is not `device`; `None` for every other instance.
    pub(super) fn device_link_hold(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<DeviceLinkState>> {
        Ok(lock(&self.device_links, HostLocation::DeviceLinkRead)?
            .machine
            .hold(instance_id))
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.4): a run's device failure `error`, met while
    /// the instance's handset is no longer `device`, as `device_link_lost` caused by it; `None`
    /// for any other failure or instance. Only a failure of the device itself (a backend that
    /// would not open or operate, a capture that failed) is the link's, whether the device
    /// layer called it fatal or not: an adb command against a handset that left fails fatal.
    /// A failure whose resource close stayed unconfirmed keeps its own handling (Workflow #403).
    /// Since 0.12.194 so does an external step during which the adb server changed
    /// (`external_adb_server_changed`): that is what lost the link, not the other way round, and it
    /// holds the run's task for a person, which a lost link does not.
    /// Since 0.12.197 only a state adb reports is a lost link: while the link is `unwatched` nobody
    /// knows whether the handset left, and the failure keeps its own code. So does a failure of the
    /// run's display map or task geometry and, since 0.12.198, a verdict of the run itself, whatever
    /// the link ([`lost_link_explains`]).
    pub(super) fn device_link_lost(
        &self,
        instance_id: InstanceId,
        error: &RuntimeHostError,
    ) -> RuntimeHostResult<Option<RuntimeHostError>> {
        if !lost_link_explains(error) {
            return Ok(None);
        }
        let held = {
            let links = lock(&self.device_links, HostLocation::DeviceLinkRun)?;
            links
                .machine
                .hold(instance_id)
                .filter(|state| reported_by_adb(*state))
                .zip(links.machine.alias(instance_id).map(str::to_owned))
        };
        Ok(held.map(|(state, alias)| {
            error
                .clone()
                .into_device_link_lost(&handset_label(&alias), state)
        }))
    }

    /// A person's self-check of the handset `instance_id` starts a failed watch again (§4.3).
    /// Workflow #513 B1-H1 (the coordinator's ruling 45): and asks a running watch that does not
    /// list it for one that does, at the next tick. Since 0.12.198 the availability of every handset
    /// that waits for that watch's first list, the phone's other applications among them, follows it
    /// out of `unwatched`: each is withheld until its own preparation passes.
    pub(super) fn device_link_rewatch(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let now_ms = self.monotonic_ms()?;
        let awaiting = {
            let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
            if links.machine.alias(instance_id).is_none() {
                return Ok(());
            }
            let awaiting = links.machine.rewatch(now_ms);
            links.machine.relist(instance_id);
            awaiting
        };
        for handset in awaiting {
            self.follow_device_link(handset)?;
        }
        Ok(())
    }

    /// Since 0.12.198 (module documentation, "A handset an instance pause holds is left alone"): what
    /// keeps the preparation `restore` waits for from being asked for, or made it already. An instance
    /// pause does, in any stage (the global one is none), and once it is gone the reconnect of its end:
    /// its claim is granted, or queued by a deferred resume, before the pause is lifted, so no tick
    /// finds neither. That reconnect passed when the handset's self-check does and nothing withholds
    /// it; otherwise the preparation is the restore's. Read last, and only once it is due: the hold of
    /// the device for another member's unconfirmed close.
    fn look_at_restore(&self, restore: &WaitingRestore) -> RuntimeHostResult<RestoreFound> {
        let instance_id = restore.instance_id;
        if self.instance_pause_holds(&restore.alias)? {
            return Ok(RestoreFound::Owed(Owed::Paused));
        }
        if restore.owed == Some(Owed::Paused) {
            if self.resume_reconnects(instance_id)? {
                return Ok(RestoreFound::Owed(Owed::Paused));
            }
            if self.link_prepared(instance_id)? {
                return Ok(RestoreFound::Prepared);
            }
        }
        if restore.due && self.device_held_for(instance_id)?.is_some() {
            return Ok(RestoreFound::Owed(Owed::DeviceHeld));
        }
        Ok(RestoreFound::Free)
    }

    /// Whether an instance pause holds `alias`, in any stage; the global pause is none.
    fn instance_pause_holds(&self, alias: &str) -> RuntimeHostResult<bool> {
        Ok(lock(&self.scheduling_pause, HostLocation::DeviceLinkRestore)?.holds_instance(alias))
    }

    /// Whether a reconnect of `instance_id` at the end of its pause (a claim of kind
    /// `resume_reconnect`) holds its device or waits for it.
    fn resume_reconnects(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        let at = HostLocation::DeviceLinkRestore;
        let scheduler = lock(&self.scheduler, at)?;
        let runs = scheduler.active_lease(instance_id).is_some_and(|lease| {
            lease.token().instance_id() == instance_id && lease.kind() == ClaimKind::ResumeReconnect
        });
        Ok(runs
            || scheduler
                .queued_on(instance_id)
                .map_err(|error| RuntimeHostError::scheduler(at, &error))?
                .iter()
                .any(|entry| {
                    entry.instance_id() == instance_id && entry.kind() == ClaimKind::ResumeReconnect
                }))
    }

    /// Whether the handset is prepared: its stored self-check passes and nothing withholds it until
    /// one. One a clean restart kept stands for no preparation of this start, which withheld the
    /// handset and passed it over.
    fn link_prepared(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(self.backend_selfcheck_passed(instance_id)?
            && self.selfcheck_withdrawal(instance_id)?.is_none())
    }

    /// The restore's preparation of `instance_id` was asked for and not made, for no failure of its
    /// own ([`LinkMachine::on_not_made`]).
    fn device_link_not_made(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let now_ms = self.monotonic_ms()?;
        lock(&self.device_links, HostLocation::DeviceLinkApply)?
            .machine
            .on_not_made(now_ms, instance_id);
        Ok(())
    }

    /// The restore preparation of `instance_id` ended, `passed` or not.
    pub(super) fn device_link_prepared(
        &self,
        instance_id: InstanceId,
        passed: bool,
    ) -> RuntimeHostResult<()> {
        let now_ms = self.monotonic_ms()?;
        let config = self.device_link_config()?;
        let (actions, listed) = {
            let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
            (
                links
                    .machine
                    .on_prepared(now_ms, &config, instance_id, passed),
                links.machine.additions,
            )
        };
        self.apply_link_actions(&actions.links, listed)
    }

    /// Carries out the handsets' actions in order. A failure that leaves the Runtime running
    /// is recorded under the handset's links and the next action goes on; a fatal one is
    /// returned. A step of a handset removed while it ran is moot, and so is its failure for want of the
    /// instance (`for_want_of_instance`), which is observed alone: the machine lost the handset before
    /// anything else of it went. Any other failure of such a step goes its usual way. A step to a state
    /// the handset left meanwhile is moot too: a tick told the first list overdue as the reader brought
    /// it, whose own step says the state it is in.
    fn apply_link_actions(&self, actions: &[LinkAction], listed: u64) -> RuntimeHostResult<()> {
        for action in actions {
            let instance_id = match *action {
                LinkAction::Waiting { instance_id, .. }
                | LinkAction::LinkState { instance_id, .. }
                | LinkAction::Linked { instance_id }
                | LinkAction::Prepare { instance_id }
                | LinkAction::Reconnect { instance_id }
                | LinkAction::Restored { instance_id }
                | LinkAction::DeviceHeld { instance_id } => instance_id,
            };
            // Only this member is busy. A swap can remove it before this point or after the
            // last fact, never between taking the old registration and sending its command.
            let (alias, working) = {
                let mut links = lock(&self.device_links, HostLocation::DeviceLinkApply)?;
                let Some(alias) = links.machine.alias_for(instance_id, action) else {
                    continue;
                };
                let member = &links.machine.handsets[&instance_id];
                if member.joined > listed {
                    continue;
                }
                (alias.to_owned(), links.working.enter(instance_id))
            };
            let links = self.device_link_links(instance_id)?;
            #[cfg(test)]
            if matches!(action, LinkAction::Reconnect { .. }) {
                self.run_membership_hook_for_test(
                    super::device_membership::MembershipPoint::Reconnecting,
                )?;
            }
            let result = match *action {
                LinkAction::Waiting { state, .. } => {
                    self.device_link_waiting(instance_id, &alias, state, &links)
                }
                LinkAction::LinkState { state, .. } => self
                    .record_link_facts(instance_id, state)
                    .and_then(|()| self.follow_device_link(instance_id)),
                LinkAction::Linked { .. } => self
                    .record_link_facts(instance_id, DeviceLinkState::Device)
                    .and_then(|()| self.record_link_connected(instance_id, true)),
                LinkAction::Prepare { .. } => {
                    self.queue_link_restore(instance_id, &alias, &working)
                }
                LinkAction::Reconnect { .. } => self.execution().and_then(|execution| {
                    execution.reconnect_handset(&alias).map_err(|error| {
                        RuntimeHostError::request(
                            HostCode::DeviceLinkReconnectFailed,
                            HostLocation::DeviceLinkReconnect,
                            RuntimeErrorCode::BackendOperationFailed,
                        )
                        .with_outcome_values(|outcome| outcome.device_label(handset_label(&alias)))
                        .with_native_detail(error.to_string())
                    })
                }),
                LinkAction::Restored { .. } => self
                    .record_link_connected(instance_id, true)
                    .and_then(|()| {
                        self.record_device_link_observed(
                            links.clone(),
                            Outcome::new(HostCode::DeviceLinkRestored)
                                .device_label(handset_label(&alias)),
                        )
                    }),
                // Nothing when the hold ended before it was told: the next tick asks.
                LinkAction::DeviceHeld { .. } => {
                    self.device_held_error(instance_id)
                        .and_then(|held| match held {
                            Some(held) => self.record_device_link_observed(
                                links.clone(),
                                held.outcome().operation(HostLocation::DeviceLinkRestore),
                            ),
                            None => Ok(()),
                        })
                }
            };
            match result {
                Ok(()) => {}
                Err(error)
                    if super::device_membership::for_want_of_instance(&error)
                        && !self.device_link_watches(instance_id)? =>
                {
                    self.record_device_link_observed(links, error.outcome())?;
                }
                // ISO-M (#419) R0.5, ISO-2 (row E22): one handset's step of this pass. A failure
                // that would stop the Runtime goes to the one decision point against the
                // handset: a `Global` one latches and ends the pass; an `Instance` one fences that
                // handset, and the next action goes on.
                Err(error) if error.is_fatal() => {
                    match self.contain_failure(error, Some(instance_id), links)? {
                        Contained::Latched(error) => return Err(error),
                        Contained::Fenced(_) | Contained::Failed(_) => {}
                    }
                }
                Err(error) => self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&error),
                    links,
                    None,
                )?,
            }
        }
        Ok(())
    }

    /// The handset left `device` for `state` (§4.2): the facts, the availability under
    /// `device_link:<state>`, `device_link_waiting`, and for a state adb reports the retained
    /// session closed and the self-check facts dropped, so only a passing preparation makes it
    /// available again.
    fn device_link_waiting(
        &self,
        instance_id: InstanceId,
        alias: &str,
        state: DeviceLinkState,
        links: &EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        self.record_link_facts(instance_id, state)?;
        self.regate_policy_instance_availability(instance_id)?;
        self.record_device_link_observed(
            links.clone(),
            Outcome::new(HostCode::DeviceLinkWaiting)
                .device_label(handset_label(alias))
                .device_link_state(state),
        )?;
        if !reported_by_adb(state) {
            return Ok(());
        }
        self.close_device_link_session(instance_id, links)?;
        // Its removal may have held the guard the close waited for.
        if !self.device_link_watches(instance_id)? {
            return Ok(());
        }
        self.invalidate_backend_selfcheck_facts(instance_id)
    }

    /// Closes the session a lease-free path retained (§4.2), through the fenced close path. A
    /// held instance is left to its holder, whose next device step fails and closes it. A handset
    /// removed while this waited for its admission guard has no session any more.
    fn close_device_link_session(
        &self,
        instance_id: InstanceId,
        links: &EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        if lock(&self.scheduler, HostLocation::DeviceLinkSessionClose)?
            .active_lease(instance_id)
            .is_some()
        {
            return Ok(());
        }
        let instance_guard = self
            .instance_guard(instance_id)
            .map_err(|failure| *failure.error)?;
        let admission = lock(&instance_guard, HostLocation::DeviceLinkSessionClose)?;
        if !self.device_link_watches(instance_id)? {
            return Ok(());
        }
        let closed = self.close_retained_instance_while_guarded(
            instance_id,
            links.clone(),
            false,
            LeaseReleaseReason::BackendFailure,
            &admission,
        )?;
        drop(admission);
        match closed {
            Ok(()) => Ok(()),
            // ISO-2 (#419, ISO-M row E22): a close whose resources were confirmed is gone and
            // its failure recorded; the handset waits as after a clean close.
            Err(close_error) => match self.settle_retained_close_failure(
                HostLocation::DeviceLinkSessionClose,
                instance_id,
                &close_error,
            )? {
                None => Ok(()),
                Some(error) => Err(error),
            },
        }
    }

    /// `device.link` = `state`, and `device.connected = false` for a state adb reports.
    fn record_link_facts(
        &self,
        instance_id: InstanceId,
        state: DeviceLinkState,
    ) -> RuntimeHostResult<()> {
        self.record_device_link_fact(
            instance_id,
            DEVICE_LINK_FACT_KEY,
            RuntimeFactValue::String(state.as_str().to_owned()),
        )?;
        if reported_by_adb(state) {
            self.record_link_connected(instance_id, false)?;
        }
        Ok(())
    }

    fn record_link_connected(
        &self,
        instance_id: InstanceId,
        connected: bool,
    ) -> RuntimeHostResult<()> {
        self.record_device_link_fact(
            instance_id,
            DEVICE_CONNECTED_FACT_KEY,
            RuntimeFactValue::Boolean(connected),
        )
    }

    /// Records one instance fact of the link when its value changes, observed now and after
    /// the stored record of its key, ledger-first.
    fn record_device_link_fact(
        &self,
        instance_id: InstanceId,
        key: &str,
        value: RuntimeFactValue,
    ) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let stored_at = {
            let store = lock(&self.runtime_facts, HostLocation::DeviceLinkApply)?;
            match store.get(&scope, key) {
                Some(record) if record.value == value => return Ok(()),
                Some(record) => Some(record.observed_at_unix_ms),
                None => None,
            }
        };
        let now = self.clock.sample()?.unix_ms;
        let observed_at_unix_ms = match stored_at {
            Some(stored) => now.max(stored.saturating_add(1)),
            None => now,
        };
        self.record_runtime_fact(RuntimeFactRecord {
            scope,
            key: key.to_owned(),
            value,
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
    }

    /// A `runtime.lifecycle_observed` `device_link_observed` record carrying `outcome`; its
    /// severity is the outcome's category.
    fn record_device_link_observed(
        &self,
        links: EventLinksDraft,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::DeviceLinkObserved { outcome },
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }

    /// `device_watch_failed` with its problem under system links; a watch that could not be
    /// started carries the OS text as its `caused_by` link. One whose first list is overdue still
    /// runs.
    fn record_device_watch_failed(
        &self,
        problem: DeviceWatchProblem,
        cause: Option<Outcome>,
    ) -> RuntimeHostResult<()> {
        let outcome = Outcome::new(HostCode::DeviceWatchFailed).device_watch_problem(problem);
        self.record_watch_failure(
            self.events.system_links()?,
            match cause {
                Some(cause) => outcome.caused_by(cause),
                None => outcome,
            },
        )
    }

    /// Since 0.12.197: a `device_watch_failed` record under `links`, handed to the daemon's log too
    /// (its developer line `ERROR actingd: device_watch_failed …` and its outcome): until a
    /// person's self-check no task runs on the handsets it leaves `unwatched`.
    fn record_watch_failure(
        &self,
        links: EventLinksDraft,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        self.record_device_link_observed(links, outcome.clone())?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }

    /// Workflow #513 B1-H1 (the coordinator's ruling 45): `device_watch_failed` (`spawn_failed`)
    /// of the watch that would list the handset `alias`, which the running watch does not list:
    /// its `device_label` names that handset, the only one left `unwatched`, under its links; the
    /// OS text is the cause (fix round 1, the coordinator's ruling 58: none when the provider
    /// opened no watch).
    fn record_relist_failed(
        &self,
        instance_id: InstanceId,
        alias: &str,
        cause: Option<Outcome>,
    ) -> RuntimeHostResult<()> {
        let outcome = Outcome::new(HostCode::DeviceWatchFailed)
            .device_watch_problem(DeviceWatchProblem::SpawnFailed)
            .device_label(handset_label(alias));
        self.record_watch_failure(
            self.device_link_links(instance_id)?,
            match cause {
                Some(cause) => outcome.caused_by(cause),
                None => outcome,
            },
        )
    }

    /// The links of a handset's records: the instance under fresh system links.
    fn device_link_links(&self, instance_id: InstanceId) -> RuntimeHostResult<EventLinksDraft> {
        Ok(self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id)))
    }

    /// Queues the handset's preparation on a self-check claim of its queue (§4.3; no new claim
    /// kind). A claim the queue refuses is recorded and counts as a failed preparation; one of a
    /// handset removed meanwhile, whose every request is refused, is the step's failure
    /// (`apply_link_actions`), no failed preparation of an application that is gone. Since 0.12.198 a
    /// refusal for another member's unconfirmed close, whose hold of the device came after the tick
    /// looked, is recorded and is no failed preparation either, as for a start's preparation of a
    /// member (`queue_held_start_preparation`).
    fn queue_link_restore(
        &self,
        instance_id: InstanceId,
        alias: &str,
        working: &Arc<()>,
    ) -> RuntimeHostResult<()> {
        let resolved = self
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?;
        let issuer = self.events.issuer();
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let request = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: alias.to_owned(),
                holder_id,
            },
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::DeviceLinkRestore,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::DeviceLinkRestore, &error)
            })?;
        let lease_ttl_ms = lock(&self.scheduler, HostLocation::DeviceLinkRestore)?
            .config()
            .lease_ttl_ms;
        let links = self
            .device_link_links(instance_id)?
            .with_causation_id(causation_id);
        let queued = self.request_host_claim_work(
            HostClaim {
                request: &request,
                instance_alias: alias,
                holder_id,
                connection_id,
                kind: ClaimKind::SelfCheck,
                priority: LeasePriority::Normal,
                lease_ttl_ms,
            },
            HostClaimWork::LinkRestore(PendingLinkRestore {
                instance_alias: alias.to_owned(),
                instance_id,
                _working: Arc::clone(working),
                links: links.clone(),
            }),
        );
        match queued {
            Ok(()) => Ok(()),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            Err(failure) if !self.device_link_watches(instance_id)? => Err(*failure.error),
            Err(failure) => {
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    links,
                    None,
                )?;
                if failure.error.code() == HostCode::DeviceHeldForMemberClose.as_str() {
                    return self.device_link_not_made(instance_id);
                }
                self.device_link_prepared(instance_id, false)
            }
        }
    }

    /// A granted restore claim on the handset's worker: today's connection preparation on the
    /// claim's key, then the key's release (to the ladder a failed preparation admitted, by
    /// `preparation_backend`), then the machine hears whether it passed. Only a fatal failure
    /// is returned. Workflow #526 standby: the preparation begins no activity, so it notes itself
    /// on the device (`HostShared::note_device_upkeep`), whatever its end: while the link was down
    /// nobody saw what became of the screen a standby package left it on. Since 0.12.198 a claim
    /// granted while an instance pause holds the handset (asked while the claim waited) releases its
    /// key and touches nothing, as a held start's preparation does (`run_held_start_preparation`); a
    /// pause asked from then on finds this claim's lease and waits for it.
    pub(super) fn run_link_restore(
        &self,
        pending: &PendingLinkRestore,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        if self.instance_pause_holds(&pending.instance_alias)? {
            self.release_host_key(&key)?;
            return self.device_link_not_made(pending.instance_id);
        }
        let validated = key.request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::DeviceLinkRestore,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        self.note_device_upkeep(pending.instance_id)?;
        let instance_guard = self
            .instance_guard(pending.instance_id)
            .map_err(|failure| *failure.error)?;
        let admission = lock(&instance_guard, HostLocation::DeviceLinkRestore)?;
        let prepared = self.prepare_instance_connection(
            &pending.instance_alias,
            pending.instance_id,
            links,
            &admission,
            &key.token,
            key.connection_id,
        );
        drop(admission);
        let (selfcheck, ladder) = prepared?;
        let released = match ladder {
            Some(ladder) => match self.release_to_preparation_ladder(
                &validated,
                key.request.request_id(),
                &key.token,
                key.connection_id,
                ladder,
            ) {
                Ok(()) => Ok(()),
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    Err(*failure.error)
                }
                Err(failure) => self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    pending.links.clone(),
                    None,
                ),
            },
            None => self.release_host_key(&key),
        };
        released?;
        self.device_link_prepared(pending.instance_id, selfcheck.failure_code.is_none())
    }
}

/// Since 0.12.198, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// Whether a tick found the preparation of the handset `instance_id`'s restore owed for its pause.
    pub(crate) fn device_link_waits_out_a_pause_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(HostLocation::DeviceLinkRead)?;
        let links = lock(&shared.device_links, HostLocation::DeviceLinkRead)?;
        Ok(links
            .machine
            .handsets
            .get(&instance_id)
            .is_some_and(|handset| handset.owed == Some(Owed::Paused)))
    }

    /// When the restore of the handset `instance_id` asks for its next preparation, on the host's
    /// clock, after a try that failed; `None` else.
    pub(crate) fn device_link_retry_due_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared = self.shared_ref(HostLocation::DeviceLinkRead)?;
        let links = lock(&shared.device_links, HostLocation::DeviceLinkRead)?;
        Ok(links
            .machine
            .handsets
            .get(&instance_id)
            .and_then(|handset| match handset.restore {
                Restore::Retrying { due_ms, .. } => Some(due_ms),
                Restore::Idle | Restore::Settling { .. } | Restore::Preparing { .. } => None,
            }))
    }
}

#[cfg(test)]
mod tests;
