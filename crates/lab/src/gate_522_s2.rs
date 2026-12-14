// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S2 (the coordinator's ruling of 12-14 on board #522; `contracts/display-adapter.md`
//! section 14, "The sweep"): the layout probe's sweep of the factor, on scores given by hand, with
//! no frame, no package and no clock but a counter.
//!
//! - `s2_the_sweep_steps_coarse_over_its_range_and_fine_around_a_centre`: from 1500 to 1875 by 10
//!   the coarse factors are 1500, 1510, ..., 1870 and 1875; the fine ones by 1 around 1735 are 1725
//!   to 1745, held to the range at either end (1500 to 1510, 1865 to 1875).
//! - `s2_the_coarse_scan_stops_two_steps_past_a_high_enough_best`: a best of 0.9 (at least 0.8);
//!   0.88 lies within 0.05 of it, 0.84 below, 0.86 within (the count starts again), 0.80 and 0.79
//!   below twice in a row: the coarse scan stops at 1070, never scores 1080 to 1100, and the fine
//!   scan scores what it had not around 1020.
//! - `s2_a_best_below_the_floor_or_one_drop_alone_never_stops_early`: a best of 0.7 with every later
//!   step far below it scans the whole range; a best of 0.95 with one step far below and the next
//!   within 0.05 scans it whole too.
//! - `s2_the_best_is_the_middle_of_its_run_of_equal_scores`: five candidates of one score are a
//!   run whose middle is the best; of four, the lower middle; a higher score alone is the best; no
//!   candidate, none.
//! - `s2_past_its_time_limit_a_sweep_ends_where_it_got_and_says_so`: a limit passed after three
//!   candidates leaves the curve at those three, `complete` false, the best among them; a limit
//!   passed before the first still scores it.

use crate::layout_probe::{SweepPlan, SweepPoint, best_point, sweep_factors};
use std::cell::Cell;

/// A candidate of `score` at `factor`, qualifying when it reaches 0.95.
fn point(factor: u32, score: f32) -> SweepPoint {
    SweepPoint {
        factor_milli: factor,
        score,
        qualified: score >= 0.95,
    }
}

/// The score `table` gives `factor` (0.1 for a factor it does not name).
fn from_table(table: &[(u32, f32)], factor: u32) -> f32 {
    table
        .iter()
        .find(|(at, _)| *at == factor)
        .map_or(0.1, |(_, score)| *score)
}

/// The factors of a curve, in order.
fn factors(curve: &[SweepPoint]) -> Vec<u32> {
    curve.iter().map(|point| point.factor_milli).collect()
}

#[test]
fn s2_the_sweep_steps_coarse_over_its_range_and_fine_around_a_centre() {
    let plan = SweepPlan {
        from: 1500,
        to: 1875,
        coarse: 10,
        fine: 1,
    };
    let coarse = plan.coarse_factors();
    let mut expected = (1500..=1870).step_by(10).collect::<Vec<u32>>();
    expected.push(1875);
    assert_eq!(coarse, expected);
    assert_eq!(plan.fine_factors(1735), (1725..=1745).collect::<Vec<u32>>());
    assert_eq!(plan.fine_factors(1500), (1500..=1510).collect::<Vec<u32>>());
    assert_eq!(plan.fine_factors(1875), (1865..=1875).collect::<Vec<u32>>());
    // A range of one factor is that factor alone.
    let single = SweepPlan {
        from: 1735,
        to: 1735,
        coarse: 10,
        fine: 1,
    };
    assert_eq!(single.coarse_factors(), [1735]);
    assert_eq!(single.fine_factors(1735), [1735]);
}

#[test]
fn s2_the_coarse_scan_stops_two_steps_past_a_high_enough_best() {
    let plan = SweepPlan {
        from: 1000,
        to: 1100,
        coarse: 10,
        fine: 5,
    };
    let table: [(u32, f32); 13] = [
        (1000, 0.50),
        (1010, 0.70),
        (1015, 0.80),
        (1020, 0.90),
        (1025, 0.89),
        (1030, 0.88),
        (1040, 0.84),
        (1050, 0.86),
        (1060, 0.80),
        (1070, 0.79),
        (1080, 0.99),
        (1090, 0.99),
        (1100, 0.99),
    ];
    let scored = Cell::new(Vec::<u32>::new());
    let run = sweep_factors(
        plan,
        |factor| {
            let mut asked = scored.take();
            asked.push(factor);
            scored.set(asked);
            Ok(point(factor, from_table(&table, factor)))
        },
        || Ok(false),
    )
    .expect("the sweep runs");
    assert!(run.stopped_early, "{run:?}");
    assert!(run.complete, "{run:?}");
    // The coarse scan to 1070, then the fine scan's new factors around 1020, smallest first.
    assert_eq!(
        scored.take(),
        [1000, 1010, 1020, 1030, 1040, 1050, 1060, 1070, 1015, 1025]
    );
    assert_eq!(
        factors(&run.curve),
        [1000, 1010, 1015, 1020, 1025, 1030, 1040, 1050, 1060, 1070]
    );
    let best = run.best.expect("a best");
    assert_eq!(best.factor_milli, 1020, "{run:?}");
    assert!((best.score - 0.90).abs() < 1e-6, "{run:?}");
    assert!(!best.qualified, "{run:?}");
}

#[test]
fn s2_a_best_below_the_floor_or_one_drop_alone_never_stops_early() {
    let plan = SweepPlan {
        from: 1000,
        to: 1050,
        coarse: 10,
        fine: 10,
    };
    // A best of 0.7, below the floor of 0.8: every later step far below it, no early stop.
    let low: [(u32, f32); 6] = [
        (1000, 0.70),
        (1010, 0.30),
        (1020, 0.20),
        (1030, 0.10),
        (1040, 0.10),
        (1050, 0.10),
    ];
    let run = sweep_factors(
        plan,
        |factor| Ok(point(factor, from_table(&low, factor))),
        || Ok(false),
    )
    .expect("the sweep runs");
    assert!(!run.stopped_early, "{run:?}");
    assert_eq!(factors(&run.curve), [1000, 1010, 1020, 1030, 1040, 1050]);
    assert_eq!(run.best.map(|best| best.factor_milli), Some(1000));

    // A best of 0.95: one step far below, the next within 0.05 of it, and so on: the count starts
    // again each time and the whole range is scanned.
    let jitter: [(u32, f32); 6] = [
        (1000, 0.95),
        (1010, 0.80),
        (1020, 0.92),
        (1030, 0.80),
        (1040, 0.93),
        (1050, 0.80),
    ];
    let run = sweep_factors(
        plan,
        |factor| Ok(point(factor, from_table(&jitter, factor))),
        || Ok(false),
    )
    .expect("the sweep runs");
    assert!(!run.stopped_early, "{run:?}");
    assert_eq!(factors(&run.curve), [1000, 1010, 1020, 1030, 1040, 1050]);
    let best = run.best.expect("a best");
    assert_eq!(best.factor_milli, 1000, "{run:?}");
    assert!(best.qualified, "{run:?}");
}

#[test]
fn s2_the_best_is_the_middle_of_its_run_of_equal_scores() {
    let curve = [
        point(1496, 0.97),
        point(1497, 0.98),
        point(1498, 1.0),
        point(1499, 1.0),
        point(1500, 1.0),
        point(1501, 1.0),
        point(1502, 1.0),
        point(1503, 0.98),
    ];
    assert_eq!(best_point(&curve).map(|best| best.factor_milli), Some(1500));
    // Four of one score: the lower middle.
    assert_eq!(
        best_point(&curve[..6]).map(|best| best.factor_milli),
        Some(1499)
    );
    // A higher score alone is the best.
    let mut single = curve;
    single[1].score = 1.5;
    assert_eq!(
        best_point(&single).map(|best| best.factor_milli),
        Some(1497)
    );
    assert_eq!(best_point(&[]), None);
}

#[test]
fn s2_past_its_time_limit_a_sweep_ends_where_it_got_and_says_so() {
    let plan = SweepPlan {
        from: 1000,
        to: 1100,
        coarse: 10,
        fine: 1,
    };
    let asked = Cell::new(0_u32);
    let run = sweep_factors(
        plan,
        |factor| {
            Ok(point(
                factor,
                f32::from(u16::try_from(factor - 990).unwrap_or(0)) / 1000.0,
            ))
        },
        || {
            asked.set(asked.get() + 1);
            // Asked before the second, the third and the fourth candidate: past the limit then.
            Ok(asked.get() >= 3)
        },
    )
    .expect("the sweep runs");
    assert!(!run.complete, "{run:?}");
    assert!(!run.stopped_early, "{run:?}");
    assert_eq!(factors(&run.curve), [1000, 1010, 1020]);
    assert_eq!(run.best.map(|best| best.factor_milli), Some(1020));

    // Past the limit before the first: the first is scored all the same, and nothing more.
    let run =
        sweep_factors(plan, |factor| Ok(point(factor, 0.5)), || Ok(true)).expect("the sweep runs");
    assert!(!run.complete, "{run:?}");
    assert_eq!(factors(&run.curve), [1000]);
    assert_eq!(run.best.map(|best| best.factor_milli), Some(1000));
}
