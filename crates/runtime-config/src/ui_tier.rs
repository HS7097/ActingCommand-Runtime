// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #429 R-4 (A.6 rule 8; register §1.239; since 0.12.36): the console's tiers of the
//! configuration keys, kept in the Runtime's key table so that the console hard-codes none of
//! them; the console reads them through the pinned crate, and no wire shape changes.
//!
//! - `daily`: the second tier's raw keys. The console shows the first four through its
//!   performance preset (`performance.presets`), not one by one.
//! - `advanced`: the third tier, at most [`MAX_ADVANCED_KEYS`] keys. A key that is not settable
//!   is shown read-only there; the configuration file changes it (the two Lab options through
//!   `actingctl install`).
//! - `developer` (since 0.12.197; `contracts/runtime-config.md`, "Console tiers"): shown only to a
//!   person who declared to the console that they are a developer. That declaration is the console's
//!   own, in its own configuration: the Runtime neither stores nor asks for it. It bounds nothing but
//!   what the console shows; the Lab reads and sets these keys as any other.
//! - `hidden`: every other key, a key the key table does not have included.
//!
//! The table names keys only. A command is never a key: the diagnostics export is a command and is
//! not in it. Neither are configuration-file members the key table does not have (the `vision`
//! section, an instance's `adb_path`): actingd reads them at assembly and reports no
//! `config.parameters` row of them.

use crate::table::{KeyName, find_row};
use crate::{
    adb_gate, emulator_host, frame_retention, host, idle, instance, lab_module, performance,
    scheduling,
};

/// The tier of one configuration key in the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UiTier {
    /// Not shown.
    Hidden,
    /// The second tier (daily control).
    Daily,
    /// The third tier (advanced settings).
    Advanced,
    /// Shown to a declared developer alone.
    Developer,
}

impl UiTier {
    /// The tier's spelling in the contract table.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Daily => "daily",
            Self::Advanced => "advanced",
            Self::Developer => "developer",
        }
    }
}

/// At most this many keys are `advanced` (A.6 rule 8).
pub const MAX_ADVANCED_KEYS: usize = 8;

/// The MuMu root actingd discovers the emulator from (an assembly key, `existing.rs`).
const MUMU_ROOT: &str = "mumu_root";

/// Every key of a tier other than `hidden`, by its key-table name: a per-instance name stands for
/// that member of every instance. The order is the contract table's.
pub static UI_TIERS: &[(KeyName, UiTier)] = &[
    // The four keys of the performance preset.
    (KeyName::Exact(performance::pacing::MODE), UiTier::Daily),
    (
        KeyName::Exact(performance::pacing::MAX_CONCURRENT_RUNS),
        UiTier::Daily,
    ),
    (
        KeyName::Exact(performance::pacing::HEAVY_DISPATCH_LIMIT_NORMAL),
        UiTier::Daily,
    ),
    (KeyName::Exact(scheduling::PARALLEL_ENABLED), UiTier::Daily),
    // The quiet times, the host's and each instance's own.
    (KeyName::Exact(scheduling::BLACKOUT_HOST), UiTier::Daily),
    (
        KeyName::PerInstance(scheduling::INSTANCE_BLACKOUT),
        UiTier::Daily,
    ),
    // Each instance's emulator: started by the daemon (settable since Workflow #429 R-3, register
    // §1.272; `advanced` holds its eight), and what an idle instance does.
    (
        KeyName::PerInstance(instance::START_EMULATOR),
        UiTier::Daily,
    ),
    (KeyName::PerInstance(idle::ACTION), UiTier::Daily),
    // Workflow #526 A1: how long an instance has no task before it rests at home (`auto`'s rest,
    // `return_home`'s only step), each instance's own.
    (
        KeyName::PerInstance(idle::RETURN_HOME_MIN_GAP_MS),
        UiTier::Daily,
    ),
    // Workflow #526 standby: the package an idle instance rests by, each instance's own.
    (KeyName::PerInstance(idle::STANDBY_PACKAGE), UiTier::Daily),
    // Workflow #526 rest here: the member a device of several rests on, each instance's own.
    (KeyName::PerInstance(idle::REST_DEVICE_HERE), UiTier::Daily),
    // FGBG-1: the desktop the emulator host program's next start belongs on, which the console
    // shows beside the status's `emulator_host`.
    (KeyName::Exact(emulator_host::NEXT_START), UiTier::Daily),
    // The third tier.
    (KeyName::Exact(MUMU_ROOT), UiTier::Advanced),
    (
        KeyName::Exact(frame_retention::EVIDENCE_MAX_AGE_DAYS),
        UiTier::Advanced,
    ),
    (
        KeyName::Exact(host::PROCESS_MEMORY_PRIORITY),
        UiTier::Advanced,
    ),
    (KeyName::Exact(host::PROCESS_IO_PRIORITY), UiTier::Advanced),
    (KeyName::Exact(lab_module::AUTHORING), UiTier::Advanced),
    (KeyName::Exact(lab_module::DEBUGGING), UiTier::Advanced),
    // #402 HS-1 (HS-M §2.1, §6; coordinator's answer to Q4): each instance's two backends, which
    // fill the eight; settable since HS-2 (register §1.270), which switches the device's backends.
    (
        KeyName::PerInstance(instance::TOUCH_BACKEND),
        UiTier::Advanced,
    ),
    (
        KeyName::PerInstance(instance::CAPTURE_BACKEND),
        UiTier::Advanced,
    ),
    // Since 0.12.197: the adb server's port, which only the configuration file changes, and what the
    // adb gate judges by.
    (KeyName::Exact(adb_gate::SERVER_PORT), UiTier::Developer),
    (KeyName::Exact(adb_gate::MODE), UiTier::Developer),
    (KeyName::Exact(adb_gate::ALLOW), UiTier::Developer),
    (
        KeyName::Exact(adb_gate::CHECK_DEVICE_REGISTRATION),
        UiTier::Developer,
    ),
];

/// The console tier of `key`, as `config.parameters` names it (a per-instance key
/// `instance.<instance id>.<member>`): its key-table row's entry in [`UI_TIERS`], otherwise
/// `hidden`, and `hidden` for a key the key table does not have.
pub fn ui_tier(key: &str) -> UiTier {
    let Some((row, _)) = find_row(key) else {
        return UiTier::Hidden;
    };
    UI_TIERS
        .iter()
        .find(|(name, _)| *name == row.name)
        .map_or(UiTier::Hidden, |(_, tier)| *tier)
}
