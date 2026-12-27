// SPDX-License-Identifier: AGPL-3.0-only

//! The keys the start-up assembly of actingd parsed and reported before D1b (Workflow #387 model
//! v1.2 §5.5 last table row, §1.3). Their parsing and defaults stay where they are until a slice
//! moves their section (§5.1); here they are hung in the key table, not settable while the
//! Runtime runs (§12 question 2): to change one, change the configuration file, commit it with
//! acsetup and restart. Workflow #513 (since 0.12.197): four of them are settable, the frame
//! classes' two dedup switches ([`crate::frame_retention::dedup`]) and the two capacity thresholds
//! ([`crate::capacity_thresholds`]); the start-up assembly still parses their file values.

use crate::capacity_thresholds;
use crate::frame_retention;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, NotSettable, Settable, ValueType,
};

/// The release from which these keys have their rows.
const SINCE: &str = "0.12.0";
/// The reader of every key here: the start-up assembly.
const READER: &str = "actingd";

const fn row(
    name: &'static str,
    file_path: FilePath,
    value_type: ValueType,
    default: DefaultSource,
    why_not: NotSettable,
) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path,
        value_type,
        range: KeyRange::Any,
        default,
        settable: Settable::No(why_not),
        reader: READER,
        since: SINCE,
    }
}

/// Workflow #513: a row of the start-up assembly whose key an instruction may change, its default
/// still the assembly's.
const fn settable_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::Code,
        settable: Settable::Yes,
        reader: READER,
        since: SINCE,
    }
}

use DefaultSource::{Code, None as NoDefault};
use FilePath::{Absent, Key};
use NotSettable::{BeforeLedgerOpen, Derived, NoFileMember, ReadAtAssembly};
use ValueType::{Boolean, DurationMs, Integer, String as Text};

/// One row per key of the manifest `apps/actingd/src/config/manifest.rs` builds.
pub(crate) static ROWS: &[KeyRow] = &[
    row("bind_host", Key, Text, NoDefault, BeforeLedgerOpen),
    row("bind_port", Key, Integer, Code, BeforeLedgerOpen),
    // Workflow #513 A1 (`actingd-config` revision 44): `device_diagnostic_mode` and
    // `frame_retention_enabled` are retired and have no row.
    settable_row(frame_retention::DEDUP_ERROR, Boolean, KeyRange::Any),
    settable_row(frame_retention::DEDUP_LAB, Boolean, KeyRange::Any),
    row(
        "secret_fingerprint_salt_bytes",
        Absent,
        Integer,
        NoDefault,
        Derived,
    ),
    // Workflow #513 (`actingd-config` revision 74): `allow_env_overrides` and
    // `governance.allowed_clients` are retired and have no row.
    row(
        "policy.catalog_transition.kind",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row(
        "policy.catalog_transition.expected_active_catalog_hash",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    // Workflow #513 A2 (`actingd-config` revision 45): `policy.monitor.io_timeout_ms`,
    // `.retry_limit`, `.retry_backoff_ms` and `.retry_backoff_max_ms` are retired and have no row.
    row("mumu_root", Key, Text, NoDefault, ReadAtAssembly),
    row(
        "device_paths.nemu_folder",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row(
        "device_paths.nemu_ipc_dll",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row(
        "device_paths.droidcast_apk",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row(
        "device_paths.minitouch_path",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row(
        "device_paths.maatouch_path",
        Key,
        Text,
        NoDefault,
        ReadAtAssembly,
    ),
    row("instances_count", Absent, Integer, NoDefault, Derived),
    row(
        "instances_deferred_count",
        Absent,
        Integer,
        NoDefault,
        Derived,
    ),
    row(
        "instances_startup_package_count",
        Absent,
        Integer,
        NoDefault,
        Derived,
    ),
    row(
        "scheduler.maximum_client_heartbeat_interval_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "scheduler.takeover_cooldown_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "scheduler.lease_ttl_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "scheduler.maximum_queue_timeout_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "scheduler.max_queue_depth_per_instance",
        Absent,
        Integer,
        Code,
        NoFileMember,
    ),
    row(
        "policy_cadence.debounce_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "policy_cadence.cooldown_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "policy_cadence.reconciliation_interval_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "policy_cadence.clock_jump_threshold_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row("io_timeout_ms", Absent, DurationMs, Code, NoFileMember),
    row("maximum_frame_bytes", Absent, Integer, Code, NoFileMember),
    row(
        "performance_control.escalation_samples",
        Absent,
        Integer,
        Code,
        NoFileMember,
    ),
    row(
        "performance_control.recovery_samples",
        Absent,
        Integer,
        Code,
        NoFileMember,
    ),
    row(
        "performance_control.transition_cooldown_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    // Workflow #385 P-c: the controller's clock jump and heavy-dispatch limits and the
    // monitor's sampling period and pressure streaks are keys of the `performance` section
    // (`performance.pacing.*`, `performance.monitor.*`, `performance.pressure_*_samples`).
    settable_row(
        capacity_thresholds::HARD_BYTES,
        Integer,
        capacity_thresholds::BYTES,
    ),
    settable_row(
        capacity_thresholds::SOFT_BYTES,
        Integer,
        capacity_thresholds::BYTES,
    ),
    // Workflow #513 A3 (`actingd-config` revision 46): `agent_dispatcher.max_attempts`,
    // `.max_session_ms` and `.max_projection_events` are retired with the section and have no row.
    row(
        "mumu_manager.control_timeout_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "mumu_manager.state_wait_start_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
    row(
        "mumu_manager.state_wait_stop_ms",
        Absent,
        DurationMs,
        Code,
        NoFileMember,
    ),
];
