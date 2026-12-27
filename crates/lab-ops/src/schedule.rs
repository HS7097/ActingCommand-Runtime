// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #386 SR-6b, MCP-19b (register §1.144; plan-mcp19 §2, Q4, Q8, Q9): what actingctl and
//! MCP show of the Runtime's `ScheduleExplanation` (register §1.143, §3 W5), the latest policy
//! evaluation since the Runtime started: per instance its not-running row, its selected task with
//! the state of its dispatch and every candidate that did not run, with its `why`, its reason
//! codes and its wake. The Runtime answers it from the policy host's memory and records nothing.
//!
//! - `actingctl schedule [--instance <alias|instance_id|ADB port>]` prints the answer verbatim,
//!   candidates included (`main.rs`), as MCP `ac_schedule` answers it (`mcp::schedule`); both
//!   read it with [`explanation`] (Workflow #434 LAB-1b). MCP passes its output budget to
//!   [`within_budget`], which cuts candidate rows (Workflow #434 LAB-5D); the CLI passes none.
//! - `overview` / `ac_overview` read it without candidates and give each instance row the
//!   `not_running` row of its entry ([`not_running_by_alias`]).
//! - `diagnose` / `ac_diagnose` read it with candidates and list the deferred rows (due, or
//!   waiting for a gate; not the rows blocked by their own trigger), at most
//!   `scheduling.not_run.diagnose_rows` per instance, the value the program fact
//!   `config.parameters.scheduling` holds ([`not_run`]).

use crate::budget::Budget;
use crate::codes::ActingctlCode;
use crate::instance_selector::{self, SelectorMiss};
use crate::overview::Warning;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, FactValue, RuntimeFactScope, RuntimeFactSnapshot, RuntimeScheduleExplanation,
    ScheduleCandidateState, config_parameter_section, config_parameters_fact_key,
};
use actingcommand_policy::PolicyCode;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The configuration key that bounds `not_run` per instance (`contracts/runtime-config.md`,
/// default 10); its row is in the program fact `config.parameters.scheduling`.
pub const DIAGNOSE_ROWS_KEY: &str = "scheduling.not_run.diagnose_rows";

/// Why [`explanation`] answered nothing.
pub enum Failure {
    /// The Runtime refused a read, or did not answer.
    Runtime(RuntimeClientError),
    /// No instance, or more than one, of the status read matches the selector.
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
}

/// `schedule` (Workflow #434 LAB-1b, from `actingctl schedule` and MCP `ac_schedule`): the latest
/// policy evaluation's explanation with every candidate, narrowed to the instance `selector`
/// names (alias, instance_id or ADB port; one status read resolves it), or of every instance
/// without one.
pub fn explanation(
    client: &RuntimeClient,
    selector: Option<&str>,
) -> Result<RuntimeScheduleExplanation, Failure> {
    let alias = match selector {
        Some(selector) => {
            let status = client.status().map_err(Failure::Runtime)?;
            let alias = instance_selector::select(status.instances(), selector)
                .map_err(|miss| Failure::Selector {
                    miss,
                    selector: selector.to_owned(),
                })?
                .instance_alias()
                .to_owned();
            Some(alias)
        }
        None => None,
    };
    client
        .schedule_explanation(alias.as_deref(), true)
        .map_err(Failure::Runtime)
}

/// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_schedule`): the answer of `schedule`, the
/// explanation's JSON, within `budget`: whole without one; with one, its candidate rows cut
/// ([`cut_to_fit`]).
pub fn within_budget(mut answer: Value, budget: Option<&Budget<'_>>) -> Value {
    if let Some(budget) = budget {
        cut_to_fit(&mut answer, budget.fits);
    }
    answer
}

/// Cuts the fewest candidate rows, from the last row of the last entry backwards, after which
/// `fits` takes `answer`; each entry that lost rows is marked `candidates_truncated: true`.
/// Nothing else is cut: when `fits` takes no answer, every candidate row is cut and the answer is
/// left so, for the caller to refuse. Cutting a row more never makes the answer larger (a row is
/// larger than the mark its entry gains), so the search halves the range.
pub fn cut_to_fit(answer: &mut Value, fits: impl Fn(&Value) -> bool) {
    if fits(answer) {
        return;
    }
    let rows = answer
        .get("instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("candidates").and_then(Value::as_array))
        .map(Vec::len)
        .sum::<usize>();
    let all_cut = cut(answer, rows);
    if !fits(&all_cut) {
        *answer = all_cut;
        return;
    }
    // Cutting `low - 1` rows does not fit, cutting `high` does.
    let (mut low, mut high) = (1, rows);
    while low < high {
        let middle = usize::midpoint(low, high);
        if fits(&cut(answer, middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    *answer = cut(answer, high);
}

/// `answer` without its last `rows` candidate rows, counted from the last row of the last entry
/// backwards, each entry that lost one marked `candidates_truncated: true`.
fn cut(answer: &Value, rows: usize) -> Value {
    let mut shortened = answer.clone();
    let mut left = rows;
    let entries = shortened
        .get_mut("instances")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .rev();
    for entry in entries {
        if left == 0 {
            break;
        }
        let Some(members) = entry.as_object_mut() else {
            continue;
        };
        let Some(candidates) = members.get_mut("candidates").and_then(Value::as_array_mut) else {
            continue;
        };
        let taken = left.min(candidates.len());
        if taken == 0 {
            continue;
        }
        candidates.truncate(candidates.len() - taken);
        left -= taken;
        members.insert("candidates_truncated".to_owned(), json!(true));
    }
    shortened
}

/// The `not_running` row of each entry of `explanation`, by the entry's instance alias, verbatim:
/// the member `overview` adds to the instance row of that alias.
pub fn not_running_by_alias(explanation: &RuntimeScheduleExplanation) -> BTreeMap<&str, Value> {
    explanation
        .instances
        .iter()
        .map(|entry| (entry.instance_alias.as_str(), json!(entry.not_running)))
        .collect()
}

/// The deferred rows of a diagnosis: the rows listed and how many there are in the answer.
pub struct NotRun {
    /// Per entry of the answer, in its order, its first rows whose `state` is `deferred`, or
    /// `blocked` by a shared run limit (at most the bound), each the candidate row verbatim with
    /// its `instance_alias`.
    pub rows: Vec<Value>,
    /// Every deferred row of the answer, listed or not.
    pub total: usize,
}

/// `not_run` of a diagnosis from the two reads it takes: `explanation`, the ScheduleExplanation
/// read with candidates (of the diagnosed instance, or of every instance), and `facts`, the
/// RuntimeFactSnapshot whose `config.parameters.scheduling` holds the bound. A read that failed,
/// or a bound that cannot be read, is one warning each and leaves no `not_run`.
pub fn not_run(
    explanation: Result<RuntimeScheduleExplanation, RuntimeClientError>,
    facts: Result<RuntimeFactSnapshot, RuntimeClientError>,
    warnings: &mut Vec<Warning>,
) -> Option<NotRun> {
    let bound = match facts {
        Ok(facts) => diagnose_rows(&facts).map_err(Warning::Outcome),
        Err(error) => Err(Warning::Runtime(error)),
    };
    match (explanation.map_err(Warning::Runtime), bound) {
        (Ok(explanation), Ok(bound)) => Some(deferred_rows(&explanation, bound)),
        (explanation, bound) => {
            warnings.extend(explanation.err());
            warnings.extend(bound.err());
            None
        }
    }
}

/// The first `bound` rows of each entry whose `state` is `deferred`, or `blocked` with a `why` of
/// a shared run limit (`heavy_scene_budget_exhausted`, `heavy_scene_budget_deferred`,
/// `policy_concurrent_runs_deferred`), in the answer's order, each with its `instance_alias`
/// first; and how many such rows the answer holds.
fn deferred_rows(explanation: &RuntimeScheduleExplanation, bound: usize) -> NotRun {
    let mut rows = Vec::new();
    let mut total = 0;
    for entry in &explanation.instances {
        // Workflow #427-B follow-up (review L1): a row the shared run limits blocked at placement
        // is listed with the deferred ones, its `why` with its numbers.
        let deferred = entry.candidates.iter().filter(|row| {
            row.state == ScheduleCandidateState::Deferred
                || (row.state == ScheduleCandidateState::Blocked
                    && [
                        PolicyCode::HeavySceneBudgetExhausted,
                        PolicyCode::HeavySceneBudgetDeferred,
                        PolicyCode::PolicyConcurrentRunsDeferred,
                    ]
                    .into_iter()
                    .any(|code| row.why.is(code)))
        });
        for (index, row) in deferred.enumerate() {
            total += 1;
            if index < bound {
                let mut members = Map::new();
                members.insert("instance_alias".to_owned(), json!(entry.instance_alias));
                if let Value::Object(row) = json!(row) {
                    members.extend(row);
                }
                rows.push(Value::Object(members));
            }
        }
    }
    NotRun { rows, total }
}

/// FACT-PREFIX: the program fact that holds `scheduling.not_run.diagnose_rows`
/// (`config.parameters.scheduling`), the one key a diagnosis reads of the Runtime's facts.
pub fn diagnose_rows_fact_key() -> String {
    config_parameters_fact_key(config_parameter_section(DIAGNOSE_ROWS_KEY))
}

/// The value of `scheduling.not_run.diagnose_rows` in the program fact
/// `config.parameters.scheduling` (one row `{key, value, source, settable}` per parameter of the
/// section, as the Runtime records the configuration in effect). A snapshot without the record
/// or the row is `config_facts_missing`; a record that is no row list, or a row whose value is no
/// integer of `0..=4294967295`, does not read back (`invalid_fact_snapshot_record`).
pub fn diagnose_rows(facts: &RuntimeFactSnapshot) -> Result<usize, Outcome> {
    let missing = || Outcome::new(ActingctlCode::ConfigFactsMissing);
    let unreadable = || Outcome::new(SanitizationCode::InvalidFactSnapshotRecord);
    let key = diagnose_rows_fact_key();
    let record = facts
        .records
        .iter()
        .find(|record| record.scope == RuntimeFactScope::Runtime && record.key == key)
        .ok_or_else(missing)?;
    let FactValue::RecordList(rows) = &record.value else {
        return Err(unreadable());
    };
    let row = rows
        .iter()
        .find(|row| {
            matches!(row.get("key"), Some(FactScalar::String(name)) if name == DIAGNOSE_ROWS_KEY)
        })
        .ok_or_else(missing)?;
    match row.get("value") {
        Some(FactScalar::Integer(value)) => u32::try_from(*value)
            .ok()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(unreadable),
        _ => Err(unreadable()),
    }
}

// Workflow #427-B follow-up (review L1; `contracts/scheduling/README.md`, "Shared run limits"): a
// diagnosis's `not_run` lists, beside the deferred rows, a row whose state is `blocked` and whose
// `why` is a shared run limit, with its numbers; a row blocked by its own trigger stays out.
// Workflow #434 LAB-7: moved here from actingctl's MCP tests (`gate_427b`), which left with
// actingctl; the rows are [`deferred_rows`]', which the Lab's diagnose row lists on the command
// line and through MCP alike.
#[cfg(test)]
mod k427b_tests {
    use super::deferred_rows;
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        RuntimeScheduleExplanation, ScheduleCandidateEligibility, ScheduleCandidateState,
        ScheduleExplanationCandidate, ScheduleExplanationInstance, ScheduleExplanationNotRunning,
    };
    use actingcommand_policy::PolicyCode;
    use serde_json::{Value, json};

    const EVALUATED_AT: u64 = 1_700_042_460_000;

    /// A shared run limit's reason with its numbers: `used` of `limit`, `admitted` and `chosen`.
    fn slot_outcome(code: PolicyCode, admitted: u16, chosen: u16, limit: u16) -> Outcome {
        Outcome::new(code)
            .used(admitted + chosen)
            .limit_count(limit)
            .admitted_count(admitted)
            .round_selected_count(chosen)
    }

    /// A due row deferred with `why`.
    fn deferred(task_id: &str, why: Outcome) -> ScheduleExplanationCandidate {
        ScheduleExplanationCandidate {
            task_id: task_id.to_owned(),
            state: ScheduleCandidateState::Deferred,
            eligibility: ScheduleCandidateEligibility::True,
            reasons: vec![
                Outcome::relayed("task_eligible").code().clone(),
                why.code().clone(),
            ],
            why,
            reasons_omitted: None,
            next_wake_unix_ms: None,
            since_unix_ms: EVALUATED_AT,
            expected_runtime_ms: None,
            expected_runtime_source: None,
        }
    }

    fn values(used: i64, limit: i64, admitted: i64, chosen: i64) -> Value {
        json!({
            "used": used,
            "limit_count": limit,
            "admitted_count": admitted,
            "round_selected_count": chosen,
        })
    }

    #[test]
    fn gate_427b_diagnose_lists_a_row_the_shared_run_limits_blocked_with_its_numbers() {
        // Both heavy-scene slots of the host are taken by dispatches admitted or running: the
        // heavy candidate is blocked at placement, 2 of 2, none chosen in the round. The other
        // row waits for its own trigger.
        let exhausted = ScheduleExplanationCandidate {
            state: ScheduleCandidateState::Blocked,
            ..deferred(
                "fixture.heavy",
                slot_outcome(PolicyCode::HeavySceneBudgetExhausted, 2, 0, 2),
            )
        };
        let waiting = ScheduleExplanationCandidate {
            task_id: "fixture.later".to_owned(),
            state: ScheduleCandidateState::Blocked,
            eligibility: ScheduleCandidateEligibility::False,
            why: Outcome::relayed("trigger_false"),
            reasons: vec![Outcome::relayed("trigger_false").code().clone()],
            reasons_omitted: None,
            next_wake_unix_ms: Some(EVALUATED_AT + 3_600_000),
            since_unix_ms: EVALUATED_AT,
            expected_runtime_ms: None,
            expected_runtime_source: None,
        };
        let explanation = RuntimeScheduleExplanation {
            evaluated_at_unix_ms: Some(EVALUATED_AT),
            catalog_hash: Some(format!("sha256:{}", "0".repeat(64))),
            instances: vec![ScheduleExplanationInstance {
                instance_alias: "neutral.third".to_owned(),
                next_wake_unix_ms: Some(EVALUATED_AT + 3_600_000),
                selected: None,
                not_running: ScheduleExplanationNotRunning {
                    task_id: Some(exhausted.task_id.clone()),
                    why: exhausted.why.clone(),
                    next_wake_unix_ms: None,
                    since_unix_ms: EVALUATED_AT,
                },
                candidates_total: 2,
                candidates: vec![exhausted, waiting],
            }],
            paused_tasks: None,
        };
        assert_eq!(explanation.validate(), Ok(()), "setup: a valid answer");

        let listed = deferred_rows(&explanation, 10);
        assert_eq!(listed.total, 1, "the trigger's row stays out");
        let [row] = listed.rows.as_slice() else {
            panic!("one row listed: {:?}", listed.rows);
        };
        assert_eq!(row["instance_alias"], json!("neutral.third"), "{row}");
        assert_eq!(row["task_id"], json!("fixture.heavy"), "{row}");
        assert_eq!(row["state"], json!("blocked"), "{row}");
        assert_eq!(
            row["why"]["code"],
            json!("heavy_scene_budget_exhausted"),
            "{row}"
        );
        assert_eq!(row["why"]["values"], values(2, 2, 2, 0), "{row}");
    }
}
