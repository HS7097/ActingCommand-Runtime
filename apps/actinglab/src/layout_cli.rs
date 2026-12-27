// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-L0 (`contracts/display-adapter.md` section 14; register §1.521): `actinglab
//! layout probe`, the operation table's row `layout probe` (MCP `ac_layout_probe`), offline. Its
//! command line is parsed by its read list ([`LAYOUT_PROBE_READS`]); the package is read as the
//! offline `recognize` reads it (`contained_resources::load`) and the scene by the Lab
//! (`actingcommand_lab::Lab::layout_probe`), which answers where each template mark of the chosen
//! pages went on the saved frame. Nothing is captured, pressed, sent or written.
//!
//! Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row;
//! `contracts/display-adapter.md` section 14, "The boxes of a page"): `actinglab layout boxes`, the
//! row `layout boxes` (MCP `ac_layout_boxes`), offline: by its read list ([`LAYOUT_BOXES_READS`]),
//! every argument refused before the package is loaded or the frame read; the package read as
//! `layout probe` reads it and the boxes placed by the Lab (`actingcommand_lab::Lab::layout_boxes`).
//! Nothing is captured, pressed or sent; nothing is written but the picture `--out` names.

use super::lab2_cli::refuse_repeated_options;
use super::offline_rule::{CALIBRATION_ROOT_FLAG, ProbeMode, SMOOTHED_RETRY_FLAG};
use super::{CliError, CliOutcome, FlagArgs, GlobalOptions};
use crate::flag_args::reads::{FlagReads, ReadPart};
use actingcommand_lab::{
    LAYOUT_BOXES_FRAME_SIDE_RANGE_PX, LAYOUT_PROBE_DEFAULT_TOLERANCE_PX, LayoutBoxesRequest,
    LayoutProbeRequest, ReadonlyRecognitionInput,
};
use serde_json::{Value, json};
use std::time::Duration;

/// The flags `layout probe` reads: the saved frame, the page and the tolerance, (#479 TPL-ALLOW)
/// the template allowance, (Workflow #392 V5b) the template variants, and the package by its path;
/// it takes no positional word. Workflow #522 S2: and a display rule given, and the sweep of the
/// factor.
pub(super) const LAYOUT_PROBE_READS: FlagReads = FlagReads {
    row: "layout probe",
    parts: &[
        &ReadPart {
            options: &["--scene", "--page", "--tolerance-px", CALIBRATION_ROOT_FLAG],
            switches: &[SMOOTHED_RETRY_FLAG],
            refused: &[],
        },
        &super::readonly_cli::TEMPLATE_ALLOWANCE_READS,
        &super::offline_variants::TEMPLATE_VARIANTS_READS,
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
        &super::offline_rule::SWEEP_READS,
    ],
    positionals: &[],
};

/// Workflow #522 C: the option of the frame's width when no frame is given, in pixels.
const FRAME_WIDTH_FLAG: &str = "--frame-width-px";
/// Workflow #522 C: the option of the frame's height when no frame is given, in pixels.
const FRAME_HEIGHT_FLAG: &str = "--frame-height-px";
/// Workflow #522 C: the option of the picture's file.
const OUT_FLAG: &str = "--out";

/// Workflow #522 C: the flags `layout boxes` reads: the saved frame or its size, the page, the
/// picture's file, the package by its path and the display rule (`layout probe`'s, without its
/// sweep); it takes no positional word.
pub(super) const LAYOUT_BOXES_READS: FlagReads = FlagReads {
    row: "layout boxes",
    parts: &[
        &ReadPart {
            options: &[
                "--scene",
                FRAME_WIDTH_FLAG,
                FRAME_HEIGHT_FLAG,
                "--page",
                OUT_FLAG,
            ],
            switches: &[],
            refused: &[],
        },
        &super::contained_resources::PACKAGE_LOCATOR_READS,
        &super::offline_rule::DISPLAY_RULE_READS,
    ],
    positionals: &[],
};

/// actinglab's `layout <subcommand>`: `probe` and (Workflow #522 C) `boxes`.
pub(super) fn run_layout(
    subcommand: &str,
    global: &GlobalOptions,
    args: &[String],
) -> CliOutcome<Value> {
    match subcommand {
        "probe" => run_probe(args),
        "boxes" => run_boxes(global, args),
        other => Err(CliError::usage(format!(
            "unknown actinglab command: layout {other}"
        ))),
    }
}

/// Workflow #522 C: `layout boxes (--scene <png> | --frame-width-px <n> --frame-height-px <n>)
/// (--package <path> | --zip <file>) [--page <id>] [--factor-milli <n>] [--anchor-area
/// screen|safe_area] [--inset-left-px <n>] [--inset-top-px <n>] [--inset-right-px <n>]
/// [--inset-bottom-px <n>] [--out <png>]`: every option given once; one saved frame or one frame's
/// size (each side within `LAYOUT_BOXES_FRAME_SIDE_RANGE_PX`), not both (`conflicting`) and not
/// neither (`required`); the rule as the offline readers take it (`offline_rule::reader_rule`: the
/// anchor area and the insets only with a factor); `--out` not the frame's own file
/// (`conflicting`), and under `--dry-run` refused (`dry_run_unsupported`), the picture being a file
/// written. Each refused before the package is loaded or the frame read.
fn run_boxes(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &LAYOUT_BOXES_READS)?;
    refuse_repeated_options(&flags, "layout boxes", &[])?;
    let scene_path = match flags.optional("--scene") {
        Some(value) if value == "true" => {
            return Err(argument_refused(
                "--scene",
                "value_missing",
                "--scene names a saved frame, a PNG".to_owned(),
            ));
        }
        given => given.map(std::path::PathBuf::from),
    };
    let side = LAYOUT_BOXES_FRAME_SIDE_RANGE_PX;
    let width = super::offline_rule::whole(&flags, FRAME_WIDTH_FLAG, side, "the frame's width")?;
    let height = super::offline_rule::whole(&flags, FRAME_HEIGHT_FLAG, side, "the frame's height")?;
    let one_of = format!(
        "the layout boxes read one saved frame (--scene <png>) or one frame's size \
         ({FRAME_WIDTH_FLAG} and {FRAME_HEIGHT_FLAG}), not both"
    );
    let frame_size = match (scene_path.is_some(), width, height) {
        (true, None, None) => None,
        (false, Some(width), Some(height)) => Some((width, height)),
        (true, Some(_), _) => {
            return Err(argument_refused(FRAME_WIDTH_FLAG, "conflicting", one_of));
        }
        (true, None, Some(_)) => {
            return Err(argument_refused(FRAME_HEIGHT_FLAG, "conflicting", one_of));
        }
        (false, None, None) => return Err(argument_refused("--scene", "required", one_of)),
        (false, Some(_), None) => {
            return Err(argument_refused(FRAME_HEIGHT_FLAG, "required", one_of));
        }
        (false, None, Some(_)) => {
            return Err(argument_refused(FRAME_WIDTH_FLAG, "required", one_of));
        }
    };
    let page = match flags.optional("--page") {
        Some(value) if value == "true" => {
            return Err(CliError::usage("--page names a page of the package"));
        }
        given => given,
    };
    let out = match flags.optional(OUT_FLAG) {
        Some(value) if value == "true" => {
            return Err(argument_refused(
                OUT_FLAG,
                "value_missing",
                format!("{OUT_FLAG} names the file the picture is written to, a PNG"),
            ));
        }
        given => given.map(std::path::PathBuf::from),
    };
    if out.is_some() && out == scene_path {
        return Err(argument_refused(
            OUT_FLAG,
            "conflicting",
            format!("{OUT_FLAG} names the saved frame itself: the picture is written beside it"),
        ));
    }
    let rule = super::offline_rule::reader_rule(&flags)?;
    if out.is_some() {
        crate::dry_run_gate::refuse(
            global,
            "layout boxes --out",
            Some("layout boxes"),
            Value::Null,
        )?;
    }
    let resources = super::contained_resources::load(&flags, "layout-boxes")?;
    let mut lab = super::env_detection::build_readonly_lab()?;
    let response = lab.layout_boxes(LayoutBoxesRequest {
        input: ReadonlyRecognitionInput {
            resources,
            scene: None,
            scene_path,
            sample_scenes: Vec::new(),
            capture_config: None,
            require_fresh: false,
            fresh_delay: Duration::ZERO,
            template_allowance: actingcommand_recognition_pack::TemplateAllowance::NONE,
            // The rule is the boxes' own, not a reader's.
            display_rule: None,
            // No template is compared.
            smoothed_retry: false,
        },
        frame_size,
        page,
        rule,
        out,
    })?;
    serde_json::to_value(response).map_err(|error| {
        CliError::device(format!(
            "failed to serialize the layout boxes' answer: {error}"
        ))
    })
}

/// Workflow #522 C: `validation_failed` naming `flag` with its `problem`.
fn argument_refused(flag: &str, problem: &str, message: String) -> CliError {
    CliError::usage(message).with_details(json!({"argument": flag, "argument_problem": problem}))
}

/// `layout probe --scene <png> (--package <path> | --zip <file>) [--page <id>] [--tolerance-px
/// <n>] [--template-allowance-milli <n>]`: every option given once, the scene required, the
/// tolerance a whole number of pixels (`LAYOUT_PROBE_DEFAULT_TOLERANCE_PX` without it), the
/// allowance a whole number of thousandths (none without it; #479 TPL-OFFLINE: within an
/// instance's range, and named in the answer when given). Workflow #392 V5b: `[--template-variants
/// <name>[,<name>...]]`, an instance's template variants, the package read for them and the
/// answer naming them when given. Workflow #522 S2: `[--factor-milli <n>] [--anchor-area
/// screen|safe_area] [--inset-left-px <n>] [--inset-top-px <n>] [--inset-right-px <n>]
/// [--inset-bottom-px <n>]`, a display rule given, or `--sweep` with `[--sweep-from-milli <n>]
/// [--sweep-to-milli <n>] [--sweep-coarse-milli <n>] [--sweep-fine-milli <n>] [--sweep-marks
/// <id>[,<id>...]] [--sweep-limit-s <n>]` and the anchor area and insets, the factor swept
/// (`offline_rule::probe_mode`). Workflow #522 C4: `--calibration-root <game directory>`
/// takes the anchors, insets and time limit, refusing the other modes' options before loading, and
/// since 0.12.198 `--smoothed-retry`, which of the probe's modes it alone takes.
fn run_probe(args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &LAYOUT_PROBE_READS)?;
    refuse_repeated_options(&flags, "layout probe", &[])?;
    let scene_path = flags.required_path("--scene")?;
    let page = match flags.optional("--page") {
        Some(value) if value == "true" => {
            return Err(CliError::usage("--page names a page of the package"));
        }
        given => given,
    };
    let tolerance_px = match flags.optional("--tolerance-px") {
        None => LAYOUT_PROBE_DEFAULT_TOLERANCE_PX,
        Some(text) => text.parse::<u32>().map_err(|_| {
            CliError::usage(format!(
                "--tolerance-px takes a whole number of pixels from 0 to {}, got {text}",
                u32::MAX
            ))
            .with_details(json!({
                "argument": "--tolerance-px",
                "argument_problem": "wrong_type",
            }))
        })?,
    };
    // #479 TPL-ALLOW: the allowance every mark's comparison takes.
    let template_allowance = super::readonly_cli::template_allowance_option(&flags)?;
    // Workflow #392 V5b: the template variants each mark's image is read for, refused off the
    // instance key's rule before the package is loaded or the scene read.
    let template_variants = super::offline_variants::template_variants_option(&flags)?;
    // Workflow #522 S2: by height, under a rule given or the factor swept, refused before the
    // package is loaded or the scene read.
    let mode = super::offline_rule::probe_mode(&flags)?;
    let resources = super::contained_resources::load(&flags, "layout-probe")?;
    let resources =
        super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
    let mut lab = super::env_detection::build_readonly_lab()?;
    let allowance =
        template_allowance.unwrap_or(actingcommand_recognition_pack::TemplateAllowance::NONE);
    let answer = match mode {
        ProbeMode::Calibrate(calibration) => serde_json::to_value(lab.probe_calibration(
            calibration,
            &scene_path,
            resources,
            allowance,
        )?),
        ProbeMode::Measure(scale) => {
            serde_json::to_value(lab.layout_probe(LayoutProbeRequest {
                input: ReadonlyRecognitionInput {
                    resources,
                    scene: None,
                    scene_path: Some(scene_path),
                    sample_scenes: Vec::new(),
                    capture_config: None,
                    require_fresh: false,
                    fresh_delay: Duration::ZERO,
                    template_allowance: allowance,
                    // Workflow #522 S2: the probe takes its rule as its scale, not as a reader's.
                    display_rule: None,
                    // The probe searches each mark once itself.
                    smoothed_retry: false,
                },
                page,
                tolerance_px,
                scale,
            })?)
        }
    }
    .map_err(|error| {
        CliError::device(format!(
            "failed to serialize the layout probe's answer: {error}"
        ))
    })?;
    // #479 TPL-OFFLINE: the allowance the probe judged under, when given. Workflow #392 V5b: and
    // the template variants it read the package for.
    super::offline_variants::answer_with_variants(
        super::readonly_cli::with_template_allowance(answer, template_allowance)?,
        template_variants.as_deref(),
    )
}
