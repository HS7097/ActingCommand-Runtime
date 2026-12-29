// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 5;
//! `contracts/resource-readings.md`, "Bookings", *Counting*): how a package makes the turns its run is
//! told to make, read from its admitted task alone, so that a run's end can tell whether the
//! confirmations of its operations count them ([`PreparedContainedTask::turns`]).
//!
//! What a dispatch tells its run of its turns is `session.dispatch.schedule.run_cap` and
//! `spend_bounded`. A package takes these two in these places:
//!
//! - **One after another**, each turn finishing its operations again, so each one is confirmed: the
//!   rounds of a bounded loop (`loop`), and the designated effects whose cap is read from a fact
//!   (`max_repeats: {"fact_key"}`).
//! - **On one page, confirmed once** whatever the number: a press step whose count is read from a
//!   fact or that presses the dialog's maximum (`presses`); a select step whose policy reads one of
//!   the two, which may choose how many as well as which.
//!
//! Every other value a step goes by may set a number of turns as well, whatever its type: a name
//! chooses which, or a multiplier by its name (fix round 1). It is taken for one that does, and what
//! the run is told of its turns then says nothing of how many it made
//! ([`PackageTurns::told_elsewhere`]):
//!
//! - any other value of the dispatch, wherever the package reads it: a variable, a capability's
//!   parameter or another schedule value, read by a press count, a cap, a select step's policy or the
//!   page its scan seeks;
//! - a fact of the store a press count or a select step's policy reads (or a round's own reading in
//!   its place);
//! - an external step, with a variable or without one: what its runner does is not in the package.
//!
//! A select step that goes by its frame and the constants of its policy alone takes none, and a
//! constant press count is part of what one run does. A constant cap above 1 is not: the run does the
//! operation at most that often ([`PackageTurns::repeats`]).

use super::linear_loop::{RUN_CAP_KEY, SPEND_BOUNDED_KEY};
use super::remedies::RUN_PARAMETERS_KEY_PREFIX;
use super::scan::ScanDeclaration;
use super::selection::TaskSelect;
use super::{PreparedContainedTask, TaskOperation, TaskProgram};
use actingcommand_contract::{DesignatedEffectRepeats, ResourceBookingDeclaration};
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
    /// A value other than the dispatch's `run_cap` and `spend_bounded` may give a number too (a
    /// variable of any type, another value of the dispatch, a stored fact, what an external step's
    /// runner does): a run told to make one turn may make more.
    pub told_elsewhere: bool,
    /// Fix round 1: a constant above 1 caps how often the run does one of its operations (a
    /// designated effect's `max_repeats`, an operation's `max_runs`). Each time is confirmed, but how
    /// often one run did it is not known from the package.
    pub repeats: bool,
}

/// Workflow #522 BOOK-B4b-1 (`contracts/resource-readings.md`, "Bookings", *Counting*):
/// what a booking can count. The host supplies the actual dispatch's limit; the Lab checks
/// both possibilities on the same admitted package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CountedTurns {
    /// The run made one turn: every booking counts it.
    #[default]
    Every,
    /// It made one turn, in which it may have done an operation several times, up to a constant
    /// cap ([`PackageTurns::repeats`]): each confirmation counts, but the run itself does not.
    Confirmed,
    /// It may have made several, one after another: a booking counted on one of these operations,
    /// which each turn finishes once, counts them; no other does.
    By(BTreeSet<String>),
    /// How many it made cannot be told.
    Unknown,
}

impl CountedTurns {
    /// `one_turn` is true only for a policy dispatch that tells the run to make one turn.
    pub fn of(package: &PackageTurns, one_turn: bool) -> Self {
        let one_run = if package.repeats {
            Self::Confirmed
        } else {
            Self::Every
        };
        match &package.turns {
            TurnUse::OneRun => one_run,
            _ if one_turn && !package.told_elsewhere => one_run,
            TurnUse::OneByOne { operations } => Self::By(operations.clone()),
            TurnUse::OnOnePage => Self::Unknown,
        }
    }

    /// Whether `booking` counts every turn the run made.
    pub fn counts(&self, booking: &ResourceBookingDeclaration) -> bool {
        match self {
            Self::Every => true,
            Self::Confirmed => booking.operation_id().is_some(),
            Self::By(operations) => booking
                .operation_id()
                .is_some_and(|counted| operations.contains(counted)),
            Self::Unknown => false,
        }
    }
}

impl PreparedContainedTask {
    /// Workflow #522 BOOK-B4b-1: how the package makes the turns of its run.
    pub fn turns(&self) -> PackageTurns {
        self.program.turns()
    }

    /// Workflow #522 BOOK-B4b-4a (since 0.12.198): whether the package has a select step. What one
    /// picks by its frame, or by a shared table, which only a select step's policy reads and which is
    /// no part of the package's content, may set how many turns a run makes, though the package makes
    /// one turn by all that [`Self::turns`] says.
    pub fn chooses(&self) -> bool {
        self.program.chooses()
    }
}

impl TaskProgram {
    /// [`PreparedContainedTask::chooses`] of the task.
    pub(super) fn chooses(&self) -> bool {
        self.operations
            .iter()
            .any(|operation| operation.select.is_some())
    }

    /// [`PreparedContainedTask::turns`] of the task.
    pub(super) fn turns(&self) -> PackageTurns {
        let effects = self
            .scheduling_outcome
            .iter()
            .filter_map(|declaration| declaration.designated_effects())
            .flatten()
            .collect::<Vec<_>>();
        let repeats = effects.iter().any(|effect| {
            matches!(effect.max_repeats(), Some(DesignatedEffectRepeats::Constant(cap)) if *cap > 1)
        }) || self
            .operations
            .iter()
            .any(|operation| operation.max_runs.is_some_and(|runs| runs > 1));
        let capped = effects
            .iter()
            .filter_map(|effect| Some((effect.operation_id(), effect.cap_fact_key()?)))
            .collect::<Vec<_>>();
        let (turns, told_elsewhere) = self.turn_use(&capped);
        PackageTurns {
            turns,
            told_elsewhere,
            repeats,
        }
    }

    /// [`PackageTurns::turns`] and [`PackageTurns::told_elsewhere`] of the task, whose designated
    /// effects `capped` read their caps from a fact, each its operation and the fact's key.
    fn turn_use(&self, capped: &[(&str, &str)]) -> (TurnUse, bool) {
        let mut on_one_page = self
            .operations
            .iter()
            .flat_map(numbers_on_its_page)
            .collect::<Vec<_>>();
        if capped.iter().any(|(_, fact_key)| {
            fact_key.starts_with(RUN_PARAMETERS_KEY_PREFIX) && !tells_turns(fact_key)
        }) {
            // Each repeat is confirmed, but the cap is another value of the dispatch: a package that
            // reads one, wherever it does, is not told apart.
            on_one_page.push(true);
        }
        if !on_one_page.is_empty() {
            return (TurnUse::OnOnePage, on_one_page.contains(&true));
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
            return (TurnUse::OneByOne { operations }, false);
        }
        if capped.is_empty() {
            return (TurnUse::OneRun, false);
        }
        let operations = capped
            .iter()
            .map(|(operation_id, _)| (*operation_id).to_owned())
            .collect();
        (
            TurnUse::OneByOne { operations },
            capped.iter().any(|(_, fact_key)| !tells_turns(fact_key)),
        )
    }
}

/// Whether `fact_key` is one of the two values a dispatch tells its run its turns by.
fn tells_turns(fact_key: &str) -> bool {
    fact_key == RUN_CAP_KEY || fact_key == SPEND_BOUNDED_KEY
}

/// Each value that may set how many turns `operation` makes on its one page: `true` when it is
/// another than those that tell the run its turns ([`PackageTurns::told_elsewhere`]).
fn numbers_on_its_page(operation: &TaskOperation) -> Vec<bool> {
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
        // A policy declares every fact it reads; what it chooses by one may be how many.
        numbers.extend(
            select
                .policy()
                .facts
                .iter()
                .map(|fact| !tells_turns(&fact.fact_key)),
        );
    }
    let seeks_by_a_variable = operation
        .select
        .as_ref()
        .and_then(TaskSelect::scan)
        .is_some_and(ScanDeclaration::declares_seek);
    if seeks_by_a_variable || operation.external.is_some() {
        numbers.push(true);
    }
    numbers
}
