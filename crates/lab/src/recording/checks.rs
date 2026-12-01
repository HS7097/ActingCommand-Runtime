// SPDX-License-Identifier: AGPL-3.0-only

//! #482 S1 (`contracts/lab-recording.md`, "Checks on a card"): the checks a select step's
//! declaration gives each slot or row besides its name, and the expansion of `--name-contains`.
//!
//! - **The declaration** (`select.checks`, at most [`LAB_RECORDING_MAX_SELECT_CHECKS`]): each
//!   check is a `passed` feature of the select's layout, read by a target of its own in each slot
//!   (a slot's target) or in each row (a target read at an offset from the row's anchor), and a
//!   `boolean_equals` gate of the policy over that feature, `want` its expected value; a card whose
//!   check reads nothing the policy can compare is dropped (`on_unknown: drop_candidate`). A
//!   check's region lies inside every slot, or inside the row (`check_region_outside`).
//! - **What is measured** on the step's own frame at a check's `from` (a select of fixed slots:
//!   its primary frame; a scrolling select: the list's first screen): a colour's mean and a
//!   digest's cells by the self-test ([`measure`]), kept with the select (`measured`), and a
//!   template's picture, cut again from the stored frame wherever a package is rendered
//!   ([`check_crops`]).
//! - **The budget**: a select whose checks read text and whose projection needs more than 16 OCR
//!   evaluations declares `provider_evaluations` ([`provider_evaluations`]); the kernel's
//!   admission holds it to its own bound.
//! - **The self-test** reports each check of each slot or row on every frame ([`slot_verdicts`])
//!   and refuses a demonstration whose pressed card fails one ([`demonstrated_failure`],
//!   `select_check_failed`).
//! - **`--name-contains`** ([`expand_name_contains`]) only expands: the names one of whose aliases
//!   contains the text become `wanted.fixed`; nothing else is recorded of the text.

use super::crosscheck::FrameCache;
use super::frames::{LoadedFrame, crop_png, rect_inside};
use super::generate::{Plan, PlanStep, SELECT_FEATURE};
use super::model::{
    LAB_RECORDING_MAX_SELECT_CHECKS, MarkRequest, RecordPoint, RecordRect, RecordSize,
    SelectCheckMeasure, SelectCheckRead, SelectCheckSpec, SelectCheckVerdict, SelectRowsSpec,
    SelectSlotChecks, SelectSpec, StepSelect,
};
use super::select::{Decided, select_invalid};
use super::store::{invalid, with_details};
use crate::codes::SelectProblem;
use actingcommand_contract::LabResult;
use actingcommand_recognition::Rect;
use actingcommand_recognition::color_digest::{ColorDigest, ColorDigestGrid};
use actingcommand_recognition_pack::normalize_name;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The longest name of a check: a feature's name is `^[a-z][a-z0-9_]{0,31}$`.
const CHECK_NAME_MAX_BYTES: usize = 32;
/// The prefix of a check's gate in the policy document: `check.<name>`.
pub(crate) const CHECK_GATE_PREFIX: &str = "check.";
/// The reason of `record_mark_rejected` (and of `record stop`'s `record_step_self_mismatch`): on
/// the primary frame the card the demonstration pressed fails a check of the select.
pub(crate) const CHECK_FAILED: &str = "select_check_failed";
/// The OCR and NN evaluations one projection may perform where its layout declares no
/// `provider_evaluations`.
const DEFAULT_PROVIDER_EVALUATIONS: u64 = 16;

/// `^[a-z][a-z0-9_]{0,31}$`, the grammar of a layout feature's name.
fn check_name_valid(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= CHECK_NAME_MAX_BYTES
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

/// The cards a check of `select` is relative to, each with the word the refusals name it by:
/// every slot of a select of fixed slots, the one declared row of a scrolling select.
fn cards(select: &SelectSpec) -> Vec<(String, RecordRect)> {
    match &select.rows {
        Some(rows) => vec![("the row".to_owned(), rows.row)],
        None => select
            .slots
            .iter()
            .enumerate()
            .map(|(slot, declared)| (format!("slot {slot}"), declared.rect))
            .collect(),
    }
}

/// Whether `region`, relative to a card's top-left corner, lies inside the card `card`.
fn within(region: RecordRect, card: RecordRect) -> bool {
    region.x >= 0
        && region.y >= 0
        && i64::from(region.x) + i64::from(region.width) <= i64::from(card.width)
        && i64::from(region.y) + i64::from(region.height) <= i64::from(card.height)
}

/// `region`, relative to the top-left corner of `card`, as a rectangle of the frame.
fn placed(card: RecordRect, region: RecordRect) -> RecordRect {
    RecordRect {
        x: card.x.saturating_add(region.x),
        y: card.y.saturating_add(region.y),
        width: region.width,
        height: region.height,
    }
}

/// #482 S1: the shape of a select's checks, before any recording is read. The Lab's own reading
/// is `validation_failed`: more than [`LAB_RECORDING_MAX_SELECT_CHECKS`] checks, a name that breaks
/// `^[a-z][a-z0-9_]{0,31}$`, is the name's own feature `name` or is given twice, a region without
/// width or height, a `from` of another size than the region, a template's `threshold_milli` or a
/// text's `minimum_confidence_milli` outside 1..=1000, a digest's grid the colour digest refuses,
/// and a blank text. A region that does not lie inside every slot (or inside the row) is
/// `record_select_invalid` with `check_region_outside`. Every other bound is the kernel's, which
/// its admission of the probe refuses at the self-test (`kernel_refused`).
pub(crate) fn validate_checks(step: Option<u32>, select: &SelectSpec) -> LabResult<()> {
    if select.checks.is_empty() {
        return Ok(());
    }
    let shape = |message: String| invalid("validation_failed", format!("select checks: {message}"));
    if select.checks.len() > LAB_RECORDING_MAX_SELECT_CHECKS {
        return Err(shape(format!(
            "at most {LAB_RECORDING_MAX_SELECT_CHECKS} checks (a layout holds at most 8 features, \
             one of them the name), got {}",
            select.checks.len()
        )));
    }
    let mut names = BTreeSet::new();
    for check in &select.checks {
        let name = check.name.as_str();
        if !check_name_valid(name) || name == SELECT_FEATURE {
            return Err(shape(format!(
                "the check name '{name}' must match ^[a-z][a-z0-9_]{{0,31}}$ and must not be \
                 '{SELECT_FEATURE}', the feature that reads the card's name"
            )));
        }
        if !names.insert(name) {
            return Err(shape(format!("the check name '{name}' is given twice")));
        }
        let region = check.region;
        if region.width < 1 || region.height < 1 {
            return Err(shape(format!(
                "the check '{name}': its region needs width and height >= 1"
            )));
        }
        if let Some(from) = check.read.from_rect()
            && (from.width != region.width || from.height != region.height)
        {
            return Err(shape(format!(
                "the check '{name}': from ({}x{}) is measured as the region is read, so it has the \
                 region's size ({}x{})",
                from.width, from.height, region.width, region.height
            )));
        }
        let milli = |value: Option<u16>| value.is_some_and(|milli| !(1..=1000).contains(&milli));
        match &check.read {
            SelectCheckRead::Template {
                threshold_milli, ..
            } if milli(*threshold_milli) => {
                return Err(shape(format!(
                    "the check '{name}': threshold_milli must be in 1..=1000"
                )));
            }
            SelectCheckRead::ColorDigest { columns, rows, .. } => {
                ColorDigestGrid::new(*columns, *rows).map_err(|error| {
                    shape(format!("the check '{name}': the digest's grid: {error}"))
                })?;
            }
            SelectCheckRead::OcrContains {
                text,
                minimum_confidence_milli,
            } => {
                if text.trim().is_empty() {
                    return Err(shape(format!(
                        "the check '{name}': the text it looks for is blank"
                    )));
                }
                if milli(*minimum_confidence_milli) {
                    return Err(shape(format!(
                        "the check '{name}': minimum_confidence_milli must be in 1..=1000"
                    )));
                }
            }
            SelectCheckRead::Template { .. } | SelectCheckRead::Color { .. } => {}
        }
    }
    for check in &select.checks {
        if let Some((card, rect)) = cards(select)
            .into_iter()
            .find(|(_, rect)| !within(check.region, *rect))
        {
            return Err(select_invalid(
                step,
                SelectProblem::CheckRegionOutside,
                format!(
                    "the region of the check '{}' does not lie inside {card} ({}x{}): a check \
                     reads its own card, relative to the card's top-left corner; nothing was \
                     written",
                    check.name, rect.width, rect.height
                ),
            ));
        }
    }
    Ok(())
}

/// #482 S1: `check_from_outside_frame` for a check of the select of step `index` whose `from` does
/// not lie inside the frame of `size`.
pub(crate) fn check_froms(index: u32, select: &SelectSpec, size: RecordSize) -> LabResult<()> {
    for check in &select.checks {
        if let Some(from) = check.read.from_rect()
            && !rect_inside(from, size)
        {
            return Err(select_invalid(
                Some(index),
                SelectProblem::CheckFromOutsideFrame,
                format!(
                    "the check '{}' of the select of step {index} is measured at a from that does \
                     not lie inside the {}x{} frame; nothing was written",
                    check.name, size.width, size.height
                ),
            ));
        }
    }
    Ok(())
}

/// The rectangle `rect` in the recognition crate's form.
fn scene_rect(rect: RecordRect) -> Rect {
    Rect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// #482 S1: the colour's mean of each `color` check and the cells of each `color_digest` check of
/// `select`, measured on the step's own frame `own` at the check's `from`, in declaration order.
pub(crate) fn measure(
    select: &SelectSpec,
    own: &LoadedFrame,
) -> LabResult<Vec<SelectCheckMeasure>> {
    let mut measured = Vec::new();
    for check in &select.checks {
        let failed = |what: &str, error: String| {
            invalid(
                "validation_failed",
                format!(
                    "the check '{}' cannot measure its {what} at from: {error}",
                    check.name
                ),
            )
        };
        match &check.read {
            SelectCheckRead::Color { from, .. } => {
                let color = own
                    .scene
                    .compare_color(scene_rect(*from), [0, 0, 0])
                    .map_err(|error| failed("colour", error.to_string()))?;
                measured.push(SelectCheckMeasure {
                    name: check.name.clone(),
                    expected: Some(color.mean),
                    cells: None,
                });
            }
            SelectCheckRead::ColorDigest {
                from,
                columns,
                rows,
                ..
            } => {
                let grid = ColorDigestGrid::new(*columns, *rows)
                    .map_err(|error| failed("digest", error.to_string()))?;
                let digest = ColorDigest::compute(&own.scene, scene_rect(*from), grid)
                    .map_err(|error| failed("digest", error.to_string()))?;
                measured.push(SelectCheckMeasure {
                    name: check.name.clone(),
                    expected: None,
                    cells: Some(digest.to_hex()),
                });
            }
            SelectCheckRead::Template { .. } | SelectCheckRead::OcrContains { .. } => {}
        }
    }
    Ok(measured)
}

/// #482 S1: the key a template check's picture is kept under while a package is rendered, which
/// is also the target id of a check of a scrolling select: `select/step_ii/check/<name>`.
pub(crate) fn check_key(plan: &Plan, step: &PlanStep, name: &str) -> String {
    format!("select/step_{}/check/{name}", plan.numbered(step.number))
}

/// #482 S1: the target that reads the check `name` in slot `slot` of the select of `step`:
/// `select/step_ii/slot_kk/<name>`.
fn slot_target_id(plan: &Plan, step: &PlanStep, slot: usize, name: &str) -> String {
    format!("{}/{name}", plan.select_slot_target_id(step, slot))
}

/// #482 S1: the asset of the picture of the template check `name` of the select of `step`, beside
/// the scrolling selects' templates (`assets/select/`), where no mark's asset is.
fn asset_of(plan: &Plan, step: &PlanStep, name: &str) -> String {
    format!(
        "assets/select/step_{}_check_{name}.png",
        plan.numbered(step.number)
    )
}

/// #482 S1: the step's own frame in `cache` that the checks of `step`'s select `select` are
/// measured and cut on: the list's first screen of a scrolling select, the primary frame of any
/// other.
pub(crate) fn own_frame<'c>(
    step: &PlanStep,
    select: &StepSelect,
    cache: &'c FrameCache,
) -> LabResult<&'c LoadedFrame> {
    let frame = match &select.scan {
        Some(scan) => scan.screens.first().map(|screen| &screen.frame),
        None => step.primary(),
    }
    .ok_or_else(|| {
        invalid(
            "validation_failed",
            format!(
                "the select of step {} has no frame of its own to cut its checks from",
                step.step.index
            ),
        )
    })?;
    cache.get(&frame.sha256).ok_or_else(|| {
        invalid(
            "validation_failed",
            format!("frame {} was not loaded", frame.frame_id),
        )
    })
}

/// #482 S1: the picture of each template check of `select` (the select of `step`), cut from the
/// step's own frame `own` at the check's `from`, under its key ([`check_key`]).
pub(crate) fn check_crops(
    plan: &Plan,
    step: &PlanStep,
    select: &SelectSpec,
    own: &LoadedFrame,
) -> LabResult<Vec<(String, Vec<u8>)>> {
    let mut crops = Vec::new();
    for check in &select.checks {
        if let SelectCheckRead::Template { from, .. } = &check.read {
            crops.push((check_key(plan, step, &check.name), crop_png(own, *from)?));
        }
    }
    Ok(crops)
}

/// #482 S1: every picture of a template check of the package, `(key, asset)`, as `render` writes
/// it from the crops the caller cut ([`check_crops`]).
pub(crate) fn template_assets(plan: &Plan) -> Vec<(String, String)> {
    let mut assets = Vec::new();
    for (step, select) in plan.select_steps() {
        for check in &select.declaration.checks {
            if matches!(check.read, SelectCheckRead::Template { .. }) {
                assets.push((
                    check_key(plan, step, &check.name),
                    asset_of(plan, step, &check.name),
                ));
            }
        }
    }
    assets
}

/// #482 S1: the rectangles of the step's own frame whose pixels the package keeps for the select
/// checks, each with its key: a template check's picture and a digest check's cells, both taken at
/// the check's `from`.
pub(crate) fn kept_pictures(plan: &Plan) -> Vec<(String, RecordRect)> {
    let mut kept = Vec::new();
    for (step, select) in plan.select_steps() {
        for check in &select.declaration.checks {
            if let SelectCheckRead::Template { from, .. }
            | SelectCheckRead::ColorDigest { from, .. } = &check.read
            {
                kept.push((check_key(plan, step, &check.name), *from));
            }
        }
    }
    kept
}

/// #482 S1: the targets a select's checks read, by their family: templates, colour probes (colours
/// and digests) and OCR targets.
#[derive(Default)]
pub(crate) struct CheckTargets {
    pub(crate) templates: Vec<Value>,
    pub(crate) probes: Vec<Value>,
    pub(crate) ocr: Vec<Value>,
}

/// Where the targets of the check `check` of the select `spec` (of `step`) read: one per slot, or
/// one at the row of the list's first screen, which the layout moves to each row's anchor.
fn check_places(
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    check: &SelectCheckSpec,
) -> Vec<(String, RecordRect)> {
    match &spec.rows {
        Some(rows) => vec![(
            check_key(plan, step, &check.name),
            placed(rows.row, check.region),
        )],
        None => spec
            .slots
            .iter()
            .enumerate()
            .map(|(slot, declared)| {
                (
                    slot_target_id(plan, step, slot, &check.name),
                    placed(declared.rect, check.region),
                )
            })
            .collect(),
    }
}

fn region_json(rect: RecordRect) -> Value {
    json!({"mode": "rect", "rect": {"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height}})
}

/// #482 S1: the OCR targets of the `ocr_contains` checks of the select `spec` of `step`: each
/// region read with the select's OCR members, `contains` the check's text, case-insensitive, at
/// the check's confidence or the read's.
pub(crate) fn ocr_check_targets(plan: &Plan, step: &PlanStep, spec: &SelectSpec) -> Vec<Value> {
    let mut targets = Vec::new();
    for check in &spec.checks {
        let SelectCheckRead::OcrContains {
            text,
            minimum_confidence_milli,
        } = &check.read
        else {
            continue;
        };
        let confidence = minimum_confidence_milli.unwrap_or(spec.read.minimum_confidence_milli);
        for (id, rect) in check_places(plan, step, spec, check) {
            targets.push(json!({
                "id": id,
                "region": region_json(rect),
                "languages": spec.read.languages,
                "timeout_ms": spec.read.timeout_ms,
                "match_mode": "contains",
                "expected": [text],
                "case_sensitive": false,
                "minimum_confidence": f64::from(confidence) / 1000.0,
                "model_ref": spec.read.model_ref,
                "model_sha256": spec.read.model_sha256
            }));
        }
    }
    targets
}

/// #482 S1: the targets of the checks of `step`'s select `select`, which no page rule names: a
/// template check's template over its picture's asset, a colour check's probe at its measured mean,
/// a digest check's probe with its measured cells (`select.measured`), and an `ocr_contains`
/// check's OCR target ([`ocr_check_targets`]). A colour or digest check without its measure (the
/// select was never self-tested) generates nothing.
pub(crate) fn check_targets(
    plan: &Plan,
    step: &PlanStep,
    select: &StepSelect,
) -> LabResult<CheckTargets> {
    let spec = &select.declaration;
    let mut targets = CheckTargets {
        ocr: ocr_check_targets(plan, step, spec),
        ..CheckTargets::default()
    };
    for check in &spec.checks {
        let measure_of = || {
            select
                .measured
                .iter()
                .find(|measure| measure.name == check.name)
                .ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!(
                            "the check '{}' of the select of step {} has no measure: mark the step \
                             again so that its self-test measures it",
                            check.name, step.step.index
                        ),
                    )
                })
        };
        match &check.read {
            SelectCheckRead::Template {
                threshold_milli, ..
            } => {
                for (id, rect) in check_places(plan, step, spec, check) {
                    let mut target = json!({
                        "id": id,
                        "template": asset_of(plan, step, &check.name),
                        "region": region_json(rect)
                    });
                    if let Some(milli) = threshold_milli {
                        target["threshold"] = json!(f64::from(*milli) / 1000.0);
                    }
                    target["provenance"] = json!({
                        "source": "lab_record",
                        "record_id": plan.record_id,
                        "step": step.number,
                        "record_index": step.step.index,
                        "select": format!("check/{}", check.name)
                    });
                    targets.templates.push(target);
                }
            }
            SelectCheckRead::Color { max_distance, .. } => {
                let expected = measure_of()?.expected.ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!("the colour check '{}' has no measured colour", check.name),
                    )
                })?;
                for (id, rect) in check_places(plan, step, spec, check) {
                    let mut target = json!({
                        "id": id,
                        "region": region_json(rect),
                        "expected": expected
                    });
                    if let Some(distance) = max_distance {
                        target["max_distance"] = json!(distance);
                    }
                    targets.probes.push(target);
                }
            }
            SelectCheckRead::ColorDigest {
                columns,
                rows,
                max_mean_milli,
                max_cell,
                ..
            } => {
                let cells = measure_of()?.cells.clone().ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!("the digest check '{}' has no measured cells", check.name),
                    )
                })?;
                let mut digest = json!({
                    "algorithm": "color_digest.v1",
                    "columns": columns,
                    "rows": rows,
                    "cells": cells,
                    "max_mean_milli": max_mean_milli
                });
                if let Some(max_cell) = max_cell {
                    digest["max_cell"] = json!(max_cell);
                }
                for (id, rect) in check_places(plan, step, spec, check) {
                    targets.probes.push(json!({
                        "id": id,
                        "region": region_json(rect),
                        "digest": digest
                    }));
                }
            }
            SelectCheckRead::OcrContains { .. } => {}
        }
    }
    Ok(targets)
}

/// #482 S1: the `passed` features of the checks of a select of fixed slots, after its name: each
/// read by the target a slot maps it to ([`slot_check_targets`]).
pub(crate) fn slot_features(spec: &SelectSpec) -> Vec<Value> {
    spec.checks
        .iter()
        .map(|check| json!({"name": check.name, "value": "passed"}))
        .collect()
}

/// #482 S1: what slot `slot` of the select `spec` of `step` maps each check's feature to, in
/// declaration order.
pub(crate) fn slot_check_targets(
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    slot: usize,
) -> Vec<(String, String)> {
    spec.checks
        .iter()
        .map(|check| {
            (
                check.name.clone(),
                slot_target_id(plan, step, slot, &check.name),
            )
        })
        .collect()
}

/// #482 S1: the `passed` features of the checks of a scrolling select, after its name: each reads
/// its target at the offset of its region from the row's anchor on the list's first screen.
pub(crate) fn row_features(
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    rows: SelectRowsSpec,
) -> Vec<Value> {
    spec.checks
        .iter()
        .map(|check| {
            let at = placed(rows.row, check.region);
            json!({
                "name": check.name,
                "value": "passed",
                "target": check_key(plan, step, &check.name),
                "offset": {"x": at.x - rows.anchor.x, "y": at.y - rows.anchor.y}
            })
        })
        .collect()
}

/// #482 S1: the layout's `provider_evaluations` of the select `spec`: `Some(count)` when one of its
/// checks reads text and one projection needs more than the 16 OCR evaluations a layout has
/// without the member (`count`, as the kernel counts them); `None` otherwise, so that a select
/// whose checks read no text, and one without checks, writes what it wrote. A count above the
/// kernel's bound is written as counted, and its admission refuses it (`kernel_refused`).
pub(crate) fn provider_evaluations(spec: &SelectSpec, count: u64) -> Option<u64> {
    let reads_text = spec
        .checks
        .iter()
        .any(|check| matches!(check.read, SelectCheckRead::OcrContains { .. }));
    (reads_text && count > DEFAULT_PROVIDER_EVALUATIONS).then_some(count)
}

/// #482 S1: the policy fields of a select's checks, after the name's: each a boolean.
pub(crate) fn check_fields(spec: &SelectSpec) -> Vec<Value> {
    spec.checks
        .iter()
        .map(|check| json!({"name": check.name, "value_type": {"type": "boolean"}}))
        .collect()
}

/// #482 S1: the gates of a select's checks, after the wanted value's: `check.<name>` keeps a card
/// whose check reads `want` (`boolean_equals`), and drops one whose check is unknown.
pub(crate) fn check_gates(spec: &SelectSpec) -> Vec<Value> {
    spec.checks
        .iter()
        .map(|check| {
            json!({
                "gate_id": format!("{CHECK_GATE_PREFIX}{}", check.name),
                "predicate": {
                    "kind": "boolean_equals",
                    "value": {"source": "field", "field": check.name},
                    "expected": check.want
                },
                "on_unknown": {"kind": "drop_candidate"}
            })
        })
        .collect()
}

/// #482 S1: `document` without the gates of the checks: what the pressed name would choose if the
/// cards were not checked, by which the self-test finds the card its demonstration pressed.
pub(crate) fn without_check_gates(document: &Value) -> Value {
    let mut bare = document.clone();
    if let Some(gates) = bare.get_mut("gates").and_then(Value::as_array_mut) {
        gates.retain(|gate| {
            !gate["gate_id"]
                .as_str()
                .is_some_and(|id| id.starts_with(CHECK_GATE_PREFIX))
        });
    }
    bare
}

/// #482 S1: each check of the select `spec` on each actionable slot or row of the dry run
/// `decided`: `passed` where the card's feature reads the check's `want`, `failed` where it reads
/// the other value, `unknown` where it reads nothing. None for a select without checks.
pub(crate) fn slot_verdicts(spec: &SelectSpec, decided: &Decided) -> Vec<SelectSlotChecks> {
    if spec.checks.is_empty() {
        return Vec::new();
    }
    decided
        .booleans
        .iter()
        .map(|(slot, read)| SelectSlotChecks {
            slot: *slot,
            checks: spec
                .checks
                .iter()
                .map(|check| {
                    let verdict = match read.get(&check.name) {
                        Some(Some(value)) if *value == check.want => SelectCheckVerdict::Passed,
                        Some(Some(_)) => SelectCheckVerdict::Failed,
                        Some(None) | None => SelectCheckVerdict::Unknown,
                    };
                    (check.name.clone(), verdict)
                })
                .collect::<BTreeMap<_, _>>(),
        })
        .collect()
}

fn holds(point: RecordPoint, rect: RecordRect) -> bool {
    i64::from(point.x) >= i64::from(rect.x)
        && i64::from(point.y) >= i64::from(rect.y)
        && i64::from(point.x) < i64::from(rect.x) + i64::from(rect.width)
        && i64::from(point.y) < i64::from(rect.y) + i64::from(rect.height)
}

/// #482 S1: the detail of the refusal `select_check_failed` of the select `spec` on its primary
/// frame, whose dry run with the package's default values is `default`: the card the demonstration
/// pressed (the one whose click box holds the executed press `executed`; before a press is
/// executed, the one the pressed name selects without the checks, `bare`) fails a check there. The
/// detail names the card (`slot`), the pressed name and each check's verdict on it. `None` when
/// the card passes every check, when no card is pressed, and for a select without checks.
pub(crate) fn demonstrated_failure(
    spec: &SelectSpec,
    default: &Decided,
    executed: Option<RecordPoint>,
    bare: impl FnOnce() -> LabResult<Option<u32>>,
) -> LabResult<Option<Value>> {
    if spec.checks.is_empty() {
        return Ok(None);
    }
    let pressed = match executed {
        Some(point) => default
            .clicks
            .iter()
            .find(|(_, rect)| holds(point, **rect))
            .map(|(slot, _)| *slot),
        None => bare()?,
    };
    let Some(slot) = pressed else {
        return Ok(None);
    };
    let Some(card) = slot_verdicts(spec, default)
        .into_iter()
        .find(|card| card.slot == slot)
    else {
        return Ok(None);
    };
    if card
        .checks
        .values()
        .all(|verdict| *verdict == SelectCheckVerdict::Passed)
    {
        return Ok(None);
    }
    Ok(Some(json!({
        "slot": slot,
        "pressed": spec.pressed_name(),
        "checks": card.checks
    })))
}

/// #482 S1 (`contracts/lab-recording.md`, "Checks on a card", `record mark --name-contains
/// <text>`, MCP `name_contains`): the request's select, which gives `wanted.name` alone, takes as
/// `wanted.fixed` every name of its `names` one of whose aliases contains `text`, in their
/// declaration order, compared as the identity compares a read (width-folded, lowercased, without
/// whitespace). Nothing else is recorded of the text: the request is then the one that gives those
/// names itself. `validation_failed` with `details{argument: "name_contains", reason, value}`
/// otherwise: `no_select` (the request declares no select), `wanted_given` (it gives
/// `wanted.default` or `wanted.fixed` already), `text_invalid` (the text normalizes to nothing)
/// and `no_name_contains` (no alias contains it); more names than `wanted.fixed` takes are refused
/// by the select's own reading.
pub fn expand_name_contains(request: &mut MarkRequest, text: &str) -> LabResult<()> {
    let refuse = |reason: &str, message: String| {
        with_details(
            invalid("validation_failed", message),
            json!({"argument": "name_contains", "reason": reason, "value": text}),
        )
    };
    let Some(select) = request.select.as_mut() else {
        return Err(refuse(
            "no_select",
            "--name-contains (MCP name_contains) needs a request that declares a select; nothing \
             was written"
                .to_owned(),
        ));
    };
    if select.wanted.default.is_some() || select.wanted.fixed.is_some() {
        return Err(refuse(
            "wanted_given",
            "--name-contains (MCP name_contains) gives the select's wanted.fixed, so the request's \
             wanted gives its name alone, neither default nor fixed; nothing was written"
                .to_owned(),
        ));
    }
    let confusions = BTreeMap::new();
    let Some(fragment) = normalize_name(text, &confusions) else {
        return Err(refuse(
            "text_invalid",
            format!("--name-contains '{text}' is no text a name can contain; nothing was written"),
        ));
    };
    let fixed = select
        .names
        .iter()
        .filter(|name| {
            name.aliases.iter().any(|alias| {
                normalize_name(alias, &confusions).is_some_and(|alias| alias.contains(&fragment))
            })
        })
        .map(|name| name.id.clone())
        .collect::<Vec<_>>();
    if fixed.is_empty() {
        return Err(refuse(
            "no_name_contains",
            format!(
                "no alias of the select's names contains '{text}', so --name-contains gives no \
                 wanted name; nothing was written"
            ),
        ));
    }
    select.wanted.fixed = Some(fixed);
    Ok(())
}
