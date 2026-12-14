// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-L0 (`contracts/display-adapter.md` section 14; register §1.521): `actinglab
//! layout probe`, the operation table's row `layout probe` (MCP `ac_layout_probe`), offline. Its
//! command line is parsed by its read list ([`LAYOUT_PROBE_READS`]); the package is read as the
//! offline `recognize` reads it (`contained_resources::load`) and the scene by the Lab
//! (`actingcommand_lab::Lab::layout_probe`), which answers where each template mark of the chosen
//! pages went on the saved frame. Nothing is captured, pressed, sent or written.

use super::lab2_cli::refuse_repeated_options;
use super::{CliError, CliOutcome, FlagArgs};
use crate::flag_args::reads::{FlagReads, ReadPart};
use actingcommand_lab::{
    LAYOUT_PROBE_DEFAULT_TOLERANCE_PX, LayoutProbeRequest, ReadonlyRecognitionInput,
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
            options: &["--scene", "--page", "--tolerance-px"],
            switches: &[],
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

/// actinglab's `layout <subcommand>`: `probe`.
pub(super) fn run_layout(subcommand: &str, args: &[String]) -> CliOutcome<Value> {
    match subcommand {
        "probe" => run_probe(args),
        other => Err(CliError::usage(format!(
            "unknown actinglab command: layout {other}"
        ))),
    }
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
/// (`offline_rule::probe_scale`); refused before the package is loaded or the scene read.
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
    let scale = super::offline_rule::probe_scale(&flags)?;
    let resources = super::contained_resources::load(&flags, "layout-probe")?;
    let resources =
        super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
    let mut lab = super::env_detection::build_readonly_lab()?;
    let response = lab.layout_probe(LayoutProbeRequest {
        input: ReadonlyRecognitionInput {
            resources,
            scene: None,
            scene_path: Some(scene_path),
            sample_scenes: Vec::new(),
            capture_config: None,
            require_fresh: false,
            fresh_delay: Duration::ZERO,
            template_allowance: template_allowance
                .unwrap_or(actingcommand_recognition_pack::TemplateAllowance::NONE),
            // Workflow #522 S2: the probe takes its rule as its scale, not as a reader's.
            display_rule: None,
        },
        page,
        tolerance_px,
        scale,
    })?;
    let answer = serde_json::to_value(response).map_err(|error| {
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
