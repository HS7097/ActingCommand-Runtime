// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby read (since 0.12.205; `runtime-client` revision 53;
//! `contracts/runtime-config.md`, "Reading the standby state"): the member `standby` of an
//! instance's status, which only a `Status` that asks for it (`with_standby`) is answered: whether
//! the idle instance rests now and on what, the standby package set aside and until when, the next
//! work, and the member its device of several is told to rest on. It is what the Runtime's idle
//! check holds in memory: nothing is read from the device for it, and a start knows none of it. A
//! status waits for that check a bounded time; one that got nothing by then has no instance's
//! `standby` and says why once, in its own member `standby_unread` ([`StandbyUnread`]).

use serde::{Deserialize, Serialize};

/// What the idle check holds of one instance's standby.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceStandby {
    /// Whether the instance rests now, and on what.
    pub rest: StandbyRest,
    /// The standby package the instance names while it is set aside: its rests go home meanwhile.
    /// Absent while none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_aside: Option<StandbyPackageSetAside>,
    /// The scheduler's plan as the latest idle check that looked at the instance read it. Absent
    /// before the first evaluation the check read, and for an instance none looked at since the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<StandbyPlan>,
    /// The member the instance's device of several is told to rest on, the same for every member of
    /// the device. Absent for a device told nothing and for an instance alone on its device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<StandbyDevice>,
}

/// Why a `Status` that asked for its instances' `standby` has none this time
/// (`RuntimeControlPlaneStatus::standby_unread`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandbyUnread {
    /// The idle check, or the end of a rest or an idle action, held what the member is read from for
    /// as long as the status waited: one that writes its records waits for the ledger. Nothing else
    /// of the status is missing; a later one reads it again.
    IdleCheckBusy,
}

/// Whether an instance rests now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum StandbyRest {
    /// No rest stands: the instance is in use, or free and not rested yet, or its device was acted on
    /// through the Runtime since it rested (pressed, taken over, handed back), or its idle action
    /// closed its application or stopped its emulator.
    NotResting,
    /// Its device of several is being moved to it, which the device is told to rest on. It rests
    /// afterwards.
    Moving,
    /// A rest is under way: the package waits for the device or runs.
    Resting { place: StandbyPlace },
    /// The rest's package ran to its end and left the instance there.
    Rested { place: StandbyPlace },
    /// The one rest of this idle stretch is spent and did not get there: its package did not run to
    /// its end, or the return-home package ended on a page it marks `busy`, an activity still in
    /// progress, or there was none to run, or the handset could not rest. None is tried before the
    /// instance's next work, but for one on a standby package it names, once that is not set aside
    /// (never on a handset that could not rest).
    Missed,
}

/// What an instance rests on, in the words `idle_action` has for it in the records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StandbyPlace {
    /// Its home, by the return-home package its game declares.
    ReturnHome,
    /// The last screen of the standby package it names.
    Standby { package_id: String },
}

/// A standby package set aside after rests on it that did not complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyPackageSetAside {
    pub package_id: String,
    /// How many rests on it in a row did not complete.
    pub failures: u32,
    /// Set aside up to this time; a check after it rests on the package again.
    pub until_unix_ms: u64,
}

/// The scheduler's plan the idle check read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyPlan {
    /// When the plan was evaluated; of a device of several, the earliest of its members' plans.
    pub evaluated_at_unix_ms: u64,
    /// When the next work is due, a task or a fact reading; of a device of several, the earliest of
    /// the members whose plans its rest reads. `evaluated_at_unix_ms` while work is due already.
    /// Absent while none with a time is planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_work_unix_ms: Option<u64>,
}

/// The member a device of several is told to rest on (`idle.rest_device_here`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyDevice {
    /// That member's alias.
    pub rests_on: String,
    /// The move of the device to that member while it is held back. Absent while it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_aside: Option<StandbyMoveSetAside>,
}

/// A move of a device set aside after moves that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyMoveSetAside {
    /// How many moves in a row failed.
    pub failures: u32,
    /// Held back up to this time. Absent once the move is given up until the device's next work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_unix_ms: Option<u64>,
}
