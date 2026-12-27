// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #378 A2a, part 2 (brief-a2a.md, test T1): every refusal of actingd's
//! `ledger-maintenance` arguments carries an active registered code of category `error` (test
//! plan A-1, the registry half). Workflow #434 LAB-6S4a (0.12.63): the `--install-held` input is
//! gone, and with it its half of T1. Workflow #513 (`actingd-config` revision 75): the ignored
//! environment override is gone, and with it T4.

use super::{ActingdError, ledger_maintenance};
use std::ffi::OsString;

fn arguments(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

/// The code a refusal carries: with no stage and no detail its `Display` is the bare code.
fn refusal_code(error: &ActingdError) -> String {
    error.to_string()
}

#[track_caller]
fn assert_registered_error(input: &str, code: &str) {
    let catalog =
        actingcommand_contract::outcome::catalog_json().expect("the embedded catalog parses");
    let entry = &catalog["codes"][code];
    assert_eq!(
        entry["status"], "active",
        "{input}: the refusal code {code} is not an active registered code"
    );
    assert_eq!(
        entry["category"], "error",
        "{input}: the refusal code {code} is not of category error"
    );
}

/// #378 A2a T1 (brief-a2a.md; test plan A-1 `apps` 12, the registry half; ruling c-items:14).
#[test]
fn gate_ledger_maintenance_refusals_carry_registered_error_codes() {
    for (input, values) in [
        ("too few arguments", vec!["ledger-maintenance", "verify"]),
        (
            "an unknown operation",
            vec!["ledger-maintenance", "compact", "--config", "actingd.json"],
        ),
        (
            "an unknown option",
            vec!["ledger-maintenance", "verify", "--state-root", "state"],
        ),
        (
            "no --config",
            vec!["ledger-maintenance", "verify", "--backup", "backup.sqlite"],
        ),
    ] {
        let refused = ledger_maintenance::run(arguments(&values))
            .expect_err("ledger-maintenance refuses the arguments");
        assert_registered_error(
            &format!("ledger-maintenance with {input}"),
            &refusal_code(&refused),
        );
    }
}
