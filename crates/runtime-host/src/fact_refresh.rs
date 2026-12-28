// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #384 D2-S4 (`rd-1009/d2/model-d2-fact-refresh.md` v1.4.2 §3.4, §3.7, §3.9, §6 S4):
//! the Runtime's side of the scheduler's fact refresh.
//!
//! - The start reads the marks of every recognition maintenance package it kept
//!   (`instances[].recognition_package`); #503 PLACE-R (register §1.569): they are read again at
//!   each check of the scheduler workbench that finds the files of a game in use's packages
//!   changed, and (fix round 1) a binding whose marks could not be read at every other check
//!   until they read. Each policy cycle hands the scheduler those readers with what the Runtime
//!   counts for them, the instances the closure's positions 1-2 hold, and the
//!   `scheduling.fact_refresh.*` settings in effect.
//! - The closure tells a fact refresh's deferrals apart: a limit (the activity window or budget,
//!   a paused pair) or for now.
//! - A fact refresh dispatch runs its instance's package for the keys its reason chain requests
//!   (`fact_refresh_requested`), as any scheduled policy run, through the instance's one queue.

use crate::codes::{HostCode, HostLocation};
use crate::policy_host::{DeviceGroupHold, InstanceOccupancy, PolicyRunContext};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{ControlGateCode, ControlGates, FactValue, PolicyBudgetDimension};
use actingcommand_execution_kernel::PreparedContainedTask;
use actingcommand_policy::{
    CandidateEligibility, DecisionReason, FACT_REFRESH_TASK_ID, InstanceHold, PolicyCode,
    RefreshLimit,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the start waits to read one recognition maintenance package's marks.
const MARKS_DEADLINE: Duration = Duration::from_secs(60);

/// One instance's recognition maintenance package as the start kept it: where it is, and its
/// package id with the keys its reading marks write (D2 model §3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FactRefreshBinding {
    pub(crate) path: PathBuf,
    /// `None` when the start could not read the package's marks: the binding serves no key, and
    /// every candidate that needs it says so (`fact_refresh_unbound`, `package_unreadable`).
    pub(crate) marks: Option<(String, BTreeSet<String>)>,
}

/// The kept bindings by instance alias, as the host holds them.
pub(crate) type FactRefreshBindings = BTreeMap<String, FactRefreshBinding>;

/// The marks of the kept bindings, read at the start without preparing any package; #503 PLACE-R
/// (register §1.569): and again, the same way, at each check of the scheduler workbench that
/// finds the files of a game in use's packages changed.
pub(crate) fn read_bindings(packages: &BTreeMap<String, PathBuf>) -> FactRefreshBindings {
    packages
        .iter()
        .map(|(alias, path)| (alias.clone(), read_binding(alias, path)))
        .collect()
}

/// The marks of one kept binding, `alias`'s at `path`, read as [`read_bindings`] reads each
/// (Workflow #513 B1-1b: the start's step for one instance, which an instance added while the
/// Runtime runs takes too).
pub(crate) fn read_binding(alias: &str, path: &Path) -> FactRefreshBinding {
    let marks =
        PreparedContainedTask::read_reading_marks(alias, path, Instant::now() + MARKS_DEADLINE)
            .ok()
            .map(|marks| (marks.package_id, marks.fact_keys.into_iter().collect()));
    FactRefreshBinding {
        path: path.to_path_buf(),
        marks,
    }
}

/// The requested key set of a fact refresh run: the keys its reason chain requests
/// (`fact_refresh_requested`, D2 model §3.4); `None` for any other run, which reads every mark.
pub(crate) fn requested_keys(context: &PolicyRunContext) -> Option<BTreeSet<String>> {
    (context.catalog_task_id() == FACT_REFRESH_TASK_ID).then(|| {
        keys_requested(
            context
                .reason_chain()
                .reasons
                .iter()
                .map(|reason| &reason.outcome),
        )
    })
}

/// The keys `reasons` request (each `fact_refresh_requested`'s `fact_key`): a fact refresh run's
/// requested key set, read from its reason chain or (#503 REFRESH-MISS) from its dispatch's
/// recorded reasons.
pub(crate) fn keys_requested<'r>(
    reasons: impl IntoIterator<Item = &'r Outcome>,
) -> BTreeSet<String> {
    reasons
        .into_iter()
        .filter(|outcome| outcome.is(PolicyCode::FactRefreshRequested))
        .filter_map(|outcome| {
            outcome
                .value("fact_key")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// What a policy run reads from its own dispatch's `policy_dispatch_parameters`
/// ([`dispatch_parameters`]), with the dispatch's admission instant.
pub(crate) struct DispatchedParameters {
    /// Workflow #411 B15 R5: each `(parameter_name, parameter_value)` of `run_parameters`, in its
    /// order; `None` when the reason carries no `run_parameters` (a reason of Workflow #411 B8's
    /// values alone), so the run reads its package's declared defaults.
    pub(crate) values: Option<Vec<(String, String)>>,
    /// Workflow #411 B8: each schedule value the reason carries, `(key, value)`, typed.
    pub(crate) schedule: Vec<(String, FactValue)>,
    pub(crate) admitted_at_unix_ms: u64,
    /// Workflow #463 V2: each `(variable_name, value)` of `variable_values` whose `value_json`
    /// reads as JSON, in its order; empty when the reason carries none, so the run reads its
    /// package's variable defaults.
    pub(crate) variables: Vec<(String, serde_json::Value)>,
    /// Workflow #455 TK-1 fix round 1 (`contracts/package-variables.md`, "A variable a rule
    /// gives"): the names of the `variable_values` records whose `variable_source` is `rule`: the
    /// values the dispatch took from its task's rule, the one source of a variable only a rule
    /// gives.
    pub(crate) rule_variables: BTreeSet<String>,
}

impl DispatchedParameters {
    /// Workflow #455 TK-1 fix round 1 (`contracts/package-variables.md`, "A variable a rule
    /// gives"): these values as a run of `prepared` reads them. A value of a variable `prepared`'s
    /// declaration says only a rule gives that the dispatch did not take from its task's rule (a
    /// default, or a value stored on the application, resolved under the declaration the dispatch
    /// was planned by, the package changed since) is no value of that variable: it is left out,
    /// so the run holds none and the kernel refuses it
    /// (`contained_task_variable_value_missing`). Every other value stays as carried.
    pub(crate) fn for_run_of(mut self, prepared: &PreparedContainedTask) -> Self {
        let rule_variables = &self.rule_variables;
        self.variables.retain(|(name, _)| {
            rule_variables.contains(name)
                || !prepared
                    .declared_variables()
                    .iter()
                    .any(|variable| variable.rule_given() && variable.name == *name)
        });
        self
    }
}

/// Workflow #411 B8: the keys of `policy_dispatch_parameters` a run reads as
/// `session.dispatch.schedule.<key>` (contracts/remedies.md section 4), with their fact types.
/// SS-6 adds `run_cap`; #506 S3 (register §1.565) adds `spend_bounded`, a boolean.
const DISPATCH_SCHEDULE_KEYS: [(&str, ScheduleValueKind); 7] = [
    ("next_occurrence_unix_ms", ScheduleValueKind::Timestamp),
    ("window_end_unix_ms", ScheduleValueKind::Timestamp),
    ("last_in_window", ScheduleValueKind::Boolean),
    ("last_daily_slot", ScheduleValueKind::Boolean),
    ("daily_remaining", ScheduleValueKind::Integer),
    ("run_cap", ScheduleValueKind::Integer),
    ("spend_bounded", ScheduleValueKind::Boolean),
];

/// SS-6 (contracts/remedies.md section 4): the record lists of `policy_dispatch_parameters` a run
/// reads as `session.dispatch.schedule.<field>.<effect_index>`, an `integer` per record: the list
/// and its amount field, which also names the key.
const DISPATCH_SCHEDULE_RECORDS: [(&str, &str); 2] = [
    ("spend_allowances", "spend_allowance"),
    ("gaps_remaining", "gap_remaining"),
];

#[derive(Clone, Copy)]
enum ScheduleValueKind {
    Timestamp,
    Boolean,
    Integer,
}

/// Workflow #411 B15 R5 (contracts/remedies.md section 4): the run parameters a policy run reads
/// from its own dispatch reason chain, as a fact refresh reads its requested keys: each
/// `(parameter_name, parameter_value)` of the chain's `policy_dispatch_parameters`, in its order,
/// and (Workflow #411 B8) each schedule value it carries, with the dispatch's admission instant;
/// `None` when the chain carries none. An entry that is not a pair of strings, or a schedule value
/// of another type, gives nothing, so a package policy that reads it meets an unknown fact and
/// decides by its own `on_unknown`.
pub(crate) fn dispatch_parameters(context: &PolicyRunContext) -> Option<DispatchedParameters> {
    let reason = context
        .reason_chain()
        .reasons
        .iter()
        .find(|reason| reason.outcome.is(PolicyCode::PolicyDispatchParameters))?;
    let values = reason
        .outcome
        .value("run_parameters")
        .and_then(serde_json::Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let text = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
                    Some((
                        text("parameter_name")?.to_owned(),
                        text("parameter_value")?.to_owned(),
                    ))
                })
                .collect()
        });
    Some(DispatchedParameters {
        values,
        schedule: dispatch_schedule_values(&reason.outcome),
        admitted_at_unix_ms: context.admission().activity.admitted_at_unix_ms,
        variables: dispatch_variable_values(&reason.outcome),
        rule_variables: dispatch_rule_variables(&reason.outcome),
    })
}

/// Workflow #455 TK-1 fix round 1 (`contracts/package-variables.md`, "A variable a rule gives"):
/// the names of `outcome`'s `variable_values` records (a `policy_dispatch_parameters`) whose
/// `variable_source` is `rule`: the values the dispatch took from its task's rule. A record
/// without a name, or of another source, gives nothing.
pub(crate) fn dispatch_rule_variables(outcome: &Outcome) -> BTreeSet<String> {
    let rule = actingcommand_contract::VariableSource::Rule.as_str();
    outcome
        .value("variable_values")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|record| {
            record
                .get("variable_source")
                .and_then(serde_json::Value::as_str)
                == Some(rule)
        })
        .filter_map(|record| {
            record
                .get("variable_name")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// Workflow #463 V2 (`contracts/package-variables.md`, "The run"): each `(variable_name, value)`
/// of `outcome`'s `variable_values` (a `policy_dispatch_parameters`), in record order, its value
/// read from its `value_json`. A record without a name, without `value_json` (a default longer
/// than a reason carries) or whose `value_json` is no JSON gives nothing: the kernel then reads
/// that variable's declared default.
pub(crate) fn dispatch_variable_values(outcome: &Outcome) -> Vec<(String, serde_json::Value)> {
    outcome
        .value("variable_values")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|record| {
            let name = record
                .get("variable_name")
                .and_then(serde_json::Value::as_str)?;
            let text = record
                .get("value_json")
                .and_then(serde_json::Value::as_str)?;
            let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
            Some((name.to_owned(), value))
        })
        .collect()
}

/// Workflow #411 B8: each schedule value `outcome` (a `policy_dispatch_parameters`) carries,
/// `(key, value)`, typed, in [`DISPATCH_SCHEDULE_KEYS`] order; then, SS-6, one
/// `(<field>.<effect_index>, integer)` per record of its spend allowances and of its remaining
/// gaps, in record order. A value of another type, and a record without an index or an integer
/// amount, gives nothing: a package policy that reads its key meets an unknown fact.
pub(crate) fn dispatch_schedule_values(outcome: &Outcome) -> Vec<(String, FactValue)> {
    let mut schedule = DISPATCH_SCHEDULE_KEYS
        .iter()
        .filter_map(|(key, kind)| {
            let value = outcome.value(key)?;
            let value = match kind {
                ScheduleValueKind::Timestamp => FactValue::TimestampMs(value.as_u64()?),
                ScheduleValueKind::Boolean => FactValue::Boolean(value.as_bool()?),
                ScheduleValueKind::Integer => FactValue::Integer(value.as_i64()?),
            };
            Some(((*key).to_owned(), value))
        })
        .collect::<Vec<_>>();
    for (list, field) in DISPATCH_SCHEDULE_RECORDS {
        let records = outcome
            .value(list)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten();
        schedule.extend(records.filter_map(|record| {
            let index = record
                .get("effect_index")
                .and_then(serde_json::Value::as_u64)?;
            let amount = record.get(field).and_then(serde_json::Value::as_i64)?;
            Some((format!("{field}.{index}"), FactValue::Integer(amount)))
        }));
    }
    schedule
}

/// What the closure's positions 1-2 hold an instance with: a control gate (Workflow #429 R-7a2:
/// the first of R-7a §2.6, an operator scheduling pause or a #403 fence; no wake: only
/// `ResumeScheduling`, a self-check or the ladder lifts it), a holder or an eligible waiting claim
/// (no wake: the driver wakes when a key returns), a takeover cooldown (a wake at its end), or a
/// closed disk capacity gate (no wake: the driver wakes when it opens).
pub(crate) struct Hold {
    gate: Code,
    reason: DecisionReason,
    next_wake_unix_ms: Option<u64>,
}

impl Hold {
    /// The closure's deferral of a candidate on the held instance; a fact refresh's names the
    /// gate, for now (D2 model §3.7 row 6).
    pub(crate) fn eligibility(&self, fact_refresh: bool) -> CandidateEligibility {
        if fact_refresh {
            CandidateEligibility::Refresh {
                reason: self.reason.clone(),
                next_wake_unix_ms: self.next_wake_unix_ms,
                gate: self.gate,
                limit: None,
            }
        } else {
            CandidateEligibility::Deferred {
                reason: self.reason.clone(),
                next_wake_unix_ms: self.next_wake_unix_ms,
            }
        }
    }

    /// The hold as the scheduler's fact refresh reads it (D2 model §3.4 step 1).
    pub(crate) fn policy_hold(&self) -> InstanceHold {
        InstanceHold {
            reason: self.reason.clone(),
            next_wake_unix_ms: self.next_wake_unix_ms,
        }
    }

    /// Workflow #437 MAPP-2b: the hold's reason and gate, as the evaluation's whole-instance
    /// holds take them for the candidates it settles before asking the closure.
    pub(crate) fn reason_and_gate(self) -> (DecisionReason, Code) {
        (self.reason, self.gate)
    }
}

/// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): the
/// closure's position 2 for a member of a device group of several whose switch failed: every
/// candidate deferred with `dispatch_instance_cooldown` (`instance_id` the member,
/// `next_eligible_unix_ms` the cooldown's end, `failure_code` `application_switch_failed`, which
/// tells it from a takeover cooldown), a wake at its end, and, like any hold of positions 1 and 2,
/// no fact refresh demand.
pub(crate) fn switch_cooldown_hold(instance_id: &str, until_unix_ms: u64) -> Hold {
    Hold {
        gate: HostCode::DispatchInstanceCooldown.code(),
        reason: DecisionReason {
            outcome: Outcome::new(HostCode::DispatchInstanceCooldown)
                .instance_id(instance_id)
                .next_eligible_unix_ms(until_unix_ms)
                .failure_code(HostCode::ApplicationSwitchFailed.code()),
            detail: format!(
                "next_eligible_unix_ms={until_unix_ms} failure_code={}",
                HostCode::ApplicationSwitchFailed.as_str()
            ),
        },
        next_wake_unix_ms: Some(until_unix_ms),
    }
}

/// The closure's positions 1-2 for `instance_id` as the cycle starts, if they hold it: its
/// control gates' effective code first (Workflow #429 R-7a2, R-7a §2.6 positions 1a to 1d; the
/// same code the fact refresh names as its gate), then its queue.
pub(crate) fn instance_hold(
    instance_id: &str,
    control: &ControlGates,
    occupancy: Option<InstanceOccupancy>,
) -> Option<Hold> {
    if let Some(gate) = control.code() {
        let code = crate::control_gates::host_code(gate);
        let (outcome, detail) = match gate {
            ControlGateCode::DispatchPausedInstance | ControlGateCode::DispatchPausedGlobal => (
                Outcome::new(code),
                "Runtime scheduling paused by the operator",
            ),
            // R-7a2: the #403 fence names its instance, as the instance's queue does.
            ControlGateCode::DispatchResourceFenced => (
                Outcome::new(code).instance_id(instance_id),
                "the instance's resources are fenced until a self-check proves their close",
            ),
            // R-7b fills the player hold's dimension.
            ControlGateCode::DispatchPlayerHeld => (
                Outcome::new(code).instance_id(instance_id),
                "a person holds the instance",
            ),
        };
        return Some(Hold {
            gate: code.code(),
            reason: DecisionReason {
                outcome,
                detail: detail.to_owned(),
            },
            next_wake_unix_ms: None,
        });
    }
    match occupancy {
        // Workflow #369 W-1: a held instance defers its candidates with no wake.
        Some(InstanceOccupancy::Held { holder_kind, count }) => Some(Hold {
            gate: HostCode::DispatchInstanceHeld.code(),
            reason: DecisionReason {
                outcome: Outcome::new(HostCode::DispatchInstanceHeld)
                    .instance_id(instance_id)
                    .holder_kind(crate::error::ClaimKindToken(holder_kind))
                    .count(count),
                detail: format!("holder_kind={} count={count}", holder_kind.as_str()),
            },
            next_wake_unix_ms: None,
        }),
        // A takeover cooldown defers with a wake at its end.
        Some(InstanceOccupancy::Cooldown { until_unix_ms }) => Some(Hold {
            gate: HostCode::DispatchInstanceCooldown.code(),
            reason: DecisionReason {
                outcome: Outcome::new(HostCode::DispatchInstanceCooldown)
                    .instance_id(instance_id)
                    .next_eligible_unix_ms(until_unix_ms),
                detail: format!("next_eligible_unix_ms={until_unix_ms}"),
            },
            next_wake_unix_ms: Some(until_unix_ms),
        }),
        None => None,
    }
}

/// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One pick per device per round"): the
/// closure's positions 1-2 for a member of a device group: [`instance_hold`], except that a
/// wait for another member of its device (`device`) takes the place of the device's holder or
/// another member's gate, with `device_group_waiting` and no wake. The member's own control
/// gates come first and keep their codes, and so does its own holder (the host names no `device`
/// hold for a member that holds the device itself). An instance alone on its device has no
/// `device` hold, so this is [`instance_hold`]. Workflow #437 MAPP-2b: after the member's own
/// control gates, its switch cooldown (`switch_cooldown`, the Unix instant it ends) holds it
/// before anything another member does ([`switch_cooldown_hold`]); an instance alone on its
/// device never has one. Since 0.12.198: after all of these, a closed disk capacity gate
/// (`capacity_closed`) holds every instance ([`capacity_hold`]), as the admission asks capacity
/// after the control gates and the queue.
pub(crate) fn member_hold(
    instance_id: &str,
    control: &ControlGates,
    switch_cooldown: Option<u64>,
    device: Option<&DeviceGroupHold>,
    occupancy: Option<InstanceOccupancy>,
    capacity_closed: bool,
) -> Option<Hold> {
    if control.code().is_none()
        && let Some(until_unix_ms) = switch_cooldown
    {
        return Some(switch_cooldown_hold(instance_id, until_unix_ms));
    }
    let held = match device {
        Some(device) if control.code().is_none() => Some(Hold {
            gate: PolicyCode::DeviceGroupWaiting.code(),
            reason: DecisionReason {
                outcome: device
                    .with_values(Outcome::new(PolicyCode::DeviceGroupWaiting), instance_id),
                detail: device.detail(),
            },
            next_wake_unix_ms: None,
        }),
        _ => instance_hold(instance_id, control, occupancy),
    };
    held.or_else(|| capacity_closed.then(capacity_hold))
}

/// Since 0.12.198 (`contracts/capacity-admission.md`, "While the gate is closed"): the hold of a
/// closed disk capacity gate on every instance: the code the admission refuses with
/// (`capacity_admission_refused`), its `operation` the evaluation's, no wake (the sample that opens
/// the gate wakes the policy driver) and, like any hold of positions 1 and 2, no fact refresh
/// demand.
fn capacity_hold() -> Hold {
    Hold {
        gate: SharedCode::CapacityAdmissionRefused.code(),
        reason: DecisionReason {
            outcome: Outcome::new(SharedCode::CapacityAdmissionRefused)
                .operation(HostLocation::EvaluatePolicyCycle),
            detail: "the disk capacity gate lets no new work in".to_owned(),
        },
        next_wake_unix_ms: None,
    }
}

/// A fact refresh's availability denial as the scheduler reads it (D2 model §3.7 rows 4 and 6):
/// a closed activity window or a spent activity budget, a spent task budget and a paused pair are
/// limits; anything else holds it back for now. `gate` is the denial's code.
pub(crate) fn refresh_denial(
    gate: Code,
    budget: Option<PolicyBudgetDimension>,
    reason: DecisionReason,
    next_wake_unix_ms: Option<u64>,
) -> CandidateEligibility {
    let limit = if gate == HostCode::PolicyActivityWindowClosed.code() {
        Some(RefreshLimit::ActivityWindow)
    } else if gate == HostCode::PolicyTaskPaused.code() {
        Some(RefreshLimit::FailurePause)
    } else if gate == HostCode::PolicyBudgetExhausted.code() {
        Some(match budget {
            Some(
                PolicyBudgetDimension::ActivityDaily
                | PolicyBudgetDimension::ActivityWindow
                | PolicyBudgetDimension::ActivityRuntime,
            ) => RefreshLimit::ActivityWindow,
            Some(
                PolicyBudgetDimension::TaskDaily
                | PolicyBudgetDimension::TaskWindow
                | PolicyBudgetDimension::TaskRuntime,
            )
            | None => RefreshLimit::DailyLimit,
        })
    } else {
        None
    };
    CandidateEligibility::Refresh {
        reason,
        next_wake_unix_ms,
        gate,
        limit,
    }
}
