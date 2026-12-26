// SPDX-License-Identifier: AGPL-3.0-only

//! Unique matches (Workflow #396 REC-2, `contracts/resource-declarations.md`, section Task
//! schema `0.9` unique matches).
//!
//! A template target or a locate OCR target may declare `"unique": {"margin_milli": n}`. Wherever
//! the target is evaluated, a second place scoring at least the best match's score minus `n`
//! (in milli, rounded down) makes the target fail under `target_match_not_unique`, so that a
//! guard sends no input. A template that declares `unique` is scored by the exact score map of
//! `actingcommand-recognition`; its search limit is the existing 5 s, and a search past it is
//! the evaluation error `target_match_search_incomplete`. Evaluated as an anchor of an OCR region
//! between two templates, and only there, a template's second place is any that reaches its bar
//! instead, however far below the best (`SecondPlace::Bar`, `contracts/ocr-fields.md`).

use crate::codes::{RecognitionPackCode, RecognitionPackLocation, TargetMatchKind};
use crate::*;
use actingcommand_contract::ResourceDeclarationReason;
use actingcommand_recognition as recognition;
use actingcommand_recognition::TemplateMatchTimingStage;

/// The declared margins: 1 to 1000 milli, written by the pack (no Runtime default).
const UNIQUE_MARGIN_MILLI: std::ops::RangeInclusive<i64> = 1..=1000;

/// Schema 0.7 `unique` of a template or locate OCR target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetUnique {
    pub margin_milli: u32,
}

/// Which second place fails a template that declares `unique`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecondPlace {
    /// Wherever the target is evaluated: a second place within its declared margin of the best,
    /// whatever its own score.
    Margin(TargetUnique),
    /// As an anchor of an OCR region between two templates (`contracts/ocr-fields.md`, "A region
    /// between two templates"): a second place that reaches the target's own bar (its threshold
    /// less the instance's allowance), however far below the best it lies.
    Bar,
}

impl SecondPlace {
    /// The margin below the best match's `score` within which a second place is looked for: the
    /// declared one, or down to the bar of `threshold`, so that every position that reaches the
    /// bar is asked.
    fn margin_milli(self, allowance: TemplateAllowance, score: f32, threshold: f32) -> u32 {
        match self {
            Self::Margin(unique) => unique.margin_milli,
            Self::Bar => recognition::score_milli(score)
                .saturating_sub(recognition::score_milli(allowance.bar(threshold))),
        }
    }

    /// Whether a second place of `score` counts before its joint acceptance: every one within
    /// the margin, or only one that reaches the bar of `threshold`.
    fn counts(self, allowance: TemplateAllowance, score: f32, threshold: f32) -> bool {
        match self {
            Self::Margin(_) => true,
            Self::Bar => allowance.admits(score, threshold),
        }
    }
}

/// The uniqueness check of a target that declares `unique`: the best match's score and the
/// margin in milli, and the second place within the margin when one exists (the target then
/// did not pass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TargetUniquenessEvidence {
    pub score_milli: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_score_milli: Option<u32>,
    pub margin_milli: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_rect: Option<PackRect>,
}

/// Records the uniqueness check on a target that otherwise passed. A second place makes it
/// fail under `target_match_not_unique`.
pub(crate) fn apply_uniqueness(
    evaluation: &mut TargetEvaluation,
    kind: TargetMatchKind,
    unique: TargetUnique,
    score_milli: u32,
    second: Option<(u32, PackRect)>,
) {
    evaluation.uniqueness = Some(TargetUniquenessEvidence {
        score_milli,
        second_score_milli: second.map(|(score, _)| score),
        margin_milli: unique.margin_milli,
        second_rect: second.map(|(_, rect)| rect),
    });
    if let Some((second_score_milli, _)) = second {
        evaluation.passed = false;
        evaluation.failure = Some(
            Outcome::new(RecognitionPackCode::TargetMatchNotUnique)
                .target_id(evaluation.id.as_str())
                .target_kind(kind)
                .score_milli(score_milli)
                .second_score_milli(second_score_milli)
                .margin_milli(unique.margin_milli)
                .stage(RecognitionPackLocation::TargetMatchUnique),
        );
        evaluation.message = "target match not unique".to_string();
    }
}

/// A template search's failure; a search past its limit carries `target_match_search_incomplete`
/// at `stage`.
pub(crate) fn search_error(
    target_id: &str,
    stage: RecognitionPackLocation,
    error: recognition::RecognitionError,
) -> RecognitionPackError {
    let incomplete = error.timing().is_some();
    let mut error = primitive_error(target_id, error);
    if incomplete {
        error.outcome = Some(
            Outcome::new(RecognitionPackCode::TargetMatchSearchIncomplete)
                .target_id(target_id)
                .timeout_ms(recognition::TEMPLATE_MATCH_TIMEOUT)
                .stage(stage),
        );
    }
    error
}

fn template_rect(matched: recognition::TemplateMatch) -> PackRect {
    PackRect {
        x: matched.x,
        y: matched.y,
        width: matched.width,
        height: matched.height,
    }
}

impl RecognitionEvaluator {
    /// A template target scored by the exact score map of its search region: one that declares
    /// `unique`, or (Workflow #396 REC-7) a `mask`, which scores only the template pixels it
    /// selects, or (REC-5) `scales`, whose template is resampled by each factor and searched on
    /// one map per factor. Its best match and its pass decision follow the ordinary rules on these
    /// exact scores over every map; a target that declares `unique` and passes is then checked
    /// for a second place on every map. Workflow #411 B13: `luma`, the check of a declared
    /// `luma_floor`, joins the joint acceptance. Workflow #392 RM-1: on a resampled scene, a
    /// template whose first maps took no match at its bar is searched once more on maps of both
    /// sides smoothed ([`recognition::Scene::smoothed_exact_score_maps`]). `unique` is the second
    /// place that fails the target: its declared margin's, or (as an anchor of an OCR region
    /// between two templates) its bar's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate_exact_template(
        &self,
        context: &SceneEvaluation<'_>,
        target: &TemplateTarget,
        unique: Option<SecondPlace>,
        mask: Option<recognition::TemplateMask>,
        template_png: &[u8],
        region: Option<recognition::Rect>,
        luma: Option<&crate::template_luma::LumaCheck>,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let scene = context.scene;
        let stage = if unique.is_some() {
            RecognitionPackLocation::TargetMatchUnique
        } else {
            RecognitionPackLocation::TargetMatchExact
        };
        let relative = target
            .color_check
            .as_ref()
            .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)));
        let timing = if relative || target.luma_floor.is_some() {
            TemplateMatchTimingStage::JointTemplateColor
        } else {
            TemplateMatchTimingStage::Exact
        };
        let factors = crate::template_scales::searched_factors(target);
        let maps = scene
            .exact_score_maps(
                template_png,
                region,
                self.default_match_metric(),
                timing,
                mask,
                &factors,
                &mut context.spectra.borrow_mut(),
                &self.search_clock,
            )
            .map_err(|error| search_error(&target.id, stage, error))?;
        let (evaluation, _) = self.judge_exact_maps(scene, target, unique, luma, &maps, stage)?;
        // Workflow #392 RM-1: on a resampled scene, a template no position of whose maps reached
        // the bar in gray is searched once more by the same maps, both sides smoothed; a match
        // they take at the bar is the template's, under the same rules (its joint acceptance, its
        // second place). Fix round 1 (the coordinator's ruling of 12-06, item 13): one whose gray
        // reached the bar and whose colour, floor or second place then refused it is judged as it
        // was, with no second comparison.
        if self.retries_smoothed(scene, target) && !self.reached_in_gray(&evaluation) {
            let smoothed = {
                let mut spectra = context.spectra.borrow_mut();
                scene.smoothed_exact_score_maps(
                    template_png,
                    region,
                    self.default_match_metric(),
                    timing,
                    mask,
                    &factors,
                    &mut spectra,
                    &self.search_clock,
                )
            }
            .map_err(|error| search_error(&target.id, stage, error))?;
            let (mut retried, found) =
                self.judge_exact_maps(scene, target, unique, luma, &smoothed, stage)?;
            if let Some(found) = found {
                if let Some(template) = retried.template.as_mut() {
                    template.smoothed = Some(crate::smoothed_evidence(found, region));
                }
                return Ok(retried);
            }
        }
        Ok(evaluation)
    }

    /// The evaluation of `target` on its exact score `maps` (see
    /// [`Self::evaluate_exact_template`]), and the match that reached the bar: the candidate its
    /// joint acceptance took, or the best position when its score reached the bar; `None` when
    /// none did. The second place `unique` names is checked after.
    fn judge_exact_maps(
        &self,
        scene: &recognition::Scene,
        target: &TemplateTarget,
        unique: Option<SecondPlace>,
        luma: Option<&crate::template_luma::LumaCheck>,
        maps: &recognition::ScaledScoreMaps,
        stage: RecognitionPackLocation,
    ) -> RecognitionPackResult<(TargetEvaluation, Option<recognition::TemplateMatch>)> {
        let relative = target
            .color_check
            .as_ref()
            .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)));
        let threshold = self.pack.template_threshold(target);
        let allowance = self.template_allowance;
        // Workflow #411 B13: a declared floor joins the joint acceptance, here and for a second
        // place.
        if relative || target.luma_floor.is_some() {
            let (mut evaluation, accepted) =
                self.joint_color_evaluation(scene, target, luma, JointSearch::Map { maps, stage })?;
            if let (Some(unique), Some(accepted)) = (unique, accepted)
                && evaluation.passed
            {
                let margin_milli =
                    unique.margin_milli(allowance, accepted.matched.score, threshold);
                let second = maps
                    .second_within(accepted.matched, margin_milli, |candidate| {
                        Ok(unique.counts(allowance, candidate.matched.score, threshold)
                            && self
                                .joint_accepts(
                                    scene,
                                    target,
                                    luma,
                                    candidate.matched,
                                    candidate.scale_milli,
                                )?
                                .passed)
                    })
                    .map_err(|error| search_error(&target.id, stage, error))?;
                apply_uniqueness(
                    &mut evaluation,
                    TargetMatchKind::Template,
                    TargetUnique { margin_milli },
                    recognition::score_milli(accepted.matched.score),
                    second.map(|second| {
                        (
                            recognition::score_milli(second.matched.score),
                            template_rect(second.matched),
                        )
                    }),
                );
            }
            return Ok((evaluation, accepted.map(|accepted| accepted.matched)));
        }

        let found = maps
            .best()
            .map_err(|error| search_error(&target.id, stage, error))?;
        let best = found.matched;
        // #479 TPL-ALLOW: the instance's allowance lowers the bar.
        let template_ok = self.template_allowance.admits(best.score, threshold);
        let color = match &target.color_check {
            Some(check) => Some(self.evaluate_color_check(scene, &target.id, check)?),
            None => None,
        };
        let color_ok = color
            .as_ref()
            .is_none_or(|color| color.distance <= color.max_distance);
        let mut evaluation = TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::Template,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed: template_ok && color_ok,
            template: Some(TemplateEvaluation {
                x: best.x,
                y: best.y,
                width: best.width,
                height: best.height,
                raw_score: best.raw_score,
                score: best.score,
                threshold,
                scale_milli: target.scales.as_ref().map(|_| found.scale_milli),
                luma: None,
                allowance: self.template_allowance.evidence(best.score, threshold),
                smoothed: None,
            }),
            color,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: template_message(template_ok, color_ok),
        };
        if let Some(unique) = unique
            && evaluation.passed
        {
            // An absolute color check holds for every position alike.
            let margin_milli = unique.margin_milli(allowance, best.score, threshold);
            let second = maps
                .second_within(best, margin_milli, |candidate| {
                    Ok(unique.counts(allowance, candidate.matched.score, threshold))
                })
                .map_err(|error| search_error(&target.id, stage, error))?;
            apply_uniqueness(
                &mut evaluation,
                TargetMatchKind::Template,
                TargetUnique { margin_milli },
                recognition::score_milli(best.score),
                second.map(|second| {
                    (
                        recognition::score_milli(second.matched.score),
                        template_rect(second.matched),
                    )
                }),
            );
        }
        Ok((evaluation, template_ok.then_some(best)))
    }
}

/// The wire shape of a schema 0.7 `unique` object on the target at `index`: a template target,
/// or an OCR target that declares `locate`, with `margin_milli` in 1..=1000.
pub(crate) fn validate_unique_wire(
    schema: &str,
    target: &Map<String, Value>,
    index: usize,
) -> RecognitionPackResult<()> {
    let Some(value) = target.get("unique") else {
        return Ok(());
    };
    let pointer = format!("/targets/{index}/unique");
    let refuse = |pointer: String, reason: ResourceDeclarationReason, explanation: &str| {
        RecognitionPackError::fatal(explanation).at_declaration(pointer, reason)
    };
    if schema != SCHEMA_0_7 {
        return Err(refuse(
            pointer,
            ResourceDeclarationReason::UnconsumedField,
            "unique requires schema_version '0.7'",
        ));
    }
    if target.get("type").and_then(Value::as_str) == Some("ocr") && !target.contains_key("locate") {
        return Err(refuse(
            pointer,
            ResourceDeclarationReason::UnconsumedField,
            "unique on an OCR target requires locate",
        ));
    }
    let unique = validate_strict_object(value, &["margin_milli"], &pointer)?;
    let margin_pointer = format!("{pointer}/margin_milli");
    let Some(margin) = unique.get("margin_milli") else {
        return Err(refuse(
            margin_pointer,
            ResourceDeclarationReason::MissingField,
            "unique lacks margin_milli",
        ));
    };
    match margin.as_i64() {
        Some(margin) if UNIQUE_MARGIN_MILLI.contains(&margin) => Ok(()),
        _ if margin.is_i64() || margin.is_u64() => Err(refuse(
            margin_pointer,
            ResourceDeclarationReason::InvalidValue,
            "unique.margin_milli must be in 1..=1000",
        )),
        _ => Err(refuse(
            margin_pointer,
            ResourceDeclarationReason::InvalidType,
            "unique.margin_milli must be an integer",
        )),
    }
}

/// The declaration rules of `unique` on a parsed pack: schema 0.7, a template target or an OCR
/// target that declares `locate`, `margin_milli` in 1..=1000 (the wire shape is checked by
/// [`validate_unique_wire`] when the pack is loaded from JSON), and no such template as a
/// candidate layout feature read at an offset or as a `repeated_anchor` anchor.
pub(crate) fn validate_unique_declarations(pack: &RecognitionPack, errors: &mut Vec<String>) {
    for (index, target) in pack.targets.iter().enumerate() {
        let (unique, ocr_without_locate) = match target {
            RecognitionTarget::Template(target) => (target.unique, false),
            RecognitionTarget::Ocr(target) => (target.unique, target.locate.is_none()),
            _ => continue,
        };
        let Some(unique) = unique else {
            continue;
        };
        if pack.schema_version != SCHEMA_0_7 {
            errors.push(format!(
                "target[{index}].unique requires schema_version '{SCHEMA_0_7}'"
            ));
        }
        if ocr_without_locate {
            errors.push(format!(
                "target[{index}].unique on an OCR target requires locate"
            ));
        }
        if !UNIQUE_MARGIN_MILLI.contains(&i64::from(unique.margin_milli)) {
            errors.push(format!(
                "target[{index}].unique.margin_milli must be in 1..=1000"
            ));
        }
    }
    // Workflow #308 SEL-L1 merge: a feature read at an offset is evaluated over one moved
    // region and a `repeated_anchor` anchor takes every accepted match; neither checks a second
    // place, so neither may name a template that declares `unique`.
    let declares_unique = |target_id: &str| {
        pack.targets.iter().any(|target| {
            matches!(target, RecognitionTarget::Template(template)
                if template.id == target_id && template.unique.is_some())
        })
    };
    for (layout_index, layout) in pack.candidate_layouts.iter().enumerate() {
        if let Some(anchor) = layout.anchor.as_deref()
            && declares_unique(anchor)
        {
            errors.push(format!(
                "/candidate_layouts/{layout_index}/anchor: template '{anchor}' declares unique, which a repeated_anchor anchor does not check"
            ));
        }
        for (feature_index, feature) in layout.features.iter().enumerate() {
            if let (Some(target_id), Some(_)) = (&feature.target, feature.offset)
                && declares_unique(target_id.as_str())
            {
                errors.push(format!(
                    "/candidate_layouts/{layout_index}/features/{feature_index}/target: template '{target_id}' declares unique, which a feature read at an offset does not check"
                ));
            }
        }
    }
}

/// The second place of a locate target's hit: another block whose text matches (a hit or a
/// weak hit), with a confidence in milli (0 when absent) of at least the hit's minus the
/// margin; the highest such, the earlier block on a tie. Cells are not considered.
pub(crate) fn second_text_block(
    blocks: &[OcrTextEvidence],
    target: &OcrTarget,
    hit_index: usize,
    hit_milli: u32,
    unique: TargetUnique,
) -> Option<(u32, PackRect)> {
    let floor = i64::from(hit_milli) - i64::from(unique.margin_milli);
    let mut second: Option<(u32, PackRect)> = None;
    for (index, block) in blocks.iter().enumerate() {
        if index == hit_index || crate::text_locate::block_match(block, target).is_none() {
            continue;
        }
        let milli =
            u32::from(actingcommand_contract::ocr_confidence_milli(block.confidence).unwrap_or(0));
        if i64::from(milli) >= floor && second.is_none_or(|(best, _)| milli > best) {
            second = Some((milli, block.rect));
        }
    }
    second
}

#[cfg(test)]
#[path = "target_unique_tests.rs"]
mod tests;
