// SPDX-License-Identifier: AGPL-3.0-only

//! An OCR region between two templates (`contracts/ocr-fields.md`, "A region between two
//! templates"): `{"mode": "between_templates", "left": {"anchor_target_id", "inset"}, "right":
//! {"anchor_target_id", "inset"}, "top": {"from", "offset"}, "height", "min_width"}`.
//!
//! On a frame both anchors are evaluated, whether or not the first passed, and the evidence keeps
//! both (`between`). An anchor here is evaluated as everywhere but for its second place: a second
//! place in its search region that reaches its own bar (its threshold less the instance's
//! allowance) fails it however far below the best it scores, where elsewhere only a second place
//! within its declared `unique` margin does; two places that both look like the anchor never let
//! one of them be picked. The region's left bound is the left anchor's matched right edge plus its
//! inset, its right bound the right anchor's matched left edge minus its inset, its top the top of
//! the `top.from` anchor's match plus `top.offset`, and it is `height` tall. A length follows the
//! factor its own anchor matched at (an inset), the others that of the `top.from` anchor (the
//! offset, the height and the least width, these two at least 1). With checked arithmetic:
//!
//! - an anchor that did not pass (absent, below its bar, or a second place at its bar) leaves the
//!   region unresolved, `anchor_not_matched`, with no provider call;
//! - a length or a bound out of the `i32` range, `coordinate_overflow`;
//! - a width (right bound less left bound) below `min_width`, the bounds crossed too,
//!   `region_too_narrow`;
//! - a region not inside the frame, `out_of_frame`, its rectangle kept.
//!
//! Nothing falls back to a fixed box: a region that cannot be placed between its two anchors is
//! not read.

use crate::target_unique::SecondPlace;
use crate::*;
use actingcommand_contract::{OcrBetweenEdgeEvidence, OcrBetweenEvidence, OcrBetweenSide};
use actingcommand_recognition::resample;

/// An anchor's match on the frame and whether it passed, a second place at its bar failing it.
fn anchor_of(
    context: &SceneEvaluation<'_>,
    anchor_target_id: &str,
) -> RecognitionPackResult<(TemplateEvaluation, bool)> {
    let evaluated = context.evaluate_between_anchor(anchor_target_id)?;
    let matched = evaluated
        .template
        .ok_or_else(|| RecognitionPackError::fatal("between OCR anchor is not a template"))?;
    Ok((matched, evaluated.passed))
}

/// The evidence of an anchor's match, as a `template_relative` region records its anchor's.
fn anchor_match_evidence(matched: &TemplateEvaluation, passed: bool) -> OcrAnchorMatch {
    OcrAnchorMatch {
        rect: OcrRegionRect {
            x: matched.x,
            y: matched.y,
            width: matched.width,
            height: matched.height,
        },
        raw_score: matched.raw_score,
        score: matched.score,
        threshold: matched.threshold,
        passed,
        // #479 TPL-ALLOW: the anchor's own comparison, as its evaluation recorded it.
        allowance: matched.allowance,
    }
}

/// The factor `matched`'s template hit at (1000 for a template without `scales`).
fn factor(matched: &TemplateEvaluation) -> u32 {
    matched
        .scale_milli
        .unwrap_or(resample::SCALE_IDENTITY_MILLI)
}

/// The region of `target` unresolved for `reason`, with its evidence.
fn unresolved(
    target: &OcrTarget,
    mut region: OcrRegionEvidence,
    reason: OcrRegionUnresolvedReason,
) -> RecognitionPackError {
    region.unresolved = Some(reason);
    RecognitionPackError {
        severity: RecognitionPackErrorSeverity::Unresolved,
        code: RecognitionPackErrorCode::RegionUnresolved,
        message: format!("OCR target '{}' region unresolved: {reason:?}", target.id),
        region: Some(Box::new(region)),
        timing: None,
        declaration_issue: None,
        ppocr_diagnostics: Vec::new(),
        sample: None,
        outcome: None,
        sample_time: None,
        provider_timed_out: false,
    }
}

impl SceneEvaluation<'_> {
    /// The template target `anchor_target_id` evaluated as an anchor of a region between two
    /// templates, once per frame: a second place that reaches its bar fails it (see the module
    /// header). Kept apart from its evaluation anywhere else on the frame, which judges a second
    /// place by its margin, so that neither takes the other's.
    fn evaluate_between_anchor(
        &self,
        anchor_target_id: &str,
    ) -> RecognitionPackResult<TargetEvaluation> {
        if let Some(result) = self.between_anchors.borrow().get(anchor_target_id) {
            return result.clone();
        }
        let result = self
            .evaluator
            .evaluate_between_anchor(self, anchor_target_id);
        self.between_anchors
            .borrow_mut()
            .insert(anchor_target_id.to_owned(), result.clone());
        result
    }

    /// The region of `target`, declared between two templates (see the module header), and its
    /// evidence; a region that cannot be read is the error `ocr_region_unresolved` with its
    /// evidence.
    pub(crate) fn between_region(
        &self,
        target: &OcrTarget,
        left: &BetweenEdge,
        right: &BetweenEdge,
        top: BetweenTop,
        height: i32,
        min_width: i32,
    ) -> RecognitionPackResult<(PackRect, OcrRegionEvidence)> {
        let (left_match, left_passed) = anchor_of(self, &left.anchor_target_id)?;
        let (right_match, right_passed) = anchor_of(self, &right.anchor_target_id)?;
        // Until the region is placed the evidence keeps the declared least width and height.
        let mut evidence = OcrRegionEvidence {
            frame_width: self.scene.width(),
            frame_height: self.scene.height(),
            anchor_target_id: None,
            anchor_match: None,
            offset: None,
            width: min_width,
            height,
            roi: None,
            unresolved: None,
            between: Some(OcrBetweenEvidence {
                left: OcrBetweenEdgeEvidence {
                    anchor_target_id: left.anchor_target_id.clone(),
                    anchor_match: anchor_match_evidence(&left_match, left_passed),
                    inset: left.inset,
                },
                right: OcrBetweenEdgeEvidence {
                    anchor_target_id: right.anchor_target_id.clone(),
                    anchor_match: anchor_match_evidence(&right_match, right_passed),
                    inset: right.inset,
                },
                top_from: top.from,
                top_offset: top.offset,
                min_width,
            }),
        };
        if !left_passed || !right_passed {
            return Err(unresolved(
                target,
                evidence,
                OcrRegionUnresolvedReason::AnchorNotMatched,
            ));
        }
        let from = match top.from {
            OcrBetweenSide::Left => left_match,
            OcrBetweenSide::Right => right_match,
        };
        // Workflow #396 REC-5: an inset follows its own anchor's factor, every other length that
        // of the `top.from` anchor.
        let lengths = (|| {
            Some((
                resample::scale_signed(left.inset, factor(&left_match))?,
                resample::scale_signed(right.inset, factor(&right_match))?,
                resample::scale_signed(top.offset, factor(&from))?,
                resample::scale_signed(height, factor(&from))?.max(1),
                resample::scale_signed(min_width, factor(&from))?.max(1),
            ))
        })();
        let Some((left_inset, right_inset, top_offset, height, min_width)) = lengths else {
            return Err(unresolved(
                target,
                evidence,
                OcrRegionUnresolvedReason::CoordinateOverflow,
            ));
        };
        let bounds = left_match
            .x
            .checked_add(left_match.width)
            .and_then(|edge| edge.checked_add(left_inset))
            .zip(right_match.x.checked_sub(right_inset))
            .zip(from.y.checked_add(top_offset))
            .and_then(|((left_bound, right_bound), top_bound)| {
                Some((left_bound, top_bound, right_bound.checked_sub(left_bound)?))
            });
        let Some((left_bound, top_bound, width)) = bounds else {
            return Err(unresolved(
                target,
                evidence,
                OcrRegionUnresolvedReason::CoordinateOverflow,
            ));
        };
        if width < min_width {
            return Err(unresolved(
                target,
                evidence,
                OcrRegionUnresolvedReason::RegionTooNarrow,
            ));
        }
        match resolve_template_relative_region(
            self.scene,
            PackPoint {
                x: left_bound,
                y: top_bound,
            },
            OcrRegionOffset { x: 0, y: 0 },
            width,
            height,
        ) {
            Ok(rect) => {
                evidence.width = rect.width;
                evidence.height = rect.height;
                evidence.roi = Some(rect.into());
                Ok((rect, evidence))
            }
            Err((rect, reason)) => {
                if let Some(rect) = rect {
                    evidence.width = rect.width;
                    evidence.height = rect.height;
                }
                evidence.roi = rect.map(Into::into);
                Err(unresolved(target, evidence, reason))
            }
        }
    }
}

/// The declaration rules of a region between two templates on a parsed pack, for the OCR target
/// at `index`: each anchor names a template target of the pack whose search region is static (a
/// rectangle or `full_frame`) and that declares `unique`, so that a second place fails it; the
/// two anchors differ; each inset lies in `0..=` the coordinate space's width, `top.offset` in
/// `-height..=height` of it, `height` in `1..=` its height and `min_width` in `1..=` its width.
/// So every length is a frame's at most, and no region placed from an anchor inside a frame
/// leaves the `i32` range.
pub(crate) fn validate_between_declaration(
    pack: &RecognitionPack,
    index: usize,
    region: &TemplateRelativeRegion,
    errors: &mut Vec<String>,
) {
    let TemplateRelativeRegion::BetweenTemplates {
        left,
        right,
        top,
        height,
        min_width,
    } = region
    else {
        return;
    };
    for (side, edge) in [("left", left), ("right", right)] {
        let anchor = &edge.anchor_target_id;
        if anchor.trim().is_empty() || anchor.len() > MAX_VISION_STRING_BYTES {
            errors.push(format!(
                "target[{index}] between_templates {side} anchor id is invalid"
            ));
        }
        match pack.targets.iter().find(|candidate| candidate.id() == anchor) {
            Some(RecognitionTarget::Template(template))
                if matches!(&template.region, PackRegion::Rect(_) | PackRegion::Keyword(_)) =>
            {
                if template.unique.is_none() {
                    errors.push(format!(
                        "target[{index}] between_templates {side} anchor '{anchor}' must declare unique"
                    ));
                }
            }
            _ => errors.push(format!(
                "target[{index}] between_templates {side} anchor '{anchor}' must name a static template target"
            )),
        }
    }
    if left.anchor_target_id == right.anchor_target_id {
        errors.push(format!(
            "target[{index}] between_templates names one anchor on both sides"
        ));
    }
    let Some(space) = pack.coordinate_space else {
        return;
    };
    let within =
        |value: i32, low: i64, high: u32| (low..=i64::from(high)).contains(&i64::from(value));
    for (side, edge) in [("left", left), ("right", right)] {
        if !within(edge.inset, 0, space.width) {
            errors.push(format!(
                "target[{index}] between_templates {side}.inset must be in 0..={}",
                space.width
            ));
        }
    }
    if !within(top.offset, -i64::from(space.height), space.height) {
        errors.push(format!(
            "target[{index}] between_templates top.offset must be in -{0}..={0}",
            space.height
        ));
    }
    if !within(*height, 1, space.height) {
        errors.push(format!(
            "target[{index}] between_templates height must be in 1..={}",
            space.height
        ));
    }
    if !within(*min_width, 1, space.width) {
        errors.push(format!(
            "target[{index}] between_templates min_width must be in 1..={}",
            space.width
        ));
    }
}

/// Whether `target_id` reads between two templates: an OCR target whose region is between two
/// templates, or a check with one as member.
pub(crate) fn reads_between_templates(pack: &RecognitionPack, target_id: &str) -> bool {
    let between = |id: &str| {
        pack.targets.iter().any(|target| {
            matches!(target, RecognitionTarget::Ocr(ocr)
                if ocr.id == id && is_between_templates(&ocr.region))
        })
    };
    between(target_id)
        || pack.targets.iter().any(|target| {
            matches!(target, RecognitionTarget::Composite(composite)
                if composite.id == target_id
                    && composite.members.iter().any(|member| between(member)))
        })
}

impl RecognitionEvaluator {
    /// Whether `target_id` reads between two templates, itself or as a member of a check: such a
    /// target that cannot be placed does not pass, so a page may not forbid it.
    pub fn reads_between_templates(&self, target_id: &str) -> bool {
        reads_between_templates(&self.pack, target_id)
    }

    /// The template target `anchor_target_id` evaluated on `context`'s scene as an anchor of a
    /// region between two templates: as a template is evaluated anywhere, but for the second place
    /// that fails it, any that reaches its bar.
    fn evaluate_between_anchor(
        &self,
        context: &SceneEvaluation<'_>,
        anchor_target_id: &str,
    ) -> RecognitionPackResult<TargetEvaluation> {
        self.validate_coordinate_space(context.scene)?;
        let RecognitionTarget::Template(target) = self.target(anchor_target_id)? else {
            return Err(RecognitionPackError::fatal(
                "between OCR anchor is not a template",
            ));
        };
        if let Some(unsupported) =
            UnsupportedRecognitionTarget::of_template(target, &self.pack.schema_version)
        {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' uses unsupported recognition semantics: {unsupported}",
                target.id
            )));
        }
        self.evaluate_template(context, target, Some(SecondPlace::Bar))
    }
}

#[cfg(test)]
#[path = "gate_ocr_between.rs"]
mod tests;
