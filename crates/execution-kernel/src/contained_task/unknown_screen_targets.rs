// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 1 and 20: what the tools read of
//! a feature package's recognition targets when a game root's `interrupts.json` names them in its
//! member `unknown_screen` ([`actingcommand_contract::UnknownScreenPackage`]). A target no page of
//! the package names is admitted as any other is, so the member may name one kept for it alone. A
//! run reads the kind of its own `text_target` alone, by the same rule
//! ([`PreparedContainedTask::read_unknown_screen`]).

use super::{
    ContainedTaskError, PreparedContainedTask, contained_task_admission_error,
    recognition_target_id,
};
use crate::ExternallyVerifiedBundle;
use actingcommand_contract::{UnknownScreenPackage, UnknownScreenTarget};
use actingcommand_recognition_pack::{
    OcrLocateBlocks, OcrLocateLineMerge, PackRegion, RecognitionTarget,
};

impl PreparedContainedTask {
    /// [`Self::describe_path`]'s admission of the package `locator` names, returning what the
    /// tools' check of `unknown_screen` reads of it: its base and the kind of each recognition
    /// target of its recognition pack by id, an OCR target with whether its region is `full_frame`,
    /// whether it declares `locate` with `blocks: "detect"`, the `gap_factor` of its `line_merge` and
    /// its `timeout_ms`.
    pub fn describe_unknown_screen_path(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<UnknownScreenPackage, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        let package = Self::from_bundle(bundle)?;
        Ok(UnknownScreenPackage {
            base: package.resolution(),
            targets: package
                .evaluator
                .pack()
                .targets
                .iter()
                .map(|target| {
                    (
                        recognition_target_id(target).to_owned(),
                        target_kind(target),
                    )
                })
                .collect(),
        })
    }

    /// The time one run of this package may take, in milliseconds: its control's `timeout_ms`, or
    /// the default of a control without one.
    pub(crate) fn task_timeout_ms(&self) -> u64 {
        self.control.task_timeout().milliseconds
    }
}

/// The kind of `target` as `unknown_screen` reads it.
pub(super) fn target_kind(target: &RecognitionTarget) -> UnknownScreenTarget {
    match target {
        RecognitionTarget::Ocr(text) => UnknownScreenTarget::Text {
            full_frame: matches!(&text.region, PackRegion::Keyword(word) if word == "full_frame"),
            detects: text
                .locate
                .as_ref()
                .is_some_and(|locate| locate.blocks == OcrLocateBlocks::Detect),
            gap_factor: match text.locate.as_ref().and_then(|locate| locate.line_merge) {
                Some(OcrLocateLineMerge::Factor(factor)) => Some(factor.gap_factor),
                Some(OcrLocateLineMerge::Keyword(_)) | None => None,
            },
            timeout_ms: text.timeout_ms,
        },
        RecognitionTarget::Template(_) => UnknownScreenTarget::Template,
        RecognitionTarget::Color(_)
        | RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::Nn(_)
        | RecognitionTarget::ColorDigest(_)
        | RecognitionTarget::ColorShare(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => UnknownScreenTarget::Other,
    }
}
