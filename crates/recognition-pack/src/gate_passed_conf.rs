// SPDX-License-Identifier: AGPL-3.0-only

// PASSED-CONF (contracts/selection-graph.md, "Feature values"; contracts/business-identity-
// consensus.md; contracts/resource-readings.md, "List readings"): the confidence of a `passed`
// feature whose target is a template. A template that did not pass carries 1000 less its score in
// milli, the score held to 0..=1000 first, so that its "no" is as sure as its score is low; one
// that passed carries its score as before. Each feature is projected from a template evaluation
// built by hand with the score and the verdict the test names; every value is made up.

use super::{CandidateFeatureDeclaration, feature_value};
use crate::{TargetEvaluation, TargetKind, TemplateEvaluation};
use actingcommand_contract::CandidateFeature;
use serde_json::json;

// The `passed` feature `marked`.
fn marked() -> CandidateFeatureDeclaration {
    serde_json::from_value(json!({"name": "marked", "value": "passed"})).expect("a passed feature")
}

// A template evaluation of the score `score` against the line 0.9, with the verdict `passed`.
fn template(score: f32, passed: bool) -> TargetEvaluation {
    let mut evaluation = TargetEvaluation::not_evaluated("card/mark", TargetKind::Template);
    evaluation.passed = passed;
    evaluation.template = Some(TemplateEvaluation {
        x: 0,
        y: 0,
        width: 8,
        height: 6,
        raw_score: score,
        score,
        threshold: 0.9,
        scale_milli: None,
        luma: None,
        allowance: None,
        smoothed: None,
    });
    evaluation
}

// The feature `marked` projected from `evaluation`.
fn projected(evaluation: &TargetEvaluation) -> Option<CandidateFeature> {
    feature_value(&marked(), evaluation).expect("the feature is projected")
}

fn boolean(value: bool, confidence: i64) -> Option<CandidateFeature> {
    Some(CandidateFeature::Boolean {
        value,
        confidence: Some(confidence),
    })
}

// Test 1: a template that did not pass, its score far below the line (125 milli), is a "no" at
// 1000 less its score, 875.
#[test]
fn passed_conf_t1_a_template_far_below_its_line_is_a_sure_no() {
    assert_eq!(projected(&template(0.125, false)), boolean(false, 875));
}

// Test 2: a template that passed is a "yes" at its score (937 milli), as before.
#[test]
fn passed_conf_t2_a_template_that_passed_keeps_its_score() {
    assert_eq!(projected(&template(0.9375, true)), boolean(true, 937));
}

// Test 3: a template that did not pass, its score just below the line of 900 (875 milli), is a
// "no" at 125: barely sure.
#[test]
fn passed_conf_t3_a_template_just_below_its_line_is_a_barely_sure_no() {
    assert_eq!(projected(&template(0.875, false)), boolean(false, 125));
}

// Test 4: a score below 0 or above 1000 milli is held to 0..=1000 before it is subtracted, so the
// "no" of a template that did not pass stays within 0..=1000: -250 milli gives 1000, 1250 gives 0.
#[test]
fn passed_conf_t4_a_score_outside_0_to_1000_is_held_before_it_is_subtracted() {
    assert_eq!(projected(&template(-0.25, false)), boolean(false, 1000));
    assert_eq!(projected(&template(1.25, false)), boolean(false, 0));
}
