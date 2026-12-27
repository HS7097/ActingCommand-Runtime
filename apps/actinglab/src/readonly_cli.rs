// SPDX-License-Identifier: AGPL-3.0-only

use super::lab2_cli::refuse_repeated_options;
use super::{
    CliError, CliOutcome, FlagArgs, GlobalOptions, RecognitionEvaluator, Scene,
    finish_semantic_result_with_ledger, parse_optional_duration_ms, read_user_config,
    record_env_needs_detection, record_env_resolved, reject_legacy_session_routing,
    resolve_instance_id, semantic_ledger_context, target_argument,
};
use crate::flag_args::reads::{FlagReads, ReadPart};
use actingcommand_lab::{
    CurrentPageRequest, DetectPageOutput, DetectPageRequest, DetectPageResponse, IsVisibleRequest,
    ReadonlyRecognitionInput, RecognizeRequest, RecognizeResponse,
};
use actingcommand_ledger::IdKind;
use serde::Serialize;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// Workflow #434 LAB-5B3: the flags `recognize-artifact` reads. Workflow #434 LAB-5B4: each list
/// of this file parses its command's line (`FlagArgs::parse_reading`), with the positionals it
/// names.
pub(super) const RECOGNIZE_ARTIFACT_READS: FlagReads = FlagReads {
    row: "recognize-artifact",
    parts: &[&ReadPart {
        options: &["--request"],
        switches: &[],
        refused: &[],
    }],
    positionals: &[],
};

/// Workflow #434 LAB-5B3: the flags `recognize` reads: the legacy routing it refuses, its target,
/// and the frame input and package of the four readers. #479 TPL-OFFLINE: and the template
/// allowance its reading judges under ([`TEMPLATE_ALLOWANCE_READS`]). Workflow #522 S2: and the
/// display rule its frames are read under (`offline_rule::DISPLAY_RULE_READS`), as each of the four
/// readers.
pub(super) const RECOGNIZE_READS: FlagReads = FlagReads {
    row: "recognize",
    parts: &[
        &super::commands::device_commands::LEGACY_ROUTING_READS,
        &ReadPart {
            options: &["--target"],
            switches: &[],
            refused: &[],
        },
        &READONLY_INPUT_READS,
        &TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &[],
};

/// Workflow #434 LAB-5B3: the flags `detect-page` reads. #479 TPL-ALLOW: and the template
/// allowance its reading judges under ([`TEMPLATE_ALLOWANCE_READS`]).
pub(super) const DETECT_PAGE_READS: FlagReads = FlagReads {
    row: "detect-page",
    parts: &[
        &super::commands::device_commands::LEGACY_ROUTING_READS,
        &ReadPart {
            options: &[],
            switches: &["--check-pages"],
            refused: &[],
        },
        &READONLY_INPUT_READS,
        &TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &[],
};

/// #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): the option that gives an
/// offline reading the template allowance of the instance whose frame it reads, in thousandths.
/// #479 TPL-OFFLINE: every reading of a saved frame that judges templates without an instance
/// takes it: the six readers (`recognize`, `detect-page`, `current-page`, `is-visible`,
/// `tap-target`, `navigate`), `layout probe`, and the `--scene` paths of `observe`, `do`, `ensure`
/// and `wait`.
pub(super) const TEMPLATE_ALLOWANCE_FLAG: &str = "--template-allowance-milli";

/// #479 TPL-OFFLINE: the member of an answer given [`TEMPLATE_ALLOWANCE_FLAG`]: the allowance the
/// reading judged under, in thousandths. No answer without the option has it.
pub(super) const TEMPLATE_ALLOWANCE_MEMBER: &str = "template_allowance_milli";

/// #479 TPL-ALLOW: the part of the read lists of `detect-page` and `layout probe` that reads the
/// template allowance; #479 TPL-OFFLINE: and of `recognize`, `current-page`, `is-visible`,
/// `tap-target` and `navigate`.
pub(super) const TEMPLATE_ALLOWANCE_READS: ReadPart = ReadPart {
    options: &[TEMPLATE_ALLOWANCE_FLAG],
    switches: &[],
    refused: &[],
};

/// #479 TPL-ALLOW: the template allowance `--template-allowance-milli` gives, a whole number of
/// thousandths; none without it. With it a saved frame answers what the runs of an instance of
/// that allowance see: every template comparison takes the bar the allowance lowers
/// (`RecognitionEvaluator::with_template_allowance`, the evaluator's own, as a run's), and a mark
/// that passed only by it says so (`template.allowance`). #479 TPL-OFFLINE: within the range of
/// the instance key it stands for (`actingcommand_lab::template_allowance_bounds`, 0 to 80): a
/// value that is no whole number is `validation_failed` naming the option `wrong_type`, one
/// outside the range `out_of_range` with `range_min` and `range_max`, before anything is loaded
/// or read.
pub(super) fn template_allowance_option(
    flags: &FlagArgs,
) -> CliOutcome<Option<actingcommand_recognition_pack::TemplateAllowance>> {
    let Some(text) = flags.optional(TEMPLATE_ALLOWANCE_FLAG) else {
        return Ok(None);
    };
    let (min, max) = actingcommand_lab::template_allowance_bounds();
    let refused = |problem: &str| {
        let mut details = json!({
            "argument": TEMPLATE_ALLOWANCE_FLAG,
            "argument_problem": problem,
        });
        if problem == "out_of_range" {
            details["range_min"] = json!(min);
            details["range_max"] = json!(max);
        }
        CliError::usage(format!(
            "{TEMPLATE_ALLOWANCE_FLAG} takes a whole number of thousandths from {min} to {max}, the range of an instance's template allowance; got {text}"
        ))
        .with_details(details)
    };
    let milli = text.parse::<i64>().map_err(|_| refused("wrong_type"))?;
    u32::try_from(milli)
        .ok()
        .filter(|milli| (min..=max).contains(milli))
        .map(|milli| Some(actingcommand_recognition_pack::TemplateAllowance::from_milli(milli)))
        .ok_or_else(|| refused("out_of_range"))
}

/// #479 TPL-OFFLINE: `answer` with [`TEMPLATE_ALLOWANCE_MEMBER`] when `--template-allowance-milli`
/// `given` an allowance, unchanged otherwise. An answer the member cannot go into, one that is no
/// JSON object, is refused, never answered without it. #479 TPL-LIVE: the live forms that judge
/// the Runtime's frames themselves give the instance's own allowance here when it is above 0.
pub(super) fn with_template_allowance(
    answer: Value,
    given: Option<actingcommand_recognition_pack::TemplateAllowance>,
) -> CliOutcome<Value> {
    let Some(allowance) = given else {
        return Ok(answer);
    };
    let Value::Object(mut members) = answer else {
        return Err(CliError::device(format!(
            "an answer that is no JSON object cannot carry {TEMPLATE_ALLOWANCE_MEMBER}"
        )));
    };
    members.insert(
        TEMPLATE_ALLOWANCE_MEMBER.to_owned(),
        json!(allowance.milli()),
    );
    Ok(Value::Object(members))
}

/// Workflow #434 LAB-5B3: the flags `current-page` reads. #479 TPL-OFFLINE: and the template
/// allowance.
pub(super) const CURRENT_PAGE_READS: FlagReads = FlagReads {
    row: "current-page",
    parts: &[
        &super::commands::device_commands::LEGACY_ROUTING_READS,
        &READONLY_INPUT_READS,
        &TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &[],
};

/// Workflow #434 LAB-5B3: the flags `is-visible` reads; its target is also its first positional
/// (`target_argument`). #479 TPL-OFFLINE: and the template allowance.
pub(super) const IS_VISIBLE_READS: FlagReads = FlagReads {
    row: "is-visible",
    parts: &[
        &super::commands::device_commands::LEGACY_ROUTING_READS,
        &ReadPart {
            options: &["--target"],
            switches: &[],
            refused: &[],
        },
        &READONLY_INPUT_READS,
        &TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &["<target>"],
};

/// Workflow #434 LAB-5B3: the flags the frame input of the readers reads ([`scene_paths`] and
/// [`prepare_recognition_input_with_config`]), a part of the read lists of `recognize`,
/// `detect-page`, `current-page`, `is-visible`, `tap-target` and `navigate`: `--capture` only to
/// refuse it (the legacy semantic capture is retired), so `--fresh-delay-ms`, which only a capture
/// would read, is never read. Workflow #428 LAB-OCR-DL: and its switch `--ocr-deadline-max`, which
/// raises the OCR inference deadline of the evaluation of the saved scene and is refused without
/// one. Since 0.12.199: and `--smoothed-retry` (`offline_rule::smoothed_retry`), refused without one
/// too.
pub(super) const READONLY_INPUT_READS: ReadPart = ReadPart {
    options: &["--scene"],
    switches: &[
        "--require-fresh",
        super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
        super::offline_rule::SMOOTHED_RETRY_FLAG,
    ],
    refused: &["--capture"],
};

pub(super) fn run_recognize_artifact(args: &[String]) -> CliOutcome<Value> {
    use actingcommand_contract::SavedArtifactOcrRequest;
    use actingcommand_runtime_client::RuntimeClient;
    use std::io::Read;
    let flags = FlagArgs::parse_reading(args, &RECOGNIZE_ARTIFACT_READS)?;
    let path = flags.required_path("--request")?;
    let file = std::fs::File::open(&path)
        .map_err(|error| CliError::usage(format!("cannot read recognition request: {error}")))?;
    let mut bytes = Vec::new();
    file.take(65_537)
        .read_to_end(&mut bytes)
        .map_err(|error| CliError::usage(format!("cannot read recognition request: {error}")))?;
    if bytes.len() > 65_536 {
        return Err(CliError::usage("recognition request exceeds 65536 bytes"));
    }
    let request: SavedArtifactOcrRequest = serde_json::from_slice(&bytes)
        .map_err(|error| CliError::usage(format!("invalid recognition request: {error}")))?;
    request
        .validate()
        .map_err(|error| CliError::usage(error.to_string()))?;
    let client = RuntimeClient::connect(crate::lab_client_config(super::runtime_state_root()?))
        .map_err(|error| CliError::device(error.to_string()))?;
    serialize_response(
        client
            .recognize_artifact(request)
            .map_err(|error| CliError::device(error.to_string()))?,
    )
}

pub(super) fn run_recognize(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &RECOGNIZE_READS)?;
    reject_legacy_session_routing(&flags)?;
    refuse_repeated_options(&flags, "recognize", &FRAME_SET_REPEATS)?;
    let target = flags.required("--target")?;
    let prepared = prepare_frame_input(global, &flags, false)?;
    require_ocr_target(&prepared.input, &target)?;
    let mut lab = super::env_detection::build_readonly_lab_for_capture(
        prepared.capture_instance_alias.as_deref(),
    )?;
    let ocr_deadline_max = prepared.ocr_deadline_max;
    let template_allowance = prepared.template_allowance;
    let template_variants = prepared.template_variants;
    let display_rule = prepared.display_rule;
    let smoothed_retry = prepared.input.smoothed_retry;
    let request = RecognizeRequest {
        input: prepared.input,
        target,
    };
    // Since 0.12.199: how the reading compared; nothing is judged of a click-only target.
    let response = lab.recognize(request)?;
    let judged = matches!(response, RecognizeResponse::Evaluated(_));
    let mut answer = serialize_response(response);
    if judged {
        answer = super::offline_rule::stating_smoothed_retry(answer, smoothed_retry);
    }
    // #479 TPL-OFFLINE: the allowance the reading judged under, when given. Workflow #392 V5b: and
    // the template variants it read the package for. Workflow #522 S2: and the display rule.
    super::offline_rule::answer_with_rule(
        super::offline_variants::answer_with_variants(
            with_template_allowance(
                super::offline_ocr::with_ocr_deadline(answer?, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )?,
        display_rule.as_ref(),
    )
}

pub(super) fn run_detect_page(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &DETECT_PAGE_READS)?;
    reject_legacy_session_routing(&flags)?;
    refuse_repeated_options(&flags, "detect-page", &FRAME_SET_REPEATS)?;
    let mut ledger = semantic_ledger_context("detect-page", global, args);
    let result = (|| -> CliOutcome<Value> {
        // `--check-pages` validates the page set and evaluates nothing. Since 0.12.199: so it takes
        // no `--smoothed-retry`, and its answer does not say how a template was compared.
        let check_pages = flags.bool("--check-pages");
        if check_pages {
            super::offline_rule::smoothed_retry(&flags, false)?;
        }
        // #479 TPL-ALLOW: the allowance the detection judges under, read with the frame input
        // (`prepare_recognition_input_with_config`).
        let prepared = prepare_frame_input(global, &flags, true)?;
        if !check_pages {
            super::offline_ocr::require_pages(&prepared.input.resources)?;
        }
        let mut lab = super::env_detection::build_readonly_lab_for_capture(
            prepared.capture_instance_alias.as_deref(),
        )?;
        let ocr_deadline_max = prepared.ocr_deadline_max;
        let template_allowance = prepared.template_allowance;
        let template_variants = prepared.template_variants;
        let display_rule = prepared.display_rule;
        let smoothed_retry = prepared.input.smoothed_retry;
        let request = DetectPageRequest {
            input: prepared.input,
            check_pages,
        };
        let mut answer = lab
            .detect_page(request)
            .and_then(|output| record_detect_page_output(&mut ledger, output));
        // Since 0.12.199: how the detection compared, a refusal of two pages that matched too.
        if !check_pages {
            answer = super::offline_rule::stating_smoothed_retry(answer, smoothed_retry);
        }
        // #479 TPL-OFFLINE: the allowance the detection judged under, when given. Workflow #392
        // V5b: and the template variants it read the package for. Workflow #522 S2: and the
        // display rule.
        super::offline_rule::answer_with_rule(
            super::offline_variants::answer_with_variants(
                with_template_allowance(
                    super::offline_ocr::with_ocr_deadline(answer?, ocr_deadline_max)?,
                    template_allowance,
                )?,
                template_variants.as_deref(),
            )?,
            display_rule.as_ref(),
        )
    })();
    finish_semantic_result_with_ledger(global, ledger, result)
}

pub(super) fn run_current_page(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &CURRENT_PAGE_READS)?;
    reject_legacy_session_routing(&flags)?;
    refuse_repeated_options(&flags, "current-page", &FRAME_SET_REPEATS)?;
    let prepared = prepare_frame_input(global, &flags, true)?;
    super::offline_ocr::require_pages(&prepared.input.resources)?;
    let mut lab = super::env_detection::build_readonly_lab_for_capture(
        prepared.capture_instance_alias.as_deref(),
    )?;
    let ocr_deadline_max = prepared.ocr_deadline_max;
    let template_allowance = prepared.template_allowance;
    let template_variants = prepared.template_variants;
    let display_rule = prepared.display_rule;
    let smoothed_retry = prepared.input.smoothed_retry;
    let request = CurrentPageRequest {
        input: prepared.input,
    };
    // Since 0.12.199: how the detection compared, a refusal of two pages that matched too.
    let answer = super::offline_rule::stating_smoothed_retry(
        lab.current_page(request).and_then(serialize_response),
        smoothed_retry,
    )?;
    // #479 TPL-OFFLINE: the allowance the detection judged under, when given. Workflow #392 V5b:
    // and the template variants it read the package for. Workflow #522 S2: and the display rule.
    super::offline_rule::answer_with_rule(
        super::offline_variants::answer_with_variants(
            with_template_allowance(
                super::offline_ocr::with_ocr_deadline(answer, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )?,
        display_rule.as_ref(),
    )
}

pub(super) fn run_is_visible(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &IS_VISIBLE_READS)?;
    reject_legacy_session_routing(&flags)?;
    refuse_repeated_options(&flags, "is-visible", &FRAME_SET_REPEATS)?;
    let prepared = prepare_frame_input(global, &flags, false)?;
    let target = target_argument(&flags, "is-visible")?;
    require_ocr_target(&prepared.input, &target)?;
    let mut lab = super::env_detection::build_readonly_lab_for_capture(
        prepared.capture_instance_alias.as_deref(),
    )?;
    let ocr_deadline_max = prepared.ocr_deadline_max;
    let template_allowance = prepared.template_allowance;
    let template_variants = prepared.template_variants;
    let display_rule = prepared.display_rule;
    let smoothed_retry = prepared.input.smoothed_retry;
    let request = IsVisibleRequest {
        input: prepared.input,
        target,
    };
    // Since 0.12.199: how the reading compared.
    let answer = super::offline_rule::stating_smoothed_retry(
        lab.is_visible(request).and_then(serialize_response),
        smoothed_retry,
    )?;
    // #479 TPL-OFFLINE: the allowance the reading judged under, when given. Workflow #392 V5b: and
    // the template variants it read the package for. Workflow #522 S2: and the display rule.
    super::offline_rule::answer_with_rule(
        super::offline_variants::answer_with_variants(
            with_template_allowance(
                super::offline_ocr::with_ocr_deadline(answer, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )?,
        display_rule.as_ref(),
    )
}

/// #411 Lab B-2 R7 (coordinator decision Q9 of 2026-10-19): the only option `recognize`,
/// `detect-page`, `current-page` and `is-visible` take more than once is `--scene`, their frame set
/// (R1, up to five frames); every other option of theirs given twice is refused as `repeated`
/// before anything is read, never last-wins.
const FRAME_SET_REPEATS: [&str; 1] = ["--scene"];

struct PreparedReadonlyInput {
    input: ReadonlyRecognitionInput,
    capture_instance_alias: Option<String>,
    /// Workflow #428 LAB-OCR-DL: whether `--ocr-deadline-max` raised the OCR inference deadline of
    /// the evaluation of the saved scene; its answer then names it.
    ocr_deadline_max: bool,
    /// #479 TPL-OFFLINE: the template allowance `--template-allowance-milli` gave, which `input`
    /// judges under; its answer then names it. `None` without the option.
    template_allowance: Option<actingcommand_recognition_pack::TemplateAllowance>,
    /// Workflow #392 V5b: the template variants `--template-variants` gave, in order, which the
    /// package of `input` is read for; its answer then names them. `None` without the option.
    template_variants: Option<Vec<String>>,
    /// Workflow #522 S2: the display rule `--factor-milli` and its anchor area and insets gave
    /// (the four readers alone), which the frames of `input` are read under; its answer then names
    /// it. `None` without it.
    display_rule: Option<actingcommand_lab::OfflineDisplayRule>,
}

/// Workflow #396 LAB-3: an OCR target (or a composite with an OCR member) is refused with
/// `lab_ocr_unavailable` when actinglab has no OCR model, before anything is evaluated.
fn require_ocr_target(input: &ReadonlyRecognitionInput, target: &str) -> CliOutcome<()> {
    match input.resources.loaded_bundle().evaluator() {
        Some(evaluator) => super::offline_ocr::require_target(evaluator, target),
        None => Ok(()),
    }
}

fn prepare_recognition_input(
    global: &GlobalOptions,
    flags: &FlagArgs,
    require_pages: bool,
) -> CliOutcome<PreparedReadonlyInput> {
    let config = read_user_config()?;
    prepare_recognition_input_with_config(global, flags, require_pages, &config)
}

/// #411 Lab B-2 (R1): the input of `recognize`, `detect-page`, `current-page` and `is-visible`:
/// one to five `--scene` frames, oldest first, the last the current frame. Counts and sizes are
/// refused before anything is evaluated (R3). One frame is read by the Lab as before; a frame set
/// is read here and handed over as the current frame and its earlier frames. Workflow #522 S2: the
/// display rule the frames are read under (`offline_rule::reader_rule`), refused before the
/// package is loaded or a frame read.
fn prepare_frame_input(
    global: &GlobalOptions,
    flags: &FlagArgs,
    require_pages: bool,
) -> CliOutcome<PreparedReadonlyInput> {
    let paths = scene_paths(flags)?;
    let display_rule = super::offline_rule::reader_rule(flags)?;
    let mut prepared = prepare_recognition_input(global, flags, require_pages)?;
    prepared.input.display_rule = display_rule;
    prepared.display_rule = display_rule;
    if paths.is_empty() {
        return Ok(prepared);
    }
    if let Some(evaluator) = prepared.input.resources.loaded_bundle().evaluator() {
        require_scene_frames(evaluator, paths.len())?;
    }
    if paths.len() > 1 {
        let mut frames = read_scene_frames(&paths)?
            .into_iter()
            .map(|(_, scene)| scene)
            .collect::<Vec<_>>();
        prepared.input.scene = frames.pop();
        prepared.input.scene_path = None;
        prepared.input.sample_scenes = frames;
    }
    Ok(prepared)
}

/// #411 Lab B-2: an offline frame set holds at most five frames, as the recognition pack's
/// aggregation owner takes them (`scene_context_with_samples`).
pub(super) const MAX_SCENE_FRAMES: usize = 5;

/// #411 Lab B-2 (R3): the refusal of the `--scene` frames: `validation_failed` (exit 2) with
/// details `{argument: "--scene", argument_problem}` and the members of `extra`.
pub(super) fn scene_refusal(problem: &str, message: String, extra: Value) -> CliError {
    let mut details = json!({"argument": "--scene", "argument_problem": problem});
    if let (Some(details), Value::Object(extra)) = (details.as_object_mut(), extra) {
        details.extend(extra);
    }
    CliError::usage(message).with_details(details)
}

/// #411 Lab B-2 (R1, R3): the `--scene` frames as given, oldest first, the last the current
/// frame, before anything is read: more than five are `out_of_range` (1..5); in a set of two or
/// more, a `--scene` without its value is `value_missing` and a path given twice is `repeated`.
/// One `--scene` without a value names no frame, as before.
pub(super) fn scene_paths(flags: &FlagArgs) -> CliOutcome<Vec<PathBuf>> {
    let given = flags.count("--scene");
    if given > MAX_SCENE_FRAMES {
        return Err(scene_refusal(
            "out_of_range",
            format!("--scene may be given 1 to {MAX_SCENE_FRAMES} times, got {given}"),
            json!({"range_min": 1, "range_max": MAX_SCENE_FRAMES}),
        ));
    }
    if given < 2 {
        return Ok(flags.optional_path("--scene").into_iter().collect());
    }
    let values = flags.values("--scene");
    if values.iter().any(|value| value == "true") {
        return Err(scene_refusal(
            "value_missing",
            "every --scene of a frame set names its <png>".to_string(),
            json!({}),
        ));
    }
    let paths = values.iter().map(PathBuf::from).collect::<Vec<_>>();
    if let Some(index) = (1..paths.len()).find(|&index| paths[..index].contains(&paths[index])) {
        return Err(scene_refusal(
            "repeated",
            format!(
                "--scene names {} twice; each frame of a set is its own capture",
                paths[index].display()
            ),
            json!({}),
        ));
    }
    Ok(paths)
}

/// #411 Lab B-2 (R3): the package's rule for `given` (1 to 5) frames, before anything is
/// evaluated: more than one frame for a package that declares no agreement over several frames
/// (target consensus and every candidate layout over one frame) is `repeated`; fewer frames than
/// its target consensus requires is `out_of_range` with `range_min` the required frames,
/// `range_max` 5, `required_frames` and `provided_frames`.
pub(super) fn require_scene_frames(
    evaluator: &RecognitionEvaluator,
    given: usize,
) -> CliOutcome<()> {
    let required = evaluator.target_sample_frames();
    let agreement = evaluator
        .pack()
        .candidate_layouts
        .iter()
        .map(|layout| layout.required_frames())
        .fold(required, usize::max);
    if given > 1 && agreement == 1 {
        return Err(scene_refusal(
            "repeated",
            format!(
                "--scene was given {given} times, but the package declares no agreement over several frames and reads one"
            ),
            json!({}),
        ));
    }
    if given < required {
        return Err(scene_refusal(
            "out_of_range",
            format!(
                "the package's target consensus requires {required} frames; --scene gave {given}"
            ),
            json!({
                "range_min": required,
                "range_max": MAX_SCENE_FRAMES,
                "required_frames": required,
                "provided_frames": given,
            }),
        ));
    }
    Ok(())
}

/// #411 Lab B-2 (R3): the frames `paths` name, oldest first, each with its PNG; a frame whose
/// size differs from the current (last) frame's is refused before anything is evaluated as
/// `unusable` with its `index` (0 the oldest).
pub(super) fn read_scene_frames(paths: &[PathBuf]) -> CliOutcome<Vec<(Vec<u8>, Scene)>> {
    let frames = paths
        .iter()
        .map(|path| {
            let png = fs::read(path).map_err(|err| {
                CliError::device(format!("failed to read {}: {err}", path.display()))
            })?;
            let scene = Scene::from_png(&png).map_err(|err| CliError::device(err.to_string()))?;
            Ok((png, scene))
        })
        .collect::<CliOutcome<Vec<_>>>()?;
    if let Some((_, current)) = frames.last()
        && let Some(index) = frames.iter().position(|(_, scene)| {
            scene.width() != current.width() || scene.height() != current.height()
        })
    {
        let scene = &frames[index].1;
        return Err(scene_refusal(
            "unusable",
            format!(
                "--scene frame {index} is {}x{} and the current frame {}x{}; the frames of a set show one screen",
                scene.width(),
                scene.height(),
                current.width(),
                current.height()
            ),
            json!({"index": index}),
        ));
    }
    Ok(frames)
}

/// The input of `tap-target` and `navigate` and what their answers name of it
/// ([`recognition_input_with_config`]).
pub(super) type DriveRecognitionInput = (
    ReadonlyRecognitionInput,
    bool,
    Option<actingcommand_recognition_pack::TemplateAllowance>,
    Option<Vec<String>>,
);

/// The input of `tap-target` and `navigate`, and (Workflow #428 LAB-OCR-DL) whether
/// `--ocr-deadline-max` raised the OCR inference deadline of its evaluation, and (#479
/// TPL-OFFLINE) the template allowance `--template-allowance-milli` gave, which the input judges
/// under, and (Workflow #392 V5b) the template variants `--template-variants` gave, which its
/// package is read for.
pub(super) fn recognition_input_with_config(
    global: &GlobalOptions,
    flags: &FlagArgs,
    require_pages: bool,
    config: &super::UserConfig,
) -> CliOutcome<DriveRecognitionInput> {
    let prepared = prepare_recognition_input_with_config(global, flags, require_pages, config)?;
    Ok((
        prepared.input,
        prepared.ocr_deadline_max,
        prepared.template_allowance,
        prepared.template_variants,
    ))
}

fn prepare_recognition_input_with_config(
    global: &GlobalOptions,
    flags: &FlagArgs,
    require_pages: bool,
    config: &super::UserConfig,
) -> CliOutcome<PreparedReadonlyInput> {
    if flags.bool("--capture") {
        return Err(CliError::usage(
            "legacy semantic --capture is retired; use observe/do/ensure/wait so one Runtime debug correlation owns capture, input, and ledger facts",
        ));
    }
    // #479 TPL-OFFLINE: the template allowance of the six readers, each of whose read lists holds
    // it, refused outside its range before the package is loaded or the scene read.
    let template_allowance = template_allowance_option(flags)?;
    // Workflow #392 V5b: and their template variants, refused off the instance key's rule before
    // the package is loaded or the scene read.
    let template_variants = super::offline_variants::template_variants_option(flags)?;
    // Workflow #428 LAB-OCR-DL: the switch only where the frame is a saved scene, refused before
    // the package is loaded or the scene read. Since 0.12.199: and the one of the second
    // comparison.
    let saved_scene = flags.optional_path("--scene").is_some();
    let ocr_deadline_max = super::offline_ocr::ocr_deadline_max(flags, saved_scene)?;
    let smoothed_retry = super::offline_rule::smoothed_retry(flags, saved_scene)?;
    let resources =
        super::contained_resources::load_with_ocr_deadline(flags, "readonly", ocr_deadline_max)?;
    // Workflow #392 V5b: the package read as it is prepared for an instance of those variants.
    let resources =
        super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
    if require_pages {
        super::contained_resources::recognition_pipeline(&resources)?;
    }
    let (capture_config, capture_instance_alias) = if !flags.bool("--capture") {
        (None, None)
    } else {
        (
            Some(super::env_detection::runtime_capture_port_config()),
            Some(resolve_instance_id(global, config)?),
        )
    };
    let fresh_delay = if capture_config.is_some() {
        parse_optional_duration_ms(flags, "--fresh-delay-ms", 160)?
    } else {
        Duration::from_millis(160)
    };
    Ok(PreparedReadonlyInput {
        input: ReadonlyRecognitionInput {
            resources,
            scene: None,
            scene_path: flags.optional_path("--scene"),
            sample_scenes: Vec::new(),
            capture_config,
            require_fresh: flags.bool("--require-fresh"),
            fresh_delay,
            // #479 TPL-ALLOW: none without `--template-allowance-milli`.
            template_allowance: template_allowance
                .unwrap_or(actingcommand_recognition_pack::TemplateAllowance::NONE),
            // Workflow #522 S2: the four readers set it (`prepare_frame_input`); none here.
            display_rule: None,
            smoothed_retry,
        },
        capture_instance_alias,
        ocr_deadline_max,
        template_allowance,
        template_variants,
        display_rule: None,
    })
}

fn record_detect_page_output(
    ledger: &mut actingcommand_lab::SemanticLedgerContext,
    output: DetectPageOutput,
) -> CliOutcome<Value> {
    record_env_resolved(ledger, "detect-page", &output.env_resolved)?;
    match output.response {
        DetectPageResponse::Check(response) => serialize_response(response),
        DetectPageResponse::Detection(mut response) => {
            let reco_id = ledger.issue(IdKind::Reco);
            response.req_id = Some(ledger.req_id.clone());
            response.reco_id = Some(reco_id.clone());
            if response.standby {
                record_env_needs_detection(
                    ledger,
                    "detect-page",
                    "current_page_unknown",
                    &response.page,
                    &output.env_resolved,
                )?;
            }
            ledger.record_drive(json!({
                "stage": "recognition",
                "command": "detect-page",
                "reco_id": reco_id,
                "page": response.page,
                "matched": response.matched,
                "standby": response.standby
            }))?;
            serialize_response(response)
        }
    }
}

fn serialize_response<T: Serialize>(response: T) -> CliOutcome<Value> {
    serde_json::to_value(response)
        .map_err(|error| CliError::device(format!("failed to serialize Lab response: {error}")))
}
