// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S2 (`contracts/display-adapter.md` sections 12 and 14; the coordinator's ruling of
//! 12-14 on board #522): the display layout rule an offline reading of a saved frame is given, the
//! rule an instance writes by `factor`: `--factor-milli <n>` (MCP `factor_milli`, 1000 to 8000, the
//! range of `instance.<instance id>.display_layout.scale.factor_milli`), `--anchor-area
//! screen|safe_area` (the screen without it) and, for the safe area, `--inset-left-px`,
//! `--inset-top-px`, `--inset-right-px` and `--inset-bottom-px` (the saved frame's pixels, 0 without
//! them). `recognize`, `detect-page`, `current-page` and `is-visible` take it ([`reader_rule`]) and
//! read every frame under it; their answers then name it (`display_rule`). `layout probe` takes it
//! too, and the sweep of the factor ([`SWEEP_READS`]). Without the options every reading and every
//! answer is as before. Each option is refused before the package is loaded or the scene read.
//!
//! Since 0.12.198 and 0.12.199 (`contracts/runtime-config.md`, "A second comparison on a resampled
//! frame"): the switch `--smoothed-retry` (MCP `smoothed_retry`) of every offline command that judges
//! a saved frame: whether a template short of its bar is compared a second time ([`smoothed_retry`]),
//! which the answer says ([`stating_smoothed_retry`]).

use super::{CliError, CliOutcome, FlagArgs};
use crate::flag_args::reads::ReadPart;
use actingcommand_contract::{CaptureInsets, DisplayArea};
use actingcommand_lab::{DisplayRuleParts, LayoutCalibration, OfflineDisplayRule, ProbeScale};
use serde_json::{Value, json};

/// The option that gives the factor, in thousandths.
pub(super) const FACTOR_FLAG: &str = "--factor-milli";
/// The option that names the area the nine anchors lie on.
pub(super) const ANCHOR_AREA_FLAG: &str = "--anchor-area";
/// The options of the safe area's insets, in the order left, top, right, bottom.
pub(super) const INSET_FLAGS: [&str; 4] = [
    "--inset-left-px",
    "--inset-top-px",
    "--inset-right-px",
    "--inset-bottom-px",
];

/// The member of an answer of the four readers given [`FACTOR_FLAG`]: the rule it read under,
/// `{factor_milli, anchor_area, insets{left, top, right, bottom}}`. No answer without it has it.
pub(super) const DISPLAY_RULE_MEMBER: &str = "display_rule";

/// The part of the read lists of the four readers and `layout probe` that reads the rule.
pub(super) const DISPLAY_RULE_READS: ReadPart = ReadPart {
    options: &[
        FACTOR_FLAG,
        ANCHOR_AREA_FLAG,
        "--inset-left-px",
        "--inset-top-px",
        "--inset-right-px",
        "--inset-bottom-px",
    ],
    switches: &[],
    refused: &[],
};

/// The switch that sweeps the factor (`layout probe`).
pub(super) const SWEEP_FLAG: &str = "--sweep";
pub(super) const CALIBRATION_ROOT_FLAG: &str = "--calibration-root";
/// Since 0.12.198: the switch that has a calibration's page check compare a template short of its
/// bar a second time, as a Runtime whose `execution.smoothed_retry.enabled` is on does. Since
/// 0.12.199 every offline command that judges a saved frame the frame gate brought to its package's
/// base takes it: the six readers (`recognize`, `detect-page`, `current-page`, `is-visible`,
/// `tap-target`, `navigate`), the `--scene` paths of `observe`, `do`, `ensure` and `wait`,
/// `unknown-screen probe`, `resource regression`, `replay`, `package list-check` and `package
/// dry-run`. Without it each compares once, as the Runtime ships.
pub(super) const SMOOTHED_RETRY_FLAG: &str = "--smoothed-retry";
/// The member of the answers of the commands that take [`SMOOTHED_RETRY_FLAG`], and of the details
/// of a refusal their reading decided ([`JUDGED_REFUSALS`]): whether it compared a second time.
pub(super) const SMOOTHED_RETRY_MEMBER: &str = "smoothed_retry";
/// The refusals of an offline reading of a saved frame that what it recognised there decides, but
/// for a run's, whose details hold its whole answer: two pages matched, no page matched, the page of
/// no guard of the target, a target that did not pass, and a wait that did not see what it waited
/// for.
const JUDGED_REFUSALS: [&str; 6] = [
    "page_recognition_conflict",
    "current_page_unknown",
    "contained_task_guard_refused",
    "target_not_visible",
    "stable_target_not_visible",
    "wait_timeout",
];
/// The sweep's options: its range, its steps, its marks and its time limit.
pub(super) const SWEEP_FROM_FLAG: &str = "--sweep-from-milli";
pub(super) const SWEEP_TO_FLAG: &str = "--sweep-to-milli";
pub(super) const SWEEP_COARSE_FLAG: &str = "--sweep-coarse-milli";
pub(super) const SWEEP_FINE_FLAG: &str = "--sweep-fine-milli";
pub(super) const SWEEP_MARKS_FLAG: &str = "--sweep-marks";
pub(super) const SWEEP_LIMIT_FLAG: &str = "--sweep-limit-s";
/// The bounds of the sweep's time limit, in seconds.
const SWEEP_LIMIT_RANGE_S: (u32, u32) = (1, 600);

/// The part of the read list of `layout probe` that reads the sweep.
pub(super) const SWEEP_READS: ReadPart = ReadPart {
    options: &[
        SWEEP_FROM_FLAG,
        SWEEP_TO_FLAG,
        SWEEP_COARSE_FLAG,
        SWEEP_FINE_FLAG,
        SWEEP_MARKS_FLAG,
        SWEEP_LIMIT_FLAG,
    ],
    switches: &[SWEEP_FLAG],
    refused: &[],
};

/// The parts of a rule the command line gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RuleOptions {
    pub(super) factor_milli: Option<u32>,
    /// The area the anchors lie on: the screen without `--anchor-area`.
    pub(super) anchor_area: DisplayArea,
    /// The safe area's insets: 0 where not given.
    pub(super) insets: CaptureInsets,
    /// The first of `--anchor-area` and the insets given, which a rule needs a factor (or a sweep)
    /// for.
    pub(super) anchors_given: Option<&'static str>,
}

/// The refusal of `flag`'s value: `validation_failed` naming it with its `problem`, and the range
/// where one is given.
fn refused(flag: &str, problem: &str, message: String, range: Option<(u32, u32)>) -> CliError {
    let mut details = json!({"argument": flag, "argument_problem": problem});
    if let Some((least, most)) = range {
        details["range_min"] = json!(least);
        details["range_max"] = json!(most);
    }
    CliError::usage(message).with_details(details)
}

/// The whole number `flag` gives, from `least` to `most`; `None` without it. Written without its
/// value `value_missing`, no whole number `wrong_type`, outside the range `out_of_range` with
/// `range_min` and `range_max`. Workflow #522 C: `layout boxes` reads a frame's size by it too.
pub(super) fn whole(
    flags: &FlagArgs,
    flag: &str,
    (least, most): (u32, u32),
    what: &str,
) -> CliOutcome<Option<u32>> {
    let Some(text) = flags.optional(flag) else {
        return Ok(None);
    };
    let message =
        || format!("{flag} takes {what}, a whole number from {least} to {most}; got {text}");
    // An option written without its value reads `true` (`FlagArgs`).
    if text == "true" {
        return Err(refused(flag, "value_missing", message(), None));
    }
    let value = text
        .parse::<i64>()
        .map_err(|_| refused(flag, "wrong_type", message(), None))?;
    u32::try_from(value)
        .ok()
        .filter(|value| (least..=most).contains(value))
        .map(Some)
        .ok_or_else(|| refused(flag, "out_of_range", message(), Some((least, most))))
}

/// The rule's parts the command line gave: the factor (`--factor-milli`, within the instance key's
/// range, `actingcommand_lab::display_factor_bounds`), the anchor area (`screen` or `safe_area`,
/// `not_recognised` otherwise) and the insets, each a whole number of pixels. An inset above 0 with
/// the anchors on the screen is `conflicting`: the insets are the safe area's.
pub(super) fn rule_options(flags: &FlagArgs) -> CliOutcome<RuleOptions> {
    let factor_milli = whole(
        flags,
        FACTOR_FLAG,
        actingcommand_lab::display_factor_bounds(),
        "the factor of an instance's rule by factor, in thousandths",
    )?;
    let mut anchors_given = None;
    let anchor_area = match flags.optional(ANCHOR_AREA_FLAG) {
        None => DisplayArea::Screen,
        Some(text) => {
            anchors_given = Some(ANCHOR_AREA_FLAG);
            match text.as_str() {
                "screen" => DisplayArea::Screen,
                "safe_area" => DisplayArea::SafeArea,
                other => {
                    let problem = if other == "true" {
                        "value_missing"
                    } else {
                        "not_recognised"
                    };
                    return Err(refused(
                        ANCHOR_AREA_FLAG,
                        problem,
                        format!(
                            "{ANCHOR_AREA_FLAG} names the area the anchors lie on, screen or \
                             safe_area; got {text}"
                        ),
                        None,
                    ));
                }
            }
        }
    };
    let mut insets = [0_u32; 4];
    for (inset, flag) in insets.iter_mut().zip(INSET_FLAGS) {
        if let Some(value) = whole(
            flags,
            flag,
            (0, u32::MAX),
            "the safe area's inset, in pixels",
        )? {
            *inset = value;
            anchors_given = anchors_given.or(Some(flag));
            if value > 0 && anchor_area != DisplayArea::SafeArea {
                return Err(refused(
                    flag,
                    "conflicting",
                    format!(
                        "{flag} is an inset of the safe area: give it with {ANCHOR_AREA_FLAG} \
                         safe_area"
                    ),
                    None,
                ));
            }
        }
    }
    let [left, top, right, bottom] = insets;
    Ok(RuleOptions {
        factor_milli,
        anchor_area,
        insets: CaptureInsets {
            left,
            top,
            right,
            bottom,
        },
        anchors_given,
    })
}

/// The rule of `recognize`, `detect-page`, `current-page` and `is-visible`: none without
/// `--factor-milli`, the anchor area and the insets then refused (`conflicting`, naming the first
/// given): they belong to a rule by a factor.
pub(super) fn reader_rule(flags: &FlagArgs) -> CliOutcome<Option<OfflineDisplayRule>> {
    let options = rule_options(flags)?;
    match (options.factor_milli, options.anchors_given) {
        (Some(factor_milli), _) => Ok(Some(OfflineDisplayRule {
            factor_milli,
            anchor_area: options.anchor_area,
            insets: options.insets,
        })),
        (None, Some(flag)) => Err(needs_factor(flag, "")),
        (None, None) => Ok(None),
    }
}

/// Since 0.12.188 (`contracts/contained-page-observation.md`, "The offline trial"): the rule of
/// `unknown-screen probe`, [`reader_rule`]'s, and what was given of one without its factor, with that
/// function's refusal of it: whether it is refused so, or read beside the game root's own display
/// declaration, is known once the root is read. A value none of its options takes is refused here.
pub(super) fn trial_rule(
    flags: &FlagArgs,
) -> CliOutcome<(Option<OfflineDisplayRule>, Option<DisplayRuleParts>)> {
    let refused = match reader_rule(flags) {
        Ok(rule) => return Ok((rule, None)),
        Err(refused) => refused,
    };
    let anchor_area = match flags.optional(ANCHOR_AREA_FLAG).as_deref() {
        None => false,
        Some("screen" | "safe_area") => true,
        Some(_) => return Err(refused),
    };
    let mut insets = [0_u32; 4];
    for (inset, flag) in insets.iter_mut().zip(INSET_FLAGS) {
        match whole(
            flags,
            flag,
            (0, u32::MAX),
            "the safe area's inset, in pixels",
        ) {
            Ok(value) => *inset = value.unwrap_or(0),
            Err(_) => return Err(refused),
        }
    }
    if flags.given(FACTOR_FLAG) {
        return Err(refused);
    }
    let [left, top, right, bottom] = insets;
    let parts = DisplayRuleParts {
        anchor_area,
        insets: CaptureInsets {
            left,
            top,
            right,
            bottom,
        },
        refused,
    };
    Ok((None, Some(parts)))
}

/// `conflicting` for `flag`, given without `--factor-milli` (`or` names what else would take it).
fn needs_factor(flag: &str, or: &str) -> CliError {
    refused(
        flag,
        "conflicting",
        format!("{flag} belongs to a display rule: give it with {FACTOR_FLAG}{or}"),
        None,
    )
}

pub(super) enum ProbeMode {
    Measure(ProbeScale),
    Calibrate(LayoutCalibration),
}

/// Workflow #522 C4: only the explicit root selects first-frame calibration.
/// The declaration and kernel own the pages, marks, tolerance, range and steps. The switch of its
/// page check is its own: no other mode judges a page.
pub(super) fn probe_mode(flags: &FlagArgs) -> CliOutcome<ProbeMode> {
    let smoothed_retry = flags.bool(SMOOTHED_RETRY_FLAG);
    let Some(root) = flags.optional(CALIBRATION_ROOT_FLAG) else {
        if smoothed_retry {
            return Err(refused(
                SMOOTHED_RETRY_FLAG,
                "conflicting",
                format!(
                    "{SMOOTHED_RETRY_FLAG} belongs to the calibration's page check: give it with \
                     {CALIBRATION_ROOT_FLAG}"
                ),
                None,
            ));
        }
        return probe_scale(flags).map(ProbeMode::Measure);
    };
    if root == "true" || root.is_empty() {
        return Err(refused(
            CALIBRATION_ROOT_FLAG,
            "value_missing",
            format!("{CALIBRATION_ROOT_FLAG} names the game directory"),
            None,
        ));
    }
    for flag in [
        "--page",
        "--tolerance-px",
        FACTOR_FLAG,
        SWEEP_FLAG,
        SWEEP_FROM_FLAG,
        SWEEP_TO_FLAG,
        SWEEP_COARSE_FLAG,
        SWEEP_FINE_FLAG,
        SWEEP_MARKS_FLAG,
    ] {
        if flags.given(flag) {
            return Err(refused(
                flag,
                "conflicting",
                format!("{flag} cannot be used with {CALIBRATION_ROOT_FLAG}"),
                None,
            ));
        }
    }
    let options = rule_options(flags)?;
    Ok(ProbeMode::Calibrate(LayoutCalibration {
        root: root.into(),
        anchor_area: options.anchor_area,
        insets: options.insets,
        limit_s: sweep_limit(flags)?.unwrap_or(actingcommand_lab::LAYOUT_PROBE_SWEEP_LIMIT_S),
        smoothed_retry,
    }))
}

fn sweep_limit(flags: &FlagArgs) -> CliOutcome<Option<u32>> {
    whole(
        flags,
        SWEEP_LIMIT_FLAG,
        SWEEP_LIMIT_RANGE_S,
        "the sweep's time limit, in seconds",
    )
}

/// `layout probe`'s scale: by height without the rule's options and `--sweep`; under the rule
/// with `--factor-milli`; the factor swept with `--sweep` (its options defaulted as
/// `actingcommand_lab`'s constants say). `--sweep` with `--factor-milli` is `conflicting`, as is a
/// sweep option without `--sweep` and the anchor area or an inset with neither.
fn probe_scale(flags: &FlagArgs) -> CliOutcome<ProbeScale> {
    use actingcommand_lab::LayoutSweep;
    let options = rule_options(flags)?;
    let sweep = flags.bool(SWEEP_FLAG);
    let (least, most) = actingcommand_lab::display_factor_bounds();
    let from_milli = whole(
        flags,
        SWEEP_FROM_FLAG,
        (least, most),
        "the sweep's first factor, in thousandths",
    )?;
    let to_milli = whole(
        flags,
        SWEEP_TO_FLAG,
        (least, most),
        "the sweep's last factor, in thousandths",
    )?;
    let coarse = whole(
        flags,
        SWEEP_COARSE_FLAG,
        (1, most - least),
        "the sweep's coarse step, in thousandths",
    )?;
    let fine = whole(
        flags,
        SWEEP_FINE_FLAG,
        (1, most - least),
        "the sweep's fine step, in thousandths",
    )?;
    let marks = sweep_marks(flags)?;
    let limit_s = sweep_limit(flags)?;
    if !sweep {
        let given = [
            (SWEEP_FROM_FLAG, from_milli.is_some()),
            (SWEEP_TO_FLAG, to_milli.is_some()),
            (SWEEP_COARSE_FLAG, coarse.is_some()),
            (SWEEP_FINE_FLAG, fine.is_some()),
            (SWEEP_MARKS_FLAG, marks.is_some()),
            (SWEEP_LIMIT_FLAG, limit_s.is_some()),
        ];
        if let Some((flag, _)) = given.into_iter().find(|(_, given)| *given) {
            return Err(refused(
                flag,
                "conflicting",
                format!("{flag} belongs to the sweep: give it with {SWEEP_FLAG}"),
                None,
            ));
        }
        return match (options.factor_milli, options.anchors_given) {
            (Some(factor_milli), _) => Ok(ProbeScale::Rule(OfflineDisplayRule {
                factor_milli,
                anchor_area: options.anchor_area,
                insets: options.insets,
            })),
            (None, Some(flag)) => Err(needs_factor(flag, " or --sweep")),
            (None, None) => Ok(ProbeScale::ByHeight),
        };
    }
    if options.factor_milli.is_some() {
        return Err(refused(
            FACTOR_FLAG,
            "conflicting",
            format!(
                "{SWEEP_FLAG} finds the factor and {FACTOR_FLAG} gives one: give one of the two"
            ),
            None,
        ));
    }
    Ok(ProbeScale::Sweep(LayoutSweep {
        anchor_area: options.anchor_area,
        insets: options.insets,
        from_milli,
        to_milli,
        coarse_step_milli: coarse
            .unwrap_or(actingcommand_lab::LAYOUT_PROBE_SWEEP_COARSE_STEP_MILLI),
        fine_step_milli: fine.unwrap_or(actingcommand_lab::LAYOUT_PROBE_SWEEP_FINE_STEP_MILLI),
        marks,
        limit_s: limit_s.unwrap_or(actingcommand_lab::LAYOUT_PROBE_SWEEP_LIMIT_S),
    }))
}

/// The marks `--sweep-marks` names, comma-separated, in order; none without it. Written without its
/// value `value_missing`, an empty name `not_recognised`, a name given twice `repeated`.
fn sweep_marks(flags: &FlagArgs) -> CliOutcome<Option<Vec<String>>> {
    let Some(text) = flags.optional(SWEEP_MARKS_FLAG) else {
        return Ok(None);
    };
    let message = || {
        format!(
            "{SWEEP_MARKS_FLAG} names the template marks the sweep judges by, comma-separated, \
             none empty and none twice; got {text}"
        )
    };
    if text == "true" {
        return Err(refused(SWEEP_MARKS_FLAG, "value_missing", message(), None));
    }
    let names = text.split(',').map(str::to_owned).collect::<Vec<_>>();
    for (index, name) in names.iter().enumerate() {
        if name.is_empty() {
            return Err(refused(SWEEP_MARKS_FLAG, "not_recognised", message(), None));
        }
        if names[..index].contains(name) {
            return Err(refused(SWEEP_MARKS_FLAG, "repeated", message(), None));
        }
    }
    Ok(Some(names))
}

/// Since 0.12.199: whether an offline reading of a saved frame compares a template short of its bar
/// a second time: [`SMOOTHED_RETRY_FLAG`], for a command whose read list holds it. `judged` is
/// whether the line has a saved frame judged; where it has none the switch says nothing and is
/// refused before anything is loaded or read, as [`probe_mode`] refuses it: `validation_failed`
/// naming it, `conflicting`.
pub(super) fn smoothed_retry(flags: &FlagArgs, judged: bool) -> CliOutcome<bool> {
    let given = flags.bool(SMOOTHED_RETRY_FLAG);
    if given && !judged {
        return Err(refused(
            SMOOTHED_RETRY_FLAG,
            "conflicting",
            format!(
                "{SMOOTHED_RETRY_FLAG} says how the templates of a saved frame are compared: give it \
                 with the frame that is judged (--scene, without --capture or --check-pages)"
            ),
            None,
        ));
    }
    Ok(given)
}

/// [`smoothed_retry`] of a command that always judges saved frames and checks its flags against its
/// own list: the switch given once, `repeated` otherwise.
pub(super) fn smoothed_retry_once(flags: &FlagArgs) -> CliOutcome<bool> {
    if flags.count(SMOOTHED_RETRY_FLAG) > 1 {
        return Err(refused(
            SMOOTHED_RETRY_FLAG,
            "repeated",
            format!("{SMOOTHED_RETRY_FLAG} is given once"),
            None,
        ));
    }
    Ok(flags.bool(SMOOTHED_RETRY_FLAG))
}

/// `result`, what an offline reading of a saved frame answered, saying how it compared: an answer
/// with [`SMOOTHED_RETRY_MEMBER`] `compared`, and a refusal the reading decided
/// ([`JUDGED_REFUSALS`]) with it in its details; every other refusal is unchanged. An answer the
/// member cannot go into, one that is no JSON object, is refused, never answered without it.
pub(super) fn stating_smoothed_retry(
    result: CliOutcome<Value>,
    compared: bool,
) -> CliOutcome<Value> {
    match result {
        Ok(Value::Object(mut members)) => {
            members.insert(SMOOTHED_RETRY_MEMBER.to_owned(), json!(compared));
            Ok(Value::Object(members))
        }
        Ok(_) => Err(CliError::device(format!(
            "an answer that is no JSON object cannot carry {SMOOTHED_RETRY_MEMBER}"
        ))),
        Err(refusal) => Err(refusal_stating_smoothed_retry(refusal, compared)),
    }
}

/// `refusal` with [`SMOOTHED_RETRY_MEMBER`] `compared` in its details when the reading decided it
/// ([`JUDGED_REFUSALS`]); unchanged otherwise.
pub(super) fn refusal_stating_smoothed_retry(mut refusal: CliError, compared: bool) -> CliError {
    if JUDGED_REFUSALS.contains(&refusal.code.as_str())
        && let Value::Object(details) = refusal.details.get_or_insert_with(|| json!({}))
    {
        details.insert(SMOOTHED_RETRY_MEMBER.to_owned(), json!(compared));
    }
    refusal
}

/// `answer` with [`DISPLAY_RULE_MEMBER`], the rule it was read under, when one was given; unchanged
/// otherwise. An answer the member cannot go into, one that is no JSON object, is refused, never
/// answered without it.
pub(super) fn answer_with_rule(
    answer: Value,
    rule: Option<&OfflineDisplayRule>,
) -> CliOutcome<Value> {
    let Some(rule) = rule else {
        return Ok(answer);
    };
    let Value::Object(mut members) = answer else {
        return Err(CliError::device(format!(
            "an answer that is no JSON object cannot carry {DISPLAY_RULE_MEMBER}"
        )));
    };
    let rule = serde_json::to_value(rule).map_err(|error| {
        CliError::device(format!(
            "failed to serialize {DISPLAY_RULE_MEMBER}: {error}"
        ))
    })?;
    members.insert(DISPLAY_RULE_MEMBER.to_owned(), rule);
    Ok(Value::Object(members))
}
