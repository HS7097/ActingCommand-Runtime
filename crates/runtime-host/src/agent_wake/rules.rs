// SPDX-License-Identifier: AGPL-3.0-only

//! The rules of an automatic wake (Workflow #432 AGT-2; `contracts/agent-wake.md`, "Rules and
//! guards"): which candidate a rule matches, and which wakes one instance's burst of candidates
//! makes. Pure: the worker hands the section's rules and the burst.
//!
//! A rule matches a candidate of one of its `kinds`, on an instance its `instances` covers; a
//! `run_failed` candidate also needs its code in the rule's `codes` (no list, no wake). A burst
//! makes at most one wake per channel: of the rules that send to a channel, the one whose matched
//! candidate is the strongest (`ladder_exhausted` before `instance_fenced` before `run_failed`;
//! the earlier one on a tie; the rule written first on a tie of both), and every other candidate
//! of the burst is listed as related.
//!
//! Since 0.12.205 a candidate may be a `storage_low` or one of what went wrong: none needs a code in
//! the rule's `codes`, each is weaker than the three above and as strong as the others, and a matter
//! of the Runtime itself ([`of_the_runtime`]) is every rule's that names its kind, whatever the rule's
//! `instances` covers.

use crate::codes::HostCode;
use actingcommand_runtime_config::agent_wake::{
    KIND_INSTANCE_FENCED, KIND_LADDER_EXHAUSTED, KIND_RUN_FAILED, KIND_STORAGE_LOW, WakeInstances,
    WakeRule,
};

/// Whether a candidate of `kind` and code `spelling` is a matter of the Runtime itself, which no
/// instance has alone: its start, its disk gate, the room left for what it stores, or policy
/// evaluations that wait for a person.
fn of_the_runtime(kind: &str, spelling: &str) -> bool {
    use actingcommand_runtime_config::agent_wake::{KIND_DISK_GATE_CLOSED, KIND_RUNTIME_STARTED};
    matches!(
        kind,
        KIND_DISK_GATE_CLOSED | KIND_RUNTIME_STARTED | KIND_STORAGE_LOW
    ) || spelling == HostCode::PolicyEvaluationAwaitingPerson.as_str()
}

/// How strong a kind is when one instance's candidates are coalesced: the stronger one wakes.
pub(crate) fn strength(kind: &str) -> u8 {
    match kind {
        KIND_LADDER_EXHAUSTED => 3,
        KIND_INSTANCE_FENCED => 2,
        KIND_RUN_FAILED => 1,
        _ => 0,
    }
}

/// Whether `rule` matches a candidate of `kind` and code `spelling` on the instance `alias`.
pub(crate) fn matches(rule: &WakeRule, kind: &str, spelling: &str, alias: Option<&str>) -> bool {
    let covered = match &rule.instances {
        _ if of_the_runtime(kind, spelling) => true,
        WakeInstances::All => true,
        WakeInstances::Listed(aliases) => {
            alias.is_some_and(|alias| aliases.iter().any(|listed| listed == alias))
        }
    };
    covered
        && rule.kinds.iter().any(|listed| listed == kind)
        && (kind != KIND_RUN_FAILED || rule.codes.iter().any(|listed| listed == spelling))
}

/// One wake of a burst: the index of its rule and of its candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) rule: usize,
    pub(crate) candidate: usize,
}

/// The channels of the rules that match a candidate of one instance's burst, each once, in the order
/// of those rules. `candidates` is each candidate's kind and code in the order they were committed.
pub(crate) fn channels<'a>(
    rules: &'a [WakeRule],
    candidates: &[(&str, &str)],
    alias: Option<&str>,
) -> Vec<&'a str> {
    let mut channels: Vec<&'a str> = Vec::new();
    for rule in rules {
        let channel = rule.to.as_str();
        let matched = candidates
            .iter()
            .any(|(kind, spelling)| matches(rule, kind, spelling, alias));
        if matched && !channels.contains(&channel) {
            channels.push(channel);
        }
    }
    channels
}

/// The one wake of one instance's burst for `channel` (module doc), `candidates` being as
/// [`channels`] takes them. `held` says whether a guard holds the wake a rule would make of a
/// candidate it matches. Such a one is left out before the strongest is chosen (since 0.12.205), so it
/// takes no other candidate of the burst with it.
pub(crate) fn choose(
    rules: &[WakeRule],
    channel: &str,
    candidates: &[(&str, &str)],
    alias: Option<&str>,
    mut held: impl FnMut(Choice) -> bool,
) -> Option<Choice> {
    let mut chosen: Option<Choice> = None;
    let sending = rules
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.to == channel);
    for (rule_index, rule) in sending {
        for (candidate_index, (kind, spelling)) in candidates.iter().enumerate() {
            let choice = Choice {
                rule: rule_index,
                candidate: candidate_index,
            };
            if !matches(rule, kind, spelling, alias) || held(choice) {
                continue;
            }
            // On a tie the rule written first stands, and of one rule the earlier candidate.
            let stronger = chosen
                .is_none_or(|earlier| strength(kind) > strength(candidates[earlier.candidate].0));
            if stronger {
                chosen = Some(choice);
            }
        }
    }
    chosen
}
