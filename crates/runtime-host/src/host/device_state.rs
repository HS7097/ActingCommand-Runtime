// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #398 RD-5b (model-398 v1.1 §7, §10.1): the device state of the handsets.
//!
//! - **Reads.** Only RD-5a's closed sets reach a handset (`DeviceStateShell`, the provider's
//!   `with_handset_state`): the read-only reads, and the two screen-check actions under a step of
//!   the run's lease. An emulator gets no device-state command (§7.2).
//! - **Sampling.** One sampler thread per Runtime, started after the daemon-start preparation and
//!   only when a bound handset is registered. A handset whose link is `device` is read every
//!   `device_state.sample_interval_ms` (power, keyguard, battery, thermal, screen-off timeout; the
//!   foreground only when an `in_use` hold is due for another look); never the screen check, so a
//!   sample wakes nothing. Each sample writes the `device.*` facts with the TTL
//!   `device_state.fact_ttl_ms` and holds or lifts the handset (§7.4).
//! - **Holds.** `locked`, `thermal` (hysteresis between `thermal_hold_at` and
//!   `thermal_resume_below`), `battery_low` (on no power source, below `battery_min_percent`),
//!   `in_use` and, since Workflow #515 NO-WAKE, `asleep`. A hold withdraws the policy availability
//!   through the one self-check gate, under `device_state:<hold>` (the first hold in
//!   [`DeviceHold`] order); no hold left, the availability comes back as the self-check and the
//!   link allow. A lifted hold records `device_hold_lifted`. A hold never ends a run that is
//!   already running (§7.4).
//! - **Start gate.** Before the first step of every package run on a handset (§7.2): thermal and
//!   battery (a held handset is not woken), then the screen check (one `KEYCODE_WAKEUP` for a dark
//!   screen, one `wm dismiss-keyguard` for a keyguard without a credential under `dismiss`, a
//!   keyguard that waits for a person is `device_locked`), then the foreground under
//!   `device_state.in_use_gate`, then the screen-off timeout for the keepalive. A refusal ends the
//!   run before its first step with its code, and no input reaches the device.
//! - **Keepalive.** Inside a run, an input that comes later than the screen-off timeout less
//!   `device_state.keepalive_margin_ms` after the last one is preceded by the screen check (§7.2).
//! - **No wake** (Workflow #515 NO-WAKE, `device_state.screen_asleep`). Under `wake` everything
//!   above is as it was. Under `wait` (the default) the start gate's screen check sends nothing to
//!   a screen that is not awake: it ends `device_asleep`, which holds the handset (`asleep`) as
//!   `device_locked` holds it; the next sample that reads the screen awake lifts the hold, as one
//!   that reads no keyguard lifts `locked`. The two screen-timeout settings, read only for the
//!   keepalive's wake, are read neither by a sample nor by the start gate. Before an input of a
//!   run nothing reaches the handset: the check reads the latest reading the machine keeps of the
//!   screen (the start gate's, or a later sample's power read, at most `fact_ttl_ms` old), and one
//!   that found it not awake ends the run `device_asleep` and holds the handset, no input sent.
//! - **The idle check's rest** (Workflow #526 A2). Its run's start gate and checks before an input
//!   send nothing to the handset under any `device_state.screen_asleep` or
//!   `device_state.keyguard_insecure`: a dark screen ends the run `device_asleep`, a keyguard
//!   `device_locked`, and neither enters a hold.
//! - **Never.** Nothing here changes a setting of the handset, presses the power key or enters a
//!   credential (§7.7); no record names a device serial: a handset is its label
//!   `handset:<alias>`.
//! - **A handset added while the Runtime runs** (Workflow #513 B1-H1, the coordinator's rulings of
//!   12-05; [`add_handset`]). A bound Android handset an `ApplyInstanceChange` adds joins the
//!   machine as a start's handsets do, its first sample one interval later, so its runs pass the
//!   start gate and the keepalive; the first one starts the sampler, as a start with one does. A
//!   sampler that cannot start is fatal, as at the start. Fix round 1 (the coordinator's ruling
//!   56): it joins right after its registration, before its worker starts and before the
//!   device-link watch takes it in, so a person's direct run on it meets the start gate from the
//!   first. Since 0.12.197 one that joins others on their device comes in with no hold, as every
//!   handset at a start: the device is read once for all of them from the next sample on, and each of
//!   its runs passes its own start gate.
//! - **A handset removed while the Runtime runs** (since 0.12.197; [`forget_handset`]). It leaves the
//!   machine as soon as its removal's door closed, so no sample reads for it any more; the device's
//!   other members are sampled as before. A sample that had it in hand looks once more before it writes
//!   its facts and records, and writes none of it then; a step that fails for want of its instance is
//!   observed (`device_state_observed` with that failure's code) and is no failure, while any other
//!   failure goes its usual way. The sampler goes on without a handset, where a start without one has
//!   none: it reads nothing, and the next handset added finds it running.
//! - **A handset bound anew while the Runtime runs** (since 0.12.200; `instance_rebind.rs`). It leaves
//!   the machine as a removed one does and, bound to a phone, comes in as an added one, with nothing of
//!   the phone before: a sample read before is not taken for it ([`HoldMachine::joined`]).
//! - **An application moved between an emulator and a phone** (since 0.12.201; `instance_swap.rs`): it leaves
//!   as a removed handset and comes in as an added one. A sample pins its membership from before the
//!   first shell command through the last fact. A swap refuses a pinned member instead of waiting.
//! - **By convention** (Workflow #515 ACIPB-WIRE, the owner's ruling: a phone that runs ACIPB is
//!   unlocked and on its home screen at all times): a handset whose touch backend in effect is
//!   `acipb` has its power and its keyguard taken as satisfied. Neither the start gate, the check
//!   before an input nor a sample reads them; it is never woken and its keyguard never dismissed;
//!   a sample records both facts as `by_convention` and lifts a `locked` or `asleep` hold. The
//!   thermal, battery and foreground checks are as for any handset. A device of several members
//!   is read by its first member's backend.
//! - **Handsets of one device** (Workflow #437 AG-1, the coordinator's rulings of 12-05, 2 to 4):
//!   the members of a device group of several bound to one Android device keep their own entries
//!   of the machine, records and availability, but the device is read once: a pass samples each
//!   device whose sample is due once, through its first member the machine watches in id order (the
//!   device key's member), and hands that one sample to every member; what a member's start gate
//!   or keepalive finds of the device (thermal and battery, the screen check's `locked`, the
//!   foreground's `in_use`, the gate passed and the last interaction) is handed to every member
//!   too. Each member records its own changes and has its availability decided again; a run's own
//!   member records an entry as its run's failure, as before, the other members as a sample does.
//!   The foreground's "another application" is one no member of the device is assigned. A handset
//!   alone on its device reads and records exactly as before. Fix round 1 (the coordinator's ruling
//!   14): a sample's changes are made for every member in one hold of the machine's lock, as a
//!   start gate's are, and only then written, so the members' holds never part.

use super::*;
use crate::codes::{DeviceHold, DeviceStateHostCode, DeviceStateLocation};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{
    BatteryPlugged, BatteryState, BatteryStatus, DeviceStateProbe, DeviceStateShell,
    InsecureKeyguardAction, KeyguardState, ScreenAsleepAction, ScreenCheckPolicy, ScreenState,
    ThermalStatus, check_screen, handset_label, read_battery, read_foreground, read_home,
    read_keyguard, read_screen, read_screen_timeout, read_thermal,
};
use actingcommand_runtime_config::{
    AsleepScreenAction, DeviceStateConfig, KeyguardInsecureAction, ThermalLevel,
};

/// The runtime facts a sample writes (instance scope, model-398 §7.6), each with the TTL
/// `device_state.fact_ttl_ms`. None names a device.
pub(super) const DEVICE_SCREEN_FACT_KEY: &str = "device.screen";
pub(super) const DEVICE_KEYGUARD_FACT_KEY: &str = "device.keyguard";
pub(super) const DEVICE_BATTERY_FACT_KEY: &str = "device.battery";
pub(super) const DEVICE_THERMAL_FACT_KEY: &str = "device.thermal";
pub(super) const DEVICE_SCREEN_OFF_TIMEOUT_FACT_KEY: &str = "device.screen_off_timeout_ms";
/// Workflow #515 ACIPB-WIRE: the value of `device.screen` and `device.keyguard` of a handset whose
/// touch is ACIPB: taken as awake and unlocked by convention, never read.
pub(super) const BY_CONVENTION: &str = "by_convention";

/// How often the sampler looks whether a sample is due and whether the Runtime stops.
const SAMPLER_POLL: Duration = Duration::from_millis(250);

/// What one sample read; a read that failed is `None` and changes no hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Sample {
    pub(super) screen: Option<ScreenState>,
    pub(super) keyguard: Option<KeyguardState>,
    pub(super) battery: Option<BatteryState>,
    pub(super) thermal: Option<ThermalStatus>,
    pub(super) screen_off_timeout_ms: Option<u64>,
    /// Whether another application than the instance's and the home screen's is in the
    /// foreground; read only for an `in_use` hold due for another look.
    pub(super) other_application: Option<bool>,
}

/// A hold a handset entered, with the value its code names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoldEntry {
    Locked,
    Thermal(ThermalLevel),
    BatteryLow(u8),
    InUse,
    /// Workflow #515 NO-WAKE.
    Asleep,
}

impl HoldEntry {
    pub(super) const fn hold(self) -> DeviceHold {
        match self {
            Self::Locked => DeviceHold::Locked,
            Self::Thermal(_) => DeviceHold::Thermal,
            Self::BatteryLow(_) => DeviceHold::BatteryLow,
            Self::InUse => DeviceHold::InUse,
            Self::Asleep => DeviceHold::Asleep,
        }
    }
}

/// A change of a handset's holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoldChange {
    Entered(HoldEntry),
    Lifted(DeviceHold),
}

/// What the Runtime knows about one bound handset's device state.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Handset {
    alias: String,
    holds: BTreeSet<DeviceHold>,
    /// When the foreground of a handset in use is looked at again.
    in_use_due_ms: Option<u64>,
    /// When the next sample is due.
    next_sample_ms: u64,
    /// The screen-off timeout last read on the handset.
    screen_off_timeout_ms: Option<u64>,
    /// When a run on the handset last reached it: its start gate's screen check or an input.
    last_interaction_ms: Option<u64>,
    /// Whether the last sample had a read that failed (`device_state_unreadable` is recorded
    /// once per failing streak).
    unreadable: bool,
    /// Workflow #515 NO-WAKE: the latest reading of the screen, when it was taken and whether it
    /// was awake: a sample's power read, or the start gate that passed (its screen check found
    /// the screen awake). Kept in memory only; the check before an input under `wait` reads it
    /// instead of the handset.
    screen_read: Option<(u64, bool)>,
    /// Hot slice 6: which of the machine's additions brought the handset in ([`HoldMachine::add`]);
    /// 0 for one of the start.
    joined: u64,
}

/// The level of a thermal status read on a handset.
pub(super) const fn thermal_level(status: ThermalStatus) -> ThermalLevel {
    match status {
        ThermalStatus::None => ThermalLevel::None,
        ThermalStatus::Light => ThermalLevel::Light,
        ThermalStatus::Moderate => ThermalLevel::Moderate,
        ThermalStatus::Severe => ThermalLevel::Severe,
        ThermalStatus::Critical => ThermalLevel::Critical,
        ThermalStatus::Emergency => ThermalLevel::Emergency,
        ThermalStatus::Shutdown => ThermalLevel::Shutdown,
    }
}

/// §7.4: on no power source and below the configured level. A handset plugged in holds no
/// battery, whether it charges or not (a battery-protection hold reads "not charging").
fn battery_low(config: &DeviceStateConfig, battery: &BatteryState) -> bool {
    battery.plugged == BatteryPlugged::Unplugged
        && battery.level_percent < config.battery_min_percent
}

/// §7.4, with hysteresis: a handset not held holds from `thermal_hold_at` on; a held one until
/// its status falls below `thermal_resume_below`.
fn thermal_held(config: &DeviceStateConfig, held: bool, level: ThermalLevel) -> bool {
    if held {
        level >= config.thermal_resume_below
    } else {
        level >= config.thermal_hold_at
    }
}

/// Whether a keyguard read lets a `locked` hold lift: none shows, or one without a credential
/// that the start gate dismisses.
fn keyguard_released(config: &DeviceStateConfig, keyguard: KeyguardState) -> bool {
    match keyguard {
        KeyguardState::None => true,
        KeyguardState::Insecure => config.keyguard_insecure == KeyguardInsecureAction::Dismiss,
        KeyguardState::Secure => false,
    }
}

/// Workflow #515 NO-WAKE: whether a screen read lets an `asleep` hold lift: the screen is awake,
/// or the start gate wakes it (`device_state.screen_asleep` `wake`), as [`keyguard_released`]
/// reads the keyguard.
fn screen_released(config: &DeviceStateConfig, screen: ScreenState) -> bool {
    screen == ScreenState::Awake || config.screen_asleep == AsleepScreenAction::Wake
}

/// Workflow #515 NO-WAKE: whether the two screen-timeout settings are read, by a sample and by the
/// start gate: they serve only the keepalive's wake, so only under `wake`.
fn reads_screen_timeout(config: &DeviceStateConfig) -> bool {
    config.screen_asleep == AsleepScreenAction::Wake
}

impl Handset {
    /// The handset `alias` holding nothing, first sampled one interval after `now_ms`.
    fn new(alias: String, now_ms: u64, config: &DeviceStateConfig) -> Self {
        Self {
            alias,
            holds: BTreeSet::new(),
            in_use_due_ms: None,
            next_sample_ms: now_ms.saturating_add(config.sample_interval_ms),
            screen_off_timeout_ms: None,
            last_interaction_ms: None,
            unreadable: false,
            screen_read: None,
            joined: 0,
        }
    }

    /// Workflow #515 NO-WAKE: the screen read awake (`awake`) or not at `at_ms`; a reading older
    /// than the one kept (a sample whose pass began before a start gate passed) changes nothing.
    fn screen_seen(&mut self, at_ms: u64, awake: bool) {
        if self.screen_read.is_none_or(|(kept_ms, _)| at_ms >= kept_ms) {
            self.screen_read = Some((at_ms, awake));
        }
    }

    /// Whether the foreground of a handset in use is due for another look at `now_ms`.
    fn look_due(&self, now_ms: u64) -> bool {
        self.holds.contains(&DeviceHold::InUse)
            && self.in_use_due_ms.is_some_and(|due| now_ms >= due)
    }

    /// Enters or lifts `hold` as `held` says; the change, if any.
    fn set(&mut self, held: bool, entry: HoldEntry) -> Option<HoldChange> {
        let hold = entry.hold();
        if held {
            self.holds
                .insert(hold)
                .then_some(HoldChange::Entered(entry))
        } else {
            self.holds.remove(&hold).then_some(HoldChange::Lifted(hold))
        }
    }

    fn power(
        &mut self,
        config: &DeviceStateConfig,
        thermal: Option<ThermalLevel>,
        battery: Option<&BatteryState>,
        changes: &mut Vec<HoldChange>,
    ) {
        if let Some(level) = thermal {
            let held = thermal_held(config, self.holds.contains(&DeviceHold::Thermal), level);
            changes.extend(self.set(held, HoldEntry::Thermal(level)));
        }
        if let Some(battery) = battery {
            changes.extend(self.set(
                battery_low(config, battery),
                HoldEntry::BatteryLow(battery.level_percent),
            ));
        }
    }
}

/// The holds of the bound handsets (model-398 §7.3-§7.5). Pure: the host gives it the time,
/// the configuration in effect and what it read, and carries out its changes.
#[derive(Debug, Default)]
pub(super) struct HoldMachine {
    handsets: BTreeMap<InstanceId, Handset>,
    /// How many handsets were added since the start ([`Self::add`]).
    additions: u64,
}

impl HoldMachine {
    /// The machine of `handsets` (instance id, alias), each first sampled one interval after
    /// `now_ms`.
    pub(super) fn new(
        handsets: impl IntoIterator<Item = (InstanceId, String)>,
        now_ms: u64,
        config: &DeviceStateConfig,
    ) -> Self {
        Self {
            handsets: handsets
                .into_iter()
                .map(|(instance_id, alias)| (instance_id, Handset::new(alias, now_ms, config)))
                .collect(),
            additions: 0,
        }
    }

    /// Workflow #513 B1-H1: the bound handset `instance_id` (`alias`), added while the Runtime
    /// runs, as [`HoldMachine::new`] takes one: first sampled one interval after `now_ms`. Hot slice 6:
    /// or bound anew, on another phone: it is told apart from the one of before ([`Self::joined`]).
    pub(super) fn add(
        &mut self,
        instance_id: InstanceId,
        alias: String,
        now_ms: u64,
        config: &DeviceStateConfig,
    ) {
        self.additions = self.additions.saturating_add(1);
        let mut handset = Handset::new(alias, now_ms, config);
        handset.joined = self.additions;
        self.handsets.insert(instance_id, handset);
    }

    /// Hot slice 6: which addition brought `instance_id` in, `None` for an instance the machine does not
    /// have: what a sample read before a handset was bound anew is not the new phone's.
    fn joined(&self, instance_id: InstanceId) -> Option<u64> {
        self.handsets
            .get(&instance_id)
            .map(|handset| handset.joined)
    }

    /// The handset `instance_id`, removed while the Runtime runs, leaves the machine with its holds;
    /// nothing for any other instance.
    pub(super) fn forget(&mut self, instance_id: InstanceId) {
        self.handsets.remove(&instance_id);
    }

    /// Workflow #513 B1-H1, tests only: the aliases of the handsets the machine has.
    #[cfg(test)]
    pub(super) fn aliases(&self) -> BTreeSet<String> {
        self.handsets
            .values()
            .map(|handset| handset.alias.clone())
            .collect()
    }

    /// Workflow #437 AG-1 fix round 1, tests only: what the machine keeps of the handset's times.
    #[cfg(test)]
    pub(super) fn times(&self, instance_id: InstanceId) -> Option<HandsetTimes> {
        self.handsets.get(&instance_id).map(|handset| HandsetTimes {
            last_interaction_ms: handset.last_interaction_ms,
            screen_off_timeout_ms: handset.screen_off_timeout_ms,
            next_sample_ms: handset.next_sample_ms,
        })
    }

    /// Whether the machine knows the instance as a bound handset.
    pub(super) fn watches(&self, instance_id: InstanceId) -> bool {
        self.handsets.contains_key(&instance_id)
    }

    /// The first hold of the instance in [`DeviceHold`] order; `None` for a handset that holds
    /// nothing and for any other instance.
    pub(super) fn hold(&self, instance_id: InstanceId) -> Option<DeviceHold> {
        self.handsets
            .get(&instance_id)
            .and_then(|handset| handset.holds.first().copied())
    }

    /// The handsets to sample at `now_ms` (every one when `all`): instance id, alias, and
    /// whether the foreground is due for another look.
    pub(super) fn due(&self, now_ms: u64, all: bool) -> Vec<(InstanceId, String, bool)> {
        self.handsets
            .iter()
            .filter(|(_, handset)| all || now_ms >= handset.next_sample_ms)
            .map(|(instance_id, handset)| {
                (
                    *instance_id,
                    handset.alias.clone(),
                    handset.look_due(now_ms),
                )
            })
            .collect()
    }

    /// Workflow #437 AG-1: the handsets among `members` (the members of one device, in id order)
    /// the machine watches, in that order: instance id, alias, and whether the foreground is due
    /// for another look at `now_ms`.
    pub(super) fn of_device(
        &self,
        members: &[InstanceId],
        now_ms: u64,
    ) -> Vec<(InstanceId, String, bool)> {
        members
            .iter()
            .filter_map(|member| {
                self.handsets
                    .get(member)
                    .map(|handset| (*member, handset.alias.clone(), handset.look_due(now_ms)))
            })
            .collect()
    }

    /// Workflow #437 AG-1: another member's run reached the device at `now_ms` (an input after its
    /// keepalive's look): the handset's last interaction, as [`Self::keepalive_due`] sets it.
    pub(super) fn interacted(&mut self, instance_id: InstanceId, now_ms: u64) {
        if let Some(handset) = self.handsets.get_mut(&instance_id) {
            handset.last_interaction_ms = Some(now_ms);
        }
    }

    /// One sample of the handset at `now_ms` (§7.2, §7.4): thermal and battery enter or lift
    /// their holds; a keyguard that no longer waits for a person lifts `locked`; Workflow #515
    /// NO-WAKE: a screen read awake (or any screen read under `wake`) lifts `asleep`; under
    /// `in_use`, a look that finds no other application lifts it, one that does waits another
    /// backoff, and a gate turned off lifts it. A sample never enters `locked`, `asleep` or
    /// `in_use`. The next sample is due one interval later; `true` when a read failed for the
    /// first time since one passed.
    pub(super) fn on_sample(
        &mut self,
        instance_id: InstanceId,
        now_ms: u64,
        config: &DeviceStateConfig,
        sample: &Sample,
        read_failed: bool,
    ) -> (Vec<HoldChange>, bool) {
        let mut changes = Vec::new();
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return (changes, false);
        };
        handset.next_sample_ms = now_ms.saturating_add(config.sample_interval_ms);
        let newly_unreadable = read_failed && !handset.unreadable;
        handset.unreadable = read_failed;
        if sample.screen_off_timeout_ms.is_some() {
            handset.screen_off_timeout_ms = sample.screen_off_timeout_ms;
        }
        handset.power(
            config,
            sample.thermal.map(thermal_level),
            sample.battery.as_ref(),
            &mut changes,
        );
        if handset.holds.contains(&DeviceHold::Locked)
            && sample
                .keyguard
                .is_some_and(|keyguard| keyguard_released(config, keyguard))
        {
            changes.extend(handset.set(false, HoldEntry::Locked));
        }
        // Workflow #515 NO-WAKE: the reading the check before an input reads under `wait`, and a
        // person who woke the handset.
        if let Some(screen) = sample.screen {
            handset.screen_seen(now_ms, screen == ScreenState::Awake);
        }
        if handset.holds.contains(&DeviceHold::Asleep)
            && sample
                .screen
                .is_some_and(|screen| screen_released(config, screen))
        {
            changes.extend(handset.set(false, HoldEntry::Asleep));
        }
        if handset.holds.contains(&DeviceHold::InUse) {
            match (config.in_use_gate, sample.other_application) {
                (false, _) | (true, Some(false)) => {
                    handset.in_use_due_ms = None;
                    changes.extend(handset.set(false, HoldEntry::InUse));
                }
                (true, Some(true)) => {
                    handset.in_use_due_ms = Some(now_ms.saturating_add(config.in_use_backoff_ms));
                }
                (true, None) => {}
            }
        }
        (changes, newly_unreadable)
    }

    /// A sample skipped because the handset's link is not `device`: the next one is due one
    /// interval later.
    pub(super) fn skipped(
        &mut self,
        instance_id: InstanceId,
        now_ms: u64,
        config: &DeviceStateConfig,
    ) {
        if let Some(handset) = self.handsets.get_mut(&instance_id) {
            handset.next_sample_ms = now_ms.saturating_add(config.sample_interval_ms);
        }
    }

    /// The start gate's thermal and battery (§7.4): the changes, and the hold that keeps the run
    /// from starting (thermal first).
    pub(super) fn on_gate_power(
        &mut self,
        instance_id: InstanceId,
        config: &DeviceStateConfig,
        thermal: ThermalLevel,
        battery: &BatteryState,
    ) -> (Vec<HoldChange>, Option<HoldEntry>) {
        let mut changes = Vec::new();
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return (changes, None);
        };
        handset.power(config, Some(thermal), Some(battery), &mut changes);
        let blocking = if handset.holds.contains(&DeviceHold::Thermal) {
            Some(HoldEntry::Thermal(thermal))
        } else if handset.holds.contains(&DeviceHold::BatteryLow) {
            Some(HoldEntry::BatteryLow(battery.level_percent))
        } else {
            None
        };
        (changes, blocking)
    }

    /// The screen check ended (§7.3): `locked` enters the hold, a ready screen lifts it. Workflow
    /// #515 NO-WAKE: `asleep` (`device_asleep`) enters its own hold, and any other end lifts it.
    pub(super) fn on_screen_check(
        &mut self,
        instance_id: InstanceId,
        locked: bool,
        asleep: bool,
    ) -> Vec<HoldChange> {
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        changes.extend(handset.set(locked, HoldEntry::Locked));
        changes.extend(handset.set(asleep, HoldEntry::Asleep));
        changes
    }

    /// The start gate's foreground (§7.5): `Some(true)` (another application) enters `in_use`,
    /// to be looked at again after the backoff; anything else (the gate off, the instance's
    /// application, the home screen, nothing) lifts it.
    pub(super) fn on_gate_foreground(
        &mut self,
        instance_id: InstanceId,
        now_ms: u64,
        config: &DeviceStateConfig,
        other_application: Option<bool>,
    ) -> Vec<HoldChange> {
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return Vec::new();
        };
        let in_use = other_application == Some(true);
        handset.in_use_due_ms = if in_use {
            Some(now_ms.saturating_add(config.in_use_backoff_ms))
        } else {
            None
        };
        handset.set(in_use, HoldEntry::InUse).into_iter().collect()
    }

    /// The start gate passed at `now_ms`, having read the screen-off timeout (or not). Workflow
    /// #515 NO-WAKE: its screen check found the screen awake, the latest reading of it.
    pub(super) fn gate_passed(
        &mut self,
        instance_id: InstanceId,
        now_ms: u64,
        screen_off_timeout_ms: Option<u64>,
    ) {
        if let Some(handset) = self.handsets.get_mut(&instance_id) {
            handset.last_interaction_ms = Some(now_ms);
            handset.screen_off_timeout_ms = screen_off_timeout_ms;
            handset.screen_seen(now_ms, true);
        }
    }

    /// Workflow #515 NO-WAKE, the check before an input under `wait`: whether the latest reading
    /// of the screen (a sample's, or the start gate's) found it not awake and is at most
    /// `fresh_ms` old at `now_ms`. No reading, or an older one, counts as awake: the start gate
    /// read the screen awake before the run's first step. Nothing reaches the handset.
    pub(super) fn read_asleep(&self, instance_id: InstanceId, now_ms: u64, fresh_ms: u64) -> bool {
        self.handsets
            .get(&instance_id)
            .and_then(|handset| handset.screen_read)
            .is_some_and(|(at_ms, awake)| !awake && now_ms.saturating_sub(at_ms) <= fresh_ms)
    }

    /// Workflow #526 A2, the idle check's rest on a handset: whether the latest reading of the
    /// screen (a sample's, or the start gate's) found it awake and is at most `fresh_ms` old at
    /// `now_ms`. No reading, an older one, or a handset the machine does not watch: not known
    /// awake. Nothing reaches the handset.
    pub(super) fn read_awake(&self, instance_id: InstanceId, now_ms: u64, fresh_ms: u64) -> bool {
        self.handsets
            .get(&instance_id)
            .and_then(|handset| handset.screen_read)
            .is_some_and(|(at_ms, awake)| awake && now_ms.saturating_sub(at_ms) <= fresh_ms)
    }

    /// Workflow #515 NO-WAKE: the check before an input under `wait` found the latest reading not
    /// awake: `asleep` enters the hold.
    pub(super) fn hold_asleep(&mut self, instance_id: InstanceId) -> Vec<HoldChange> {
        self.handsets
            .get_mut(&instance_id)
            .and_then(|handset| handset.set(true, HoldEntry::Asleep))
            .into_iter()
            .collect()
    }

    /// Workflow #515 NO-WAKE, tests only: what a sample's power read at `now_ms` leaves of the
    /// screen, without the rest of a sample.
    #[cfg(test)]
    pub(super) fn screen_seen(&mut self, instance_id: InstanceId, now_ms: u64, awake: bool) {
        if let Some(handset) = self.handsets.get_mut(&instance_id) {
            handset.screen_seen(now_ms, awake);
        }
    }

    /// An input of a run at `now_ms` (§7.2 keepalive): whether the time since the last
    /// interaction reached the screen-off timeout less `margin_ms`, so the screen is checked
    /// first. An unknown timeout checks nothing. The input is the new last interaction.
    pub(super) fn keepalive_due(
        &mut self,
        instance_id: InstanceId,
        now_ms: u64,
        margin_ms: u64,
    ) -> bool {
        let Some(handset) = self.handsets.get_mut(&instance_id) else {
            return false;
        };
        let due = match (handset.last_interaction_ms, handset.screen_off_timeout_ms) {
            (Some(last), Some(timeout)) => {
                now_ms.saturating_sub(last) >= timeout.saturating_sub(margin_ms)
            }
            _ => false,
        };
        handset.last_interaction_ms = Some(now_ms);
        due
    }
}

/// Workflow #437 AG-1 fix round 1, tests only: what the machine keeps of a handset's times: its
/// last interaction, the screen-off timeout it knows and when its next sample is due.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HandsetTimes {
    pub(crate) last_interaction_ms: Option<u64>,
    pub(crate) screen_off_timeout_ms: Option<u64>,
    pub(crate) next_sample_ms: u64,
}

/// The host's device-state state: the machine and the sampler.
#[derive(Default)]
pub(super) struct DeviceStates {
    machine: HoldMachine,
    pub(super) sampling: super::instance_swap::PhoneWork,
    sampler: Option<JoinHandle<RuntimeHostResult<()>>>,
}

impl DeviceStates {
    pub(super) fn leave_for_swap(&mut self, instance_id: InstanceId) {
        self.machine.forget(instance_id);
    }

    /// Workflow #513 B1-H1, tests only: the aliases of the handsets the machine has (the
    /// coordinator's ruling 49: the members, not their holds, which are observed).
    #[cfg(test)]
    pub(super) fn handset_aliases(&self) -> BTreeSet<String> {
        self.machine.aliases()
    }

    /// Workflow #513 B1-H1, tests only: the sampler's thread, once one was started (fix round 1:
    /// its id, so a test sees whether another one replaced it).
    #[cfg(test)]
    pub(super) fn sampler_thread(&self) -> Option<thread::ThreadId> {
        self.sampler.as_ref().map(|sampler| sampler.thread().id())
    }
}

/// The sampler's start, after the daemon-start preparation: the machine of every bound handset,
/// then the sampler thread when there is one (§7.2).
pub(super) fn start(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    let handsets = lock(&shared.registered_instances, DeviceStateLocation::Sample)?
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
    if handsets.is_empty() {
        return Ok(());
    }
    let machine = HoldMachine::new(
        handsets,
        shared.monotonic_ms()?,
        &shared.device_state_config()?,
    );
    lock(&shared.device_states, DeviceStateLocation::Sample)?.machine = machine;
    let sampler = spawn_sampler(shared)?;
    lock(&shared.device_states, DeviceStateLocation::Sample)?.sampler = Some(sampler);
    Ok(())
}

/// Workflow #513 B1-H1 (module documentation; the coordinator's rulings 41, 47 and 48): the bound
/// Android handset `instance_id` (`alias`), added while the Runtime runs and held by its
/// first-start pause, joins the machine as a start's handsets do; the first handset starts the
/// sampler. A sampler that cannot start is fatal.
pub(super) fn add_handset(
    shared: &Arc<HostShared>,
    instance_id: InstanceId,
    alias: &str,
) -> RuntimeHostResult<()> {
    add_handsets(shared, [(instance_id, alias)])
}

/// Publish the complete device to the sampler under one lock, with one first due time.
pub(super) fn add_handsets<'a>(
    shared: &Arc<HostShared>,
    members: impl IntoIterator<Item = (InstanceId, &'a str)>,
) -> RuntimeHostResult<()> {
    let now_ms = shared.monotonic_ms()?;
    let config = shared.device_state_config()?;
    let mut states = lock(&shared.device_states, DeviceStateLocation::Sample)?;
    for (instance_id, alias) in members {
        states
            .machine
            .add(instance_id, alias.to_owned(), now_ms, &config);
    }
    if states.sampler.is_none() {
        states.sampler = Some(spawn_sampler(shared)?);
    }
    Ok(())
}

/// Module documentation ("A handset removed while the Runtime runs"): the handset `instance_id` leaves
/// the machine; nothing for any other instance. It takes the machine's lock alone.
pub(super) fn forget_handset(
    shared: &HostShared,
    instance_id: InstanceId,
) -> RuntimeHostResult<()> {
    lock(&shared.device_states, DeviceStateLocation::Apply)?
        .machine
        .forget(instance_id);
    Ok(())
}

/// Workflow #513 B1-H1, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// The device-state sampler's thread, once one was started (at the start, or by the first
    /// handset an apply added); `None` before.
    pub(crate) fn device_state_sampler_for_test(
        &self,
    ) -> RuntimeHostResult<Option<thread::ThreadId>> {
        let shared = self.shared_ref(DeviceStateLocation::Read)?;
        Ok(lock(&shared.device_states, DeviceStateLocation::Read)?.sampler_thread())
    }

    /// Workflow #437 AG-1 fix round 1: what the machine keeps of the times of the handset
    /// `instance_id`; `None` for an instance it does not watch.
    pub(crate) fn device_state_times_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<HandsetTimes>> {
        let shared = self.shared_ref(DeviceStateLocation::Read)?;
        Ok(lock(&shared.device_states, DeviceStateLocation::Read)?
            .machine
            .times(instance_id))
    }

    /// Workflow #526 A2: the device-state hold that keeps the handset `instance_id` unavailable
    /// (its first hold); `None` when nothing holds it.
    pub(crate) fn device_state_hold_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<DeviceHold>> {
        self.shared_ref(DeviceStateLocation::Read)?
            .device_state_hold(instance_id)
    }

    /// Workflow #515 NO-WAKE: a call, for a capture hook inside a run, that leaves in the machine
    /// what a sample's power read of the handset `instance_id` at that moment (`awake` or not)
    /// leaves, without reading the handset.
    pub(crate) fn device_state_screen_seen_for_test(
        &self,
        instance_id: InstanceId,
        awake: bool,
    ) -> RuntimeHostResult<Box<dyn FnOnce() + Send>> {
        let shared = Arc::clone(self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                DeviceStateLocation::Read,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?);
        Ok(Box::new(move || {
            let now_ms = shared.monotonic_ms().expect("the Runtime clock");
            lock(&shared.device_states, DeviceStateLocation::Apply)
                .expect("the device-state machine")
                .machine
                .screen_seen(instance_id, now_ms, awake);
        }))
    }
}

/// Starts the sampler thread; one that cannot start is fatal.
fn spawn_sampler(shared: &Arc<HostShared>) -> RuntimeHostResult<JoinHandle<RuntimeHostResult<()>>> {
    let sampler_shared = Arc::clone(shared);
    thread::Builder::new()
        .name("actingcommand-runtime-device-state".to_string())
        .spawn(move || sample_loop(&sampler_shared))
        .map_err(|_| {
            RuntimeHostError::fatal(
                DeviceStateHostCode::SamplingFailed,
                DeviceStateLocation::Sample,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
}

/// The sampler: the due samples until the Runtime stops. Only a fatal failure ends it early, and
/// marks the Runtime.
fn sample_loop(shared: &HostShared) -> RuntimeHostResult<()> {
    while !shared.fatal.is_shutdown_requested() {
        thread::sleep(SAMPLER_POLL);
        if shared.fatal.is_shutdown_requested() {
            break;
        }
        if let Err(error) = sample(shared, false) {
            shared.fatal.mark(error.clone())?;
            return Err(error);
        }
    }
    Ok(())
}

/// Joins the sampler, which ends with the shutdown request.
pub(super) fn stop(shared: &HostShared) -> RuntimeHostResult<()> {
    let sampler = lock(&shared.device_states, DeviceStateLocation::Sample)?
        .sampler
        .take();
    join_runtime_thread(sampler, DeviceStateLocation::Sample)
}

/// One pass of the sampler: each handset whose sample is due (each one when `all`). Workflow #437
/// AG-1: each device once, its sample handed to every member the machine watches
/// ([`HostShared::sample_device`]). A failure that leaves the Runtime running is recorded under the
/// handset's links and the next handset goes on; a fatal one is returned.
pub(super) fn sample(shared: &HostShared, all: bool) -> RuntimeHostResult<()> {
    let now_ms = shared.monotonic_ms()?;
    let config = shared.device_state_config()?;
    let (due, listed) = {
        let states = lock(&shared.device_states, DeviceStateLocation::Apply)?;
        (states.machine.due(now_ms, all), states.machine.additions)
    };
    #[cfg(test)]
    if !due.is_empty() {
        shared.run_membership_hook_for_test(
            super::device_membership::MembershipPoint::SampleListed,
        )?;
    }
    let mut sampled = BTreeSet::new();
    for (instance_id, _, _) in due {
        if !sampled.insert(shared.device_key(instance_id)) {
            continue;
        }
        let members = shared.device_members(instance_id);
        // The alias can leave and come back between the due list and this device's turn. Pin only
        // this device, without holding either machine's lock over a read, a callback or a write.
        let (handsets, _sampling) = {
            let mut states = lock(&shared.device_states, DeviceStateLocation::Apply)?;
            let machine = &states.machine;
            if machine
                .joined(instance_id)
                .is_none_or(|joined| joined > listed)
            {
                continue;
            }
            let handsets = machine.of_device(&members, now_ms);
            let sampling = handsets
                .iter()
                .map(|(member, _, _)| states.sampling.enter(*member))
                .collect::<Vec<_>>();
            (handsets, sampling)
        };
        let Some(reader) = handsets.first().map(|(reader, _, _)| *reader) else {
            continue;
        };
        shared.contain_handset_failure(reader, shared.sample_device(&handsets, now_ms, &config))?;
    }
    Ok(())
}

/// The first failure among the reads, the value of each that passed.
fn kept<T>(read: Result<T, Outcome>, failure: &mut Option<Outcome>) -> Option<T> {
    match read {
        Ok(value) => Some(value),
        Err(outcome) => {
            failure.get_or_insert(outcome);
            None
        }
    }
}

/// Whether another application than `application_id`, `members` and the home screen is in the
/// foreground (§7.5). No resumed activity (a transition) is no other application. STORE-FG-2
/// (design §2.6): for a store update package's own run, its declared store (`store`) is no other
/// application either. Workflow #437 AG-1 (the coordinator's ruling 4): nor the application of
/// another member of the device (`members`; none for a handset alone on its device), so a member
/// left in front by the last run holds no other member.
fn other_application(
    shell: &mut dyn DeviceStateShell,
    application_id: &str,
    members: &[String],
    store: Option<&str>,
) -> Result<bool, Outcome> {
    let Some(foreground) = read_foreground(shell)? else {
        return Ok(false);
    };
    if foreground == application_id
        || members.contains(&foreground)
        || store == Some(foreground.as_str())
    {
        return Ok(false);
    }
    Ok(foreground != read_home(shell)?)
}

/// The screen check's configured values (§7.8).
fn screen_policy(config: &DeviceStateConfig) -> ScreenCheckPolicy {
    ScreenCheckPolicy {
        wake_settle: Duration::from_millis(config.wake_settle_ms),
        keyguard_insecure: match config.keyguard_insecure {
            KeyguardInsecureAction::Dismiss => InsecureKeyguardAction::Dismiss,
            KeyguardInsecureAction::Wait => InsecureKeyguardAction::Wait,
        },
        screen_asleep: match config.screen_asleep {
            AsleepScreenAction::Wait => ScreenAsleepAction::Wait,
            AsleepScreenAction::Wake => ScreenAsleepAction::Wake,
        },
    }
}

/// A run's screen check (§7.3): the values it takes, and whether it is the idle check's rest.
#[derive(Clone, Copy)]
struct ScreenCheck {
    policy: ScreenCheckPolicy,
    /// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): the idle check's
    /// rest sends nothing to the handset whatever `device_state.screen_asleep` and
    /// `device_state.keyguard_insecure` say (a dark screen ends the check `device_asleep`, a
    /// keyguard `device_locked`), and a check of it that does not end ready enters no hold.
    idle_rest: bool,
}

/// The screen check of a run: the configured values (§7.8); for the idle check's rest
/// (`idle_rest`, Workflow #526 A2) `wait` for a dark screen and for a keyguard without a
/// credential alike.
fn screen_check(config: &DeviceStateConfig, idle_rest: bool) -> ScreenCheck {
    let configured = screen_policy(config);
    let policy = if idle_rest {
        ScreenCheckPolicy {
            keyguard_insecure: InsecureKeyguardAction::Wait,
            screen_asleep: ScreenAsleepAction::Wait,
            ..configured
        }
    } else {
        configured
    };
    ScreenCheck { policy, idle_rest }
}

/// Workflow #515 NO-WAKE: the failure of a run whose check before an input found the latest
/// reading of the handset `instance_alias`'s screen not awake: `device_asleep`, before the input.
fn asleep_before_input_failure(instance_alias: &str) -> RequestFailure {
    device_state_failure(
        Outcome::new(DeviceStateCode::DeviceAsleep).device_label(handset_label(instance_alias)),
        DeviceStateLocation::Keepalive,
    )
}

/// Workflow #515 ACIPB-WIRE (the owner's ruling: a phone that runs ACIPB is unlocked and on its
/// home screen at all times): whether the handset `resolved` is taken as awake and unlocked by
/// convention: its touch backend in effect is `acipb`.
fn acipb_by_convention(resolved: &crate::ResolvedExecutionInstance) -> bool {
    resolved.configuration().is_some_and(|configuration| {
        configuration.input_backend == actingcommand_contract::ACIPB_BACKEND
    })
}

/// A device-state outcome of the device layer (RD-5a) as the error that ends a run at
/// `location`: its own code on top, the outcome as it is (with its `caused_by` link), and the
/// projection of a backend operation that failed, so a run whose handset left `device` ends
/// with `device_link_lost` (RD-2). The checks end only with the device layer's own codes.
fn device_state_failure(outcome: Outcome, location: DeviceStateLocation) -> RequestFailure {
    let code = DeviceStateCode::ALL
        .iter()
        .copied()
        .find(|code| outcome.is(*code))
        .unwrap_or(DeviceStateCode::DeviceStateUnreadable);
    RequestFailure::request(
        RuntimeHostError::request(code, location, RuntimeErrorCode::BackendOperationFailed)
            .with_outcome_values(|_| outcome.operation(location)),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// A hold that keeps a run from starting, as its error: the hold's code with its values.
fn hold_failure(entry: HoldEntry, device_label: &str) -> RequestFailure {
    let location = DeviceStateLocation::Gate;
    let error = match entry {
        HoldEntry::Thermal(level) => RuntimeHostError::request(
            DeviceStateHostCode::ThermalHold,
            location,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.thermal_status(level).device_label(device_label)),
        HoldEntry::BatteryLow(percent) => RuntimeHostError::request(
            DeviceStateHostCode::BatteryLow,
            location,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.battery_percent(percent).device_label(device_label)),
        HoldEntry::InUse => RuntimeHostError::request(
            DeviceStateHostCode::InUse,
            location,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.device_label(device_label)),
        HoldEntry::Locked => RuntimeHostError::request(
            DeviceStateCode::DeviceLocked,
            location,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.device_label(device_label)),
        HoldEntry::Asleep => RuntimeHostError::request(
            DeviceStateCode::DeviceAsleep,
            location,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.device_label(device_label)),
    };
    RequestFailure::request(error, RuntimeReceiptState::Failed, None)
}

/// A host failure on a run's path: fatal ones poison the Runtime, the others end the run.
fn run_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(error)
    } else {
        RequestFailure::request(error, RuntimeReceiptState::Failed, None)
    }
}

fn screen_word(screen: ScreenState) -> &'static str {
    match screen {
        ScreenState::Awake => "awake",
        ScreenState::Asleep => "asleep",
        ScreenState::Dozing => "dozing",
        ScreenState::Dreaming => "dreaming",
    }
}

fn keyguard_word(keyguard: KeyguardState) -> &'static str {
    match keyguard {
        KeyguardState::None => "none",
        KeyguardState::Insecure => "insecure",
        KeyguardState::Secure => "secure",
    }
}

fn plugged_word(plugged: BatteryPlugged) -> &'static str {
    match plugged {
        BatteryPlugged::Unplugged => "unplugged",
        BatteryPlugged::Ac => "ac",
        BatteryPlugged::Usb => "usb",
        BatteryPlugged::Wireless => "wireless",
        BatteryPlugged::Dock => "dock",
    }
}

fn battery_status_word(status: BatteryStatus) -> &'static str {
    match status {
        BatteryStatus::Unknown => "unknown",
        BatteryStatus::Charging => "charging",
        BatteryStatus::Discharging => "discharging",
        BatteryStatus::NotCharging => "not_charging",
        BatteryStatus::Full => "full",
    }
}

/// The `device.*` facts of a sample, by key (§7.6). No value names a device. Workflow #515
/// ACIPB-WIRE: a handset taken as awake and unlocked `by_convention` has both facts so.
fn sample_facts(sample: &Sample, by_convention: bool) -> Vec<(&'static str, ContractFactValue)> {
    let mut facts = Vec::new();
    if by_convention {
        for key in [DEVICE_SCREEN_FACT_KEY, DEVICE_KEYGUARD_FACT_KEY] {
            facts.push((key, ContractFactValue::String(BY_CONVENTION.to_owned())));
        }
    }
    if let Some(screen) = sample.screen {
        facts.push((
            DEVICE_SCREEN_FACT_KEY,
            ContractFactValue::String(screen_word(screen).to_owned()),
        ));
    }
    if let Some(keyguard) = sample.keyguard {
        facts.push((
            DEVICE_KEYGUARD_FACT_KEY,
            ContractFactValue::String(keyguard_word(keyguard).to_owned()),
        ));
    }
    if let Some(battery) = &sample.battery {
        facts.push((
            DEVICE_BATTERY_FACT_KEY,
            ContractFactValue::RecordList(vec![BTreeMap::from([
                (
                    "level".to_owned(),
                    FactScalar::Integer(i64::from(battery.level_percent)),
                ),
                (
                    "plugged".to_owned(),
                    FactScalar::String(plugged_word(battery.plugged).to_owned()),
                ),
                (
                    "status".to_owned(),
                    FactScalar::String(battery_status_word(battery.status).to_owned()),
                ),
                (
                    "temperature_deci_c".to_owned(),
                    FactScalar::Integer(i64::from(battery.temperature_deci_c)),
                ),
            ])]),
        ));
    }
    if let Some(thermal) = sample.thermal {
        facts.push((
            DEVICE_THERMAL_FACT_KEY,
            ContractFactValue::String(thermal_level(thermal).as_str().to_owned()),
        ));
    }
    if let Some(timeout) = sample.screen_off_timeout_ms {
        facts.push((
            DEVICE_SCREEN_OFF_TIMEOUT_FACT_KEY,
            ContractFactValue::DurationMs(timeout),
        ));
    }
    facts
}

impl HostShared {
    /// Whether the instance is a bound handset whose device state the Runtime keeps.
    fn device_state_watches(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(&self.device_states, DeviceStateLocation::Read)?
            .machine
            .watches(instance_id))
    }

    /// The device-state hold that keeps the instance unavailable (the availability gate): a
    /// handset's first hold; `None` for every other instance.
    pub(super) fn device_state_hold(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<DeviceHold>> {
        Ok(lock(&self.device_states, DeviceStateLocation::Read)?
            .machine
            .hold(instance_id))
    }

    /// `work` with the device-state shell of the bound handset `instance_alias` and its
    /// application id; `false` when the provider has no such handset. A provider that cannot
    /// reach the instance fails the first read `work` makes, `probe`: `device_state_unreadable`
    /// at `location`, the provider's text in the developer diagnostics.
    fn handset_state(
        &self,
        instance_alias: &str,
        location: DeviceStateLocation,
        probe: DeviceStateProbe,
        work: &mut dyn FnMut(&mut dyn DeviceStateShell, &str),
    ) -> RuntimeHostResult<bool> {
        self.execution()?
            .with_handset_state(instance_alias, work)
            .map_err(|error| {
                RuntimeHostError::request(
                    DeviceStateCode::DeviceStateUnreadable,
                    location,
                    RuntimeErrorCode::BackendOperationFailed,
                )
                .with_outcome_values(|outcome| outcome.device_state_probe(probe))
                .with_native_detail(error.to_string())
            })
    }

    /// A failure of a handset's step that leaves the Runtime running is recorded under the
    /// handset's links (`instance_id`); a fatal one is returned. A handset removed while its step ran
    /// left the machine before its registration went, so a step that fails for want of that
    /// registration (`for_want_of_instance`) finds it gone here: observed, and no failure, where it
    /// would otherwise stop the Runtime. Any other failure of such a step goes its usual way.
    fn contain_handset_failure(
        &self,
        instance_id: InstanceId,
        result: RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        match result {
            Ok(()) => Ok(()),
            Err(error)
                if super::device_membership::for_want_of_instance(&error)
                    && !self.device_state_watches(instance_id)? =>
            {
                self.record_device_state_observed(instance_id, error.outcome())
            }
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&error),
                self.device_state_links(instance_id)?,
                None,
            ),
        }
    }

    /// Workflow #437 AG-1: the other handsets of `instance_id`'s device the machine watches (id,
    /// alias), in id order; none for a handset alone on its device and for any other instance.
    fn device_state_others(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
        let members = self.device_members(instance_id);
        if members.len() < 2 {
            return Ok(Vec::new());
        }
        let now_ms = self.monotonic_ms()?;
        Ok(lock(&self.device_states, DeviceStateLocation::Read)?
            .machine
            .of_device(&members, now_ms)
            .into_iter()
            .filter(|(member, _, _)| *member != instance_id)
            .map(|(member, alias, _)| (member, alias))
            .collect())
    }

    /// Workflow #437 AG-1 (the coordinator's ruling 4): the applications the provider registered
    /// for the members `aliases`, which the foreground's "another application" does not count.
    fn member_applications<'a>(
        &self,
        aliases: impl IntoIterator<Item = &'a str>,
    ) -> RuntimeHostResult<Vec<String>> {
        let execution = self.execution()?;
        Ok(aliases
            .into_iter()
            .filter_map(|alias| execution.assigned_application_id(alias))
            .collect())
    }

    /// One sample of a device at `now_ms` (§7.2), `handsets` its members the machine watches in id
    /// order (one for a handset alone on its device): read once, through the first, only while its
    /// link is `device`; Workflow #437 AG-1: the sample then handed to every member, the machine
    /// taking it for all of them in one hold of its lock (fix round 1), then each member's facts,
    /// records and availability ([`Self::apply_sample`]), a member's failure recorded under its own
    /// links. The foreground is looked at when any member's look is due, every member's application
    /// its own.
    fn sample_device(
        &self,
        handsets: &[(InstanceId, String, bool)],
        now_ms: u64,
        config: &DeviceStateConfig,
    ) -> RuntimeHostResult<()> {
        let Some((reader, reader_alias, _)) = handsets.first() else {
            return Ok(());
        };
        if self.device_link_hold(*reader)?.is_some() {
            let mut states = lock(&self.device_states, DeviceStateLocation::Apply)?;
            for (member, _, _) in handsets {
                states.machine.skipped(*member, now_ms, config);
            }
            return Ok(());
        }
        // Hot slice 6: a handset bound anew while its device is read has another phone from then on.
        let joined = {
            let states = lock(&self.device_states, DeviceStateLocation::Apply)?;
            handsets
                .iter()
                .map(|(member, _, _)| states.machine.joined(*member))
                .collect::<Vec<_>>()
        };
        let look_at_foreground = handsets.iter().any(|(_, _, look)| *look);
        let members = if look_at_foreground {
            self.member_applications(handsets[1..].iter().map(|(_, alias, _)| alias.as_str()))?
        } else {
            Vec::new()
        };
        let read_timeout = reads_screen_timeout(config);
        // Workflow #515 ACIPB-WIRE: a handset whose touch is ACIPB has neither its power nor its
        // keyguard read.
        let by_convention = self.screen_by_convention(reader_alias)?;
        let mut read = None;
        let reached = self.handset_state(
            reader_alias,
            DeviceStateLocation::Sample,
            if by_convention {
                DeviceStateProbe::Battery
            } else {
                DeviceStateProbe::Power
            },
            &mut |shell: &mut dyn DeviceStateShell, application_id: &str| {
                let mut failure = None;
                let sample = Sample {
                    screen: if by_convention {
                        None
                    } else {
                        kept(read_screen(shell), &mut failure)
                    },
                    keyguard: if by_convention {
                        None
                    } else {
                        kept(read_keyguard(shell), &mut failure)
                    },
                    battery: kept(read_battery(shell), &mut failure),
                    thermal: kept(read_thermal(shell), &mut failure),
                    // Workflow #515 NO-WAKE: read only under `wake`.
                    screen_off_timeout_ms: if read_timeout {
                        kept(read_screen_timeout(shell), &mut failure)
                            .map(|settings| settings.screen_off_timeout_ms)
                    } else {
                        None
                    },
                    other_application: if look_at_foreground {
                        kept(
                            other_application(shell, application_id, &members, None),
                            &mut failure,
                        )
                    } else {
                        None
                    },
                };
                read = Some((sample, failure));
            },
        )?;
        let Some((sample, failure)) = read.filter(|_| reached) else {
            return Ok(());
        };
        // Workflow #515 ACIPB-WIRE: the holds see a handset taken as awake and unlocked by
        // convention as one read so, so that a `locked` or `asleep` it held before lifts.
        let held_by = if by_convention {
            Sample {
                screen: Some(ScreenState::Awake),
                keyguard: Some(KeyguardState::None),
                ..sample.clone()
            }
        } else {
            sample.clone()
        };
        // Fix round 1 (the coordinator's ruling 14): every member's changes in one hold of the
        // machine's lock, so a start gate's changes never fall between two members' and the
        // members' holds never part.
        let taken = {
            let mut states = lock(&self.device_states, DeviceStateLocation::Apply)?;
            handsets
                .iter()
                .zip(joined)
                .filter_map(|((member, alias, _), joined)| {
                    if states.machine.joined(*member) != joined {
                        return None;
                    }
                    let changes = states.machine.on_sample(
                        *member,
                        now_ms,
                        config,
                        &held_by,
                        failure.is_some(),
                    );
                    Some((*member, alias.as_str(), joined, changes))
                })
                .collect::<Vec<_>>()
        };
        #[cfg(test)]
        self.run_membership_hook_for_test(super::device_membership::MembershipPoint::SampleTaken)?;
        for (member, alias, joined, (changes, newly_unreadable)) in taken {
            // Removed since the sample was taken for it, or bound anew: nothing of it is written any
            // more.
            if lock(&self.device_states, DeviceStateLocation::Read)?
                .machine
                .joined(member)
                != joined
            {
                continue;
            }
            self.contain_handset_failure(
                member,
                self.apply_sample(
                    member,
                    alias,
                    config,
                    (&sample, by_convention),
                    failure.as_ref().filter(|_| newly_unreadable),
                    &changes,
                ),
            )?;
        }
        Ok(())
    }

    /// Workflow #515 ACIPB-WIRE (the owner's ruling: a phone that runs ACIPB is unlocked and on its
    /// home screen at all times): whether the handset `instance_alias` is taken as awake and
    /// unlocked by convention: its touch backend in effect is `acipb`. Nothing reaches the
    /// handset.
    fn screen_by_convention(&self, instance_alias: &str) -> RuntimeHostResult<bool> {
        let resolved = self
            .execution()?
            .resolve(instance_alias)
            .map_err(|error| RuntimeHostError::execution(DeviceStateLocation::Read, &error))?;
        Ok(acipb_by_convention(&resolved))
    }

    /// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): whether the screen
    /// of the bound handset `instance_id` (`instance_alias`) is known awake now, for the idle
    /// check's rest: taken as awake by convention (Workflow #515 ACIPB-WIRE), or its latest reading
    /// found it awake and is at most `device_state.fact_ttl_ms` old by the sampler's own clock
    /// ([`HoldMachine::read_awake`]). An alias the execution resolves no more (its instance removed
    /// meanwhile) is not known awake, and no error: the idle check asks every second. Nothing
    /// reaches the handset.
    pub(super) fn screen_known_awake(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let Ok(resolved) = self.execution()?.resolve(instance_alias) else {
            return Ok(false);
        };
        if acipb_by_convention(&resolved) {
            return Ok(true);
        }
        let fresh_ms = self.device_state_config()?.fact_ttl_ms;
        let now_ms = self.monotonic_ms()?;
        Ok(lock(&self.device_states, DeviceStateLocation::Read)?
            .machine
            .read_awake(instance_id, now_ms, fresh_ms))
    }

    /// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"):
    /// whether the screen of the bound handset `instance_alias` reads awake with no keyguard shown
    /// now, asked before the idle check stops an application to move the device: two reads, nothing
    /// sent. True for a handset taken as awake and unlocked by convention (Workflow #515 ACIPB-WIRE)
    /// and for one whose screen is not read (an iOS handset). A failed read is
    /// `device_state_unreadable`.
    pub(super) fn screen_awake_now(&self, instance_alias: &str) -> RuntimeHostResult<bool> {
        if self.screen_by_convention(instance_alias)? {
            return Ok(true);
        }
        let location = DeviceStateLocation::Read;
        let mut awake = None;
        self.handset_state(
            instance_alias,
            location,
            DeviceStateProbe::Power,
            &mut |shell: &mut dyn DeviceStateShell, _: &str| {
                awake =
                    Some(read_screen(shell).and_then(|screen| {
                        Ok(screen == ScreenState::Awake
                            && read_keyguard(shell)? == KeyguardState::None)
                    }));
            },
        )?;
        awake
            .unwrap_or(Ok(true))
            .map_err(|outcome| *device_state_failure(outcome, location).error)
    }

    /// Workflow #526 rest here: whether `foreground`, the package a read found in front of the device
    /// of the bound Android handset `instance_alias`, is its home screen's; one read, nothing sent. A
    /// failed read is `device_state_unreadable`.
    pub(super) fn home_screen_in_front(
        &self,
        instance_alias: &str,
        foreground: &str,
    ) -> RuntimeHostResult<bool> {
        let location = DeviceStateLocation::Read;
        let mut home = None;
        self.handset_state(
            instance_alias,
            location,
            DeviceStateProbe::Home,
            &mut |shell: &mut dyn DeviceStateShell, _: &str| {
                home = Some(read_home(shell));
            },
        )?;
        match home {
            Some(Ok(home)) => Ok(home == foreground),
            Some(Err(outcome)) => Err(*device_state_failure(outcome, location).error),
            None => Ok(false),
        }
    }

    /// One handset's part of a sample whose changes of its holds the machine made (`changes`): its
    /// facts, then the record of a read that failed for the first time since one passed
    /// (`failure`), then its holds' records and its availability. Workflow #515 ACIPB-WIRE: the
    /// sample beside whether its handset is taken as awake and unlocked by convention.
    fn apply_sample(
        &self,
        instance_id: InstanceId,
        alias: &str,
        config: &DeviceStateConfig,
        (sample, by_convention): (&Sample, bool),
        failure: Option<&Outcome>,
        changes: &[HoldChange],
    ) -> RuntimeHostResult<()> {
        self.record_device_state_facts(instance_id, sample, by_convention, config)?;
        if let Some(failure) = failure {
            self.record_device_state_observed(
                instance_id,
                failure.clone().operation(DeviceStateLocation::Sample),
            )?;
        }
        self.apply_hold_changes(instance_id, alias, changes, true)
    }

    /// Writes the facts of a sample, each with the TTL `device_state.fact_ttl_ms`: a changed
    /// value at once, an unchanged one when its record would expire before the next sample.
    fn record_device_state_facts(
        &self,
        instance_id: InstanceId,
        sample: &Sample,
        by_convention: bool,
        config: &DeviceStateConfig,
    ) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        for (key, value) in sample_facts(sample, by_convention) {
            let now = self.clock.sample()?.unix_ms;
            let stored_at = {
                let store = lock(&self.runtime_facts, DeviceStateLocation::Apply)?;
                match store.get(&scope, key) {
                    Some(record)
                        if record.value == value
                            && record.ttl_ms == Some(config.fact_ttl_ms)
                            && record.expires_at_unix_ms().is_some_and(|expires| {
                                expires > now.saturating_add(config.sample_interval_ms)
                            }) =>
                    {
                        continue;
                    }
                    Some(record) => Some(record.observed_at_unix_ms),
                    None => None,
                }
            };
            let observed_at_unix_ms = match stored_at {
                Some(stored) => now.max(stored.saturating_add(1)),
                None => now,
            };
            self.record_runtime_fact(RuntimeFactRecord {
                scope: scope.clone(),
                key: key.to_owned(),
                value,
                observed_at_unix_ms,
                source: OriginModule::Runtime,
                ttl_ms: Some(config.fact_ttl_ms),
            })?;
        }
        Ok(())
    }

    /// Carries out the changes of the handset's holds: `device_hold_lifted` for each lifted
    /// hold, the hold's own record for each entered one when `record_entries` (a sample's; a
    /// start gate's refusal is the run's own record), then the availability decided again.
    fn apply_hold_changes(
        &self,
        instance_id: InstanceId,
        alias: &str,
        changes: &[HoldChange],
        record_entries: bool,
    ) -> RuntimeHostResult<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let label = handset_label(alias);
        for change in changes {
            let outcome = match *change {
                HoldChange::Lifted(hold) => Some(
                    Outcome::new(DeviceStateHostCode::HoldLifted)
                        .device_hold(hold)
                        .device_label(&label),
                ),
                HoldChange::Entered(_) if !record_entries => None,
                HoldChange::Entered(HoldEntry::Thermal(level)) => Some(
                    Outcome::new(DeviceStateHostCode::ThermalHold)
                        .thermal_status(level)
                        .device_label(&label),
                ),
                HoldChange::Entered(HoldEntry::BatteryLow(percent)) => Some(
                    Outcome::new(DeviceStateHostCode::BatteryLow)
                        .battery_percent(percent)
                        .device_label(&label),
                ),
                HoldChange::Entered(HoldEntry::InUse) => {
                    Some(Outcome::new(DeviceStateHostCode::InUse).device_label(&label))
                }
                HoldChange::Entered(HoldEntry::Locked) => {
                    Some(Outcome::new(DeviceStateCode::DeviceLocked).device_label(&label))
                }
                HoldChange::Entered(HoldEntry::Asleep) => {
                    Some(Outcome::new(DeviceStateCode::DeviceAsleep).device_label(&label))
                }
            };
            if let Some(outcome) = outcome {
                self.record_device_state_observed(instance_id, outcome)?;
            }
        }
        self.regate_policy_instance_availability(instance_id)
    }

    /// Workflow #437 AG-1 (the coordinator's rulings 2 and 3): the changes a run's own member found
    /// of its device for the device's other members (`changes`, by member), each carried out as a
    /// sample's: its entries recorded, its availability decided again; a member's failure that
    /// leaves the Runtime running recorded under its own links.
    fn apply_member_changes(
        &self,
        changes: &[(InstanceId, String, Vec<HoldChange>)],
    ) -> RuntimeHostResult<()> {
        for (member, alias, member_changes) in changes {
            self.contain_handset_failure(
                *member,
                self.apply_hold_changes(*member, alias, member_changes, true),
            )?;
        }
        Ok(())
    }

    /// A `runtime.lifecycle_observed` `device_state_observed` record carrying `outcome`, linked
    /// to the handset's instance.
    fn record_device_state_observed(
        &self,
        instance_id: InstanceId,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.device_state_links(instance_id)?,
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::DeviceStateObserved { outcome },
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }

    /// The links of a handset's records: the instance under fresh system links.
    fn device_state_links(&self, instance_id: InstanceId) -> RuntimeHostResult<EventLinksDraft> {
        Ok(self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id)))
    }

    /// A step of the run's lease for the screen check's two device-effect commands (the wake
    /// key, the keyguard dismissal): the Business witness `begin_destructive_step` issues, as
    /// for an input. A refusal of the lease ends the run.
    fn begin_device_state_step(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<FencedWrite, RequestFailure> {
        lock(&self.scheduler, DeviceStateLocation::Step)
            .and_then(|mut scheduler| {
                scheduler
                    .begin_destructive_step(token, connection_id, self.monotonic_ms()?)
                    .map_err(|error| {
                        RuntimeHostError::scheduler(DeviceStateLocation::Step, &error)
                            .naming_lease(token.lease_id())
                    })
            })
            .map_err(run_failure)
    }

    /// Ends the screen check's step. ISO-5a (#419, ISO-M row E32): a step the scheduler does not
    /// take back because the run's lease ended or is no longer the run's (a scheduler refusal,
    /// not fatal) ends only the run (fail-op), as a refusal at the step's start does; a fatal
    /// failure (the scheduler's lock) poisons as before.
    fn finish_device_state_step(
        &self,
        witness: FencedWrite,
        connection_id: ConnectionId,
    ) -> Result<(), RequestFailure> {
        let lease_id = witness.token().lease_id();
        lock(&self.scheduler, DeviceStateLocation::Step)
            .and_then(|mut scheduler| {
                scheduler
                    .finish_destructive_step(witness, connection_id)
                    .map_err(|error| {
                        RuntimeHostError::scheduler(DeviceStateLocation::Step, &error)
                            .naming_lease(lease_id)
                    })
            })
            .map_err(run_failure)
    }

    /// The screen check (§7.3) under a step of the run's lease, at `location`: `device_screen_woken`
    /// when it lit the screen, `locked` (and since Workflow #515 NO-WAKE `asleep`) entered or
    /// lifted, and a check that did not end ready as the run's failure with its own code. Workflow
    /// #437 AG-1 (the coordinator's ruling 2): `locked` and `asleep` entered or lifted for the
    /// device's other members too, each recording its own. Workflow #526 A2: the idle check's rest
    /// (`check`) sends nothing, and a check of it that does not end ready enters and lifts no hold.
    fn checked_screen(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        token: &LeaseToken,
        connection_id: ConnectionId,
        check: ScreenCheck,
        location: DeviceStateLocation,
    ) -> Result<(), RequestFailure> {
        let others = self.device_state_others(instance_id).map_err(run_failure)?;
        let witness = self.begin_device_state_step(token, connection_id)?;
        let policy = check.policy;
        let mut checked = None;
        let reached = self.handset_state(
            instance_alias,
            location,
            DeviceStateProbe::Power,
            &mut |shell: &mut dyn DeviceStateShell, _: &str| {
                checked = Some(check_screen(shell, &witness, policy));
            },
        );
        let finished = self.finish_device_state_step(witness, connection_id);
        let reached = reached.map_err(run_failure)?;
        finished?;
        let Some(checked) = checked.filter(|_| reached) else {
            return Ok(());
        };
        let locked = matches!(&checked, Err(outcome) if outcome.is(DeviceStateCode::DeviceLocked));
        let asleep = matches!(&checked, Err(outcome) if outcome.is(DeviceStateCode::DeviceAsleep));
        // Workflow #526 A2: the idle check's rest holds nothing; only a ready screen changes a hold.
        let (changes, member_changes) = if check.idle_rest && checked.is_err() {
            (Vec::new(), Vec::new())
        } else {
            let mut states =
                lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
            let changes = states.machine.on_screen_check(instance_id, locked, asleep);
            let member_changes = others
                .iter()
                .map(|(member, alias)| {
                    (
                        *member,
                        alias.clone(),
                        states.machine.on_screen_check(*member, locked, asleep),
                    )
                })
                .collect::<Vec<_>>();
            (changes, member_changes)
        };
        if let Ok(ready) = &checked
            && ready.woken
        {
            self.record_device_state_observed(
                instance_id,
                Outcome::new(DeviceStateHostCode::ScreenWoken)
                    .device_label(handset_label(instance_alias)),
            )
            .map_err(run_failure)?;
        }
        self.apply_hold_changes(instance_id, instance_alias, &changes, false)
            .map_err(run_failure)?;
        self.apply_member_changes(&member_changes)
            .map_err(run_failure)?;
        checked
            .map(|_ready| ())
            .map_err(|outcome| device_state_failure(outcome, location))
    }

    /// Workflow #398 RD-5b (model-398 v1.1 §7.2-§7.5): the start gate of a package run on a
    /// bound handset, before its first step; any other instance passes untouched.
    ///
    /// 1. Thermal and battery: a handset held for either (with the thermal hysteresis) does not
    ///    start the run (`device_thermal_hold`, `device_battery_low`), and is not woken.
    /// 2. The screen check under a step of the run's lease: `device_wake_failed`,
    ///    `device_keyguard_dismiss_failed`, `device_locked` (which holds the handset) and, under
    ///    `device_state.screen_asleep` `wait` (Workflow #515 NO-WAKE), `device_asleep` (which
    ///    holds it too, nothing sent) keep the run from starting.
    /// 3. Under `device_state.in_use_gate`, another application than the instance's and the home
    ///    screen's in the foreground holds the handset and keeps the run from starting
    ///    (`device_in_use`). STORE-FG-2 (design §2.6): for a store update package's own run,
    ///    `store_application_id`, its declared store, is not another application.
    /// 4. Under `device_state.screen_asleep` `wake`, the screen-off timeout, for the keepalive; a
    ///    failed read is recorded (`device_state_unreadable`) and the run starts without the
    ///    keepalive. Under `wait` it is not read (Workflow #515 NO-WAKE).
    ///
    /// A read that fails or answers an unknown shape is `device_state_unreadable`. Every
    /// refusal is the run's failure with its own code, before any input.
    ///
    /// Workflow #437 AG-1 (the coordinator's rulings 2 to 4): a member of a device group of several
    /// hands what each step found of the device (thermal and battery, `locked`, `in_use`, the gate
    /// passed) to the device's other members, each recording its own changes as a sample does; in
    /// 3, another member's application is not another application.
    ///
    /// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): for the idle check's
    /// rest (`idle_rest`), 2 sends nothing under either `device_state.screen_asleep` and either
    /// `device_state.keyguard_insecure`: a dark screen ends the run `device_asleep`, a keyguard
    /// `device_locked`, and neither holds the handset.
    pub(super) fn device_state_gate(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        token: &LeaseToken,
        connection_id: ConnectionId,
        store_application_id: Option<&str>,
        idle_rest: bool,
    ) -> Result<(), RequestFailure> {
        if !self
            .device_state_watches(instance_id)
            .map_err(run_failure)?
        {
            return Ok(());
        }
        let location = DeviceStateLocation::Gate;
        let config = self.device_state_config().map_err(run_failure)?;
        let label = handset_label(instance_alias);
        let others = self.device_state_others(instance_id).map_err(run_failure)?;
        let mut power = None;
        let reached = self
            .handset_state(
                instance_alias,
                location,
                DeviceStateProbe::Thermal,
                &mut |shell: &mut dyn DeviceStateShell, _: &str| {
                    power =
                        Some(read_thermal(shell).and_then(|thermal| {
                            read_battery(shell).map(|battery| (thermal, battery))
                        }));
                },
            )
            .map_err(run_failure)?;
        let Some(power) = power.filter(|_| reached) else {
            return Ok(());
        };
        let (thermal, battery) =
            power.map_err(|outcome| device_state_failure(outcome, location))?;
        let level = thermal_level(thermal);
        let (changes, blocking, member_changes) = {
            let mut states =
                lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
            let (changes, blocking) =
                states
                    .machine
                    .on_gate_power(instance_id, &config, level, &battery);
            let member_changes = others
                .iter()
                .map(|(member, alias)| {
                    let (changes, _) = states
                        .machine
                        .on_gate_power(*member, &config, level, &battery);
                    (*member, alias.clone(), changes)
                })
                .collect::<Vec<_>>();
            (changes, blocking, member_changes)
        };
        self.apply_hold_changes(instance_id, instance_alias, &changes, false)
            .map_err(run_failure)?;
        self.apply_member_changes(&member_changes)
            .map_err(run_failure)?;
        if let Some(entry) = blocking {
            return Err(hold_failure(entry, &label));
        }
        // Workflow #515 ACIPB-WIRE: a handset whose touch is ACIPB is awake and unlocked by
        // convention: no screen check reads, wakes or dismisses anything on it.
        if !self
            .screen_by_convention(instance_alias)
            .map_err(run_failure)?
        {
            self.checked_screen(
                instance_id,
                instance_alias,
                token,
                connection_id,
                screen_check(&config, idle_rest),
                location,
            )?;
        }
        let members = if config.in_use_gate {
            self.member_applications(others.iter().map(|(_, alias)| alias.as_str()))
                .map_err(run_failure)?
        } else {
            Vec::new()
        };
        // Workflow #515 NO-WAKE: the screen-off timeout only under `wake`; with neither it nor
        // the foreground to read, nothing more reaches the handset.
        let read_timeout = reads_screen_timeout(&config);
        let rest = if config.in_use_gate || read_timeout {
            let mut rest = None;
            let first_read = if config.in_use_gate {
                DeviceStateProbe::Foreground
            } else {
                DeviceStateProbe::Settings
            };
            self.handset_state(
                instance_alias,
                location,
                first_read,
                &mut |shell: &mut dyn DeviceStateShell, application_id: &str| {
                    let foreground = config.in_use_gate.then(|| {
                        other_application(shell, application_id, &members, store_application_id)
                    });
                    rest = Some((foreground, read_timeout.then(|| read_screen_timeout(shell))));
                },
            )
            .map_err(run_failure)?;
            rest
        } else {
            Some((None, None))
        };
        let Some((foreground, timeout)) = rest else {
            return Ok(());
        };
        let other = foreground
            .transpose()
            .map_err(|outcome| device_state_failure(outcome, location))?;
        let now_ms = self.monotonic_ms().map_err(run_failure)?;
        let (changes, member_changes) = {
            let mut states =
                lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
            let changes = states
                .machine
                .on_gate_foreground(instance_id, now_ms, &config, other);
            let member_changes = others
                .iter()
                .map(|(member, alias)| {
                    (
                        *member,
                        alias.clone(),
                        states
                            .machine
                            .on_gate_foreground(*member, now_ms, &config, other),
                    )
                })
                .collect::<Vec<_>>();
            (changes, member_changes)
        };
        self.apply_hold_changes(instance_id, instance_alias, &changes, false)
            .map_err(run_failure)?;
        self.apply_member_changes(&member_changes)
            .map_err(run_failure)?;
        if other == Some(true) {
            return Err(hold_failure(HoldEntry::InUse, &label));
        }
        let timeout = match timeout {
            Some(Ok(settings)) => Some(settings.screen_off_timeout_ms),
            Some(Err(outcome)) => {
                self.record_device_state_observed(instance_id, outcome.operation(location))
                    .map_err(run_failure)?;
                None
            }
            None => None,
        };
        let mut states =
            lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
        states.machine.gate_passed(instance_id, now_ms, timeout);
        for (member, _) in &others {
            states.machine.gate_passed(*member, now_ms, timeout);
        }
        Ok(())
    }

    /// Workflow #398 RD-5b (model-398 v1.1 §7.2): the keepalive before an input of a run on a
    /// bound handset. When the time since the last interaction reached the screen-off timeout
    /// less `device_state.keepalive_margin_ms`, the screen is checked first under a step of the
    /// run's lease (a dark screen gets the wake key); a check that does not end ready ends the
    /// run with its code, before the input. Any other instance, and an input within the time,
    /// pass untouched. Workflow #437 AG-1 (the coordinator's ruling 2): the input is the last
    /// interaction of the device's other members too, and the check's `locked` theirs as well.
    /// Workflow #515 NO-WAKE: all of this under `device_state.screen_asleep` `wake`. Under `wait`
    /// nothing reaches the handset here: the check reads only the latest reading the machine keeps
    /// of the screen (the start gate's, or a later sample's power read, at most
    /// `device_state.fact_ttl_ms` old), and one that found it not awake ends the run
    /// `device_asleep` before the input, the handset (and the device's other members) holding
    /// `asleep`. Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): for the
    /// idle check's rest (`idle_rest`), under either `device_state.screen_asleep`, the check reads
    /// only that latest reading, as under `wait`, and one not awake ends the run `device_asleep`
    /// before the input with no hold.
    pub(super) fn device_state_keepalive(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        token: &LeaseToken,
        connection_id: ConnectionId,
        idle_rest: bool,
    ) -> Result<(), RequestFailure> {
        if !self
            .device_state_watches(instance_id)
            .map_err(run_failure)?
        {
            return Ok(());
        }
        let config = self.device_state_config().map_err(run_failure)?;
        let others = self.device_state_others(instance_id).map_err(run_failure)?;
        // Workflow #515 ACIPB-WIRE: a handset whose touch is ACIPB is awake and unlocked by
        // convention: no screen check before its inputs, and no reading of its screen read either.
        let by_convention = self
            .screen_by_convention(instance_alias)
            .map_err(run_failure)?;
        let now_ms = self.monotonic_ms().map_err(run_failure)?;
        let (due, asleep) = {
            let mut states =
                lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
            let due = states
                .machine
                .keepalive_due(instance_id, now_ms, config.keepalive_margin_ms);
            for (member, _) in &others {
                states.machine.interacted(*member, now_ms);
            }
            let asleep = (idle_rest || config.screen_asleep == AsleepScreenAction::Wait)
                && states
                    .machine
                    .read_asleep(instance_id, now_ms, config.fact_ttl_ms);
            (due, asleep)
        };
        match config.screen_asleep {
            _ if by_convention => Ok(()),
            // Workflow #526 A2: the idle check's rest wakes nothing and holds nothing.
            _ if idle_rest && asleep => Err(asleep_before_input_failure(instance_alias)),
            _ if idle_rest => Ok(()),
            AsleepScreenAction::Wake if due => self.checked_screen(
                instance_id,
                instance_alias,
                token,
                connection_id,
                screen_check(&config, false),
                DeviceStateLocation::Keepalive,
            ),
            AsleepScreenAction::Wait if asleep => {
                self.asleep_before_input(instance_id, instance_alias, &others)
            }
            AsleepScreenAction::Wake | AsleepScreenAction::Wait => Ok(()),
        }
    }

    /// Workflow #515 NO-WAKE: the check before an input under `wait` found the latest reading of
    /// the screen not awake: `asleep` holds the handset and the device's other members (each of
    /// them recording its own `device_asleep`), and the run ends `device_asleep` before the input.
    fn asleep_before_input(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        others: &[(InstanceId, String)],
    ) -> Result<(), RequestFailure> {
        let (changes, member_changes) = {
            let mut states =
                lock(&self.device_states, DeviceStateLocation::Apply).map_err(run_failure)?;
            let changes = states.machine.hold_asleep(instance_id);
            let member_changes = others
                .iter()
                .map(|(member, alias)| {
                    (*member, alias.clone(), states.machine.hold_asleep(*member))
                })
                .collect::<Vec<_>>();
            (changes, member_changes)
        };
        self.apply_hold_changes(instance_id, instance_alias, &changes, false)
            .map_err(run_failure)?;
        self.apply_member_changes(&member_changes)
            .map_err(run_failure)?;
        Err(asleep_before_input_failure(instance_alias))
    }
}

#[cfg(test)]
mod tests;
