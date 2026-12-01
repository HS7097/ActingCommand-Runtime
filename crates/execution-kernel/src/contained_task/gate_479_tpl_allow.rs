// SPDX-License-Identifier: AGPL-3.0-only

// #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): a task prepared for an
// instance judges every template comparison of its run under that instance's template allowance,
// through its one evaluator: an operation's guard (`verify_template`) and a page's required and
// forbidden marks take the same bar, the threshold lowered by the allowance, and their evidence
// says when the score reached only that bar. Without an allowance the task judges and records as
// before. Only the task prepared with an allowance takes it.
//
// The frames are synthetic: a black 64 x 16 frame with a page marker pixel and a patterned 8 x 6
// badge whose right half is dimmed to three tenths, so the badge template scores below 1 there.
// The score is read from the evaluation itself, and each threshold is set from it: 0.024 above
// it (reached by an allowance of 30 thousandths and not without one) and 0.04 above it (reached
// by neither).

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    AssetResolver, RecognitionPackError, RecognitionPackResult, TemplateAllowanceEvidence,
    TemplateReach, load_pack_from_json_str,
};
use serde_json::{Value, json};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 16;
const BADGE_WIDTH: u32 = 8;
const BADGE_HEIGHT: u32 = 6;
const BADGE_X: u32 = 20;
const BADGE_Y: u32 = 2;
/// An allowance of 30 thousandths.
const THIRTY: TemplateAllowance = TemplateAllowance::from_milli(30);

/// The badge's pixels: a pattern with no black pixel; `dimmed` takes its right half to three
/// tenths of its brightness.
fn badge(dimmed: bool) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..BADGE_HEIGHT {
        for x in 0..BADGE_WIDTH {
            let pixel = [
                ((x * 17 + y * 7) % 251 + 1) as u8,
                ((x * 11 + y * 19 + 23) % 239 + 1) as u8,
                ((x * 5 + y * 29 + 41) % 227 + 1) as u8,
            ];
            if dimmed && x >= BADGE_WIDTH / 2 {
                pixels.extend(pixel.map(|value| (u16::from(value) * 3 / 10) as u8));
            } else {
                pixels.extend_from_slice(&pixel);
            }
        }
    }
    pixels
}

/// What a frame shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// The page `other`'s green marker at (1, 0) and the dimmed badge.
    OtherWithBadge,
    /// The page `terminal`'s yellow marker at (2, 0).
    Terminal,
}

fn pixels(shown: Shown) -> Vec<u8> {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    let mut put = |x: u32, y: u32, rgb: &[u8]| {
        let start = ((y * WIDTH + x) * 3) as usize;
        pixels[start..start + 3].copy_from_slice(rgb);
    };
    match shown {
        Shown::OtherWithBadge => {
            put(1, 0, &[0, 255, 0]);
            let icon = badge(true);
            for y in 0..BADGE_HEIGHT {
                for x in 0..BADGE_WIDTH {
                    let start = ((y * BADGE_WIDTH + x) * 3) as usize;
                    put(BADGE_X + x, BADGE_Y + y, &icon[start..start + 3]);
                }
            }
        }
        Shown::Terminal => put(2, 0, &[255, 255, 0]),
    }
    pixels
}

fn scene(shown: Shown) -> Scene {
    Scene::from_rgb8(WIDTH, HEIGHT, &pixels(shown)).expect("scene")
}

fn frame(shown: Shown) -> Frame {
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels(shown),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
}

/// The badge template's PNG, undimmed.
#[derive(Debug)]
struct BadgeAsset(Vec<u8>);

impl AssetResolver for BadgeAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == "badge.png" {
            Ok(self.0.clone())
        } else {
            Err(RecognitionPackError::fatal("no such fixture asset"))
        }
    }
}

/// The pack: the two page markers and the badge template at `threshold`, searched around the
/// badge.
fn evaluator(threshold: f64) -> RecognitionEvaluator {
    let marker = |id: &str, x: u32, rgb: [u8; 3]| {
        json!({"type": "color", "id": id, "region": {"x": x, "y": 0, "width": 1, "height": 1},
               "expected": rgb})
    };
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": WIDTH, "height": HEIGHT},
            "defaults": {"color_max_distance": 0.0},
            "targets": [
                marker("page/other", 1, [0, 255, 0]),
                marker("page/terminal", 2, [255, 255, 0]),
                {"type": "template", "id": "icon/badge", "template_path": "badge.png",
                 "region": {"x": 16, "y": 0, "width": 16, "height": 12}, "threshold": threshold}
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    let png = Frame::from_pixels(
        BADGE_WIDTH,
        BADGE_HEIGHT,
        badge(false),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("badge frame")
    .png_for_artifact()
    .expect("badge PNG");
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(BadgeAsset(png)))
        .expect("recognition evaluator")
}

fn detector(pages: Value) -> PageDetector {
    PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.6", "pages": pages})).expect("page set"),
    )
    .expect("page detector")
}

/// The badge's score on the frame that shows it, as recognition scores it; the fixture keeps it
/// low enough that both thresholds set from it are thresholds.
fn badge_score() -> f32 {
    let score = evaluator(0.5)
        .evaluate_target(&scene(Shown::OtherWithBadge), "icon/badge")
        .expect("the badge is evaluated")
        .template
        .expect("template evidence")
        .score;
    assert!(
        score > 0.5 && score < 0.95,
        "the dimmed badge scores {score}"
    );
    score
}

/// One operation from `other` to `terminal`, the task's target page, guarded by the badge
/// template: a task of `threshold`, prepared with `allowance` when one is given.
fn task(threshold: f64, allowance: Option<TemplateAllowance>) -> PreparedContainedTask {
    let control: TaskControl = serde_json::from_value(json!({
        "schema_version": PHASED_CONTROL_SCHEMA,
        "package_id": "neutral.allowance.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "timeout_ms": 1000
    }))
    .expect("task control");
    let program: TaskProgram = serde_json::from_value(json!({
        "schema_version": "0.9", "task_id": "task", "game": "neutral", "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT}, "target_page": "terminal",
        "operations": [{
            "id": "confirm", "from": "other", "to": "terminal",
            "click": {"kind": "rect", "x": 50, "y": 4, "width": 8, "height": 8},
            "guard": {"page_id": "other", "target_id": "icon/badge",
                      "expected_rect": {"x": 50, "y": 4, "width": 8, "height": 8},
                      "verify_template": "icon/badge"}
        }]
    }))
    .expect("task program");
    let prepared = PreparedContainedTask {
        control,
        program,
        evaluator: evaluator(threshold),
        detector: detector(json!([
            {"id": "neutral/other", "required": ["page/other"]},
            {"id": "neutral/terminal", "required": ["page/terminal"]}
        ])),
        entry_page: None,
        scheduling_outcome: None,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    };
    match allowance {
        Some(allowance) => prepared.with_template_allowance(allowance),
        None => prepared,
    }
}

/// A device that shows `other` with the badge until the first input, then `terminal`; it keeps
/// every input and the guard's evaluations. Its clock is a scripted runtime's, which plays no
/// frame of this run and which only this device's waits advance.
struct BadgeRuntime {
    shown: Shown,
    inputs: Vec<InputAction>,
    guard: Vec<RecognitionPackResult<TargetEvaluation>>,
    clock: ScriptedRuntime,
}

impl BadgeRuntime {
    fn new() -> Self {
        Self {
            shown: Shown::OtherWithBadge,
            inputs: Vec::new(),
            guard: Vec::new(),
            clock: ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(1, 1, &[[0, 0, 0]])]]),
        }
    }
}

impl ContainedTaskRuntime for BadgeRuntime {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        Ok(frame(self.shown).into())
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inputs.push(action);
        self.shown = Shown::Terminal;
        Ok(())
    }

    fn record(&mut self, _trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        Ok(())
    }

    fn record_guard_evaluation(
        &mut self,
        _target_id: Option<&str>,
        result: Option<&RecognitionPackResult<TargetEvaluation>>,
        _evaluation: ContainedTaskGuardEvaluation,
    ) -> Result<(), Self::Error> {
        self.guard.extend(result.cloned());
        Ok(())
    }

    fn monotonic_now(&mut self) -> Instant {
        self.clock.monotonic_now()
    }

    fn pause(&mut self, duration: Duration) {
        self.clock.pause(duration);
    }
}

/// The guard's evaluation: every one the run recorded concluded and judged alike (a step may look
/// again before its input); the first of them.
fn guard_evaluation(runtime: &BadgeRuntime) -> &TargetEvaluation {
    let Some(Ok(first)) = runtime.guard.first() else {
        panic!("a guard evaluation that concluded: {:?}", runtime.guard);
    };
    for later in &runtime.guard {
        let Ok(later) = later else {
            panic!("every guard evaluation concluded: {:?}", runtime.guard);
        };
        assert_eq!(later.passed, first.passed, "{:?}", runtime.guard);
        assert_eq!(later.template, first.template, "{:?}", runtime.guard);
    }
    first
}

/// The badge's row on `page`.
fn badge_row(page: &PageEvaluation) -> &TargetEvaluation {
    &page
        .target_results
        .iter()
        .find(|target| target.target_id == "icon/badge")
        .expect("the badge's row")
        .evaluation
}

/// The page set the page checks read: a page that requires the badge and one that forbids it.
fn badge_pages() -> PageDetector {
    detector(json!([
        {"id": "neutral/badged", "required": ["icon/badge"]},
        {"id": "neutral/clear", "required": ["page/other"], "forbidden": ["icon/badge"]}
    ]))
}

// A threshold 0.024 above the badge's score: with an allowance of 30 the guard passes and the
// input is sent, the page that requires the badge matches and the page that forbids it does not,
// each by the allowance alone; the guard's evaluation and both page rows are one evidence, the
// declared threshold, the score, the allowance 30 and `reached` `allowance`. Without one the
// guard refuses with no input, the required badge is missing and the forbidden one absent, and no
// evidence names an allowance.
#[test]
fn tpl_allow_the_guard_and_the_page_marks_judge_under_the_tasks_one_allowance() {
    let score = badge_score();
    let threshold = f64::from(score) + 0.024;
    let shown = scene(Shown::OtherWithBadge);

    let allowed = task(threshold, Some(THIRTY));
    assert_eq!(allowed.template_allowance(), THIRTY);
    let mut runtime = BadgeRuntime::new();
    let _ = allowed.run(&mut runtime);
    assert_eq!(runtime.inputs.len(), 1, "the guard let the input through");
    let guard = guard_evaluation(&runtime);
    assert!(guard.passed, "{guard:?}");
    let evidence = guard.template.expect("the guard's template evidence");
    assert!(evidence.score < evidence.threshold, "{evidence:?}");
    assert_eq!(
        evidence.allowance,
        Some(TemplateAllowanceEvidence {
            allowance_milli: 30,
            reached: TemplateReach::Allowance,
        })
    );
    let pages = badge_pages();
    let badged = pages
        .evaluate_page(&allowed.evaluator, &shown, "neutral/badged")
        .expect("the required page");
    let clear = pages
        .evaluate_page(&allowed.evaluator, &shown, "neutral/clear")
        .expect("the forbidding page");
    assert!(
        badged.matched,
        "the required badge is seen by the allowance"
    );
    assert!(
        !clear.matched,
        "the forbidden badge is present by the allowance"
    );
    assert_eq!(clear.forbidden_passed, 1);
    for row in [badge_row(&badged), badge_row(&clear)] {
        assert!(row.passed);
        assert_eq!(
            row.template, guard.template,
            "one evidence for page and guard"
        );
    }

    let plain = task(threshold, None);
    assert_eq!(plain.template_allowance(), TemplateAllowance::NONE);
    let mut runtime = BadgeRuntime::new();
    let Err(ContainedTaskRunError::Task(error)) = plain.run(&mut runtime) else {
        panic!("without the allowance the guard refuses the input");
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskGuardRefused.as_str()
    );
    assert!(runtime.inputs.is_empty(), "zero inputs");
    let guard = guard_evaluation(&runtime);
    assert!(!guard.passed);
    assert_eq!(guard.template.expect("template evidence").allowance, None);
    let badged = pages
        .evaluate_page(&plain.evaluator, &shown, "neutral/badged")
        .expect("the required page");
    let clear = pages
        .evaluate_page(&plain.evaluator, &shown, "neutral/clear")
        .expect("the forbidding page");
    assert!(!badged.matched);
    assert!(clear.matched);
    for row in [badge_row(&badged), badge_row(&clear)] {
        assert!(!row.passed);
        assert_eq!(row.template.expect("template evidence").allowance, None);
    }
}

// A threshold 0.04 above the badge's score: an allowance of 30 does not reach it either. The
// guard refuses with no input and its evidence says `neither`; the required badge is missing and
// the forbidden one absent, by the same evidence.
#[test]
fn tpl_allow_a_score_past_the_allowance_fails_with_the_allowance_recorded() {
    let threshold = f64::from(badge_score()) + 0.04;
    let allowed = task(threshold, Some(THIRTY));
    let mut runtime = BadgeRuntime::new();
    let Err(ContainedTaskRunError::Task(error)) = allowed.run(&mut runtime) else {
        panic!("the guard refuses the input");
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskGuardRefused.as_str()
    );
    assert!(runtime.inputs.is_empty(), "zero inputs");
    let guard = guard_evaluation(&runtime);
    assert!(!guard.passed);
    let reached = Some(TemplateAllowanceEvidence {
        allowance_milli: 30,
        reached: TemplateReach::Neither,
    });
    assert_eq!(
        guard.template.expect("template evidence").allowance,
        reached
    );
    let shown = scene(Shown::OtherWithBadge);
    let pages = badge_pages();
    let badged = pages
        .evaluate_page(&allowed.evaluator, &shown, "neutral/badged")
        .expect("the required page");
    let clear = pages
        .evaluate_page(&allowed.evaluator, &shown, "neutral/clear")
        .expect("the forbidding page");
    assert!(!badged.matched);
    assert!(clear.matched);
    assert_eq!(badge_row(&badged).template, guard.template);
    assert_eq!(badge_row(&clear).template, guard.template);
}

// Without an allowance, a task prepared with `TemplateAllowance::NONE` judges and records byte for
// byte as one never given an allowance: the same guard verdict and the same serialized guard and
// page evaluations, which carry no `allowance` member, for a threshold the score reaches and one
// it does not. Only the task prepared with an allowance takes it: two tasks from one fixture, one
// prepared with 30, the other not, judge the same threshold apart.
#[test]
fn tpl_allow_none_is_byte_for_byte_and_only_the_prepared_task_takes_an_allowance() {
    let score = badge_score();
    let shown = scene(Shown::OtherWithBadge);
    for threshold in [f64::from(score) - 0.01, f64::from(score) + 0.024] {
        let never = task(threshold, None);
        let none = task(threshold, Some(TemplateAllowance::NONE));
        let mut never_runtime = BadgeRuntime::new();
        let mut none_runtime = BadgeRuntime::new();
        let never_result = never.run(&mut never_runtime).is_ok();
        let none_result = none.run(&mut none_runtime).is_ok();
        assert_eq!(never_result, none_result, "{threshold}");
        assert_eq!(never_runtime.inputs.len(), none_runtime.inputs.len());
        let never_guard =
            serde_json::to_string(guard_evaluation(&never_runtime)).expect("serialize");
        let none_guard = serde_json::to_string(guard_evaluation(&none_runtime)).expect("serialize");
        assert_eq!(never_guard, none_guard, "{threshold}");
        assert!(!none_guard.contains("allowance"), "{none_guard}");
        let pages = badge_pages();
        for page in ["neutral/badged", "neutral/clear"] {
            let never_page = serde_json::to_string(
                &pages
                    .evaluate_page(&never.evaluator, &shown, page)
                    .expect("page"),
            )
            .expect("serialize");
            let none_page = serde_json::to_string(
                &pages
                    .evaluate_page(&none.evaluator, &shown, page)
                    .expect("page"),
            )
            .expect("serialize");
            assert_eq!(never_page, none_page, "{threshold} {page}");
            assert!(!none_page.contains("allowance"), "{none_page}");
        }
        let guard = guard_evaluation(&none_runtime);
        let template = guard.template.expect("template evidence");
        assert_eq!(guard.passed, template.score >= template.threshold);
    }

    let threshold = f64::from(score) + 0.024;
    let set = task(threshold, Some(THIRTY));
    let unset = task(threshold, None);
    let on_set = set
        .evaluator
        .evaluate_target(&shown, "icon/badge")
        .expect("evaluated");
    let on_unset = unset
        .evaluator
        .evaluate_target(&shown, "icon/badge")
        .expect("evaluated");
    assert!(on_set.passed && !on_unset.passed);
    assert_eq!(unset.template_allowance(), TemplateAllowance::NONE);
}
