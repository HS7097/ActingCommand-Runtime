// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 13, 14 and 29): the open's
//! read-only self-check of an Android handset's InputBridge, its three status commands run in turn
//! by S0's one-shot runner and judged. Wired into no backend yet: the touch slice (S1b) opens with
//! it, and makes a phone whose controlled root is not at its baseline give up the whole device.
//!
//! - **The policy** (`inputbridge-policy status`): `ACTIVE`, else `PolicyNotActive`.
//! - **The controlled root** (`inputbridge-ctl adb-root status`): at its baseline, `OFF`, not
//!   enabled and no unscoped root granted, else `RootNotOff` (someone maintains the phone).
//! - **The touch channel** (`inputbridge-ctl touch status`): `OK`, not quarantined by the kernel
//!   (`TouchQuarantined`) or the broker (`BrokerQuarantined`), its display calibrated
//!   (`DisplayNotCalibrated`). `bound` and `suspended` are read into the result and hold nothing
//!   back in this slice.
//!
//! Each answer's `schema` is pinned ([`super::answer`]); an answer that cannot be read, another
//! `schema` among them, or a child that gave none is `Unanswered` with the command and the runner's
//! cause. The first check that does not pass ends the self-check; the commands after it are not
//! run. The Runtime repairs nothing here: it only reads.

use super::InputBridgeSource;
use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgePolicyState,
    InputBridgePolicyStatus, InputBridgeTouchCheck, InputBridgeUnreadable,
    read_inputbridge_adb_root_check, read_inputbridge_policy_check, read_inputbridge_touch_check,
};
use super::command::InputBridgeCommand;
use super::run::InputBridgeProblem;
use crate::DeviceError;

/// What the self-check read of a phone whose InputBridge can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeReady {
    pub policy: InputBridgePolicyStatus,
    pub adb_root: InputBridgeAdbRootStatus,
    pub touch: InputBridgeTouchCheck,
}

/// Why the self-check did not pass: one closed cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeCheckProblem {
    /// The policy is not `ACTIVE`.
    PolicyNotActive,
    /// The controlled root is not at its baseline: not `OFF`, enabled, or an unscoped root
    /// granted.
    RootNotOff,
    /// The kernel's injector is quarantined (`l4_quarantined`).
    TouchQuarantined,
    /// The broker is quarantined (`broker_quarantined`).
    BrokerQuarantined,
    /// The display is not calibrated.
    DisplayNotCalibrated,
    /// `command` gave nothing the Runtime reads: its answer unreadable (another `schema`, another
    /// word, a missing member) or its child's own cause.
    Unanswered {
        command: InputBridgeCommand,
        problem: InputBridgeProblem,
    },
}

/// The self-check did not pass: its cause, and the end of a child or of a stream that could not be
/// confirmed.
#[derive(Debug)]
pub struct InputBridgeNotReady {
    pub problem: InputBridgeCheckProblem,
    pub unconfirmed: Option<Box<DeviceError>>,
}

impl InputBridgeNotReady {
    const fn of(problem: InputBridgeCheckProblem) -> Self {
        Self {
            problem,
            unconfirmed: None,
        }
    }
}

/// Runs `command` once on `source` and reads its output with `read`.
fn status<T>(
    source: &InputBridgeSource,
    command: InputBridgeCommand,
    read: fn(&[u8]) -> Result<T, InputBridgeUnreadable>,
) -> Result<T, InputBridgeNotReady> {
    let output = source
        .run_once(command)
        .map_err(|refused| InputBridgeNotReady {
            problem: InputBridgeCheckProblem::Unanswered {
                command,
                problem: refused.problem,
            },
            unconfirmed: refused.unconfirmed,
        })?;
    read(&output.output).map_err(|unreadable| {
        InputBridgeNotReady::of(InputBridgeCheckProblem::Unanswered {
            command,
            problem: InputBridgeProblem::Unreadable(unreadable),
        })
    })
}

/// Workflow #437 InputBridge S1a: the open's self-check of the phone of `source`: its policy, its
/// controlled root and its touch channel, in turn, each judged as the coordinator's rulings of
/// 12-06, 29 say; the first that does not pass ends it.
pub fn inputbridge_self_check(
    source: &InputBridgeSource,
) -> Result<InputBridgeReady, InputBridgeNotReady> {
    let policy = status(
        source,
        InputBridgeCommand::PolicyStatus,
        read_inputbridge_policy_check,
    )?;
    if policy.state != InputBridgePolicyState::Active {
        return Err(InputBridgeNotReady::of(
            InputBridgeCheckProblem::PolicyNotActive,
        ));
    }
    let adb_root = status(
        source,
        InputBridgeCommand::AdbRootStatus,
        read_inputbridge_adb_root_check,
    )?;
    if adb_root.status != InputBridgeAdbRootState::Off
        || adb_root.enabled
        || adb_root.unscoped_shell_root_granted
    {
        return Err(InputBridgeNotReady::of(InputBridgeCheckProblem::RootNotOff));
    }
    let touch = status(
        source,
        InputBridgeCommand::TouchStatus,
        read_inputbridge_touch_check,
    )?;
    let refused = if touch.status.l4_quarantined {
        Some(InputBridgeCheckProblem::TouchQuarantined)
    } else if touch.broker_quarantined {
        Some(InputBridgeCheckProblem::BrokerQuarantined)
    } else if !touch.status.display_calibrated {
        Some(InputBridgeCheckProblem::DisplayNotCalibrated)
    } else {
        None
    };
    match refused {
        Some(problem) => Err(InputBridgeNotReady::of(problem)),
        None => Ok(InputBridgeReady {
            policy,
            adb_root,
            touch,
        }),
    }
}
