// SPDX-License-Identifier: AGPL-3.0-only

//! Test plan v2.2, L-1 G13 (inventory-ledger key 33): maintenance limits, disjoint backup
//! paths and relative destinations (`contracts/ledger-maintenance.md`).

use actingcommand_runtime_database::{
    MaintenanceLimits, require_disjoint, resolve_maintenance_destination,
};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[test]
fn gate_maintenance_limits_accept_defaults_and_caps_and_refuse_zero_and_over_cap() {
    let defaults = MaintenanceLimits::default();
    assert_eq!(defaults.max_bytes, 512 * 1024 * 1024);
    assert_eq!(defaults.max_files, 16_384);
    assert_eq!(defaults.max_events, 200_000);
    assert_eq!(defaults.timeout_seconds, 120);
    assert_eq!(defaults.pages_per_step, 128);
    assert!(defaults.deadline().is_ok(), "the defaults are valid");
    for max_bytes in [defaults.max_bytes, 4 * 1024 * 1024 * 1024] {
        let limits = MaintenanceLimits {
            max_bytes,
            ..defaults
        };
        let deadline = limits.deadline().expect("a legal backup limit");
        assert!(limits.check(max_bytes, 0, deadline).is_ok());
        assert_eq!(
            limits
                .check(max_bytes + 1, 0, deadline)
                .expect_err("over the limit")
                .code()
                .as_str(),
            "maintenance_budget_exceeded"
        );
    }

    type Set = fn(&mut MaintenanceLimits, u64);
    let fields: [(&str, u64, Set); 5] = [
        ("max_bytes", 4 * 1024 * 1024 * 1024, |limits, value| {
            limits.max_bytes = value;
        }),
        ("max_files", 65_536, |limits, value| {
            limits.max_files = usize::try_from(value).expect("entries");
        }),
        ("max_events", 1_000_000, |limits, value| {
            limits.max_events = usize::try_from(value).expect("events");
        }),
        ("timeout_seconds", 600, |limits, value| {
            limits.timeout_seconds = value;
        }),
        ("pages_per_step", 1_024, |limits, value| {
            limits.pages_per_step = i32::try_from(value).expect("pages");
        }),
    ];
    for (field, cap, set) in fields {
        for (value, valid) in [(0, false), (cap, true), (cap + 1, false)] {
            let mut limits = MaintenanceLimits::default();
            set(&mut limits, value);
            assert_eq!(
                limits.deadline().is_ok(),
                valid,
                "{field} = {value}: accepted must be {valid}"
            );
        }
    }
}

#[test]
fn gate_maintenance_backup_path_must_be_disjoint_from_the_source() {
    let root = TempDir::new().expect("root");
    let source = root.path().join("source");
    fs::create_dir(&source).expect("source directory");

    assert!(
        require_disjoint(&source, &source).is_err(),
        "the target is the source"
    );
    assert!(
        require_disjoint(&source, &source.join("backup")).is_err(),
        "the target is inside the source"
    );
    assert!(
        require_disjoint(&source, root.path()).is_err(),
        "the source is inside the target"
    );
    let sibling = require_disjoint(&source, &root.path().join("backup"));
    assert!(sibling.is_ok(), "a sibling target: {sibling:?}");
}

#[test]
fn gate_relative_maintenance_destination_resolves_against_the_working_directory() {
    let name = "gate-l1-relative-maintenance-destination";
    assert!(
        !Path::new(name).exists(),
        "{name} must not exist in the working directory"
    );
    let expected = std::env::current_dir()
        .expect("working directory")
        .canonicalize()
        .expect("canonical working directory")
        .join(name);

    let resolved = resolve_maintenance_destination(Path::new(name)).expect("resolved");

    assert_eq!(resolved, expected);
}
