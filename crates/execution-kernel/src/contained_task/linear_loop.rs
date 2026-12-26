// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"; register §1.564; the
//! coordinator's rulings in the work order of board #506): a bounded loop of a `linear_steps`
//! task's step plan. The entry task declares one `loop`: its body is the operations from `first` to
//! `last` in plan order, which leaves the loop page (`first`'s page) and comes back to it;
//! `rounds.at_most` bounds its rounds, `round_ms` is the time one round takes at the pacing factor
//! 1, and the optional `continue` names a target judged as a page graph's `when` is. The recorded
//! chain is unchanged: the loop only runs the body again, and every operation of every round is
//! dispatched as any operation is.
//!
//! - **The rounds in effect** ([`rounds_in_effect`], one function, decided once after `RunStarted`
//!   and before the first capture): a policy dispatch that carries `run_cap` makes the lesser of it
//!   and `at_most`; one whose spending nothing bounds (`spend_bounded` false) `at_most`; any other
//!   policy dispatch one round, the one run its evaluation judged; a run without a dispatch
//!   `at_most`. An absence is never read as permission.
//! - **A round** starts where the cursor reaches `first`. Its checks come in this order: the rounds
//!   made against the rounds in effect; from the second round on, the time left against
//!   `round_ms`, the lesser of the task's own budget and the run's time left where the run has one
//!   (fix round 1, the coordinator's ruling 5); then the round's condition on the frame `first`
//!   decides on (with an action gap, the fresh frame after it): `continue` when declared, then a
//!   select `first`'s own decision. A condition that holds goes on; one read and not holding ends
//!   the loop; any other answer fails the run before the round's first input
//!   (`contained_task_loop_condition_unresolved`), so an unread balance, an unrecognised page or a
//!   failed reading never means "go on".
//! - **What a round reads** (fix round 1, rulings 1, 3 and 4): its frame, and no stored fact but
//!   the dispatch's own values. Admission refuses a select `first` whose policy declares a fact
//!   outside the dispatch overlay (`loop_select_fact`, in the select steps' admission), whose
//!   value would be the one from before the run in every round after the first; a `first` that
//!   declares a retry (`loop_first_retry`), whose second attempt would press without the
//!   condition; and a `continue` of `absent` where the round has no positive reading of its frame,
//!   a select `first` or a guard on `first` (`loop_condition`).
//! - **Every end** goes to the operation after `last`, on the frame of the loop page it was decided
//!   on, and is written as an info row of the run's diagnostics: the condition not met, the rounds
//!   reached, the time short. Nothing persists between rounds but the run's own memory.
//!
//! Workflow #506 S2 (`contracts/linear-steps.md`, "What a round reads"; register §1.570; the
//! coordinator's rulings 1 to 7 in the work order of board #506): a loop whose `first` is a select
//! may name reading marks of the task on the loop page, `reads`. The select that opens a round
//! judges each named mark on the frame its layout is projected on, by the judgement the run's end
//! gives a mark's reading ([`judge_resource_reading`], one function), and every select of the body
//! decides that round with each mark's keys holding that reading in place of the store's record of
//! them ([`RoundReadings`]); a mark that gives no reading makes its keys unknown for the round,
//! never the store's older value. The round's readings are the run's memory: nothing stores or
//! publishes them (fix round 1: the round's row of the diagnostics records what was judged), and
//! the marks' own readings are handed off and published at the run's end as before. Admission
//! refuses a select of the body whose policy declares a stored fact no mark of `reads` publishes
//! (`loop_select_fact`, in the select steps' admission), and a `reads`
//! beside a `first` that is no select (`loop_reads_first`), an entry named twice
//! (`loop_reads_duplicate`), one that names no reading mark of the loop page (`loop_reads_mark`)
//! and one whose mark declares an agreement of frames (`loop_reads_agreement`), which one frame of
//! a round cannot give.
//!
//! Workflow #506 S2, fix round 1 (the coordinator's rulings 1 to 5 on the review of the first
//! round): `reads: null` is no `reads`, as the declaration gate reads it. What a round judged by is
//! on record before the round's first input: each frame the select that opens a round judges the
//! marks on is written as one row of the run's task diagnostics, as the loop's ends are
//! (`contained_task_loop_round_read`: the round's number, and for each key a mark of `reads`
//! publishes the mark, the key, and the value with its confidence or why it is unknown), so it
//! stands whether the round then selects, ends the loop or fails the run. Each of the three
//! refusals of an entry names it (`reading_id`). A round's entry for a reading is the run's end's
//! value of it ([`ResourceReadingValue::fact_value`]), read as a policy reads a stored record of it
//! ([`SelectionFactEntry::of_value`]).
//!
//! Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"; register §1.572; the
//! coordinator's rulings 1 to 9 in the work order of board #506): a press step may press the
//! control that sets a dialog's quantity to its maximum, `{"maximum": true}`. What the run was told
//! of the bound of its spending is read once, before its first capture, by S1's reading
//! ([`PreparedContainedTask::run_told`]), and judged by S1's one rule of the rounds' source
//! ([`RunTold::rounds_source`]), with or without a loop: a package without one has no rounds but
//! the same source. The maximum is pressed only where that source is `unbounded` (the dispatch told
//! `spend_bounded` false) or `requested` (a run without a dispatch); every other run of such a
//! package ends once its start is recorded, before any capture, input or effect intent, with
//! `contained_task_spend_unbounded_refused`, naming the step and the source
//! ([`PreparedContainedTask::refuse_maximum_press`]): the host asks before anything of its run
//! touches the device (an entry gate's first capture included), the kernel again after
//! `RunStarted`, before its own first capture.
//!
//! Workflow #482 LOOP-EMPTY (`contracts/linear-steps.md`, "A bounded loop", "A round"): a select
//! `first` may declare `on_empty`. Its `empty` decision with nothing unknown, in any round, then
//! ends the run on the loop page with that key, as any select step's empty end does, and no step
//! after the loop runs; without `on_empty` it is the loop's exit, as before. The rounds reached,
//! the time short and a `continue` that does not hold still end the loop and go on after it.

use super::designated_effects::CapUnknownReason;
use super::linear::{
    LinearEffect, LinearFrom, LinearPresses, LinearStep, OptionalRun, TaskPresses,
};
use super::readings::{ResourceReadingProblem, judge_resource_reading};
use crate::codes::{ExecutionKernelCode, RoundsSource};
use crate::contained_task::candidates::{TaskWhen, definitely_failed};
use crate::contained_task::{
    ContainedTaskError, ContainedTaskGuardEvaluation, ContainedTaskRunError, ContainedTaskRuntime,
    ContainedTaskTimingContext, PageObservation, PreparedContainedTask, ResourceReadingValue,
    TaskOperation, budget_now, target_evaluation_failure_code,
};
use actingcommand_contract::ResourceReadingDeclaration;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome, Record};
use actingcommand_selection_policy::{SelectionFactEntry, SelectionFactSnapshot, UnknownReason};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::time::{Duration, UNIX_EPOCH};

/// The task member that declares a step plan's loop.
pub(in crate::contained_task) const LOOP_MEMBER: &str = "loop";

/// The word of a package with a loop where it may not be used: no prerequisite, return-home,
/// entry recovery, startup or recognition package.
pub(in crate::contained_task) const LINEAR_LOOP: &str = "linear_loop";

/// The fact a policy dispatch hands its run as the turns its evaluation allows (SS-6).
pub(super) const RUN_CAP_KEY: &str = "session.dispatch.schedule.run_cap";

/// The fact a policy dispatch hands its run as whether its evaluation bounds the run's spending;
/// this build only reads it (slice S3 makes the evaluation hand it).
pub(super) const SPEND_BOUNDED_KEY: &str = "session.dispatch.schedule.spend_bounded";

/// A task's `loop`, as the package writes it; the declaration gate holds its form, linear
/// admission its ids, pages and bounds ([`TaskLoop::admit`]).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::contained_task) struct TaskLoop {
    first: String,
    last: String,
    rounds: TaskLoopRounds,
    round_ms: u64,
    #[serde(default, rename = "continue")]
    condition: Option<TaskWhen>,
    /// Workflow #506 S2: the ids of the reading marks a round reads for the selects of its body;
    /// none without `reads`. Fix round 1 (ruling 1): `reads: null` is none, as the declaration
    /// gate and the contract read it ([`Self::reads`]); the revision table counts the member's
    /// name whatever it holds.
    #[serde(default)]
    reads: Option<Vec<String>>,
}

/// A loop's `rounds`: `{"at_most": 1..=1000}`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskLoopRounds {
    at_most: u32,
}

/// An admitted loop: the indexes of its first and last operations, its bounds and its condition.
pub(super) struct LinearLoop {
    pub(super) first: usize,
    pub(super) last: usize,
    at_most: u32,
    round_ms: Duration,
    pub(super) condition: Option<TaskWhen>,
    /// Workflow #506 S2: the reading marks `reads` names, in its order; empty without `reads`.
    pub(super) reads: Vec<ResourceReadingDeclaration>,
}

/// The rounds a run of a loop makes, and which bound gave them.
#[derive(Clone, Copy)]
pub(super) struct LoopRounds {
    count: u32,
    source: RoundsSource,
}

/// Workflow #506 S4: what a run was told of the bound of its spending, read once after
/// `RunStarted` and before its first capture ([`PreparedContainedTask::run_told`], S1's reading):
/// whether a policy dispatched it and, for one that was, the `run_cap` and `spend_bounded` its
/// snapshot holds.
#[derive(Clone, Copy)]
pub(super) struct RunTold {
    policy_dispatch: bool,
    run_cap: Option<u32>,
    spend_bounded: Option<bool>,
}

impl RunTold {
    /// The rounds' source of the run (`contracts/linear-steps.md`, "A bounded loop", the table of
    /// the rounds in effect), S1's one rule, which [`rounds_in_effect`] and (Workflow #506 S4) a
    /// maximum press both read: a run without a dispatch `requested`; a policy dispatch that
    /// carries `run_cap` `run_cap`; else, where it carries `spend_bounded` false, `unbounded`;
    /// every other policy dispatch, `spend_bounded` true or absent, `one_run`. An absence is never
    /// read as permission.
    pub(super) fn rounds_source(self) -> RoundsSource {
        match (self.policy_dispatch, self.run_cap, self.spend_bounded) {
            (false, _, _) => RoundsSource::Requested,
            (true, Some(_), _) => RoundsSource::RunCap,
            (true, None, Some(false)) => RoundsSource::Unbounded,
            (true, None, _) => RoundsSource::OneRun,
        }
    }
}

/// What the step that opens a round judges on its decision frame: the loop's `continue`, when it
/// declares one, and the round's place, for the failure that names it.
#[derive(Clone, Copy)]
pub(super) struct RoundGate<'p> {
    pub(super) condition: Option<&'p TaskWhen>,
    pub(super) made: u32,
    pub(super) rounds: LoopRounds,
}

/// Workflow #506 S2: one key a mark of `reads` publishes, with what a policy reads for it this
/// round: the mark's reading of the round's frame, or why it gave none. Fix round 1 (ruling 2): with
/// the mark that publishes it, which the round's row names.
struct RoundRead {
    mark_id: String,
    fact_key: String,
    entry: SelectionFactEntry,
}

/// Workflow #506 S2: one round's readings, each key a mark of `reads` publishes, in the order of
/// `reads` and of each mark's keys. In the run's memory only: never stored or published; fix round
/// 1 (ruling 2): what a round judged by is written as the round's row of the run's diagnostics
/// ([`Self::row`]), and nowhere else.
pub(super) struct RoundReadings {
    reads: Vec<RoundRead>,
}

impl RoundReadings {
    /// The facts a select of the round decides with: each key the round read holds the round's
    /// entry for it in place of whatever `facts`, the snapshot of the store and the dispatch's
    /// values, held for it; every other key stays as it is.
    pub(super) fn overlay(&self, facts: &mut SelectionFactSnapshot) {
        for read in &self.reads {
            facts
                .facts
                .insert(read.fact_key.clone(), read.entry.clone());
        }
    }

    /// Workflow #506 S2, fix round 1 (ruling 2; `contracts/linear-steps.md`, "What a round
    /// reads"): the row of the run's diagnostics a frame the round judged these readings on is
    /// written as, `contained_task_loop_round_read`: the select that opens the round
    /// (`pack_operation_id`, `operation`), the page `frame` showed (`page_id`), the round's number
    /// (`count`, from 1), the frame's capture time (`observed_at_unix_ms`, where it is a Unix
    /// instant) and one record per key (`round_readings`): the mark (`reading_id`), the key
    /// (`fact_key`), and the value the policy is given (`reading_value`, its canonical JSON) with its
    /// confidence (`score_milli`), or the reason the key is unknown this round (`unknown_reason`,
    /// the word the policy is given). No text read, no region, no image.
    fn row(
        &self,
        (operation, frame): (&TaskOperation, &PageObservation),
        round: u32,
        observed_at_unix_ms: Option<u64>,
    ) -> Outcome {
        let records = self.reads.iter().map(|read| {
            let record = Record::new()
                .reading_id(read.mark_id.as_str())
                .fact_key(read.fact_key.as_str());
            match &read.entry {
                SelectionFactEntry::Published {
                    value,
                    confidence_milli,
                    ..
                } => {
                    let record = record.score_milli(*confidence_milli);
                    match serde_json::to_string(value) {
                        Ok(text) => record.reading_value(text),
                        Err(_) => record,
                    }
                }
                SelectionFactEntry::Unusable { reason } => {
                    record.unknown_reason(CapUnknownReason(*reason))
                }
                SelectionFactEntry::RecordList { .. } => {
                    record.unknown_reason(CapUnknownReason(UnknownReason::FactNotScalar))
                }
            }
        });
        let outcome = Outcome::new(ExecutionKernelCode::ContainedTaskLoopRoundRead.code())
            .pack_operation_id(operation.id.as_str())
            .page_id(frame.page_label.as_str())
            .count(round)
            .round_readings(records);
        match observed_at_unix_ms {
            Some(observed_at_unix_ms) => outcome.observed_at_unix_ms(observed_at_unix_ms),
            None => outcome,
        }
    }
}

/// Workflow #506 S2: what a step of the body of a loop that declares `reads` takes of its round:
/// the marks, and the round's readings (`slot`), which the select that opens the round judges and
/// every select of the body reads.
pub(super) struct RoundReads<'p, 'r> {
    marks: &'p [ResourceReadingDeclaration],
    slot: &'r mut Option<RoundReadings>,
}

impl<'p, 'r> RoundReads<'p, 'r> {
    pub(super) fn new(
        marks: &'p [ResourceReadingDeclaration],
        slot: &'r mut Option<RoundReadings>,
    ) -> Self {
        Self { marks, slot }
    }

    /// The round's readings a select of the body (`operation`) decides with. The select that opens
    /// the round (`opening`, its round's gate given) judges them first on `frame`, the frame its
    /// layout is projected on, in place of any it judged on an earlier frame; a later select of the
    /// round reads them as they are. `None` where no select of the round judged them, which
    /// admission rules out (`reads` stands only beside a select `first`, which opens every round).
    ///
    /// Fix round 1 (ruling 2): each judgement is written at once, before the select decides, as
    /// the round's row of the run's diagnostics ([`ContainedTaskRuntime::record_loop_round`],
    /// [`RoundReadings::row`]), so the row stands whether the round then selects, ends the loop or
    /// fails the run; a judgement on a later frame of the same attempt writes its own row. A
    /// failure to write it is the runtime's and ends the run there, before any input.
    pub(super) fn for_select<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
        prepared: &PreparedContainedTask,
        (operation, opening): (&TaskOperation, Option<RoundGate<'_>>),
        frame: &PageObservation,
    ) -> Result<Option<&RoundReadings>, ContainedTaskRunError<R::Error>> {
        if let Some(gate) = opening {
            let (readings, observed_at_unix_ms) = prepared.judge_round_readings(self.marks, frame);
            runtime
                .record_loop_round(readings.row(
                    (operation, frame),
                    gate.made.saturating_add(1),
                    observed_at_unix_ms,
                ))
                .map_err(ContainedTaskRunError::Boundary)?;
            *self.slot = Some(readings);
        }
        Ok(self.slot.as_ref())
    }
}

/// What a step of a loop's body takes of its round: the round's gate, for the step that opens it
/// (Workflow #506 S1), and (S2) the round's readings, for a step of the body of a loop that
/// declares `reads`.
pub(super) struct RoundStep<'p, 'r> {
    pub(super) gate: Option<RoundGate<'p>>,
    pub(super) reads: Option<RoundReads<'p, 'r>>,
}

impl TaskLoop {
    /// The id of the operation that opens each round.
    pub(in crate::contained_task) fn first(&self) -> &str {
        &self.first
    }

    /// The loop's `continue`, when it declares one.
    pub(in crate::contained_task) fn condition(&self) -> Option<&TaskWhen> {
        self.condition.as_ref()
    }

    /// Workflow #506 S2: the entries of `reads`, none where the loop has no `reads` or (fix round
    /// 1, ruling 1) `reads: null`.
    fn reads(&self) -> &[String] {
        self.reads.as_deref().unwrap_or_default()
    }

    /// The indexes of `first` and `last` among `operations`, when both name one.
    fn positions(&self, operations: &[TaskOperation]) -> Option<(usize, usize)> {
        let position = |id: &str| operations.iter().position(|operation| operation.id == id);
        Some((position(&self.first)?, position(&self.last)?))
    }

    /// Workflow #506 S2: the indexes of the loop's body among `operations`, `first` to `last`, when
    /// both name one in that order.
    pub(in crate::contained_task) fn body_indexes(
        &self,
        operations: &[TaskOperation],
    ) -> Option<RangeInclusive<usize>> {
        let (first, last) = self.positions(operations)?;
        (first <= last).then_some(first..=last)
    }

    /// Workflow #506 S2: the fact keys the marks `reads` names publish, among the task's marks
    /// `marks`: each one's key and (Workflow #390 READ-1) its capacity key.
    pub(in crate::contained_task) fn read_keys(
        &self,
        marks: &[ResourceReadingDeclaration],
    ) -> BTreeSet<String> {
        marks
            .iter()
            .filter(|mark| self.reads().contains(&mark.id))
            .flat_map(|mark| mark.fact_keys())
            .map(str::to_owned)
            .collect()
    }

    /// The most operations a run of a plan of `operations` with this loop dispatches: each one
    /// once, and the body's again in every round after the first. `None` where the ids name no
    /// body (admission refuses it).
    pub(in crate::contained_task) fn step_bound(
        &self,
        operations: &[TaskOperation],
    ) -> Option<u64> {
        let (first, last) = self.positions(operations)?;
        let body = u64::try_from(last.checked_sub(first)?)
            .ok()?
            .checked_add(1)?;
        let count = u64::try_from(operations.len()).ok()?;
        let again = u64::from(self.rounds.at_most.checked_sub(1)?).checked_mul(body)?;
        count.checked_add(again)
    }

    /// Linear admission of the loop over the plan's `steps` and their runs of optional operations
    /// (`runs`), in a task of `task_timeout_ms`: a refusal is a `contained_task_linear_invalid`
    /// with its reason and, where one is at fault, the operation, built by `invalid`, the step
    /// plan's own refusal (`TaskProgram::validate_linear`). In this order: `loop_bounds` (`first`
    /// and `last` name operations, `first` not after `last`), `loop_page` (`last` arrives on
    /// `first`'s page), `loop_last` (an operation follows `last`), `loop_rounds` (`at_most` from 1,
    /// and the step bound within the 1000 steps a run may execute), `loop_round_ms` (1 to the task
    /// timeout), `loop_condition` (`continue`, or a select step as `first`; fix round 1, ruling 4: a
    /// `continue` of `absent` only where the round has a positive reading of its frame, a select
    /// `first` or a guard on `first`), `loop_member` (no application step, no list reading, no
    /// press step whose count reads a fact, (Workflow #501 S3) no external step and (Workflow #463
    /// SELECT-STAY) no select step that stays on its page in the body), `loop_optional` (`first`, `last` and the
    /// operation after `last` required, a run of optional operations wholly inside or wholly outside
    /// the body) and (fix round 1, ruling 3) `loop_first_retry` (`first` declares no retry: the
    /// round's condition is judged on its first attempt, so a second would press on a new frame
    /// without it); (Workflow #482 LOOP-EMPTY) a select `first` may declare `on_empty`, whose page
    /// the rules of any `on_empty` step hold, so `loop_select_on_empty` is no rule any more. Then
    /// (Workflow #506 S2, ruling 5) its `reads`, among the task's reading marks `marks` of the game
    /// `game`: `loop_reads_first` (`reads` beside a `first` that is no select, which nothing of a
    /// round would read), and for each entry in its order `loop_reads_duplicate` (named before),
    /// `loop_reads_mark` (no reading mark of the task of that id lies on the loop page) and
    /// `loop_reads_agreement` (its mark declares an agreement, whose frames one frame of a round
    /// cannot give), each (fix round 1, ruling 4) naming the entry ([`reads_refusal`]).
    pub(super) fn admit(
        &self,
        operations: &[TaskOperation],
        (steps, runs): (&[LinearStep], &[OptionalRun]),
        (marks, game): (&[ResourceReadingDeclaration], &str),
        task_timeout_ms: u64,
        invalid: impl Fn(&'static str, Option<&TaskOperation>) -> ContainedTaskError,
    ) -> Result<LinearLoop, ContainedTaskError> {
        let Some((first, last)) = self
            .positions(operations)
            .filter(|(first, last)| first <= last)
        else {
            return Err(invalid("loop_bounds", None));
        };
        if !matches!(&steps[first].from, LinearFrom::Page(page) if *page == steps[last].to) {
            return Err(invalid("loop_page", Some(&operations[last])));
        }
        if last + 1 >= steps.len() {
            return Err(invalid("loop_last", Some(&operations[last])));
        }
        if self.rounds.at_most == 0
            || self
                .step_bound(operations)
                .is_none_or(|bound| bound > crate::MAX_GATED_STEPS)
        {
            return Err(invalid("loop_rounds", None));
        }
        if self.round_ms == 0 || self.round_ms > task_timeout_ms {
            return Err(invalid("loop_round_ms", None));
        }
        let opening = &operations[first];
        let select_first = matches!(steps[first].effect, LinearEffect::Select);
        // Fix round 1 (ruling 4): a condition that holds where its target is not seen holds too
        // where nothing could be read, so `absent` stands only beside a positive reading of the
        // round's own frame: the select's decision, or the guard of `first`.
        let positive = select_first || opening.guard.is_some();
        let unread = match &self.condition {
            None => !select_first,
            Some(TaskWhen::Absent(_)) => !positive,
            Some(TaskWhen::Present(_)) => false,
        };
        if unread {
            return Err(invalid("loop_condition", Some(opening)));
        }
        if let Some(member) = (first..=last).find(|index| {
            let step = &steps[*index];
            // Workflow #501 S3 (K3): nor an external step. Workflow #463 SELECT-STAY: nor a select
            // step that stays on its page, whose choices a round would leave half made where the
            // rounds end and the step after the loop confirms them.
            matches!(
                step.effect,
                LinearEffect::Application(_) | LinearEffect::ReadList | LinearEffect::External
            ) || matches!(step.presses, Some(LinearPresses::Parameter { .. }))
                || step.select_stays()
        }) {
            return Err(invalid("loop_member", Some(&operations[member])));
        }
        if let Some(optional) = [first, last, last + 1]
            .into_iter()
            .find(|index| steps[*index].optional.is_some())
        {
            return Err(invalid("loop_optional", Some(&operations[optional])));
        }
        let body = first..=last;
        if let Some(run) = runs.iter().find(|run| {
            let inside = run
                .members
                .iter()
                .filter(|member| body.contains(*member))
                .count();
            inside != 0 && inside != run.members.len()
        }) {
            return Err(invalid(
                "loop_optional",
                run.members.first().map(|member| &operations[*member]),
            ));
        }
        // Workflow #482 LOOP-EMPTY: a select `first` may declare `on_empty` (the rule
        // `loop_select_on_empty` is gone): its empty decision then ends the run on the loop page
        // with that key, and its page is held to the rules of any `on_empty` step
        // (`select_on_empty_target`, `select_on_empty_terminal`), where the step plan's admission
        // checks the scheduling outcome.
        // Fix round 1 (ruling 3): a select or a key step declares no retry already
        // (`select_retry`, `key_retry`); a click or a press step as `first` declares none either.
        if opening.retryable.is_some()
            || opening.max_attempts.is_some()
            || opening.retry_interval_ms.is_some()
        {
            return Err(invalid("loop_first_retry", Some(opening)));
        }
        // Workflow #506 S2 (ruling 5): the marks a round reads, each once, each a reading mark of
        // the task on the loop page that one frame judges, and only where a select opens the round.
        let declared = self.reads();
        if !declared.is_empty() && !select_first {
            return Err(invalid("loop_reads_first", Some(opening)));
        }
        // The loop page: `last`'s destination, which `loop_page` held to be `first`'s page.
        let loop_page = steps[last].to.as_str();
        let mut reads = Vec::with_capacity(declared.len());
        for (index, id) in declared.iter().enumerate() {
            if declared[..index].contains(id) {
                return Err(reads_refusal("loop_reads_duplicate", id));
            }
            let Some(mark) = marks.iter().find(|mark| {
                mark.id == *id && crate::page_anchor_matches(game, loop_page, &mark.page_id)
            }) else {
                return Err(reads_refusal("loop_reads_mark", id));
            };
            if mark.agreement.is_some() {
                return Err(reads_refusal("loop_reads_agreement", id));
            }
            reads.push(mark.clone());
        }
        Ok(LinearLoop {
            first,
            last,
            at_most: self.rounds.at_most,
            round_ms: Duration::from_millis(self.round_ms),
            condition: self.condition.clone(),
            reads,
        })
    }
}

/// The rounds in effect of a loop that asks for `at_most` (`contracts/linear-steps.md`, "A bounded
/// loop", the table of the rounds in effect), by the source of what the run was told (`told`,
/// [`RunTold::rounds_source`]): for a run its policy dispatched that carries `run_cap`, the lesser
/// of the two (`run_cap`); else, where it carries `spend_bounded` false, `at_most` (`unbounded`);
/// for every other policy dispatch, `spend_bounded` true or absent, one round (`one_run`); for a
/// run without a dispatch `at_most` (`requested`).
pub(super) fn rounds_in_effect(at_most: u32, told: RunTold) -> LoopRounds {
    let source = told.rounds_source();
    let count = match source {
        RoundsSource::RunCap => told.run_cap.map_or(at_most, |run_cap| at_most.min(run_cap)),
        RoundsSource::OneRun => 1,
        RoundsSource::Unbounded | RoundsSource::Requested => at_most,
    };
    LoopRounds { count, source }
}

/// The values of a loop's end, or of the failure of its round, as `code`: the operation that opens
/// the rounds (`pack_operation_id`), the loop page as the frame decided on showed it (`page_id`),
/// the rounds made (`count`), the rounds in effect (`limit_count`) and which bound gave them
/// (`rounds_source`).
pub(super) fn loop_end(
    code: Code,
    operation: &TaskOperation,
    page: &str,
    made: u32,
    rounds: LoopRounds,
) -> Outcome {
    Outcome::new(code)
        .pack_operation_id(operation.id.as_str())
        .page_id(page)
        .count(made)
        .limit_count(rounds.count)
        .rounds_source(rounds.source)
}

/// Workflow #506 S2, fix round 1 (ruling 4): the linear admission's refusal of the entry `id` of a
/// loop's `reads` for the rule `word`, naming the entry (`contained_task_linear_invalid`, detail
/// `reason=<word> reading_id=<id>`), so that a `reads` of several entries says which one.
fn reads_refusal(word: &str, id: &str) -> ContainedTaskError {
    ContainedTaskError::with_detail(
        ExecutionKernelCode::ContainedTaskLinearInvalid.code(),
        format!("reason={word} reading_id={id}"),
    )
}

impl PreparedContainedTask {
    /// The rounds in effect of the plan's loop (`linear_loop`), `None` without one: read once,
    /// after `RunStarted` and before the run's first capture. A run without a dispatch reads
    /// nothing. A policy dispatch's run reads its fact snapshot as a press count does
    /// ([`Self::cap_facts`]): `run_cap` an unexpired integer from 0 to 1000 where the snapshot holds
    /// it, `spend_bounded` an unexpired Boolean where it holds it; a snapshot that cannot be had,
    /// or either value held and unreadable, ends the run there with
    /// `contained_task_designated_effect_cap_unresolved`, naming `first` and the key.
    pub(super) fn loop_rounds<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        linear_loop: Option<&LinearLoop>,
    ) -> Result<Option<LoopRounds>, ContainedTaskRunError<R::Error>> {
        let Some(linear_loop) = linear_loop else {
            return Ok(None);
        };
        let first = self
            .program
            .operations
            .get(linear_loop.first)
            .map(|operation| operation.id.as_str())
            .unwrap_or_default();
        let told = self.run_told(runtime, first)?;
        Ok(Some(rounds_in_effect(linear_loop.at_most, told)))
    }

    /// Workflow #506 S1's reading, which S4 shares: what the run was told of the bound of its
    /// spending. A run without a dispatch reads nothing. A policy dispatch's run reads its fact
    /// snapshot once, as a press count does ([`Self::cap_facts`]): `run_cap` an unexpired integer
    /// from 0 to 1000 where the snapshot holds it, `spend_bounded` an unexpired Boolean where it
    /// holds it; a snapshot that cannot be had, or either value held and unreadable, ends the run
    /// there with `contained_task_designated_effect_cap_unresolved`, naming `operation_id` and the
    /// key.
    pub(super) fn run_told<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation_id: &str,
    ) -> Result<RunTold, ContainedTaskRunError<R::Error>> {
        if !runtime.policy_dispatch() {
            return Ok(RunTold {
                policy_dispatch: false,
                run_cap: None,
                spend_bounded: None,
            });
        }
        let facts = self.cap_facts(runtime, operation_id, RUN_CAP_KEY)?;
        let run_cap = facts.read_present(operation_id, RUN_CAP_KEY)?;
        let spend_bounded = facts.read_boolean_present(operation_id, SPEND_BOUNDED_KEY)?;
        Ok(RunTold {
            policy_dispatch: true,
            run_cap,
            spend_bounded,
        })
    }

    /// Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"; rulings 2 and 3): a run of a
    /// package whose step plan holds a press of the dialog's maximum (`{"maximum": true}`, its
    /// first such step) goes on only where the rounds' source of what it was told, S1's one rule
    /// ([`Self::run_told`], [`RunTold::rounds_source`]), is `unbounded` (the dispatch told
    /// `spend_bounded` false) or `requested` (a run without a dispatch); a package without a loop
    /// has no rounds but the same source. Every other run, told `run_cap`, told `spend_bounded`
    /// true or told neither, ends here with `contained_task_spend_unbounded_refused`, detail
    /// `operation=<the step>`, values `pack_operation_id` (the step) and `rounds_source` (the
    /// source found). A package without such a step asks nothing and reads nothing. Called once the
    /// run's start is recorded and before any capture, input or effect intent: by the kernel's own
    /// run of a `linear_steps` package after `RunStarted`, beside the key steps' refusal, and by
    /// the host before anything of its run touches the device, its entry gate's first capture
    /// included (`contracts/linear-steps.md`, "The maximum").
    pub fn refuse_maximum_press<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let Some(operation) = self.program.operations.iter().find(|operation| {
            operation
                .presses
                .as_ref()
                .is_some_and(TaskPresses::asks_maximum)
        }) else {
            return Ok(());
        };
        let source = self.run_told(runtime, &operation.id)?.rounds_source();
        if matches!(source, RoundsSource::Unbounded | RoundsSource::Requested) {
            return Ok(());
        }
        let code = ExecutionKernelCode::ContainedTaskSpendUnboundedRefused.code();
        Err(
            ContainedTaskError::with_detail(code, format!("operation={}", operation.id))
                .with_values(
                    Outcome::new(code)
                        .pack_operation_id(operation.id.as_str())
                        .rounds_source(source),
                )
                .into(),
        )
    }

    /// The end of the loop before the round after `made` rounds starts, if it ends there: the
    /// rounds in effect made (`contained_task_loop_rounds_reached`), or, from the second round on,
    /// the time left below `round_ms` (`contained_task_loop_time_short`, with `required_ms` and
    /// `remaining_ms`): fix round 1 (ruling 5), the lesser of the task's time left on its budget
    /// clock (`timing`) and, where the run has one, the run's own time left
    /// ([`ContainedTaskRuntime::run_time_left`], its host deadline or the end of its admitted
    /// runtime budget), taken onto the same clock, so that a round does not start where it cannot
    /// end. `None`: the round starts, its condition judged by its first operation (`operation`) on
    /// its frame. `page` is the loop page the cursor stands on.
    pub(super) fn round_end<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        timing: ContainedTaskTimingContext,
        (linear_loop, rounds): (&LinearLoop, LoopRounds),
        (operation, page, made): (&TaskOperation, &str, u32),
    ) -> Option<Outcome> {
        if made >= rounds.count {
            return Some(loop_end(
                ExecutionKernelCode::ContainedTaskLoopRoundsReached.code(),
                operation,
                page,
                made,
                rounds,
            ));
        }
        if made == 0 {
            return None;
        }
        let task_left = timing
            .deadline()
            .saturating_duration_since(budget_now(runtime, timing.pace()));
        let remaining = match runtime.run_time_left() {
            Some(run_left) => task_left.min(timing.pace().budget_span(run_left)),
            None => task_left,
        };
        if remaining < linear_loop.round_ms {
            return Some(
                loop_end(
                    ExecutionKernelCode::ContainedTaskLoopTimeShort.code(),
                    operation,
                    page,
                    made,
                    rounds,
                )
                .required_ms(linear_loop.round_ms)
                .remaining_ms(remaining),
            );
        }
        None
    }

    /// Whether the round's `continue` (`condition`) holds on `frame`, the frame the round's first
    /// operation (`operation`) decides on, recorded as a `when` evaluation is. `present` holds
    /// where its target passes and does not hold where it fails definitely (a plain miss, or a
    /// value test whose comparison does not hold); `absent` the other way round. Every other
    /// answer, a failure with another registered reason or an evaluation that does not conclude,
    /// fails the run before the round's first input with `contained_task_loop_condition_unresolved`,
    /// naming the target's reason (`failure_code`) where it has one.
    pub(super) fn round_condition_holds<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        (gate, condition): (RoundGate<'_>, &TaskWhen),
        frame: &PageObservation,
    ) -> Result<bool, ContainedTaskRunError<R::Error>> {
        let target = condition.target_id();
        let result = self.evaluator.evaluate_target(&frame.scene, target);
        runtime
            .record_guard_evaluation(
                Some(target),
                Some(&result),
                ContainedTaskGuardEvaluation::When,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
        let verdict = match &result {
            Ok(evaluation) => {
                let present = matches!(condition, TaskWhen::Present(_));
                match (evaluation.passed, definitely_failed(evaluation)) {
                    (true, _) => Ok(present),
                    (false, true) => Ok(!present),
                    (false, false) => Err(evaluation
                        .failure
                        .as_ref()
                        .and_then(|failure| failure.code().registered())),
                }
            }
            Err(error) => Err(Some(target_evaluation_failure_code(
                error,
                SharedCode::ContainedTaskRecognitionFailed.code(),
            ))),
        };
        verdict.map_err(|failure| {
            let code = ExecutionKernelCode::ContainedTaskLoopConditionUnresolved.code();
            let values = loop_end(code, operation, &frame.page_label, gate.made, gate.rounds);
            let values = match failure {
                Some(failure) => values.failure_code(failure),
                None => values,
            };
            ContainedTaskError::with_detail(code, format!("operation={}", operation.id))
                .with_values(values)
                .into()
        })
    }

    /// Workflow #506 S2 (`contracts/linear-steps.md`, "What a round reads"; rulings 2 and 3): the
    /// readings of a round, each mark of `marks` judged on `frame` at once by the judgement the
    /// run's end gives its reading ([`judge_resource_reading`]): the mark's OCR target evaluated on
    /// the frame, its text trimmed and parsed as the mark declares, its confidence held to the
    /// mark's floor. A mark that held gives each key it publishes that reading ([`round_entry`]);
    /// one that gave no reading makes each of its keys unknown for the round ([`round_miss`]),
    /// never the store's older value. Nothing is stored or published here: the frames the run
    /// reaches the mark's page on are handed off and published at its end as before. Fix round 1
    /// (ruling 2): with the frame's capture time in Unix ms, which the round's row names (`None`
    /// where it is no Unix instant).
    fn judge_round_readings(
        &self,
        marks: &[ResourceReadingDeclaration],
        frame: &PageObservation,
    ) -> (RoundReadings, Option<u64>) {
        let observed_at_unix_ms = frame
            .captured_at
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| u64::try_from(since.as_millis()).ok());
        let mut reads = Vec::new();
        for mark in marks {
            let result = self
                .evaluator
                .evaluate_ocr_observation(&frame.scene, &mark.target_id);
            let judged = judge_resource_reading(mark, &result);
            for key in mark.fact_keys() {
                let entry = match &judged {
                    Ok(readings) => readings
                        .iter()
                        .find(|reading| reading.fact_key == key)
                        .map_or_else(
                            || round_miss(None),
                            |reading| round_entry(reading, observed_at_unix_ms),
                        ),
                    Err(problem) => round_miss(Some(*problem)),
                };
                reads.push(RoundRead {
                    mark_id: mark.id.clone(),
                    fact_key: key.to_owned(),
                    entry,
                });
            }
        }
        (RoundReadings { reads }, observed_at_unix_ms)
    }
}

/// Workflow #506 S2: what a policy reads for one reading of a round, as the reading's record would
/// read once the run's end published it, observed at the frame's capture (`observed_at_unix_ms`).
/// Fix round 1 (ruling 5): one conversion: the value and the expiry the run's end writes into the
/// reading's fact record ([`ResourceReadingValue::fact_value`]: a completion time the capture time
/// plus the countdown, valid for the mark's `valid_for_ms`), read as a policy reads that record
/// from the store ([`SelectionFactEntry::of_value`]), at the reading's confidence. A value or a
/// lifetime no fact record holds, or a capture time that is no Unix instant, is `fact_missing`, as
/// the key of a reading that is never published.
fn round_entry(
    reading: &ResourceReadingValue,
    observed_at_unix_ms: Option<u64>,
) -> SelectionFactEntry {
    observed_at_unix_ms
        .and_then(|observed| {
            let (value, expires_at_unix_ms) = reading.fact_value(observed)?;
            Some(SelectionFactEntry::of_value(
                &value,
                observed,
                Some(expires_at_unix_ms),
                reading.confidence_milli,
            ))
        })
        .unwrap_or_else(|| round_miss(None))
}

/// Workflow #506 S2 (ruling 3): the unknown a key of a mark is for a round in which the mark gave
/// no reading (`problem`, the word of its miss, or none where its reading cannot be held): in the
/// reasons a policy already knows, `fact_low_confidence` where the mark's confidence missed
/// (`low_confidence`, `confidence_missing`), `fact_missing` for every other miss, as for a key the
/// store holds no record of.
fn round_miss(problem: Option<ResourceReadingProblem>) -> SelectionFactEntry {
    let reason = match problem {
        Some(ResourceReadingProblem::LowConfidence | ResourceReadingProblem::ConfidenceMissing) => {
            UnknownReason::FactLowConfidence
        }
        _ => UnknownReason::FactMissing,
    };
    SelectionFactEntry::Unusable { reason }
}
