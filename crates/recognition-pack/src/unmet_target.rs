// SPDX-License-Identifier: AGPL-3.0-only

//! Why a target that did not pass did not, in one word and one number (since 0.12.198;
//! `contracts/display-adapter.md` section 15, "What a failure measured"). It is read of the
//! target's evaluation: nothing is judged again, and no text a read gave leaves with it.

use crate::text_locate::block_match;
use crate::*;
use actingcommand_contract::ocr_confidence_milli;
use actingcommand_recognition::score_milli;

/// A target that did not pass, why, and the score of its template or the confidence of its read in
/// thousandths, rounded down, where it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmetTarget {
    pub target_id: String,
    pub problem: UnmetTargetProblem,
    pub score_milli: Option<u32>,
}

/// The word of a target that did not pass, and its score or confidence.
type Told = (UnmetTargetProblem, Option<u32>);

impl RecognitionEvaluator {
    /// Why the target `evaluation` was made of did not pass. Of a check it is the first of its
    /// members that did not; a target sampled more than once is told of its first sample that did
    /// not. `None` for a target that passed or was not evaluated.
    pub fn unmet_target(&self, evaluation: &TargetEvaluation) -> Option<UnmetTarget> {
        if evaluation.passed {
            return None;
        }
        if let Some(check) = &evaluation.composite {
            return check
                .members
                .iter()
                .find_map(|member| self.unmet_target(&member.evaluation));
        }
        let judged = evaluation
            .sample_evaluations
            .iter()
            .find(|sample| !sample.passed)
            .unwrap_or(evaluation);
        let mismatched = (UnmetTargetProblem::ColorMismatch, None);
        let (problem, score_milli) = match evaluation.kind {
            TargetKind::Template => self.unmet_template(judged),
            TargetKind::Color => judged.color.map(|_| mismatched),
            TargetKind::ColorDigest => judged.color_digest.as_ref().map(|_| mismatched),
            TargetKind::ColorShare => judged.color_share.as_ref().map(|_| mismatched),
            TargetKind::Ocr => self.unmet_text(judged),
            TargetKind::Nn => judged.nn.as_ref().map(|read| match read.selected_score {
                Some(score) => (UnmetTargetProblem::LowConfidence, Some(score_milli(score))),
                None => (UnmetTargetProblem::LabelMissing, None),
            }),
            TargetKind::ValueTest => evaluation.failure.as_ref().map(|failure| {
                if failure.is(RecognitionPackCode::ValueTestNotMet) {
                    (UnmetTargetProblem::ValueNotMet, None)
                } else {
                    (UnmetTargetProblem::ValueUnresolved, None)
                }
            }),
            TargetKind::Composite | TargetKind::ClickOnly => None,
        }?;
        Some(UnmetTarget {
            target_id: evaluation.id.clone(),
            problem,
            score_milli,
        })
    }

    /// A template: its score first, as the search judges it, then what else it must hold.
    ///
    /// At its bar and found once, it did not pass for its colour or its floor alone. One that
    /// declares neither passes there: its region and its mask only place and score it, and a
    /// second comparison is answered only where a match of it reached the bar, by the same rules,
    /// the first one otherwise, short of the bar. With either the best place itself was refused, so
    /// what was measured there tells which. The floor is read, not taken for what is left: an
    /// evaluation that fits none of these is told by no word rather than by a wrong one.
    fn unmet_template(&self, evaluation: &TargetEvaluation) -> Option<Told> {
        let matched = evaluation.template?;
        let Ok(RecognitionTarget::Template(target)) = self.target(&evaluation.id) else {
            return None;
        };
        let below_floor = target
            .luma_floor
            .zip(matched.luma)
            .is_some_and(|(floor, luma)| !floor.admits(luma));
        let problem = if !self
            .template_allowance
            .admits(matched.score, matched.threshold)
        {
            UnmetTargetProblem::TemplateBelowThreshold
        } else if failed_by(evaluation, RecognitionPackCode::TargetMatchNotUnique) {
            UnmetTargetProblem::MatchNotUnique
        } else {
            match evaluation.color {
                Some(color) if color.distance > color.max_distance => {
                    UnmetTargetProblem::ColorMismatch
                }
                None if target.color_check.is_some() => UnmetTargetProblem::ColorUnplaced,
                _ if below_floor => UnmetTargetProblem::LumaBelowFloor,
                _ => return None,
            }
        };
        Some((problem, Some(score_milli(matched.score))))
    }

    /// A text: whether its region could be placed, then what the read gave.
    fn unmet_text(&self, evaluation: &TargetEvaluation) -> Option<Told> {
        let read = evaluation.ocr.as_deref()?;
        let Ok(RecognitionTarget::Ocr(target)) = self.target(&evaluation.id) else {
            return None;
        };
        let milli = |confidence: Option<f32>| ocr_confidence_milli(confidence).map(u32::from);
        // An expected text that was read, with its confidence: a located one is a block's, any
        // other the whole read's.
        let expected = if target.locate.is_some() {
            read.blocks
                .iter()
                .find(|block| block_match(block, target).is_some())
                .map(|block| block.confidence)
        } else {
            read.matched_expected.as_ref().map(|_| read.confidence)
        };
        let told = match read.region.unresolved {
            Some(OcrRegionUnresolvedReason::AnchorNotMatched) => (
                UnmetTargetProblem::AnchorNotMatched,
                missed_anchor_score(&read.region).map(score_milli),
            ),
            Some(OcrRegionUnresolvedReason::RegionTooNarrow) => {
                (UnmetTargetProblem::RegionTooNarrow, None)
            }
            // These two are errors of the evaluation, so no target is evaluated with them.
            Some(
                OcrRegionUnresolvedReason::CoordinateOverflow
                | OcrRegionUnresolvedReason::OutOfFrame,
            ) => return None,
            None if failed_by(evaluation, RecognitionPackCode::TextLocateOutsideCells) => {
                (UnmetTargetProblem::TextOutsideCells, milli(expected?))
            }
            None if failed_by(evaluation, RecognitionPackCode::TargetMatchNotUnique) => {
                (UnmetTargetProblem::MatchNotUnique, milli(expected?))
            }
            None => match expected {
                Some(confidence) => (UnmetTargetProblem::LowConfidence, milli(confidence)),
                None if read.text.trim().is_empty() => {
                    (UnmetTargetProblem::TextNotRead, milli(read.confidence))
                }
                None => (UnmetTargetProblem::TextMismatch, milli(read.confidence)),
            },
        };
        Some(told)
    }
}

/// Whether `evaluation` did not pass under `code`.
fn failed_by(evaluation: &TargetEvaluation, code: RecognitionPackCode) -> bool {
    evaluation
        .failure
        .as_ref()
        .is_some_and(|failure| failure.is(code))
}

/// The score of the template the text's region hangs on that was not found, of two the left one
/// first.
fn missed_anchor_score(region: &OcrRegionEvidence) -> Option<f32> {
    let edges = region
        .between
        .iter()
        .flat_map(|between| [&between.left.anchor_match, &between.right.anchor_match]);
    region
        .anchor_match
        .iter()
        .chain(edges)
        .find(|anchor| !anchor.passed)
        .map(|anchor| anchor.score)
}
