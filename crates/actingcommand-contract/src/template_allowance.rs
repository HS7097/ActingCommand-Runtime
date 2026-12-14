// SPDX-License-Identifier: AGPL-3.0-only

//! #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): an instance's template
//! score allowance, in thousandths, and the one rule every comparison of a template score with its
//! threshold on that instance's frames is judged by.
//!
//! A package's templates and thresholds are recorded on frames of its base. A device whose frames
//! are first brought to the base by a pure scale scores the same element a few thousandths lower,
//! so a threshold set tight to the base's frames fails there. The allowance lowers the bar every
//! template comparison of the instance's frames uses by itself, never below 0: a score passes
//! when it reaches `threshold − allowance / 1000`. It holds alike for a mark that must be seen
//! (a page's `required` and `any_of` targets, a check's members, a guard that wants its template)
//! and for one that must not be (a page's `forbidden` targets, a guard that wants its template
//! gone): the same element on such a frame scores low either way, so a forbidden mark that
//! reaches only the lowered bar counts as present.
//!
//! With the allowance 0 the bar is the threshold itself, unchanged: every judgement and every
//! record is what it was without one. The allowance is a value of the configuration, set by a
//! person for an instance (`instance.<instance id>.execution.template_allowance_milli`); its range
//! is the key table's alone, and no code derives one from a frame's size.

use serde::{Deserialize, Serialize};

/// An instance's template score allowance, in thousandths of a normalized score.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TemplateAllowance {
    milli: u32,
}

/// How a template score stood against its threshold under an allowance: it reached the declared
/// threshold, it reached only the bar the allowance lowered, or it reached neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateReach {
    Threshold,
    Allowance,
    Neither,
}

/// #479 TPL-ALLOW: the evidence of one template comparison made under an allowance above 0: the
/// allowance it used, in thousandths, and how its score stood. The comparison's record keeps its
/// declared `threshold` and its `score` beside it, so a mark that passed only by the allowance
/// (`reached` `allowance`) tells itself from one that reached its threshold, whether the page
/// requires the mark or forbids it. A comparison without an allowance records none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateAllowanceEvidence {
    pub allowance_milli: u32,
    pub reached: TemplateReach,
}

impl TemplateAllowance {
    /// No allowance: every bar is its threshold.
    pub const NONE: Self = Self { milli: 0 };

    /// The allowance of `milli` thousandths.
    pub const fn from_milli(milli: u32) -> Self {
        Self { milli }
    }

    /// The allowance in thousandths.
    pub const fn milli(self) -> u32 {
        self.milli
    }

    /// Whether this is no allowance (0).
    pub const fn is_none(self) -> bool {
        self.milli == 0
    }

    /// The bar a template score of `threshold` is compared with: the threshold itself without an
    /// allowance, otherwise the threshold lowered by the allowance, never below 0 (no score is).
    /// Every template comparison of an instance's frames, and every search a threshold bounds,
    /// takes its bar here.
    pub fn bar(self, threshold: f32) -> f32 {
        if self.milli == 0 {
            return threshold;
        }
        let lowered = f64::from(threshold) - f64::from(self.milli) / 1000.0;
        (lowered as f32).max(0.0)
    }

    /// Whether `score` passes `threshold` under this allowance: it reaches the bar.
    pub fn admits(self, score: f32, threshold: f32) -> bool {
        score >= self.bar(threshold)
    }

    /// How `score` stands against `threshold` under this allowance.
    pub fn reach(self, score: f32, threshold: f32) -> TemplateReach {
        if score >= threshold {
            TemplateReach::Threshold
        } else if score >= self.bar(threshold) {
            TemplateReach::Allowance
        } else {
            TemplateReach::Neither
        }
    }

    /// The evidence of comparing `score` with `threshold` under this allowance; `None` without an
    /// allowance, so a record made without one keeps its bytes.
    pub fn evidence(self, score: f32, threshold: f32) -> Option<TemplateAllowanceEvidence> {
        (self.milli != 0).then(|| TemplateAllowanceEvidence {
            allowance_milli: self.milli,
            reached: self.reach(score, threshold),
        })
    }

    /// The allowance a comparison's evidence says it used; none for a comparison without evidence.
    pub fn of_evidence(evidence: Option<TemplateAllowanceEvidence>) -> Self {
        evidence.map_or(Self::NONE, |used| Self::from_milli(used.allowance_milli))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // #479 TPL-ALLOW: without an allowance the bar is the threshold, bit for bit, for thresholds
    // across the range, and nothing is recorded.
    #[test]
    fn tpl_allow_no_allowance_is_the_threshold_bit_for_bit() {
        for threshold in [0.0_f32, 0.5, 0.8, 0.9, 0.95, 0.97, 0.99, 1.0] {
            let bar = TemplateAllowance::NONE.bar(threshold);
            assert_eq!(bar.to_bits(), threshold.to_bits(), "{threshold}");
            assert_eq!(TemplateAllowance::NONE.evidence(0.5, threshold), None);
            for score in [0.0_f32, 0.93, 0.946, 0.9699, 0.97, 1.0] {
                assert_eq!(
                    TemplateAllowance::NONE.admits(score, threshold),
                    score >= threshold,
                    "{score} {threshold}"
                );
                assert_ne!(
                    TemplateAllowance::NONE.reach(score, threshold),
                    TemplateReach::Allowance
                );
            }
        }
    }

    // #479 TPL-ALLOW: 30 thousandths lets 0.946 pass a threshold of 0.97 by the allowance and not
    // 0.93; 0.97 reaches the threshold itself; the bar is never below 0.
    #[test]
    fn tpl_allow_thirty_admits_0_946_and_not_0_93_at_0_97() {
        let allowance = TemplateAllowance::from_milli(30);
        assert!(allowance.admits(0.946, 0.97));
        assert!(!allowance.admits(0.93, 0.97));
        assert_eq!(allowance.reach(0.946, 0.97), TemplateReach::Allowance);
        assert_eq!(allowance.reach(0.93, 0.97), TemplateReach::Neither);
        assert_eq!(allowance.reach(0.97, 0.97), TemplateReach::Threshold);
        assert_eq!(
            allowance.evidence(0.946, 0.97),
            Some(TemplateAllowanceEvidence {
                allowance_milli: 30,
                reached: TemplateReach::Allowance,
            })
        );
        assert_eq!(TemplateAllowance::from_milli(80).bar(0.05), 0.0);
        assert_eq!(
            TemplateAllowance::of_evidence(allowance.evidence(0.9, 0.97)),
            allowance
        );
        assert_eq!(
            TemplateAllowance::of_evidence(None),
            TemplateAllowance::NONE
        );
    }
}
