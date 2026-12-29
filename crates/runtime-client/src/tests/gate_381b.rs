// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #381 B, test plan C-3 (F4.7, coordinator answer D3): the receipt wait of one
//! emulator control action, including name checks, the optional second launch and both old-VM
//! waits. The historical gate name stays registered.

use crate::client::emulator_control_response_timeout;
use actingcommand_contract::EmulatorInstanceAction;
use std::time::Duration;

#[test]
fn gate_the_emulator_control_receipt_wait_is_440_s_for_a_restart_and_230_s_otherwise() {
    for (action, seconds) in [
        // Both phases plus the old process's waits, its last reads and a checked end;
        // the queue and IO allowances are shared.
        (EmulatorInstanceAction::Restart, 1315),
        (EmulatorInstanceAction::Start, 405),
        (EmulatorInstanceAction::Stop, 260),
    ] {
        assert_eq!(
            emulator_control_response_timeout(action),
            Duration::from_secs(seconds),
            "{action:?}"
        );
    }
}
