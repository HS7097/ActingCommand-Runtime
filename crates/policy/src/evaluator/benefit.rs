// SPDX-License-Identifier: AGPL-3.0-only

//! SS-2b (register §1.225; Alice's ruling 104 point 3, approved 2026-10-30 with 104, held for the
//! research check of #386 comment 6523148251; ruling 116 of 2026-10-30 23:2x–23:3x): the net
//! benefit of a judged candidate within its tier.
//!
//! - **Who is judged.** A candidate whose task the catalog marks `benefit_judged` (the
//!   standard-pack composer marks every rule whose package is not maintenance-role), unless it
//!   continues a business chain or is a manual request ([`manual_request`]). SS-2e (register
//!   §1.229, design `rd-1029/design-sch-state.md` §4.10): a candidate in a chain head's run
//!   window (SS-2, register §1.222 (2)) continues a business chain when at least one link walked
//!   from it up to that head, the head included, is marked; it then rides with that chain. One
//!   whose walked links are all unmarked (a business task after a maintenance task such as a
//!   return home) is a business decision of its own and is judged, like a candidate in no chain
//!   window; it still ranks with the head SS-2 finds. Every other candidate ranks as before.
//! - **The net benefit** `B(k) = Σ_p produce(k,p)·W(k,p)/Q_p − Σ_p consume(k,p)·P(k,p)/Q_p`, in
//!   milli, summed exactly and floored once. `produce` is the resource layer's own `r(k,p)` and
//!   `W(k,p)` its effective weight, the base weight plus a covering goal's shortfall weight;
//!   `consume` is the task's declared consumption in thousandths, exact (SS-2g, register
//!   §1.232: `C = Σ amount × 1000 + Σ expected_amount_milli`; the reserve gate reads
//!   `⌈C/1000⌉`); `Q_p` is the pool's `valuation.scale`. `P(k,p)`, the cost of consuming pool
//!   `p`, is `W(k,p)` whatever the pool's fill (SS-2h, register §1.289; Alice's ruling 138 and
//!   her answer of 11-09 16:39: below the cap nothing is spent for free). SS-2b's linear discount
//!   `W·clamp((cap − cur)/(cap − reserve), 0, 1)` is retired; a pool that reached its cap is spent
//!   by the capped spending order ([`super::capped`]).
//! - **Unknown is never 0.** No declared effect, a pending entry, a pending or missing valuation
//!   of a pool it touches, or an unknown or expired reading of a regenerating pool it consumes
//!   makes `B` unknown: the candidate is not dispatched (`benefit_unknown`), and the known part
//!   is never added up. An unknown reading also asks the fact refresh for it. A known `B ≤ 0` is
//!   not dispatched either (`policy_benefit_nonpositive`).
//! - **A declared 0** (#455 SL1, register §1.540; `contracts/scheduling/README.md`, "A pool whose
//!   spending a line governs"). A pool that writes `spend_line` (it writes no valuation) and that
//!   the task consumes is no gap: while no line is set its consumption adds no term to `B` and no
//!   share to `ε`, whatever its amount, and its item `<pool>:-0` stands at its place among the
//!   consumption's. The pool says its spending is governed by a line and no line is set; this is
//!   not an unknown read as 0. A pending amount on it stays `entry_pending`; a production of it is
//!   read as any pool's without a valuation; its reading is not read here. A task without a fixed
//!   value whose only effect is such a consumption has `S = ε = 0`: a sum without a rounding bound
//!   is exact, so it is not within the band and its known `B = 0` is `policy_benefit_nonpositive`.
//! - **Below a line** (#455 SL3, register §1.559; `contracts/scheduling/README.md`, "A pool whose
//!   spending a line governs"). With a line `L` in effect on the instance on such a pool (a stored
//!   goal `{at_least}` on it, read from the stored records by the walk that leaves it out of what
//!   is weighed) and a net consumption `c` of it above 0 (a run's consumption less its production
//!   of the pool, in whole units), the pool's amount `r` is read as the pools' lines read it
//!   ([`line_read`], [`super::capped::pool_amount`]); unknown, `B` is unknown (`reading_unknown`)
//!   and the fact refresh is asked for the reading, as for a regenerating pool's. With
//!   `a = r − c` `a ≥ L` adds nothing, as before; otherwise, `d = L − a`, the pressing
//!   `P = price_milli · min(d, scale) · min(c, d) ÷ scale²` in milli (the pool's `spend_line`) is
//!   subtracted from `S` exactly, adds no share of `ε` and no consumed term, its item is
//!   `<pool>:-⌈P⌉` (never `-0`: `P` is above 0), and the decision carries `spend_line_pressed`
//!   (`pressing_milli` ⌊P⌋, the exact `P` in its text) where `benefit_fixed_value` is
//!   placed. The codes that decide stay the others. The price rises with the shortfall, so the
//!   task with the least return for each unit stops first. The turns a dispatch is told are held
//!   to the line by the spend values (`crate::resource_targets::LineAllowance`).
//! - **The one-way rule.** Nothing here writes a pool weight: the weights are read from the
//!   resource layer's own term, which reads no task state.
//! - **The zero band** (SS-2d, register §1.235; Alice's ruling 127, the review's version; design
//!   `rd-1031/design-acm-price-addendum2.1.md` §7.2 and §7.3). The exact sum `S` (before the
//!   floor) differs from the model's value at the exported prices by at most
//!   `ε = Σ_produces [R/(2000·Q) + n·(2W+1)/(4000·Q)] + Σ_consumes [C/(2000·Q) +
//!   m·(2W+1)/(4000·Q)]`: `R` and `C` the per-run production and consumption in thousandths, `n`
//!   and `m` the pool's `expected_amount_milli` entries in each direction, `W` the weight read
//!   above and `Q` the scale, summed exactly as `S` is (SS-2h: the whole `C`, as no share of the
//!   cost is discounted; SS-2d's regenerating share `σ` is retired with the discount). With `|S| ≤ ε`
//!   the sign is the rounding's and is not trusted: the candidate is `benefit_within_tolerance`,
//!   neither positive nor `policy_benefit_nonpositive`. A task marked `benefit_realization` whose
//!   produced pools include one weighed above 0 and whose latest run did not fail is released
//!   (`zero_tier: released`) into the last place of its tier ([`super::allocation_order`]); every
//!   other is deferred (`unmarked`, `no_downstream_value`, `latest_failed`). Outside the band the
//!   gate is SS-2b's: `B = ⌊S⌋ > 0` is positive, any other known `B` not positive.
//! - **The pool lines** (SS-2h, register §1.289): between judging and deciding, the gate asks the
//!   pools' lines ([`super::capped::plan`]). A consumer of a capped pool that its round's order
//!   tries is kept whatever the sign of its `B` (its own `B` charging only the part of its
//!   consumption below the stop line); any other consumer of a capped pool is held; a candidate
//!   that would pass but leave a pool below its hard line is held too.
//! - **A fixed value** (SCHED-C1a, register §1.299; Alice's two kinds of scoring of 11-09 15:47
//!   and 15:50; `contracts/scheduling/README.md`, "Fixed values written in the pack"). A task
//!   that writes `benefit_fixed_value_milli` `V` is judged by
//!   `B = V + Σ_g produce(k,g)·Γ(k,g)/Q_g − Σ_p consume(k,p)·W(k,p)/Q_p`: `V` itself without a
//!   consumption and without a goal term. #503 FIXV (register §1.550): `V` is of either sign, 0
//!   included, and its base value alone: a produced pool's base valuation is never added to it. A
//!   consumed pool still needs its valuation and a
//!   regenerating one its reading, as above; a fixed value is exact and adds nothing to `ε`. So
//!   below the cap a consumer's `B` is `V − W·c` plus its goal terms, and in a capped round its
//!   value without the pool's cost is `V` plus its goal terms less the other pools' cost
//!   ([`super::capped`] reads it from `S`). Static and dynamic candidates rank on the one scale
//!   `B ÷ E`. Every decision whose `B` came from a fixed value carries `benefit_fixed_value` before
//!   its other reasons.
//! - **A goal term of a fixed value** (#455 B1, register §1.518; the coordinator's rulings of
//!   11-23; `contracts/resource-targets.md`, "Resource weights (v2)"). Each pool `g` the task
//!   produces whose gap weight `Γ` the resource layer gives above 0 for it adds
//!   `produce(k,g)·Γ(k,g)/Q_g`, with its share of `ε` (`Γ` as its `W`) and its item: `Γ` comes only
//!   from a goal in force that covers the task with an open gap, and `Q` is the step its term
//!   divides by (a priced pool's `valuation.scale`, else the goal's `scale`). #503 FIXV: a priced
//!   or pending pool may be produced beside `V`, and its base valuation is not read; for a pool
//!   without a valuation `Γ` is its whole weight, as before. Any other pool it produces is not read:
//!   no goal, a pending goal (an unknown reading, `Γ = 0`) and a met goal add nothing, so without
//!   such a goal `B`, `ε` and every record are `V`'s and the consumption's alone, and a goal never
//!   lowers a `B`. Ruling 9 (a goal chooses which task
//!   spends a pool, the pool's lines choose when), as corrected: below the trigger line of a
//!   regenerating pool it consumes (the capacity without a written one; a pool whose lines give no
//!   value counts as below), with no capped episode under way ([`super::capped`]), whether the task
//!   may spend is judged by `S` and `ε` without its goal terms, as before them; the order it takes
//!   once it passes reads them with the terms. At or above the line, and for a pool that does not
//!   regenerate, the terms count everywhere. Ruling 11: a reason judged without them lists no goal
//!   term, says so once in its detail, and `benefit_fixed_value` gives the `B` judged. #455 RR3b
//!   ruling A1 (register §1.542): the goal term of a pool that writes `goal_tiers`, whose gap weight
//!   is bounded, is counted below the line too; ruling 9 leaves out only the goal terms of pools
//!   without the member, and a reason judged so lists the counted ones. When every goal term is of
//!   such a pool the gate reads the sums with every term and says nothing of it.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use actingcommand_contract::outcome::Outcome;
use actingcommand_selection_policy::UnknownReason;

use super::capped::{self, CappedMemory, Disposition, TriggerAt};
use super::fact_refresh::AffectedCandidate;
use super::list_reading::ListWaits;
use super::{
    DecisionReason, DetectionSuggestion, EvaluationFacts, InstanceSnapshot, LiftingReads,
    PlacementCandidate, PlacementContext, PolicyEvaluationError, PolicyEvaluationResult,
    SchedulingDecisionState, TaskWork, UnknownReasonToken, activity_window_at, asking_candidate,
    asking_for_pools, asking_for_reads, asleep_below_trigger_reason, min_wake,
    next_pool_projection_change, project_pool_value, reason_with, resource_suggestion,
    scope_matches_instance, unknown_token, with_amount_source, with_gain_unread,
};
use crate::codes::{BenefitGap, PolicyCode, ZeroTier};
use crate::resource_targets::PoolWeight;
use crate::{
    ObservationRef, PoolProjection, PoolSpec, PoolSpendLine, PredicateSpec, TaskSpec,
    TaskTerminalState, ValuationDeclaration,
};

/// The instance fact family of instructions: a person's or an agent's request is a fact of it.
const INSTRUCTION_PREFIX: &str = "session.";

/// A manual request (design `rd-1029/design-sch-state.md` §4.9): a task whose trigger requires
/// an instruction, a `fact` or `fact_time_reached` predicate on a key of the `session.` family,
/// reached from the trigger's root only through `all`. It runs because it was asked for, not by
/// its net benefit. SCHED-C1c (register §1.299): the compiler's check of a pool its lines cannot
/// spend reads the capped order's consumers by it too.
pub(crate) fn manual_request(task: &TaskSpec) -> bool {
    super::tie_break::required_conditions(&task.trigger)
        .into_iter()
        .any(|condition| match condition {
            PredicateSpec::Fact { fact_key, .. }
            | PredicateSpec::FactTimeReached { fact_key, .. } => {
                fact_key.starts_with(INSTRUCTION_PREFIX)
            }
            _ => false,
        })
}

/// A judged candidate's known net benefit `B` and the expected duration `E` it is divided by:
/// positive, except for a consumer a capped spending order tries (SS-2h), whose `B` may be any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct KnownBenefit {
    /// `B` in milli, floored, within the `i64` range.
    pub(super) benefit_milli: i64,
    /// `E`: the duration the utility term divides by, at least 1.
    pub(super) expected_duration_ms: u64,
    /// SCHED-C1a (register §1.299): `V`, the task's fixed value `B` was computed from; `None` for
    /// a `B` the effects give. A judged winner's `rank_breakdown` names it.
    pub(super) fixed_value_milli: Option<i64>,
}

impl KnownBenefit {
    /// `Less` when `self` goes first: the higher `B ÷ E`, compared exactly as `B·E' > B'·E` (a
    /// 64-bit and a 63-bit factor never overflow 128 bits). SS-2h: signed, so a capped head whose
    /// `B` is not positive goes after every positive one; two positive ones compare as before.
    pub(super) fn order(&self, other: &Self) -> Ordering {
        let left = i128::from(self.benefit_milli) * i128::from(other.expected_duration_ms);
        let right = i128::from(other.benefit_milli) * i128::from(self.expected_duration_ms);
        right.cmp(&left)
    }

    /// ` benefit_milli=<B> expected_duration_ms=<E>`, the developer text of a record.
    pub(super) fn detail(&self) -> String {
        format!(
            " benefit_milli={} expected_duration_ms={}",
            self.benefit_milli, self.expected_duration_ms
        )
    }
}

/// Why a judged candidate's net benefit is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Gap {
    NoEffects,
    EntryPending(String),
    ValuationPending(String),
    ValuationMissing(String),
    ReadingUnknown {
        pool_id: String,
        fact_key: Option<String>,
        unknown_reason: Option<UnknownReason>,
    },
}

/// What a judged candidate's inputs give.
enum Judgement {
    Known {
        /// SS-2d: `S`, the exact sum before the floor; `B = ⌊S⌋`.
        sum: ExactSum,
        /// SS-2d: `ε`, the exact rounding bound of `S` (module doc).
        tolerance: ExactSum,
        items: Vec<String>,
        /// The next step of a regenerating pool it consumes (SS-2h: its cost stays `W` a unit;
        /// the evaluation still wakes as the pool fills, as before).
        wake_unix_ms: Option<u64>,
        /// SS-2d: a pool it produces is weighed above 0 on the instance (a model price or a
        /// goal's shortfall gives it a use).
        downstream: bool,
        /// SS-2h: the term of each pool it consumes, in declaration order (each pool once); #455
        /// SL1: a pool whose spending a line governs has none (it has no valuation and no lines).
        consumed: Vec<ConsumedTerm>,
        /// #455 B1 ruling 9 (register §1.518): for a task with a fixed value and at least one
        /// goal term, its judgement without them, which the gate reads below the trigger line of
        /// a regenerating pool it consumes; `None` otherwise. #455 RR3b ruling A1 (register
        /// §1.542): without those of pools that do not write `goal_tiers`; `None` too when every
        /// goal term is of a pool that writes it.
        without_goals: Option<WithoutGoals>,
        /// #455 SL3 (register §1.559): `spend_line_pressed` for each pool whose line in effect
        /// presses its consumption, in the consumption's declaration order; empty otherwise.
        pressed: Vec<DecisionReason>,
        /// Workflow #522 BOOK-B4b-3: what the pressings would be by the covering rows of the pools' keys;
        /// `None` where no pressed pool has one.
        eased: Option<Box<EasedPressing>>,
    },
    Unknown {
        gap: Gap,
        /// The readings it waits for, as a predicate on them would ask.
        suggestions: Vec<DetectionSuggestion>,
    },
}

/// Workflow #522 BOOK-B4b-3: how much less the pressed pools' lines would charge by the amounts of the
/// covering rows of their keys ([`super::PoolValues::covering_row`]): added to `S`, the sum the
/// candidate would be judged by.
struct EasedPressing {
    /// By the rows' amounts without a gain no reading showed, 0 where that is the amount read already.
    without_gain: ExactSum,
    /// By the rows' amounts with such gains.
    with_gain: ExactSum,
    pools: Vec<EasedPool>,
}

/// One pool of an [`EasedPressing`].
struct EasedPool {
    pool_id: String,
    /// Whether its row holds more, without a gain no reading showed, than the amount read: its record's
    /// reading is the lower one.
    above_read: bool,
    /// Whether its row holds such a gain.
    gain: bool,
}

impl EasedPressing {
    /// The readings that would let the sum `sum` of the rounding bound `tolerance` pass by what the rows
    /// hold: of the pools whose record's reading is the lower amount, where the rows' amounts without
    /// the gains are enough; of these and of those with a gain, where only the gains make them enough;
    /// empty where nothing does. `None` on overflow.
    fn lifting_reads(&self, sum: &ExactSum, tolerance: &ExactSum) -> Option<LiftingReads> {
        let passes = |eased: &ExactSum| {
            let sum = sum.joined(eased)?;
            Some(sum.floor() > 0 && sum.exceeds(tolerance)?)
        };
        let mut reads = LiftingReads::default();
        let gains = !passes(&self.without_gain)?;
        if gains && !passes(&self.with_gain)? {
            return Some(reads);
        }
        for pool in &self.pools {
            let gain = gains && pool.gain;
            if gain || pool.above_read {
                reads.note(&pool.pool_id, gain);
            }
        }
        Some(reads)
    }
}

/// #455 B1 ruling 9 (register §1.518): a fixed value's judgement without its goal terms; #455 RR3b
/// ruling A1 (register §1.542): without the goal terms of pools that do not write `goal_tiers`,
/// those of pools that write it counted.
struct WithoutGoals {
    /// `S` without the goal terms left out.
    sum: ExactSum,
    /// `ε` without their bounds.
    tolerance: ExactSum,
    /// Ruling 11: the judgement's items without the goal terms left out, in their order.
    items: Vec<String>,
}

/// #455 B1 ruling 11 (register §1.518): what the detail of a judged candidate's reason says once
/// when the goal terms were not counted, below the trigger line of a pool it consumes.
const GOAL_TERMS_UNCOUNTED: &str = " goal_terms=not_counted_below_trigger_line";

/// SS-2h (register §1.289): one consumed pool's part of a judged candidate's `S` and `ε`, which
/// the capped spending order takes out again: its value without the pool's cost is `S` plus
/// `cost`, and that value's bound `ε` less `bound`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ConsumedTerm {
    pub(super) pool_id: String,
    /// `C`, the declared consumption in thousandths (SS-2g).
    pub(super) consumed_milli: u128,
    /// `W`, the weight the cost reads.
    pub(super) weight_milli: u64,
    /// `Q`, the pool's valuation scale.
    pub(super) scale: u64,
    /// `C·W/(1000·Q)`, the cost subtracted from `S`, as a reduced fraction.
    pub(super) cost: (u128, u128),
    /// `[2C + m·(2W+1)]/(4000·Q)`, the term added to `ε`, as a reduced fraction.
    pub(super) bound: (u128, u128),
}

/// An exact signed sum of rational terms, reduced as it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExactSum {
    numerator: i128,
    denominator: i128,
}

impl ExactSum {
    const fn new() -> Self {
        Self {
            numerator: 0,
            denominator: 1,
        }
    }

    /// #455 B1 (register §1.518): this sum with `other` added; `None` on overflow.
    fn joined(&self, other: &Self) -> Option<Self> {
        let mut sum = self.clone();
        sum.add(
            other.numerator.unsigned_abs(),
            other.denominator.unsigned_abs(),
            other.numerator < 0,
        )?;
        Some(sum)
    }

    /// SS-2h: this sum with one more term; `None` on overflow.
    pub(super) fn plus(
        &self,
        (numerator, denominator): (u128, u128),
        negative: bool,
    ) -> Option<Self> {
        let mut sum = self.clone();
        sum.add(numerator, denominator, negative)?;
        Some(sum)
    }

    /// SS-2h: the sum as a non-negative reduced fraction `(numerator, denominator)`; `None` when
    /// it is negative.
    pub(super) fn non_negative(&self) -> Option<(u128, u128)> {
        Some((
            u128::try_from(self.numerator).ok()?,
            self.denominator.unsigned_abs(),
        ))
    }

    /// SS-2h: `self > bound` for a bound that is not negative, compared exactly; `None` for a
    /// negative bound.
    pub(super) fn exceeds(&self, bound: &Self) -> Option<bool> {
        Some(self.numerator > 0 && !self.within(bound)?)
    }

    fn add(&mut self, numerator: u128, denominator: u128, negative: bool) -> Option<()> {
        let numerator = i128::try_from(numerator).ok()?;
        let numerator = if negative { -numerator } else { numerator };
        let denominator = i128::try_from(denominator).ok()?;
        let common = gcd(self.denominator.unsigned_abs(), denominator.unsigned_abs());
        let common = i128::try_from(common).ok()?;
        let left = self.numerator.checked_mul(denominator / common)?;
        let right = numerator.checked_mul(self.denominator / common)?;
        let sum = left.checked_add(right)?;
        let product = self.denominator.checked_mul(denominator / common)?;
        let reduce = i128::try_from(gcd(sum.unsigned_abs(), product.unsigned_abs()))
            .ok()?
            .max(1);
        self.numerator = sum / reduce;
        self.denominator = product / reduce;
        Some(())
    }

    /// #455 SL1 (register §1.540): whether the sum is 0.
    fn is_zero(&self) -> bool {
        self.numerator == 0
    }

    /// The floor of the sum.
    pub(super) fn floor(&self) -> i128 {
        self.numerator.div_euclid(self.denominator)
    }

    /// SS-2d: the ceiling of a sum that is not negative (a rounding bound).
    fn ceil(&self) -> i128 {
        -(-self.numerator).div_euclid(self.denominator)
    }

    /// SS-2d: `|self| ≤ bound` for a bound that is not negative, compared exactly by
    /// [`compare_ratios`], which never multiplies; `None` for a negative bound.
    fn within(&self, bound: &Self) -> Option<bool> {
        let bound_numerator = u128::try_from(bound.numerator).ok()?;
        Some(
            compare_ratios(
                (
                    self.numerator.unsigned_abs(),
                    self.denominator.unsigned_abs(),
                ),
                (bound_numerator, bound.denominator.unsigned_abs()),
            ) != Ordering::Greater,
        )
    }

    /// SS-2d: the reduced fraction `<numerator>/<denominator>`, for a record's developer text.
    fn fraction(&self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }
}

/// SS-2d: `a/b` against `c/d` (non-negative numerators, positive denominators), exactly and
/// without a product that could overflow: equal integer parts compare their remainders' reciprocals
/// the other way round, as the continued fractions of the two ratios do; Euclid's steps end it.
pub(super) fn compare_ratios(
    (mut a, mut b): (u128, u128),
    (mut c, mut d): (u128, u128),
) -> Ordering {
    loop {
        let (left, right) = (a / b, c / d);
        if left != right {
            return left.cmp(&right);
        }
        let (left_rest, right_rest) = (a % b, c % d);
        match (left_rest == 0, right_rest == 0) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
        // left_rest/b against right_rest/d is d/right_rest against b/left_rest.
        (a, b, c, d) = (d, right_rest, b, left_rest);
    }
}

/// SS-2d: the numerator over `4000·Q` of one pool's rounding bound before its regenerating share,
/// `2·quantity + expected·(2·W + 1)`: `quantity/(2000·Q)` for the weight's half step on what it
/// produces or consumes, and `(2·W + 1)/(4000·Q)` for each `expected_amount_milli` entry's half
/// thousandth (design §7.2). `None` on overflow.
fn rounding_numerator(
    quantity_milli: u128,
    expected_entries: usize,
    weight_milli: u64,
) -> Option<u128> {
    let per_entry = u128::from(weight_milli).checked_mul(2)?.checked_add(1)?;
    quantity_milli.checked_mul(2)?.checked_add(
        u128::try_from(expected_entries)
            .ok()?
            .checked_mul(per_entry)?,
    )
}

/// SS-2d: how many of `effects`' entries for `pool_id` declare `expected_amount_milli`.
fn expected_entries(effects: &[crate::ResourceEffectSpec], pool_id: &str) -> usize {
    effects
        .iter()
        .filter(|effect| effect.pool_id == pool_id && effect.expected_amount_milli.is_some())
        .count()
}

fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

/// `Π numerators ÷ Π denominators`, reduced while multiplying; `None` on overflow or a zero
/// denominator.
pub(super) fn ratio(numerators: &[u128], denominators: &[u128]) -> Option<(u128, u128)> {
    let mut numerator = 1_u128;
    let mut denominator = 1_u128;
    for &factor in denominators {
        if factor == 0 {
            return None;
        }
        denominator = denominator.checked_mul(factor)?;
    }
    for &factor in numerators {
        let common = gcd(factor, denominator).max(1);
        numerator = numerator.checked_mul(factor / common)?;
        denominator /= common;
    }
    Some((numerator, denominator))
}

/// The pool a judged task touches, with its declared valuation, or why it gives none.
fn valued_pool<'a>(
    pool_id: &str,
    instance: &InstanceSnapshot,
    context: &'a PlacementContext<'_>,
) -> Result<(&'a PoolSpec, &'a crate::PoolValuation), Gap> {
    let pool = context
        .pool_specs
        .get(pool_id)
        .copied()
        .filter(|pool| scope_matches_instance(&pool.scope, instance))
        .ok_or_else(|| Gap::ValuationMissing(pool_id.to_owned()))?;
    match &pool.valuation {
        Some(ValuationDeclaration::Declared(valuation)) => Ok((pool, valuation)),
        Some(ValuationDeclaration::Pending) => Err(Gap::ValuationPending(pool_id.to_owned())),
        None => Err(Gap::ValuationMissing(pool_id.to_owned())),
    }
}

/// #455 SL1 (register §1.540; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs"): `pool_id`'s pool when it is a pool of the instance that writes `spend_line`. A judged
/// task's consumption of it is no gap and, while no line is in effect, costs nothing (module doc,
/// "A declared 0"); its production is read as any pool's without a valuation. #455 SL3 (register
/// §1.559): below a line in effect its consumption is pressed (module doc, "Below a line").
pub(super) fn spend_line_pool<'a>(
    pool_id: &str,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'a>,
) -> Option<&'a PoolSpec> {
    context
        .pool_specs
        .get(pool_id)
        .copied()
        .filter(|pool| pool.spend_line.is_some() && scope_matches_instance(&pool.scope, instance))
}

/// #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs", "Below a line"): what a judged candidate reads of a pool whose spending a line
/// governs ([`line_read`]).
pub(super) enum LineRead<'a> {
    /// No line is in effect on the instance, or the task's net consumption of the pool is 0:
    /// nothing is read, and the consumption costs nothing.
    Free,
    /// A line is in effect and the pool's amount is not known at the evaluation.
    Unread(&'a PoolSpec),
    /// A line `line` (`L`) is in effect, the pool's amount is `reading` (`r`), the task's net
    /// consumption `spent` (`c`, at least 1), and the pool's `spend_line` is `declared`.
    Read {
        line: u64,
        reading: i128,
        spent: u64,
        declared: &'a PoolSpendLine,
        /// Workflow #522 BOOK-B4a-2: whether `reading` is the pool's row's in its instance's
        /// resource book ([`super::PoolValues::spend`]).
        booked: bool,
        /// Workflow #522 BOOK-B4b-3: the pool's amounts by its key's covering row, where it has one
        /// ([`capped::row_readings`]).
        row: Option<capped::RowReadings>,
    },
}

/// #455 SL3 (register §1.559, rulings 1, 2 and 5 and the coordinator's ruling on the net of
/// 11-29): `pool`, a pool of the instance that writes `spend_line` ([`spend_line_pool`]), as a
/// judged candidate of `task` reads it: the line `L` in effect on the instance
/// ([`crate::resource_targets::StoredSpendLines`]); the task's net consumption `c`, `max(0,
/// consumption − production)` of the pool for one run in thousandths, in whole units as a
/// consumption is counted ([`super::capped::units`]): a production is never weighed by the line,
/// and a token production does not take a spending out of it; and the pool's amount `r` as the
/// pools' lines read it ([`super::capped::pool_amount`]). The one reading both the pressing
/// ([`judge`]) and the turns a dispatch is told (the evaluation's spend values) take.
pub(super) fn line_read<'a>(
    task: &TaskSpec,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'a>,
    facts: &EvaluationFacts,
    pool: &'a PoolSpec,
) -> PolicyEvaluationResult<LineRead<'a>> {
    let (Some(line), Some(declared)) = (
        context.stored_lines.line(&instance.instance_id, &pool.id),
        pool.spend_line.as_ref(),
    ) else {
        return Ok(LineRead::Free);
    };
    let consumed = crate::resource_targets::consumption_milli(
        task,
        &pool.id,
        context.amounts.on(&instance.instance_id),
    )?;
    let produced = crate::resource_targets::production_milli(&task.produces, &pool.id);
    let spent = capped::units(consumed.saturating_sub(produced))?;
    if spent == 0 {
        return Ok(LineRead::Free);
    }
    let Some(value) = context.pool_values.spend(pool.id.as_str()) else {
        return Ok(LineRead::Unread(pool));
    };
    let Some(holding) = capped::pool_amount(context, facts, instance, pool, value)? else {
        return Ok(LineRead::Unread(pool));
    };
    Ok(LineRead::Read {
        line,
        reading: holding.reading(),
        spent,
        declared,
        booked: context.pool_values.spends_book(&pool.id),
        row: capped::row_readings(context, facts, instance, pool)?,
    })
}

/// #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs", "Below a line"): what a consumption is charged below a pool's line.
struct Pressing {
    /// `d = L − (r − c)`, the shortfall the spending leaves, at least 1.
    shortfall: u128,
    /// `P` in milli as a reduced fraction.
    cost: (u128, u128),
}

/// #455 SL3 (register §1.559): the pressing of a consumption of `consumed` whole units (`c`) of a
/// pool read at `reading` (`r`) whose line in effect is `line` (`L`) and whose `spend_line` is
/// `declared`. With `a = r − c ≥ L` nothing (`None`), and nothing where the spending takes no unit
/// from below the line (`c = 0`). Otherwise `d = L − a`, the units below the line `min(c, d)` and
/// `P = price_milli · min(d, scale) · min(c, d) ÷ scale²` in milli, exact: the price of `scale`
/// units at `f = min(1, d ÷ scale)` of it, on every unit taken from below the line. An overflow is
/// the evaluation's overflow error, as for the other terms.
fn pressing(
    line: u64,
    reading: i128,
    consumed: u64,
    declared: &PoolSpendLine,
) -> PolicyEvaluationResult<Option<Pressing>> {
    let overflow = || PolicyEvaluationError::overflow("a pressing below a line overflowed");
    let after = reading
        .checked_sub(i128::from(consumed))
        .ok_or_else(overflow)?;
    if after >= i128::from(line) {
        return Ok(None);
    }
    let shortfall = i128::from(line)
        .checked_sub(after)
        .and_then(|shortfall| u128::try_from(shortfall).ok())
        .ok_or_else(overflow)?;
    let below = shortfall.min(u128::from(consumed));
    if below == 0 {
        return Ok(None);
    }
    let (price, scale) = (u128::from(declared.price_milli), u128::from(declared.scale));
    let cost =
        ratio(&[price, shortfall.min(scale), below], &[scale, scale]).ok_or_else(overflow)?;
    Ok(Some(Pressing { shortfall, cost }))
}

/// #455 RR3b ruling A1 (register §1.542; `contracts/scheduling/README.md`, "Fixed values written in
/// the pack"): whether `pool_id` is a pool of the instance that writes `goal_tiers`. A fixed value's
/// goal term on it is counted below the trigger line of a regenerating pool the task consumes too;
/// ruling 9 leaves out only the goal terms of the other pools.
fn goal_tiers_pool(
    pool_id: &str,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'_>,
) -> bool {
    context.pool_specs.get(pool_id).is_some_and(|pool| {
        pool.goal_tiers.is_some() && scope_matches_instance(&pool.scope, instance)
    })
}

/// The candidate's net benefit (module doc). `weight` is the resource layer's effective weight
/// `W(k,p)` of a pool the task produces, with its step, when its term holds one; otherwise the
/// pool's base weight is `W`.
///
/// SCHED-C1a (register §1.299): with the task's fixed value `V` the sum starts at `V` and the
/// consumption is judged as before: `B = V` without one, `V` less its cost otherwise. #455 B1
/// (register §1.518): of its `produces` only the pools its term weighs above 0 are read, each a
/// production term at its term's step `Q` (a goal's `scale`), with its share of `ε` and its item;
/// no other produced pool is looked up, so neither its valuation nor an entry's pending amount
/// makes `B` unknown. #503 FIXV (register §1.550): `V` of either sign; a produced pool is read by
/// its gap weight `Γ` alone ([`PoolWeight::gap_weight_milli`]), at the step its term divides by (a
/// priced pool's `valuation.scale`), so its base valuation is never added to `V`; for a pool
/// without a valuation `Γ` is the whole weight, as before. #455 SL1 (register §1.540): a consumed
/// pool that writes `spend_line` needs no valuation and adds no term, no share of `ε` and no
/// consumed term, only its item `<pool>:-0`. #455 SL3 (register §1.559): below a line in effect on
/// it, the term `−P` and its item `<pool>:-⌈P⌉` (module doc, "Below a line").
fn judge(
    task: &TaskSpec,
    instance: &InstanceSnapshot,
    context: &PlacementContext<'_>,
    facts: &EvaluationFacts,
    weight: impl Fn(&str) -> Option<PoolWeight>,
) -> PolicyEvaluationResult<Judgement> {
    let unknown = |gap| Judgement::Unknown {
        gap,
        suggestions: Vec::new(),
    };
    let fixed_value = task.benefit_fixed_value_milli;
    // The entries checked below: a fixed value's `produces` are not (module doc).
    let checked: &[crate::ResourceEffectSpec] = match fixed_value {
        Some(_) => &[],
        None => &task.produces,
    };
    if fixed_value.is_none() && task.produces.is_empty() && task.consumes.is_empty() {
        return Ok(unknown(Gap::NoEffects));
    }
    // Every entry and every pool it touches, in declaration order, produces first. #455 SL1: a
    // pool that writes `spend_line` and that it consumes is no gap, its pending amount aside.
    for (index, effect) in checked.iter().chain(&task.consumes).enumerate() {
        if effect.is_pending() {
            return Ok(unknown(Gap::EntryPending(effect.pool_id.clone())));
        }
        if index >= checked.len() && spend_line_pool(&effect.pool_id, instance, context).is_some() {
            continue;
        }
        if let Err(gap) = valued_pool(&effect.pool_id, instance, context) {
            return Ok(unknown(gap));
        }
    }
    let overflow = || {
        PolicyEvaluationError::overflow(format!(
            "task '{}' net benefit overflowed on instance '{}'",
            task.id, instance.instance_id
        ))
    };
    let mut sum = ExactSum::new();
    // SCHED-C1a: a fixed value is exact, so it adds nothing to `ε`. #503 FIXV (register §1.550):
    // of either sign, 0 included, added as it is written.
    if let Some(value) = fixed_value {
        sum.add(u128::from(value.unsigned_abs()), 1, value < 0)
            .ok_or_else(overflow)?;
    }
    // SS-2d: the rounding bound `ε` of `sum`, accumulated as exactly (module doc).
    let mut tolerance = ExactSum::new();
    // #455 B1 ruling 9 (register §1.518): a fixed value's goal terms and their bounds, summed apart
    // and joined to `S` and `ε` at the end, so the pools' lines can read the two without them.
    let mut goal_sum = ExactSum::new();
    let mut goal_bound = ExactSum::new();
    let mut goal_items = 0_usize;
    // #455 RR3b ruling A1 (register §1.542): of those, the terms of pools that write `goal_tiers`,
    // which ruling 9's gate counts too, and the places in `items` of the others, which it leaves out.
    let mut counted_sum = ExactSum::new();
    let mut counted_bound = ExactSum::new();
    let mut left_out = Vec::<usize>::new();
    let mut downstream = false;
    let mut items = Vec::new();
    let mut seen = Vec::<&str>::new();
    for effect in &task.produces {
        if seen.contains(&effect.pool_id.as_str()) {
            continue;
        }
        seen.push(effect.pool_id.as_str());
        // `W` and `Q`: the pool's valuation's, its term's weight where it holds one; #455 B1, with
        // a fixed value, only a pool its term weighs above 0, at that term's step; #503 FIXV
        // (register §1.550): by its gap weight `Γ` alone, so a priced product's base valuation is
        // never added to the fixed value.
        let (weight_milli, scale) = match fixed_value {
            None => {
                let (_, valuation) =
                    valued_pool(&effect.pool_id, instance, context).map_err(|_| {
                        PolicyEvaluationError::invalid("a judged pool lost its valuation")
                    })?;
                (
                    weight(&effect.pool_id).map_or_else(
                        || u64::from(valuation.base_weight_milli),
                        |term| term.weight_milli,
                    ),
                    valuation.scale,
                )
            }
            Some(_) => match weight(&effect.pool_id) {
                Some(term) if term.gap_weight_milli > 0 => (term.gap_weight_milli, term.step),
                _ => continue,
            },
        };
        let produced = crate::resource_targets::per_run_yield(&task.produces, &effect.pool_id);
        downstream |= weight_milli > 0;
        let (terms, bounds) = match fixed_value {
            None => (&mut sum, &mut tolerance),
            Some(_) => {
                goal_items += 1;
                (&mut goal_sum, &mut goal_bound)
            }
        };
        let (numerator, denominator) = ratio(
            &[produced, u128::from(weight_milli)],
            &[u128::from(scale), 1_000],
        )
        .ok_or_else(overflow)?;
        terms
            .add(numerator, denominator, false)
            .ok_or_else(overflow)?;
        // SS-2d: `R/(2000·Q) + n·(2W+1)/(4000·Q)`.
        let rounding = rounding_numerator(
            produced,
            expected_entries(&task.produces, &effect.pool_id),
            weight_milli,
        )
        .ok_or_else(overflow)?;
        let (bound_numerator, bound_denominator) =
            ratio(&[rounding], &[u128::from(scale), 4_000]).ok_or_else(overflow)?;
        bounds
            .add(bound_numerator, bound_denominator, false)
            .ok_or_else(overflow)?;
        if fixed_value.is_some() {
            if goal_tiers_pool(&effect.pool_id, instance, context) {
                counted_sum
                    .add(numerator, denominator, false)
                    .ok_or_else(overflow)?;
                counted_bound
                    .add(bound_numerator, bound_denominator, false)
                    .ok_or_else(overflow)?;
            } else {
                left_out.push(items.len());
            }
        }
        items.push(format!(
            "{}:+{}",
            effect.pool_id,
            numerator / denominator.max(1)
        ));
    }
    let mut seen = Vec::<&str>::new();
    let mut readings = Vec::new();
    let mut wake_unix_ms = None;
    let mut consumed = Vec::new();
    let mut pressed = Vec::new();
    let mut eased: Option<Box<EasedPressing>> = None;
    for effect in &task.consumes {
        if seen.contains(&effect.pool_id.as_str()) {
            continue;
        }
        seen.push(effect.pool_id.as_str());
        // #455 SL1 (register §1.540): a pool whose spending a line governs, with no line in
        // effect, costs nothing whatever the amount: no term of `S`, no share of `ε`, no consumed
        // term (it has no valuation, so no lines and no capped order); its item says it was read.
        // #455 SL3 (register §1.559): with a line `L` in effect on the instance and a net
        // consumption `c` of the pool above 0 ([`line_read`]) its amount `r` is read as the pools'
        // lines read it; unknown, `B` is unknown as for a regenerating pool's reading; below the
        // line the consumption is pressed by an exact term `P`, no share of `ε`, its item
        // `<pool>:-⌈P⌉`, its reason `spend_line_pressed`; at or above the line nothing is added.
        if let Some(pool) = spend_line_pool(&effect.pool_id, instance, context) {
            match line_read(task, instance, context, facts, pool)? {
                LineRead::Free => items.push(format!("{}:-0", effect.pool_id)),
                LineRead::Unread(unread) => readings.push(unread),
                LineRead::Read {
                    line,
                    reading,
                    spent,
                    declared,
                    booked,
                    row,
                } => match pressing(line, reading, spent, declared)? {
                    None => items.push(format!("{}:-0", effect.pool_id)),
                    Some(charged) => {
                        if let Some(row) = row {
                            let by_rows = eased.get_or_insert_with(|| {
                                Box::new(EasedPressing {
                                    without_gain: ExactSum::new(),
                                    with_gain: ExactSum::new(),
                                    pools: Vec::new(),
                                })
                            });
                            for (less, amount) in [
                                (&mut by_rows.without_gain, row.without_gain),
                                (&mut by_rows.with_gain, row.with_gain),
                            ] {
                                let (numerator, denominator) = charged.cost;
                                less.add(numerator, denominator, false)
                                    .ok_or_else(overflow)?;
                                if let Some(by_row) = pressing(line, amount, spent, declared)? {
                                    let (numerator, denominator) = by_row.cost;
                                    less.add(numerator, denominator, true)
                                        .ok_or_else(overflow)?;
                                }
                            }
                            by_rows.pools.push(EasedPool {
                                pool_id: effect.pool_id.clone(),
                                above_read: row.without_gain > reading,
                                gain: row.with_gain > row.without_gain,
                            });
                        }
                        let (numerator, denominator) = charged.cost;
                        sum.add(numerator, denominator, true).ok_or_else(overflow)?;
                        // The fix round after the review: rounded up, as a valued consumption's
                        // item is, so a pressing (always above 0) never reads `-0`; `S` is exact.
                        items.push(format!(
                            "{}:-{}",
                            effect.pool_id,
                            numerator.div_ceil(denominator.max(1))
                        ));
                        pressed.push(with_amount_source(
                            pressed_reason(&effect.pool_id, line, reading, spent, &charged),
                            booked,
                        ));
                    }
                },
            }
            continue;
        }
        let (pool, valuation) = valued_pool(&effect.pool_id, instance, context)
            .map_err(|_| PolicyEvaluationError::invalid("a judged pool lost its valuation"))?;
        // SS-2g: in thousandths, so an expected consumption costs exactly its share; an integer
        // catalog's numerator is the `amount × 1000` of before. SCHED-C1f1 (register §1.303): an
        // amount read from a fact as it is in effect on the instance, an integer, so it adds to
        // no `m` of `ε`.
        let consumed_milli = crate::resource_targets::consumption_milli(
            task,
            &effect.pool_id,
            context.amounts.on(&instance.instance_id),
        )?;
        let weight_milli = weight(&effect.pool_id).map_or_else(
            || u64::from(valuation.base_weight_milli),
            |term| term.weight_milli,
        );
        // SS-2h (register §1.289): a unit consumed costs its full weight `W` whatever the pool's
        // fill; SS-2b's linear discount is retired. A regenerating pool still needs its reading,
        // as before (unknown or expired, `B` is unknown), and wakes the evaluation at its next
        // step.
        if let PoolProjection::Regenerating(_) = &pool.projection {
            // Workflow #522 BOOK-B4a-2: only whether the amount is known, so what no gate spends by.
            let Some(reading) = context.pool_values.read(effect.pool_id.as_str()) else {
                readings.push(pool);
                continue;
            };
            if project_pool_value(pool, reading.bound, &reading.snapshot, context.time.unix_ms)
                .is_err()
            {
                readings.push(pool);
                continue;
            }
            if let Ok(Some(next)) = next_pool_projection_change(
                pool,
                reading.bound,
                &reading.snapshot,
                context.time.unix_ms,
            ) {
                wake_unix_ms = min_wake(wake_unix_ms, Some(next));
            }
        }
        let (numerator, denominator) = ratio(
            &[consumed_milli, u128::from(weight_milli)],
            &[u128::from(valuation.scale), 1_000],
        )
        .ok_or_else(overflow)?;
        sum.add(numerator, denominator, true).ok_or_else(overflow)?;
        // SS-2d: `C/(2000·Q) + m·(2W+1)/(4000·Q)`, SS-2g's thousandths as `C`, the whole of `C`
        // (SS-2h: no share of it is discounted).
        let rounding = rounding_numerator(
            consumed_milli,
            expected_entries(&task.consumes, &effect.pool_id),
            weight_milli,
        )
        .ok_or_else(overflow)?;
        let (bound_numerator, bound_denominator) =
            ratio(&[rounding], &[u128::from(valuation.scale), 4_000]).ok_or_else(overflow)?;
        tolerance
            .add(bound_numerator, bound_denominator, false)
            .ok_or_else(overflow)?;
        items.push(format!(
            "{}:-{}",
            effect.pool_id,
            numerator.div_ceil(denominator.max(1))
        ));
        consumed.push(ConsumedTerm {
            pool_id: effect.pool_id.clone(),
            consumed_milli,
            weight_milli,
            scale: valuation.scale,
            cost: (numerator, denominator),
            bound: (bound_numerator, bound_denominator),
        });
    }
    if let Some(first) = readings.first() {
        // #455 P2 (register §1.505): a pool read from rows of a list names its list's key. The
        // reason is the one the evaluation's pool values give (#477 LF-1: `fact_stale` after a run
        // handed a `run_cap`).
        let fact_key = match &first.observation {
            ObservationRef::Fact { fact_key } | ObservationRef::ListRows { fact_key, .. } => {
                Some(fact_key.clone())
            }
            ObservationRef::Outcome { .. } => None,
        };
        return Ok(Judgement::Unknown {
            gap: Gap::ReadingUnknown {
                pool_id: first.id.clone(),
                fact_key,
                unknown_reason: context
                    .pool_values
                    .unknown_reason(first, facts, context.time),
            },
            suggestions: readings
                .iter()
                .map(|pool| resource_suggestion(pool, facts, context.pool_values, context.time))
                .collect(),
        });
    }
    // #455 B1: `S` and `ε` with the goal terms; ruling 9: without them beside, for the lines. The
    // goal terms' items lead `items`: a fixed value's every production item is one.
    if goal_items == 0 {
        return Ok(Judgement::Known {
            sum,
            tolerance,
            items,
            wake_unix_ms,
            downstream,
            consumed,
            without_goals: None,
            pressed,
            eased,
        });
    }
    let full_sum = sum.joined(&goal_sum).ok_or_else(overflow)?;
    let full_tolerance = tolerance.joined(&goal_bound).ok_or_else(overflow)?;
    // #455 RR3b ruling A1 (register §1.542): ruling 9's gate leaves out only the goal terms of pools
    // that do not write `goal_tiers`. With none left out it reads the sums with every term, as at
    // the line; with none counted (every goal term of such a pool) the sums of before.
    let without_goals = if left_out.is_empty() {
        None
    } else if left_out.len() == goal_items {
        Some(WithoutGoals {
            sum,
            tolerance,
            items: items[goal_items..].to_vec(),
        })
    } else {
        Some(WithoutGoals {
            sum: sum.joined(&counted_sum).ok_or_else(overflow)?,
            tolerance: tolerance.joined(&counted_bound).ok_or_else(overflow)?,
            items: items
                .iter()
                .enumerate()
                .filter(|(index, _)| !left_out.contains(index))
                .map(|(_, item)| item.clone())
                .collect(),
        })
    };
    Ok(Judgement::Known {
        sum: full_sum,
        tolerance: full_tolerance,
        items,
        wake_unix_ms,
        downstream,
        consumed,
        without_goals,
        pressed,
        eased,
    })
}

/// The expected duration `E` the utility term divides by (SCH-M ED-1): the pair's `E` when its
/// snapshot carries one, else the last settled run's duration, else the declared one; at least 1.
pub(super) fn expected_duration_ms(candidate: &PlacementCandidate) -> u64 {
    candidate
        .expected_runtime_ms
        .unwrap_or_else(|| {
            candidate
                .last_duration_ms
                .filter(|duration| *duration > 0)
                .unwrap_or(candidate.expected_duration_ms)
        })
        .max(1)
}

/// The benefit gate (module doc) over the score stage's ranked candidates, before the reserve
/// gate: an unjudged candidate passes untouched; a judged one passes with its known positive `B`
/// and `E`, or is deferred with `policy_benefit_nonpositive` or `benefit_unknown` and takes no
/// part in the allocation. `weights` holds, by work index, the effective weight of each pool
/// the candidate's resource term weighs, with its step. With `refreshing`, a candidate whose only
/// gap is an unknown reading asks the fact refresh for it through `affected`.
///
/// SS-2d (register §1.235): three ways for a known `B`. Within its rounding error (`|S| ≤ ε`)
/// it is `benefit_within_tolerance`: released (`zero_tier`, the allocation's last place in its
/// tier) or deferred; outside, as before, positive with `B` or `policy_benefit_nonpositive`.
///
/// SS-2h (register §1.289): every judged candidate is judged first; the pools' lines then decide
/// ([`capped::plan`], with the Runtime's `memory` of the capped episodes):
/// a consumer a capped round tries is kept with its own `B` whatever its sign, another consumer of
/// a capped pool is held, and a candidate that would pass but leave a pool below its hard line is
/// held. Without a valued pool nothing changes.
///
/// #455 RR3e ruling 1 (register §1.560; `contracts/resource-targets.md`, "A pool a run was told
/// enough to close the gap on"): `unread_goals` holds, by work index, the pools on which a goal that
/// covers the candidate waits for a reading because the production told under its gap left the
/// pool unread. With `refreshing`, a candidate held as not positive (`policy_benefit_nonpositive`)
/// asks the fact refresh for those pools' readings through `affected`, as one whose only gap is an
/// unknown reading does; a pool read from rows of a list is left out there, so nothing is asked for
/// it. A candidate that passes asks nothing. Ruling 2: every reading such a candidate, or one whose
/// net benefit is unknown, waits for is added to `waits` by its instance and key, refreshing or
/// not, so the owed reading of a list sees the candidates that wait on it. Fix round 1 (ruling 2):
/// a wait of one held as not positive is not due, so on an instance the idle action closed it
/// starts nothing, neither the fact refresh's reader nor a list's; one whose net benefit is unknown
/// is due, as before. Ruling 4: the lines' plan adds the waits of the consumers it holds on a pool
/// read from rows of a list that the runs left unread (`capped::plan`).
///
/// Workflow #522 BOOK-B4a-2 (the coordinator's rulings of 12-26, ruling 2): with `refreshing`, a
/// candidate the lines hold because their pool's amount is unknown asks for that pool's reading,
/// where its instance's resource books are in use ([`asking_for_pools`]).
///
/// BOOK-B4a-3: `stopped_goals` holds, by work index, the pools a goal bounds the candidate's turns on
/// whose key's row stopped. A capped round that passed a candidate for them holds it until the round
/// ends, before the check that would hold it for them again ([`super::hold_unbounded_turns`]), and a
/// round can last: another member of it may wait at another pool's line. So a candidate still waiting
/// for such a pool says so after the round's reason and asks for the reading as it did when it was
/// passed; what the round decides is unchanged.
///
/// BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b, question 3): a candidate the hard lines hold,
/// or a line in effect presses below passing, though what its pools' covering rows hold would let it
/// pass, and that its own reserves would let run once they are read (`reserves_would_pass`), is held
/// all the same and, with `refreshing`, asks for those pools' readings ([`asking_for_reads`]); where a
/// gain no reading showed is what it lacks it says so (`pool_amount_source` `book_gain_unread`). One
/// pressed so is no more due than any other held as not positive. Without a covering row nothing
/// changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn gate(
    context: &PlacementContext<'_>,
    facts: &EvaluationFacts,
    ranked: Vec<PlacementCandidate>,
    work: &mut [TaskWork],
    weights: &BTreeMap<usize, BTreeMap<String, PoolWeight>>,
    unread_goals: &BTreeMap<usize, Vec<String>>,
    stopped_goals: &BTreeMap<usize, Vec<String>>,
    refreshing: bool,
    affected: &mut Vec<AffectedCandidate>,
    memory: &mut CappedMemory,
    waits: &mut ListWaits,
    reserves_would_pass: &ReservesWouldPass<'_>,
) -> PolicyEvaluationResult<Vec<PlacementCandidate>> {
    // Phase 1: judge every judged candidate.
    let mut judged = Vec::with_capacity(ranked.len());
    for candidate in &ranked {
        if !candidate.judged {
            judged.push(None);
            continue;
        }
        let task = context
            .tasks
            .get(candidate.task_id.as_str())
            .map(|(_, task)| *task)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "judged task '{}' is missing from the catalog",
                    candidate.task_id
                ))
            })?;
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == candidate.instance_id)
            .ok_or_else(|| {
                PolicyEvaluationError::invalid(format!(
                    "judged candidate's instance '{}' is missing from the snapshot",
                    candidate.instance_id
                ))
            })?;
        let candidate_weights = weights.get(&candidate.work_index);
        let judgement = judge(task, instance, context, facts, |pool_id| {
            candidate_weights.and_then(|weights| weights.get(pool_id).copied())
        })?;
        judged.push(Some((task, instance, judgement)));
    }
    // Phase 2 (SS-2h): the pools' lines and the capped spending order.
    let dispositions = {
        let known = ranked
            .iter()
            .zip(&judged)
            .map(|(candidate, judged)| match judged {
                Some((
                    task,
                    _,
                    Judgement::Known {
                        sum,
                        tolerance,
                        consumed,
                        ..
                    },
                )) => Some(capped::Known {
                    candidate,
                    task,
                    sum,
                    tolerance,
                    consumed,
                }),
                _ => None,
            })
            .collect::<Vec<_>>();
        capped::plan(context, facts, &ranked, &known, work, memory, waits)?
    };
    // Phase 3: decide. A candidate that waits for readings asks the fact refresh for them, lending
    // the reader its catalog rank before the score stage, with its manual offset (D2 model §3.4);
    // #455 RR3e ruling 2: and the readings are noted as waited for on its instance; fix round 1
    // (ruling 2): `due` whether the candidate is due, false for one held as not positive.
    let mut ask = |candidate: &PlacementCandidate,
                   task_work: &TaskWork,
                   instance: &InstanceSnapshot,
                   suggestions: &[DetectionSuggestion],
                   due: bool| {
        for suggestion in suggestions {
            waits.note(
                &instance.instance_id,
                &suggestion.fact_key,
                &candidate.task_id,
                due,
            );
        }
        if refreshing {
            affected.extend(asking_candidate(
                context,
                candidate,
                task_work,
                instance,
                suggestions,
                !due,
            ));
        }
    };
    // Workflow #522 BOOK-B4a-2: those the lines hold on a pool of unknown amount.
    let mut held_unknown = Vec::new();
    let mut kept = Vec::with_capacity(ranked.len());
    for ((mut candidate, judged), disposition) in ranked.into_iter().zip(judged).zip(dispositions) {
        let Some((task, instance, judgement)) = judged else {
            kept.push(candidate);
            continue;
        };
        let expected = expected_duration_ms(&candidate);
        let task_work = &mut work[candidate.work_index];
        match judgement {
            Judgement::Known {
                sum,
                tolerance,
                items,
                wake_unix_ms,
                downstream,
                consumed: _,
                without_goals,
                pressed,
                eased,
            } => {
                let defer = |task_work: &mut TaskWork, reason: DecisionReason| {
                    task_work.state = SchedulingDecisionState::Deferred;
                    task_work.reasons.push(reason);
                    if let Some(wake) = wake_unix_ms.filter(|wake| *wake > context.time.unix_ms) {
                        task_work.next_wake_unix_ms =
                            min_wake(task_work.next_wake_unix_ms, Some(wake));
                    }
                };
                // SS-2h: a capped pool's order decides before the sign of `B`. SCHED-C1a: a `B`
                // computed from a fixed value says so first, whatever the gate then decides. #455
                // SL3 (register §1.559): so does each pressing below a pool's line, after it.
                let (hold, below_trigger, trigger_at) = match disposition {
                    Disposition::Held(held) => {
                        note_pressed(task_work, &pressed);
                        note_fixed_value(task_work, task, saturating_milli(sum.floor()), expected);
                        let asks = refreshing.then_some(&mut held_unknown);
                        let said = line_hold_reason(
                            context,
                            &candidate,
                            task_work,
                            held,
                            asks,
                            reserves_would_pass,
                        )?;
                        let goal_pools = stopped_goals
                            .get(&candidate.work_index)
                            .filter(|_| capped::passed_for_goal_pool(&said));
                        defer(task_work, said);
                        if let Some(goal_pools) = goal_pools
                            && let Some(first) = goal_pools
                                .first()
                                .and_then(|pool_id| context.pool_specs.get(pool_id.as_str()))
                        {
                            let unknown_reason =
                                context
                                    .pool_values
                                    .unknown_reason(first, facts, context.time);
                            task_work
                                .reasons
                                .push(capped::unknown_goal_reason(first, unknown_reason));
                            if refreshing {
                                let unread = goal_pools.iter().map(String::as_str);
                                held_unknown.extend(asking_for_pools(
                                    context, &candidate, task_work, unread,
                                ));
                            }
                        }
                        continue;
                    }
                    Disposition::Member { benefit, mut slot } => {
                        note_pressed(task_work, &pressed);
                        note_fixed_value(task_work, task, benefit.benefit_milli, expected);
                        // SS-2h fix 1: a fallback of its block that waits takes the wake a held
                        // candidate takes.
                        slot.wake_unix_ms =
                            wake_unix_ms.filter(|wake| *wake > context.time.unix_ms);
                        candidate.benefit = Some(benefit);
                        candidate.capped = Some(*slot);
                        if let Some(record) = task_work.record.as_mut() {
                            record.benefit = Some(benefit);
                        }
                        kept.push(candidate);
                        continue;
                    }
                    Disposition::Normal {
                        hold,
                        below_trigger,
                        trigger_at,
                    } => (hold, below_trigger, trigger_at),
                };
                let benefit_milli = saturating_milli(sum.floor());
                // #455 B1 ruling 9 (register §1.518): below the trigger line of a regenerating pool
                // it consumes, whether a task with a fixed value may spend is judged without its
                // goal terms, as before them; once it passes, its order reads `B` with them. Ruling
                // 11: a reason judged without them lists no goal term and says so once. #455 RR3b
                // ruling A1 (register §1.542): only the goal terms of pools that do not write
                // `goal_tiers` are left out; the others are counted and listed.
                let (gated_sum, gated_tolerance, gated_items, uncounted) = match &without_goals {
                    Some(plain) if below_trigger => (
                        &plain.sum,
                        &plain.tolerance,
                        plain.items.as_slice(),
                        GOAL_TERMS_UNCOUNTED,
                    ),
                    _ => (&sum, &tolerance, items.as_slice(), ""),
                };
                let gated_milli = saturating_milli(gated_sum.floor());
                // SS-2d: within its rounding error the sign is not trusted (module doc). #455 SL1
                // (register §1.540): a sum without a rounding bound is exact, so its sign is: the
                // only such known `B` that is not positive is a task without a fixed value whose
                // only effects consume pools whose spending a line governs, `S = ε = 0`.
                let within = gated_sum.within(gated_tolerance).ok_or_else(|| {
                    PolicyEvaluationError::invalid(format!(
                        "task '{}' net benefit tolerance is negative on instance '{}'",
                        task.id, instance.instance_id
                    ))
                })? && !gated_tolerance.is_zero();
                // SCHED-C1a: the `B` the decision reads, with the goal terms once it passes, else the
                // one judged (ruling 11).
                let passes = !within && gated_milli > 0;
                note_pressed(task_work, &pressed);
                note_fixed_value(
                    task_work,
                    task,
                    if passes { benefit_milli } else { gated_milli },
                    expected,
                );
                if within {
                    let tier = if !task.is_benefit_realization() {
                        ZeroTier::Unmarked
                    } else if !downstream {
                        ZeroTier::NoDownstreamValue
                    } else if context.last_result(task, instance).is_some_and(|state| {
                        state.terminal_state == Some(TaskTerminalState::Failed)
                    }) {
                        ZeroTier::LatestFailed
                    } else {
                        ZeroTier::Released
                    };
                    let mut said = tolerance_reason(
                        (gated_milli, gated_sum),
                        (saturating_milli(gated_tolerance.ceil()), gated_tolerance),
                        tier,
                        gated_items,
                    );
                    said.detail.push_str(uncounted);
                    task_work.reasons.push(said);
                    if matches!(tier, ZeroTier::Released) {
                        // SS-2h: a released one is held by a pool's lines as a positive one is.
                        if let Some(held) = hold {
                            let asks = refreshing.then_some(&mut held_unknown);
                            let said = line_hold_reason(
                                context,
                                &candidate,
                                task_work,
                                held,
                                asks,
                                reserves_would_pass,
                            )?;
                            defer(task_work, said);
                            continue;
                        }
                        // Every later gate applies; the allocation takes it last in its tier.
                        candidate.zero_tier = true;
                        kept.push(candidate);
                        continue;
                    }
                    task_work.state = SchedulingDecisionState::Deferred;
                    if let Some(wake) = wake_unix_ms.filter(|wake| *wake > context.time.unix_ms) {
                        task_work.next_wake_unix_ms =
                            min_wake(task_work.next_wake_unix_ms, Some(wake));
                    }
                    let reads = pressed_reads(
                        &candidate,
                        eased.as_deref(),
                        (gated_sum, gated_tolerance),
                        hold.as_ref(),
                        reserves_would_pass,
                    )?;
                    note_unread_gains(task_work, &reads.gains);
                    if refreshing {
                        held_unknown.extend(asking_for_reads(
                            context,
                            &candidate,
                            task_work,
                            &reads.pools,
                            true,
                        ));
                    }
                    continue;
                }
                if passes {
                    // SS-2h: positive, but a pool's lines hold it (its hard line, or a capped
                    // pool's order).
                    if let Some(held) = hold {
                        let asks = refreshing.then_some(&mut held_unknown);
                        let said = line_hold_reason(
                            context,
                            &candidate,
                            task_work,
                            held,
                            asks,
                            reserves_would_pass,
                        )?;
                        defer(task_work, said);
                        continue;
                    }
                    // #503 WAKE (register §1.549; `contracts/scheduling/README.md`, "Below a
                    // pool's trigger line"): on an asleep instance, below the trigger line of a
                    // regenerating pool it consumes whose lines read, it is no reason to wake the
                    // instance before its release; it waits, kept by no later gate, and the round
                    // goes on to the instance's next candidate. With no release after now it
                    // passes as on an awake instance.
                    if let Some(trigger) = &trigger_at
                        && let Some(release) =
                            asleep_release(context, &candidate, task_work, trigger, expected)?
                    {
                        task_work.state = SchedulingDecisionState::Deferred;
                        task_work.reasons.push(asleep_below_trigger_reason(
                            &candidate.instance_id,
                            trigger,
                            release,
                        ));
                        task_work.next_wake_unix_ms = Some(release);
                        continue;
                    }
                    let known = KnownBenefit {
                        benefit_milli,
                        expected_duration_ms: expected,
                        fixed_value_milli: task.benefit_fixed_value_milli,
                    };
                    candidate.benefit = Some(known);
                    if let Some(record) = task_work.record.as_mut() {
                        record.benefit = Some(known);
                    }
                    kept.push(candidate);
                    continue;
                }
                task_work.state = SchedulingDecisionState::Deferred;
                let mut said = nonpositive_reason(gated_milli, expected, gated_items);
                said.detail.push_str(uncounted);
                task_work.reasons.push(said);
                if let Some(wake) = wake_unix_ms.filter(|wake| *wake > context.time.unix_ms) {
                    task_work.next_wake_unix_ms = min_wake(task_work.next_wake_unix_ms, Some(wake));
                }
                // #455 RR3e ruling 1 (register §1.560): held so while a goal that covers it waits on
                // a pool the production told under the goal's gap left unread, it asks for that
                // pool's reading, the key and reason a trigger that reads the pool asks for.
                if let Some(pools) = unread_goals.get(&candidate.work_index) {
                    let suggestions = pools
                        .iter()
                        .filter_map(|pool_id| context.pool_specs.get(pool_id.as_str()))
                        .map(|pool| {
                            resource_suggestion(pool, facts, context.pool_values, context.time)
                        })
                        .collect::<Vec<_>>();
                    ask(&candidate, task_work, instance, &suggestions, false);
                }
                // Workflow #522 BOOK-B4b-3: held so by pressings that what its pools' covering rows hold
                // would ease enough, it asks for their readings.
                let reads = pressed_reads(
                    &candidate,
                    eased.as_deref(),
                    (gated_sum, gated_tolerance),
                    hold.as_ref(),
                    reserves_would_pass,
                )?;
                note_unread_gains(task_work, &reads.gains);
                if refreshing {
                    held_unknown.extend(asking_for_reads(
                        context,
                        &candidate,
                        task_work,
                        &reads.pools,
                        true,
                    ));
                }
            }
            Judgement::Unknown { gap, suggestions } => {
                task_work.state = SchedulingDecisionState::Deferred;
                task_work.reasons.push(unknown_reason(&gap));
                if !suggestions.is_empty() {
                    ask(&candidate, task_work, instance, &suggestions, true);
                }
            }
        }
    }
    affected.extend(held_unknown);
    Ok(kept)
}

/// Workflow #522 BOOK-B4b-3: whether a candidate's own reserves would let it run once what its pools'
/// rows hold is read ([`crate::resource_targets::passes_once_read`]).
pub(super) type ReservesWouldPass<'r> =
    dyn Fn(&PlacementCandidate) -> PolicyEvaluationResult<bool> + 'r;

/// The reason of a hold of the pools' lines, and what the held candidate asks the fact refresh for,
/// through `asks` when it takes any. Workflow #522 BOOK-B4a-2 (ruling 2): the reading of the pool whose
/// amount is unknown. BOOK-B4b-3: the readings that would lift the hold, when its own reserves would
/// then let it run; the reason says where a gain no reading showed is what it lacks.
fn line_hold_reason(
    context: &PlacementContext<'_>,
    candidate: &PlacementCandidate,
    task_work: &TaskWork,
    held: capped::LineHold,
    asks: Option<&mut Vec<AffectedCandidate>>,
    reserves_would_pass: &ReservesWouldPass<'_>,
) -> PolicyEvaluationResult<DecisionReason> {
    let reads = if held.reads.is_empty() || !reserves_would_pass(candidate)? {
        LiftingReads::default()
    } else {
        held.reads
    };
    if let Some(asks) = asks {
        let unknown = held.unknown_pool.as_deref();
        asks.extend(asking_for_pools(context, candidate, task_work, unknown));
        asks.extend(asking_for_reads(
            context,
            candidate,
            task_work,
            &reads.pools,
            false,
        ));
    }
    Ok(with_gain_unread(held.reason, &reads.gains))
}

/// Workflow #522 BOOK-B4b-3: the readings that would let a candidate pressed below its pools' lines
/// pass, judged by `(sum, tolerance)`, by what the covering rows of those pools hold (`eased`), with
/// those that would lift the pools' own `hold` of it when there is one; none where no reading would lift
/// that hold, where its own reserves would then hold it, and without a covering row.
fn pressed_reads(
    candidate: &PlacementCandidate,
    eased: Option<&EasedPressing>,
    (sum, tolerance): (&ExactSum, &ExactSum),
    hold: Option<&capped::LineHold>,
    reserves_would_pass: &ReservesWouldPass<'_>,
) -> PolicyEvaluationResult<LiftingReads> {
    let Some(eased) = eased else {
        return Ok(LiftingReads::default());
    };
    let mut reads = eased
        .lifting_reads(sum, tolerance)
        .ok_or_else(|| PolicyEvaluationError::overflow("a pressing by a row overflowed"))?;
    let lifted = !reads.is_empty() && hold.is_none_or(|hold| !hold.reads.is_empty());
    if !lifted || !reserves_would_pass(candidate)? {
        return Ok(LiftingReads::default());
    }
    if let Some(hold) = hold {
        reads.join(&hold.reads);
    }
    Ok(reads)
}

/// Workflow #522 BOOK-B4b-3: says on each `spend_line_pressed` of a held candidate that the gain of its
/// pool, one of `gains`, is what it lacks.
fn note_unread_gains(task_work: &mut TaskWork, gains: &[String]) {
    if gains.is_empty() {
        return;
    }
    for reason in &mut task_work.reasons {
        if reason.outcome.is(PolicyCode::SpendLinePressed) {
            *reason = with_gain_unread(reason.clone(), gains);
        }
    }
}

/// #503 WAKE (register §1.549, the coordinator's ruling 1 as fix round 1 states it;
/// `contracts/scheduling/README.md`, "Below a pool's trigger line"): when a consumer that would
/// pass on an asleep instance below a regenerating pool's trigger line is let through: the earlier
/// of the time the pool reaches the line (`trigger`, the earliest of such pools it consumes) and
/// the end of its chance less its expected duration `expected`. Its chance ends at the earliest
/// time at which what lets it run now stops for a reason of time: its trigger's and its feedback
/// stop's own boundaries (`TaskWork::chance_end_unix_ms`, which never holds a regenerating pool's
/// projection step, whatever its value: that is the evaluation's next reading of the pool, no end
/// of anything) and the end of the activity window open now. `None` when that release is not after
/// the evaluation: the consumer passes as on an awake instance. Fix round 2 (review F7): the run
/// that release leaves room for is the longer of `expected` and the duration the candidate's
/// dispatch would carry (its pair's measured `E`, else the declared one), which the host's
/// day-boundary fit checks, so a release at a window's end is never later than that fit allows.
fn asleep_release(
    context: &PlacementContext<'_>,
    candidate: &PlacementCandidate,
    task_work: &TaskWork,
    trigger: &TriggerAt,
    expected: u64,
) -> PolicyEvaluationResult<Option<u64>> {
    let now = context.time.unix_ms;
    let window_end = context
        .profiles
        .iter()
        .find(|profile| profile.id == candidate.activity_profile_id)
        .map(|profile| activity_window_at(profile, now))
        .transpose()?
        .flatten()
        .map(|window| window.until_unix_ms);
    let run = expected.max(candidate.expected_duration_ms);
    let release = match min_wake(task_work.chance_end_unix_ms, window_end) {
        Some(end) => trigger.unix_ms.min(end.saturating_sub(run)),
        None => trigger.unix_ms,
    };
    Ok((release > now).then_some(release))
}

/// `B` or `ε` in milli as a record value, saturated at the `i64` range.
pub(super) fn saturating_milli(value: i128) -> i64 {
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}

/// SS-2d: `benefit_within_tolerance` (info; `benefit_milli` ⌊S⌋, `tolerance_milli` ⌈ε⌉,
/// `zero_tier`); the developer text also gives `S` and `ε` as exact reduced fractions in milli.
fn tolerance_reason(
    (benefit_milli, sum): (i64, &ExactSum),
    (tolerance_milli, tolerance): (i64, &ExactSum),
    tier: ZeroTier,
    items: &[String],
) -> DecisionReason {
    let outcome = Outcome::new(PolicyCode::BenefitWithinTolerance)
        .benefit_milli(benefit_milli)
        .tolerance_milli(tolerance_milli)
        .zero_tier(tier);
    reason_with(
        outcome,
        format!(
            "benefit_milli={benefit_milli} tolerance_milli={tolerance_milli} zero_tier={} sum={} \
             tolerance={} items={}",
            tier.as_str(),
            sum.fraction(),
            tolerance.fraction(),
            items.join(",")
        ),
    )
}

/// SCHED-C1a (register §1.299): a judged candidate whose task has a fixed value carries
/// `benefit_fixed_value` with the `B` its decision reads before its other reasons; SCHED-C1f1
/// (register §1.303 SC1F-4): after the warnings `consumption_fact_unusable`, which come first.
fn note_fixed_value(task_work: &mut TaskWork, task: &TaskSpec, benefit_milli: i64, expected: u64) {
    if let Some(value) = task.benefit_fixed_value_milli {
        let first = leading_warnings(task_work);
        task_work
            .reasons
            .insert(first, fixed_value_reason(benefit_milli, value, expected));
    }
}

/// SCHED-C1f1 (register §1.303 SC1F-4): how many warnings `consumption_fact_unusable` open a
/// decision, which come before `benefit_fixed_value` and (#455 SL3) `spend_line_pressed`.
fn leading_warnings(task_work: &TaskWork) -> usize {
    task_work
        .reasons
        .iter()
        .take_while(|reason| reason.outcome.is(PolicyCode::ConsumptionFactUnusable))
        .count()
}

/// #455 SL3 (register §1.559): a judged candidate pressed below the lines of pools it consumes
/// carries `spend_line_pressed` for each, in its consumption's order, placed as
/// `benefit_fixed_value` is: before its other reasons, after the warnings
/// `consumption_fact_unusable`. [`note_fixed_value`] runs after it, so `benefit_fixed_value`
/// comes first.
fn note_pressed(task_work: &mut TaskWork, pressed: &[DecisionReason]) {
    let first = leading_warnings(task_work);
    for (offset, reason) in pressed.iter().enumerate() {
        task_work.reasons.insert(first + offset, reason.clone());
    }
}

/// #455 SL3 (register §1.559): `spend_line_pressed` (info; `pool_id`, `line_at_least` `L`,
/// `pool_reading` `r`, `consumption` `c`, `line_shortfall` `d`, `pressing_milli` ⌊P⌋); the
/// developer text also gives `P` as an exact reduced fraction in milli. Each integer is saturated
/// at the `i64` range of a record value.
fn pressed_reason(
    pool_id: &str,
    line: u64,
    reading: i128,
    spent: u64,
    charged: &Pressing,
) -> DecisionReason {
    let (numerator, denominator) = charged.cost;
    let floor = i64::try_from(numerator / denominator.max(1)).unwrap_or(i64::MAX);
    let outcome = Outcome::new(PolicyCode::SpendLinePressed)
        .pool_id(pool_id)
        .line_at_least(i64::try_from(line).unwrap_or(i64::MAX))
        .pool_reading(saturating_milli(reading))
        .consumption(i64::try_from(spent).unwrap_or(i64::MAX))
        .line_shortfall(i64::try_from(charged.shortfall).unwrap_or(i64::MAX))
        .pressing_milli(floor);
    reason_with(
        outcome,
        format!(
            "pool_id={pool_id} line_at_least={line} pool_reading={reading} consumption={spent} \
             line_shortfall={} pressing_milli={floor} pressing={numerator}/{denominator}",
            charged.shortfall
        ),
    )
}

/// SCHED-C1a (register §1.299): `benefit_fixed_value` (info; `benefit_milli` `B`,
/// `fixed_value_milli` `V`, `expected_duration_ms` `E`).
fn fixed_value_reason(benefit_milli: i64, fixed_value_milli: i64, expected: u64) -> DecisionReason {
    let outcome = Outcome::new(PolicyCode::BenefitFixedValue)
        .benefit_milli(benefit_milli)
        .fixed_value_milli(fixed_value_milli)
        .expected_duration_ms(expected);
    reason_with(
        outcome,
        format!(
            "benefit_milli={benefit_milli} fixed_value_milli={fixed_value_milli} \
             expected_duration_ms={expected}"
        ),
    )
}

/// `policy_benefit_nonpositive` (info; `benefit_milli`).
fn nonpositive_reason(benefit_milli: i64, expected: u64, items: &[String]) -> DecisionReason {
    let outcome = Outcome::new(PolicyCode::PolicyBenefitNonpositive)
        .benefit_milli(benefit_milli)
        .expected_duration_ms(expected);
    reason_with(
        outcome,
        format!(
            "benefit_milli={benefit_milli} expected_duration_ms={expected} items={}",
            items.join(",")
        ),
    )
}

/// `benefit_unknown` (info; `benefit_gap`; `pool_id`, `fact_key`, `unknown_reason` when they
/// apply).
fn unknown_reason(gap: &Gap) -> DecisionReason {
    let (token, pool_id) = match gap {
        Gap::NoEffects => (BenefitGap::NoEffects, None),
        Gap::EntryPending(pool) => (BenefitGap::EntryPending, Some(pool)),
        Gap::ValuationPending(pool) => (BenefitGap::ValuationPending, Some(pool)),
        Gap::ValuationMissing(pool) => (BenefitGap::ValuationMissing, Some(pool)),
        Gap::ReadingUnknown { pool_id, .. } => (BenefitGap::ReadingUnknown, Some(pool_id)),
    };
    let mut outcome = Outcome::new(PolicyCode::BenefitUnknown).benefit_gap(token);
    let mut detail = format!("benefit_gap={}", token.as_str());
    if let Some(pool_id) = pool_id {
        outcome = outcome.pool_id(pool_id.as_str());
        detail.push_str(&format!(" pool_id={pool_id}"));
    }
    if let Gap::ReadingUnknown {
        fact_key,
        unknown_reason,
        ..
    } = gap
    {
        if let Some(fact_key) = fact_key {
            outcome = outcome.fact_key(fact_key.as_str());
            detail.push_str(&format!(" fact_key={fact_key}"));
        }
        if let Some(unknown_reason) = unknown_reason {
            outcome = outcome.unknown_reason(UnknownReasonToken(*unknown_reason));
            detail.push_str(&format!(
                " unknown_reason={}",
                unknown_token(*unknown_reason)
            ));
        }
    }
    reason_with(outcome, detail)
}
