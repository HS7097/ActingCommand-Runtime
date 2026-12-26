// SPDX-License-Identifier: AGPL-3.0-only

#[test]
fn roi_comparison_waits_until_roi_becomes_stable() {
    let baseline = color_target_evaluation("target/button", [0, 0, 0], true);
    let changed = color_target_evaluation("target/button", [8, 0, 0], true);
    assert!(!target_evaluations_stable_for_wait(&baseline, &changed));
    assert!(target_evaluations_stable_for_wait(&changed, &changed));
}

#[test]
fn roi_comparison_passes_static_roi_on_first_followup_frame() {
    let baseline = color_target_evaluation("target/button", [0, 0, 0], true);
    assert!(target_evaluations_stable_for_wait(&baseline, &baseline));
}

#[test]
fn roi_comparison_rejects_continuously_changing_roi() {
    let mut previous = color_target_evaluation("target/button", [0, 0, 0], true);
    for mean in [[3, 0, 0], [6, 0, 0], [9, 0, 0]] {
        let current = color_target_evaluation("target/button", mean, true);
        assert!(!target_evaluations_stable_for_wait(&previous, &current));
        previous = current;
    }
}

// `package` 58: a colour share is compared by its share (10 thousandths) and its region's median (2
// levels a channel), so an area that still changes is not taken as still.
#[test]
fn roi_comparison_reads_a_colour_shares_numbers() {
    let share = |share_milli: u32, median: [u8; 3]| {
        let mut evaluation = TargetEvaluation::not_evaluated(
            "tab/on",
            actingcommand_recognition_pack::TargetKind::ColorShare,
        );
        evaluation.passed = true;
        evaluation.color_share = Some(Box::new(
            actingcommand_contract::TaskDiagnosticColorShareData {
                region: actingcommand_contract::OcrRegionRect {
                    x: 0,
                    y: 0,
                    width: 40,
                    height: 25,
                },
                pixels: 1000,
                near_pixels: u64::from(share_milli),
                share_milli,
                min_milli: 700,
                colors: vec![[250, 210, 60]],
                tolerance: 16,
                median,
            },
        ));
        evaluation
    };
    let baseline = share(800, [250, 210, 60]);
    for (current, stable) in [
        (share(810, [252, 208, 60]), true),
        (share(811, [250, 210, 60]), false),
        (share(800, [250, 213, 60]), false),
    ] {
        assert_eq!(
            target_evaluations_stable_for_wait(&baseline, &current),
            stable,
            "{current:?}"
        );
    }
}

#[test]
fn roi_comparison_resets_when_target_fails() {
    let baseline = color_target_evaluation("target/button", [0, 0, 0], true);
    let failed = color_target_evaluation("target/button", [0, 0, 0], false);
    assert!(!target_evaluations_stable_for_wait(&baseline, &failed));
    assert!(!target_evaluations_stable_for_wait(&failed, &baseline));
    assert!(target_evaluations_stable_for_wait(&baseline, &baseline));
}
#[test]
fn page_namespace_matches_operation_anchors_without_blind_split() {
    assert_eq!(canonical_page_anchor("fixture-game-a", "fixture-game-a/home"), "home");
    assert_eq!(
        canonical_page_anchor("fixture-game-a", "fixture-game-a/navigation/home_to_task"),
        "navigation/home_to_task"
    );
    assert_eq!(canonical_page_anchor("fixture-game-a", "home"), "home");
    assert!(page_anchor_matches("fixture-game-a", "fixture-game-a/home", "home"));
    assert!(page_anchor_matches("fixture-game-a", "home", "home"));
    assert!(page_anchor_matches(
        "fixture-game-a",
        "fixture-game-a/quickswitch_dropdown",
        "quickswitch_dropdown"
    ));
    assert!(!page_anchor_matches(
        "fixture-game-a",
        "fixture-game-c/home",
        "home"
    ));
}
