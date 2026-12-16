// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 13, 14 and 29): the open's
//! read-only self-check of an Android handset's InputBridge, its three status commands run in turn
//! by S0's one-shot runner (`inputbridge-policy status`, `inputbridge-ctl adb-root status`,
//! `inputbridge-ctl touch status`) and judged. Wired into no backend yet: the touch slice (S1b)
//! opens with it.
//!
//! Workflow #515 ACIPB-T4 (the owner's ruling: whether this backend is used is its handshake's
//! alone): the self-check holds a phone back only for a quarantine an answer says in so many words,
//! each its own cause ([`InputBridgeCheckProblem`]): the policy `FAILED_QUARANTINED`
//! (`PolicyQuarantined`), the touch channel quarantined by the kernel (`l4_quarantined` true:
//! `TouchQuarantined`) or by the broker (`broker_quarantined` true: `BrokerQuarantined`), each read
//! apart from the answer's other members. Everything else it meets is noted, one closed word each
//! ([`InputBridgeCheckNote`]), lets the phone pass and runs the commands after it all the same: the
//! policy not `ACTIVE`; the controlled root not at its baseline (`OFF`, not enabled, no unscoped
//! root granted); the display not calibrated; an answer's `ok` or `clean` false (neither is looked
//! at when an answer has none); an answer whose `schema` is not the one its reader was written for
//! (it is read all the same); an answer that cannot be read, or a child that gave none. Members it
//! does not read, records of past errors among them (`first_error` and its kind), change nothing;
//! `bound` and `suspended` are read into the result and hold nothing back. A child whose end, or
//! whose streams' end, cannot be confirmed ends the self-check there, its resources beside the
//! cause (`Unconfirmed`): no child is started after it. The Runtime repairs nothing here: it only
//! reads.

use super::InputBridgeSource;
use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgePolicyState,
    InputBridgePolicyStatus, InputBridgeQuarantine, InputBridgeStatusRead, InputBridgeTouchCheck,
    InputBridgeUnreadable, read_inputbridge_adb_root_check, read_inputbridge_policy_check,
    read_inputbridge_touch_check,
};
use super::command::InputBridgeCommand;
use super::run::InputBridgeProblem;
use crate::DeviceError;

/// What the self-check read of a phone whose InputBridge can be used: each answer's members it
/// judges, `None` when they could not be read (a note says why), and what it noted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBridgeReady {
    pub policy: Option<InputBridgePolicyStatus>,
    pub adb_root: Option<InputBridgeAdbRootStatus>,
    pub touch: Option<InputBridgeTouchCheck>,
    /// Workflow #515 ACIPB-T4: what the self-check noted and let pass, in the order it met them.
    pub notes: Vec<InputBridgeCheckNote>,
}

/// Workflow #515 ACIPB-T4: what the self-check notes and lets pass: one closed word each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeCheckNote {
    /// The policy is not `ACTIVE` (`OFF`), and not quarantined.
    PolicyNotActive,
    /// The controlled root is not at its baseline: not `OFF`, enabled, or an unscoped root
    /// granted.
    RootNotOff,
    /// The display is not calibrated.
    DisplayNotCalibrated,
    /// The answer of `command` says `ok` false.
    NotOk { command: InputBridgeCommand },
    /// The answer of `command` says `clean` false.
    NotClean { command: InputBridgeCommand },
    /// The answer of `command` names another `schema` than the one its reader was written for
    /// (another version, another name, or none); it is read all the same.
    SchemaOther { command: InputBridgeCommand },
    /// `command` gave nothing the self-check reads, its child's end confirmed: its answer
    /// unreadable (another word, a member judged missing or of another form, an exit other than 0)
    /// or its child's own cause.
    Unanswered {
        command: InputBridgeCommand,
        problem: InputBridgeProblem,
    },
}

/// Why the self-check did not pass: one closed cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeCheckProblem {
    /// Workflow #515 ACIPB-T4: the policy is quarantined (`FAILED_QUARANTINED`).
    PolicyQuarantined,
    /// The kernel's injector is quarantined (`l4_quarantined`).
    TouchQuarantined,
    /// The broker is quarantined (`broker_quarantined`).
    BrokerQuarantined,
    /// Workflow #515 ACIPB-T4: `command`'s child, or its streams, could not be confirmed ended
    /// (the resources in `unconfirmed`), with what the runner saw: no child is started after it.
    Unconfirmed {
        command: InputBridgeCommand,
        problem: InputBridgeProblem,
    },
}

/// The self-check did not pass: its cause, what it noted before it (Workflow #515 ACIPB-T4), and
/// the end of a child or of a stream that could not be confirmed.
#[derive(Debug)]
pub struct InputBridgeNotReady {
    pub problem: InputBridgeCheckProblem,
    pub notes: Vec<InputBridgeCheckNote>,
    pub unconfirmed: Option<Box<DeviceError>>,
}

/// The cause of `quarantine`.
const fn quarantined(quarantine: InputBridgeQuarantine) -> InputBridgeCheckProblem {
    match quarantine {
        InputBridgeQuarantine::Policy => InputBridgeCheckProblem::PolicyQuarantined,
        InputBridgeQuarantine::Kernel => InputBridgeCheckProblem::TouchQuarantined,
        InputBridgeQuarantine::Broker => InputBridgeCheckProblem::BrokerQuarantined,
    }
}

/// Runs `command` once on `source` and reads its output with `read`: the members it is judged by,
/// `None` when they could not be read. What it meets is pushed to `notes`; it ends the self-check
/// only for a quarantine its answer says or a child whose end could not be confirmed.
fn status<T>(
    source: &InputBridgeSource,
    command: InputBridgeCommand,
    read: fn(&[u8]) -> Result<InputBridgeStatusRead<T>, InputBridgeUnreadable>,
    notes: &mut Vec<InputBridgeCheckNote>,
) -> Result<Option<T>, InputBridgeNotReady> {
    let output = match source.run_once(command) {
        Ok(output) => output,
        Err(refused) if refused.unconfirmed.is_some() => {
            return Err(InputBridgeNotReady {
                problem: InputBridgeCheckProblem::Unconfirmed {
                    command,
                    problem: refused.problem,
                },
                notes: std::mem::take(notes),
                unconfirmed: refused.unconfirmed,
            });
        }
        Err(refused) => {
            notes.push(InputBridgeCheckNote::Unanswered {
                command,
                problem: refused.problem,
            });
            return Ok(None);
        }
    };
    let answer = match read(&output.output) {
        Ok(answer) => answer,
        Err(unreadable) => {
            notes.push(InputBridgeCheckNote::Unanswered {
                command,
                problem: InputBridgeProblem::Unreadable(unreadable),
            });
            return Ok(None);
        }
    };
    if !answer.schema_known {
        notes.push(InputBridgeCheckNote::SchemaOther { command });
    }
    if answer.ok == Some(false) {
        notes.push(InputBridgeCheckNote::NotOk { command });
    }
    if answer.clean == Some(false) {
        notes.push(InputBridgeCheckNote::NotClean { command });
    }
    let reading = match answer.reading {
        Ok(reading) => Some(reading),
        Err(unreadable) => {
            notes.push(InputBridgeCheckNote::Unanswered {
                command,
                problem: InputBridgeProblem::Unreadable(unreadable),
            });
            None
        }
    };
    match answer.quarantined {
        Some(quarantine) => Err(InputBridgeNotReady {
            problem: quarantined(quarantine),
            notes: std::mem::take(notes),
            unconfirmed: None,
        }),
        None => Ok(reading),
    }
}

/// Workflow #437 InputBridge S1a: the open's self-check of the phone of `source`: its policy, its
/// controlled root and its touch channel, in turn. Workflow #515 ACIPB-T4: a quarantine said in so
/// many words, or a child whose end could not be confirmed, ends it; everything else is noted and
/// the phone passes.
pub fn inputbridge_self_check(
    source: &InputBridgeSource,
) -> Result<InputBridgeReady, InputBridgeNotReady> {
    let mut notes = Vec::new();
    let policy = status(
        source,
        InputBridgeCommand::PolicyStatus,
        read_inputbridge_policy_check,
        &mut notes,
    )?;
    if policy.is_some_and(|policy| policy.state != InputBridgePolicyState::Active) {
        notes.push(InputBridgeCheckNote::PolicyNotActive);
    }
    let adb_root = status(
        source,
        InputBridgeCommand::AdbRootStatus,
        read_inputbridge_adb_root_check,
        &mut notes,
    )?;
    if adb_root.is_some_and(|root| {
        root.status != InputBridgeAdbRootState::Off
            || root.enabled
            || root.unscoped_shell_root_granted
    }) {
        notes.push(InputBridgeCheckNote::RootNotOff);
    }
    let touch = status(
        source,
        InputBridgeCommand::TouchStatus,
        read_inputbridge_touch_check,
        &mut notes,
    )?;
    if touch.is_some_and(|touch| !touch.status.display_calibrated) {
        notes.push(InputBridgeCheckNote::DisplayNotCalibrated);
    }
    Ok(InputBridgeReady {
        policy,
        adb_root,
        touch,
        notes,
    })
}
