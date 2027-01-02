// SPDX-License-Identifier: AGPL-3.0-only

//! The key table (Workflow #387 model v1.2 §5.5): one row per configuration key, with where it
//! lives in the configuration file, its type and range, where its default comes from, whether an
//! instruction may change it while the Runtime runs, which slice reads it and since when. D1b
//! fixes the format; each section adds its rows in its own file (§5.1).

use crate::{
    action_gap, adb_gate, agent_wake, device_link, device_state, display_safe_area,
    emulator_control, emulator_host, execution, existing, external_runners, frame_retention, host,
    host_claims, idle, install, instance, lab_module, ledger_observer, live_view, performance,
    recovery_ladder, scheduling, standard_packs, startup_discovery, store_foreground, touch,
    watchdog,
};

/// The type of a key's value (§5.5 `type`). A decimal, a list and an object are reported in
/// `config.parameters` as canonical JSON text, since a fact scalar has no such type (§5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Boolean,
    Integer,
    DurationMs,
    String,
    Decimal,
    List,
    Object,
}

/// The values a key allows (§5.5 `range`): schema, not a threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRange {
    /// Any value of the key's type.
    Any,
    /// An integer or millisecond value within `min..=max`.
    Integer { min: i64, max: i64 },
    /// One of these words.
    Tokens(&'static [&'static str]),
}

/// Where a key's value comes from when the configuration file does not name it (§5.5
/// `default`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultSource {
    /// The defaults file `actingd.defaults.json` holds it.
    File,
    /// None: the key is required, or a key the file does not name is not in effect.
    None,
    /// The effective value of the section-level key named here.
    Section(&'static str),
    /// A value still defined in code: a key that existed before the defaults file and whose
    /// default no slice has moved yet (§1.3).
    Code,
}

/// Why an instruction may not change a key while the Runtime runs (§5.5 `why_not`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSettable {
    /// The value is used before the ledger opens, where no instruction value is known yet.
    BeforeLedgerOpen,
    /// The start-up assembly reads the value once.
    ReadAtAssembly,
    /// The configuration file has no member for the key; the value is a code constant.
    NoFileMember,
    /// The value is derived from the configuration, not set by it.
    Derived,
}

/// Whether an instruction may change a key while the Runtime runs (§5.5 `settable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settable {
    Yes,
    No(NotSettable),
}

impl Settable {
    pub const fn is_settable(self) -> bool {
        matches!(self, Self::Yes)
    }
}

/// Where a key lives in the configuration file (§5.5 `file_path`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePath {
    /// At the key itself, its dots naming nested members.
    Key,
    /// At another dotted path: an older key whose manifest name differs from its file member.
    At(&'static str),
    /// In the `instances[]` entry whose `instance_id` is the key's instance, under the key's
    /// member name.
    InstanceMember,
    /// In the `instances[]` entry whose `instance_id` is the key's instance, at this dotted path:
    /// a per-instance key whose manifest name differs from its member (Workflow #398 RD-1b).
    InstanceMemberAt(&'static str),
    /// Nowhere: the file has no member for the key.
    Absent,
}

/// A key's name (§5.5 `key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyName {
    /// One key.
    Exact(&'static str),
    /// One key per configured instance, `instance.<instance id>.<member>`.
    PerInstance(&'static str),
}

/// One row of the key table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRow {
    pub name: KeyName,
    pub file_path: FilePath,
    pub value_type: ValueType,
    pub range: KeyRange,
    pub default: DefaultSource,
    pub settable: Settable,
    /// The slice whose code reads the key.
    pub reader: &'static str,
    /// The Runtime release from which the key has this row.
    pub since: &'static str,
}

/// The first segment of every per-instance key: the section of the per-instance rows (the contract
/// crate's one spelling of it, whose `config_parameter_fact_section` gives each instance's rows a
/// fact of their own, Workflow #515 INSTANCE-FACTS).
pub const INSTANCE_SECTION: &str = actingcommand_contract::CONFIG_INSTANCE_SECTION;

/// The per-instance key of `member` for the instance whose registry id is `instance_id`.
pub fn instance_key(instance_id: &str, member: &str) -> String {
    format!("{INSTANCE_SECTION}.{instance_id}.{member}")
}

impl KeyRow {
    /// Whether `key` is this row's key: `Some(None)` for an exact key, `Some(Some(id))` for a
    /// per-instance key with the instance id it names, `None` otherwise.
    pub fn matches<'k>(&self, key: &'k str) -> Option<Option<&'k str>> {
        match self.name {
            KeyName::Exact(name) => (name == key).then_some(None),
            KeyName::PerInstance(member) => {
                let rest = key.strip_prefix(INSTANCE_SECTION)?.strip_prefix('.')?;
                let (instance, tail) = rest.split_once('.')?;
                (!instance.is_empty() && tail == member).then_some(Some(instance))
            }
        }
    }

    /// This row's key, for `instance` when the row is per instance; `None` when the two do not
    /// fit (an exact row with an instance, a per-instance row without one).
    pub fn key_for(&self, instance: Option<&str>) -> Option<String> {
        match (self.name, instance) {
            (KeyName::Exact(name), None) => Some(name.to_owned()),
            (KeyName::PerInstance(member), Some(instance)) => Some(instance_key(instance, member)),
            _ => None,
        }
    }
}

/// The rows of the keys the start-up assembly of actingd parses and reports itself, unchanged
/// since before D1b (§1.3): the configuration manifest carries their values.
pub fn assembly_rows() -> &'static [KeyRow] {
    existing::ROWS
}

/// The rows of the sections this crate resolves and renders (§5.1), one file each: their file
/// layer, defaults file and section defaults. The section-level keys come before the
/// per-instance section whose defaults they are. A new section is one more line; nothing counts
/// the sections by hand (Workflow #420 S6).
fn mechanism_sections() -> Vec<&'static [KeyRow]> {
    // Workflow #429 R-2: `presets` after `calibration`, the last of the section.
    let [monitor, responsiveness, pacing, calibration, presets] = performance::sections();
    vec![
        recovery_ladder::ROWS,
        host_claims::ROWS,
        standard_packs::ROWS,
        monitor,
        responsiveness,
        pacing,
        calibration,
        presets,
        scheduling::ROWS,
        ledger_observer::ROWS,
        lab_module::ROWS,
        device_link::ROWS,
        device_state::ROWS,
        startup_discovery::ROWS,
        touch::ROWS,
        emulator_control::ROWS,
        // Workflow #511 HOSTDESK-2: where the emulator host program belongs.
        emulator_host::ROWS,
        watchdog::ROWS,
        execution::ROWS,
        action_gap::ROWS,
        idle::ROWS,
        display_safe_area::ROWS,
        frame_retention::ROWS,
        crate::artifact_store::ROWS,
        // #285 S12: how often the Runtime reads how much it stores, and its two warning lines; since
        // 0.12.206 what its ledger holds go by.
        crate::storage::ROWS,
        install::ROWS,
        host::ROWS,
        // Since 0.12.195: the adb server the Runtime and its programs use.
        adb_gate::ROWS,
        store_foreground::ROWS,
        // The console's live view, S2: the bounds of the live views.
        live_view::ROWS,
        // Workflow #432 AGT-1a: every default is none, so a file that does not name the section
        // renders no row of it.
        agent_wake::ROWS,
        // Workflow #501 S2: no default either; a file that does not name the key renders no row.
        external_runners::ROWS,
        instance::ROWS,
        action_gap::INSTANCE_ROWS,
    ]
}

/// The rows whose values this crate resolves and renders, in manifest order (§5.1): the
/// `recovery_ladder`, `host_claims` and `standard_packs` sections (D1c), the `performance`
/// section (Workflow #385 P-c), the `scheduling` section (Workflow #386 SR-1), the
/// `ledger_observer` section (Workflow #383 AO-1), the two Lab options (Workflow #389 U-2), the
/// `device_link` section (Workflow #398 RD-2), the `device_state` section (Workflow #398 RD-5b),
/// the `startup_discovery` section (Workflow #390 DISC-1), the `touch` section (Workflow #406
/// T12), the `emulator_control` section (#411 A50), the `emulator_host` section (Workflow #511
/// HOSTDESK-2), the `watchdog` section (#411 A66), the
/// `execution` section (PERF-B1), the `idle` section (IDLE-1), the `display_safe_area` section
/// (Workflow #392 DA-4b-D), the evidence-frame key (#422 LN-7c Q) with the diagnostic JSON age
/// (no default, so a file that does not name it renders no row), the `artifact_store` section
/// (Workflow #407 PF-1), the `storage` section (#285 S12), the `install` section
/// (Workflow #421 INST-1), the `host` section (RB-2), the `adb_gate` section, the
/// `store_foreground` section (STORE-FG-2), the `live_view` section (the console's live view, S2),
/// the `agent_wake` section (Workflow #432 AGT-1a), the `external_runners` key (Workflow #501 S2),
/// then the per-instance section (D1b) with its `execution.action_gap` keys (ACT-1).
pub fn mechanism_rows() -> Vec<KeyRow> {
    mechanism_sections()
        .into_iter()
        .flatten()
        .copied()
        .collect()
}

/// Every row of the key table.
pub fn rows() -> impl Iterator<Item = &'static KeyRow> {
    assembly_rows()
        .iter()
        .chain(mechanism_sections().into_iter().flatten())
}

/// The row of `key` and, for a per-instance key, the instance id it names.
pub fn find_row(key: &str) -> Option<(&'static KeyRow, Option<&str>)> {
    rows().find_map(|row| row.matches(key).map(|instance| (row, instance)))
}
