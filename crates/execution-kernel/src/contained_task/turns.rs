// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 5;
//! `contracts/resource-readings.md`, "Bookings", *Counting*): how a package makes the turns its run is
//! told to make, read from its admitted task alone, so that a run's end can tell whether the
//! confirmations of its operations count them ([`PreparedContainedTask::turns`]).
//!
//! What a dispatch tells its run of its turns is `session.dispatch.schedule.run_cap` and
//! `spend_bounded`. A package takes them, or a number from elsewhere, in these places alone:
//!
//! - **One after another**, each turn finishing its operations again, so each one is confirmed: the
//!   rounds of a bounded loop (`loop`), and the designated effects whose cap is read from a fact
//!   (`max_repeats: {"fact_key"}`).
//! - **On one page, confirmed once** whatever the number: a press step whose count is read from a
//!   fact or that presses the dialog's maximum (`presses`); a select step whose policy reads a value
//!   of the dispatch, which may choose how many as well as which; an external step whose arguments
//!   carry a variable.
//!
//! What cannot be told from the package counts as the second: a select step's value of the dispatch is
//! never read further. A constant (a press count, a cap) is part of what one run does.

use super::linear_loop::{RUN_CAP_KEY, SPEND_BOUNDED_KEY};
use super::remedies::RUN_PARAMETERS_KEY_PREFIX;
use super::{PreparedContainedTask, TaskOperation, TaskProgram};
use actingcommand_contract::{PackageVariable, VariableKind};
use actingcommand_selection_policy::ValueType;
use std::collections::BTreeSet;

/// How a package makes the turns of its run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnUse {
    /// Nothing of the package takes a number of turns: its run is one turn.
    OneRun,
    /// The run makes its turns one after another, and each turn finishes each of `operations` once.
    OneByOne { operations: BTreeSet<String> },
    /// The number is set on one page and confirmed once, or the package does not tell.
    OnOnePage,
}

/// How a package makes the turns of its run, and whether what the run is told of its turns is all
/// that says how many there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageTurns {
    pub turns: TurnUse,
    /// A value other than the dispatch's `run_cap` and `spend_bounded` gives a number too (an
    /// `integer` variable, an amount the dispatch hands, a stored fact): a run told to make one turn
    /// may make more.
    pub told_elsewhere: bool,
}

impl PreparedContainedTask {
    /// Workflow #522 BOOK-B4b-1: how the package makes the turns of its run.
    pub fn turns(&self) -> PackageTurns {
        self.program.turns(&self.control.variables)
    }
}

impl TaskProgram {
    /// [`PreparedContainedTask::turns`] of the task of a package that declares `variables`.
    pub(super) fn turns(&self, variables: &[PackageVariable]) -> PackageTurns {
        let on_one_page = self
            .operations
            .iter()
            .flat_map(|operation| numbers_on_its_page(operation, variables))
            .collect::<Vec<_>>();
        if !on_one_page.is_empty() {
            return PackageTurns {
                turns: TurnUse::OnOnePage,
                told_elsewhere: on_one_page.contains(&true),
            };
        }
        if let Some(rounds) = &self.linear_loop {
            // Admission refuses a loop whose ids name no body: it then has no operation here.
            let operations = rounds
                .body_indexes(&self.operations)
                .map(|body| {
                    self.operations[body]
                        .iter()
                        .map(|operation| operation.id.clone())
                        .collect()
                })
                .unwrap_or_default();
            return PackageTurns {
                turns: TurnUse::OneByOne { operations },
                told_elsewhere: false,
            };
        }
        let capped = self
            .scheduling_outcome
            .iter()
            .filter_map(|declaration| declaration.designated_effects())
            .flatten()
            .filter_map(|effect| Some((effect.operation_id(), effect.cap_fact_key()?)))
            .collect::<Vec<_>>();
        if capped.is_empty() {
            return PackageTurns {
                turns: TurnUse::OneRun,
                told_elsewhere: false,
            };
        }
        PackageTurns {
            turns: TurnUse::OneByOne {
                operations: capped
                    .iter()
                    .map(|(operation_id, _)| (*operation_id).to_owned())
                    .collect(),
            },
            told_elsewhere: capped.iter().any(|(_, fact_key)| !tells_turns(fact_key)),
        }
    }
}

/// Whether `fact_key` is one of the two values a dispatch tells its run its turns by.
fn tells_turns(fact_key: &str) -> bool {
    fact_key == RUN_CAP_KEY || fact_key == SPEND_BOUNDED_KEY
}

/// Each value that may set how many turns `operation` makes on its one page: `true` when it is
/// another than those that tell the run its turns ([`PackageTurns::told_elsewhere`]).
fn numbers_on_its_page(operation: &TaskOperation, variables: &[PackageVariable]) -> Vec<bool> {
    let mut numbers = Vec::new();
    if let Some(presses) = &operation.presses {
        if let Some(fact_key) = presses.fact_key() {
            numbers.push(!tells_turns(fact_key));
        } else if presses.asks_maximum() {
            // Pressed only by a run told that nothing bounds its spending, or by one no policy
            // dispatched.
            numbers.push(false);
        }
    }
    if let Some(select) = operation.prepared_select.as_deref() {
        numbers.extend(
            select
                .policy()
                .facts
                .iter()
                .filter(|fact| fact.fact_key.starts_with(RUN_PARAMETERS_KEY_PREFIX))
                // A number that is not the turns told may be one all the same; a name or a list of
                // names chooses which, or a multiplier by its name.
                .map(|fact| {
                    !tells_turns(&fact.fact_key) && matches!(fact.value_type, ValueType::Integer)
                }),
        );
    }
    if let Some(external) = &operation.external {
        numbers.extend(external.variables().map(|name| {
            variables
                .iter()
                .find(|variable| variable.name == name)
                .is_none_or(|variable| matches!(variable.kind, VariableKind::Integer { .. }))
        }));
    }
    numbers
}
