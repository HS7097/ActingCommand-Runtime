// SPDX-License-Identifier: AGPL-3.0-only

//! LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; the coordinator's ruling A1 to A7, not
//! the owner's words): a block of a `linear_steps` task's step plan that is gone through again from
//! its start when a round of it did not take. The entry task declares one `again`: its block is the
//! operations from `first` to `last` in plan order, and the block's page P is `first`'s page, the
//! page the screen is back on when a round of the block did nothing. The recorded chain is
//! unchanged: `again` only sends the cursor back to `first`.
//!
//! - **A round that did not take** (ruling A2). A step of the block that leaves another page awaits
//!   P after its own candidates, by the same judgement of its arrival: P passing ends the round. A
//!   step of the block that leaves P (pressed, the screen is on P anyway) awaits its own candidates
//!   alone; where they do not pass, one again decision awaits its gate first and P after it, as a
//!   retry decision awaits its gate and its own page: P passing ends the round. Once `last`'s
//!   destination passed the round took, and nothing after it awaits P.
//! - **After a round that did not take** (ruling A3). With rounds left the run writes one info row
//!   of its diagnostics (`contained_task_again_round_not_taken`: the step after which P passed, P,
//!   the round's number and `at_most`), waits `settle_ms`, then awaits P within the step timeout
//!   by the entry's wait (fix round 1: loading frames and shared interrupt pages as there; none
//!   passing is `contained_task_page_unknown`) and goes on at `first`, whose guard judges the frame
//!   P passed on. The round confirms no resource adjustment. The rounds are `at_most` for every
//!   run, a policy dispatch's too.
//! - **No round took** (ruling A4): the run fails with `contained_task_again_rounds_exhausted`
//!   (warning, class `none`), the same values with `at_most` rounds; nothing changed on the screen.
//! - **Admission** (ruling A5), [`TaskAgain::admit`]: refused before `PackageAdmitted`, each rule
//!   with its reason.

use super::linear::{LinearEffect, LinearFrom, LinearStep, OptionalRun};
use crate::codes::ExecutionKernelCode;
use crate::contained_task::{ContainedTaskError, TaskOperation};
use actingcommand_contract::ResourceAdjustmentDeclaration;
use actingcommand_contract::outcome::{Code, Outcome};
use serde::Deserialize;
use std::ops::RangeInclusive;
use std::time::Duration;

/// The task member that declares a step plan's `again`.
pub(in crate::contained_task) const AGAIN_MEMBER: &str = "again";

/// The word of a package with `again` where it may not be used: no prerequisite, return-home,
/// entry recovery, startup or recognition package.
pub(in crate::contained_task) const LINEAR_AGAIN: &str = "linear_again";

/// The rounds `at_most` may ask for (ruling A1); the declaration gate holds the same range.
const AGAIN_ROUNDS: RangeInclusive<u32> = 2..=10;

/// The longest `settle_ms` (ruling A1); the declaration gate holds the same bound.
const MAX_AGAIN_SETTLE_MS: u64 = 60_000;

/// A task's `again`, as the package writes it; the declaration gate holds its form, linear
/// admission its ids, pages and bounds ([`TaskAgain::admit`]).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::contained_task) struct TaskAgain {
    first: String,
    last: String,
    at_most: u32,
    settle_ms: u64,
}

/// An admitted `again`: the indexes of its first and last operations, its page P (the detector
/// page `first` leaves), its rounds and its settle.
pub(super) struct LinearAgain {
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) page: String,
    pub(super) at_most: u32,
    pub(super) settle: Duration,
}

impl LinearAgain {
    /// Whether operation `index` is one of the block's.
    pub(super) fn holds(&self, index: usize) -> bool {
        (self.first..=self.last).contains(&index)
    }
}

impl TaskAgain {
    /// The indexes of `first` and `last` among `operations`, when both name one.
    fn positions(&self, operations: &[TaskOperation]) -> Option<(usize, usize)> {
        let position = |id: &str| operations.iter().position(|operation| operation.id == id);
        Some((position(&self.first)?, position(&self.last)?))
    }

    /// The most operations a run of a plan of `operations` with this `again` dispatches: each one
    /// once, and the block's again in every round after the first, as a loop's bound is counted.
    /// `None` where the ids name no block (admission refuses it).
    pub(in crate::contained_task) fn step_bound(
        &self,
        operations: &[TaskOperation],
    ) -> Option<u64> {
        let (first, last) = self.positions(operations)?;
        let block = u64::try_from(last.checked_sub(first)?)
            .ok()?
            .checked_add(1)?;
        let count = u64::try_from(operations.len()).ok()?;
        let again = u64::from(self.at_most.checked_sub(1)?).checked_mul(block)?;
        count.checked_add(again)
    }

    /// Linear admission of `again` over the plan's `steps` and their runs of optional operations
    /// (`runs`), with the task's resource adjustments (`adjustments`), whether the task declares a
    /// loop (`looped`), its resolved target page (`target`) and its task timeout
    /// (`task_timeout_ms`): a refusal is a
    /// `contained_task_linear_invalid` with its reason and, where one is at fault, the operation,
    /// built by `invalid`, the step plan's own refusal. In this order: `again_bounds` (`first` and
    /// `last` name operations, `first` not after `last`), `again_page` (P, `first`'s page, is no
    /// `any` and not the target page), `again_last` (`last` does not arrive on P), `again_member`
    /// (no application step, no list reading, no select step that declares `on_empty`, (Workflow
    /// #501 S3) no external step and (Workflow #463 SELECT-STAY) no select step that stays on its
    /// page in the block), `again_optional` (no optional step in the block, nor right after `last`),
    /// `again_retry` (a step of the block that leaves P declares no retry), `again_transition` (a
    /// step of the block that leaves another page declares no intermediate page), `again_loading`
    /// (nor names P among its confirmation's loading pages), `again_spend` (no resource adjustment
    /// names a step of the block but `last`), `again_loop` (no `loop` beside it), `again_rounds`
    /// (`at_most` from 2 to 10, and the step bound within the 1000 steps a run may execute) and
    /// `again_settle` (`settle_ms` at most 60000, and below the task timeout, as a retry's interval
    /// is held to it: a settle that long would end the run at its first round not taken).
    pub(super) fn admit(
        &self,
        operations: &[TaskOperation],
        (steps, runs): (&[LinearStep], &[OptionalRun]),
        (adjustments, looped): (&[ResourceAdjustmentDeclaration], bool),
        (target, task_timeout_ms): (&str, u64),
        invalid: impl Fn(&'static str, Option<&TaskOperation>) -> ContainedTaskError,
    ) -> Result<LinearAgain, ContainedTaskError> {
        let Some((first, last)) = self
            .positions(operations)
            .filter(|(first, last)| first <= last)
        else {
            return Err(invalid("again_bounds", None));
        };
        let page = match &steps[first].from {
            LinearFrom::Page(page) if page != target => page.clone(),
            _ => return Err(invalid("again_page", Some(&operations[first]))),
        };
        if steps[last].to == page {
            return Err(invalid("again_last", Some(&operations[last])));
        }
        let block = first..=last;
        // Workflow #501 S3 (K3): nor an external step. Workflow #463 SELECT-STAY: nor a select step
        // that stays on its page, on any page of the block, as a loop's body holds none: a round
        // that did not take goes through the block again on a page that still shows the round's
        // choices, where its tap would take one out or choose another, and `last` would confirm
        // them.
        if let Some(member) = block.clone().find(|index| {
            matches!(
                steps[*index].effect,
                LinearEffect::Application(_) | LinearEffect::ReadList | LinearEffect::External
            ) || operations[*index].on_empty_key().is_some()
                || steps[*index].select_stays()
        }) {
            return Err(invalid("again_member", Some(&operations[member])));
        }
        // The step after `last` too: optional, it would make `last`'s arrival a run's candidates.
        if let Some(optional) = (first..=last + 1)
            .filter(|index| *index < steps.len())
            .find(|index| steps[*index].optional.is_some())
        {
            return Err(invalid("again_optional", Some(&operations[optional])));
        }
        // Admission of the runs keeps every run out of the block once no step of it is optional;
        // this holds it should a run ever reach into it otherwise.
        if let Some(run) = runs
            .iter()
            .find(|run| run.members.iter().any(|member| block.contains(member)))
        {
            return Err(invalid(
                "again_optional",
                run.members.first().map(|member| &operations[*member]),
            ));
        }
        let leaves_page =
            |index: usize| matches!(&steps[index].from, LinearFrom::Page(from) if *from == page);
        if let Some(retried) = block.clone().find(|index| {
            let operation = &operations[*index];
            leaves_page(*index)
                && (operation.retryable.is_some()
                    || operation.max_attempts.is_some()
                    || operation.retry_interval_ms.is_some())
        }) {
            return Err(invalid("again_retry", Some(&operations[retried])));
        }
        if let Some(intermediate) = block
            .clone()
            .find(|index| !leaves_page(*index) && steps[*index].declares_page_transition())
        {
            return Err(invalid("again_transition", Some(&operations[intermediate])));
        }
        if let Some(loading) = block
            .clone()
            .find(|index| !leaves_page(*index) && steps[*index].adds_loading_page(&page))
        {
            return Err(invalid("again_loading", Some(&operations[loading])));
        }
        if let Some(spending) = block.clone().find(|index| {
            *index != last
                && adjustments
                    .iter()
                    .any(|adjustment| adjustment.operation_id == operations[*index].id)
        }) {
            return Err(invalid("again_spend", Some(&operations[spending])));
        }
        if looped {
            return Err(invalid("again_loop", None));
        }
        if !AGAIN_ROUNDS.contains(&self.at_most)
            || self
                .step_bound(operations)
                .is_none_or(|bound| bound > crate::MAX_GATED_STEPS)
        {
            return Err(invalid("again_rounds", None));
        }
        if self.settle_ms > MAX_AGAIN_SETTLE_MS || self.settle_ms >= task_timeout_ms {
            return Err(invalid("again_settle", None));
        }
        Ok(LinearAgain {
            first,
            last,
            page,
            at_most: self.at_most,
            settle: Duration::from_millis(self.settle_ms),
        })
    }
}

/// The values of a round of `again` that came back to its page, or of the run's end once every
/// round did, as `code`: the step after which the page passed (`pack_operation_id`), the page as
/// the frame showed it (`page_id`), the round's number from 1, or the rounds made (`count`), and
/// `at_most` (`limit_count`).
pub(super) fn again_values(
    code: Code,
    operation: &TaskOperation,
    page: &str,
    round: u32,
    at_most: u32,
) -> Outcome {
    Outcome::new(code)
        .pack_operation_id(operation.id.as_str())
        .page_id(page)
        .count(round)
        .limit_count(at_most)
}

/// Ruling A4: the run's end once every round of `again` came back to its page, after
/// `operation` in the last of them: `contained_task_again_rounds_exhausted`, detail
/// `operation=<id>`, with [`again_values`].
pub(super) fn rounds_exhausted(
    operation: &TaskOperation,
    page: &str,
    at_most: u32,
) -> ContainedTaskError {
    let code = ExecutionKernelCode::ContainedTaskAgainRoundsExhausted.code();
    ContainedTaskError::with_detail(code, format!("operation={}", operation.id))
        .with_values(again_values(code, operation, page, at_most, at_most))
}
