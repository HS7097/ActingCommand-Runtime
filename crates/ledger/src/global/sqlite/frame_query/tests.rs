// SPDX-License-Identifier: AGPL-3.0-only

//! #422 LN-7c Q, test T-plan (`rd-1026/ln7c/final-query.md` §1.3, §7 row Q): statements W, L and
//! K, on an empty database built as a new root's is, pass the plan rule (no scan of a ledger table,
//! the type index only with a sequence bound or as a one-entry seek, no history-wide index) and
//! their plans equal their golden texts (`plan_w.txt`, `plan_l.txt`, `plan_k.txt`). A plan that
//! changes needs a deliberate re-record, which needs the coordinator's approval. The rule is held
//! for all three statements before any text is compared; then every statement whose plan is not
//! its golden text prints its whole plan as it is now, between two marker lines, so a re-record
//! can copy it from the test's output (fix round 1). The keyed statement of a moved frame's owner
//! point passes the rule too.

use super::super::plan_check::{PlanCheck, check_plan};
use super::{CHANGES, DIAGNOSTICS, KEPT, LIVE, OWNER, WAITS};

#[test]
fn ln7c_q_t_plan_w_l_and_k_pass_the_rule_and_equal_their_golden_plans() {
    let statements = [
        ("W", "plan_w.txt", WAITS, include_str!("plan_w.txt")),
        ("L", "plan_l.txt", LIVE, include_str!("plan_l.txt")),
        ("K", "plan_k.txt", KEPT, include_str!("plan_k.txt")),
    ];
    let checks = statements
        .iter()
        .map(|(name, golden_file, sql, golden)| (*name, *golden_file, check_plan(sql), *golden))
        .collect::<Vec<(&str, &str, PlanCheck, &str)>>();
    // The rule first, for every statement.
    let broken = checks
        .iter()
        .filter(|(_, _, check, _)| !check.violations.is_empty())
        .map(|(name, _, check, _)| {
            format!(
                "statement {name} breaks the plan rule: {:?}\nits plan:\n{}",
                check.violations,
                check.plan.join("\n")
            )
        })
        .collect::<Vec<_>>();
    assert!(broken.is_empty(), "{}", broken.join("\n\n"));
    // Then the texts: every statement whose plan differs prints its whole plan.
    let differing = checks
        .iter()
        .filter(|(_, _, check, golden)| check.plan != golden.lines().collect::<Vec<_>>())
        .map(|(name, golden_file, check, _)| {
            format!(
                "statement {name}'s plan is not its golden text {golden_file}; its plan now:\n\
                 ----- begin {golden_file} -----\n{}\n----- end {golden_file} -----",
                check.plan.join("\n")
            )
        })
        .collect::<Vec<_>>();
    assert!(differing.is_empty(), "{}", differing.join("\n\n"));
}

#[test]
fn ln7c_q_t_plan_the_owner_point_statement_passes_the_rule() {
    let check = check_plan(OWNER);
    assert!(
        check.violations.is_empty(),
        "{:?}\n{}",
        check.violations,
        check.plan.join("\n")
    );
}

/// The diagnostic JSON objects of ended runs: statement D passes the rule (no scan of a ledger
/// table, the type index only with a sequence bound, no history-wide index, no automatic index on
/// a ledger table), every ledger access is an index named by the statement or a key, and its plan
/// equals its golden text (`plan_d.txt`); a plan that differs is printed whole between two marker
/// lines, as T-plan prints it, so a re-record can copy it.
#[test]
fn diag_evict_t_plan_statement_d_passes_the_rule_and_equals_its_golden_plan() {
    let check = check_plan(DIAGNOSTICS);
    assert!(
        check.violations.is_empty(),
        "statement D breaks the plan rule: {:?}\nits plan:\n{}",
        check.violations,
        check.plan.join("\n")
    );
    for step in check
        .plan
        .iter()
        .filter(|step| step.trim_start().starts_with("SEARCH "))
    {
        assert!(
            step.contains(" USING INDEX ledger_")
                || step.contains(" USING COVERING INDEX ledger_")
                || step.contains(" USING INTEGER PRIMARY KEY (rowid=?)")
                || step.contains(" USING PRIMARY KEY (target_kind=? AND target_id=?")
                || step.contains(" USING AUTOMATIC COVERING INDEX (run_id=?) LEFT-JOIN"),
            "statement D reads by an index or a key: {step}\n{}",
            check.plan.join("\n")
        );
    }
    let golden = include_str!("plan_d.txt");
    assert!(
        check.plan == golden.lines().collect::<Vec<_>>(),
        "statement D's plan is not its golden text plan_d.txt; its plan now:\n\
         ----- begin plan_d.txt -----\n{}\n----- end plan_d.txt -----",
        check.plan.join("\n")
    );
}

/// Workflow #503 FR-1: statement C passes the rule; every access it makes is a range above its
/// head (the type index with a sequence bound, the frame index's sequence index) or a key.
#[test]
fn fr1_t_plan_statement_c_passes_the_rule_and_reads_only_ranges_above_its_head() {
    let check = check_plan(CHANGES);
    assert!(
        check.violations.is_empty(),
        "{:?}\n{}",
        check.violations,
        check.plan.join("\n")
    );
    for step in check
        .plan
        .iter()
        .filter(|step| step.trim_start().starts_with("SEARCH "))
    {
        assert!(
            step.contains("(event_type=? AND sequence>?)")
                || step.contains("ledger_frame_refs_sequence (sequence>?)")
                || step.contains("INTEGER PRIMARY KEY (rowid=?)"),
            "statement C reads a range above its head or a key: {step}\n{}",
            check.plan.join("\n")
        );
    }
}
