// SPDX-License-Identifier: AGPL-3.0-only

//! How the Runtime's own frame gate judges a frame of a size on an instance (Workflow #392, the
//! coordinator's rulings of 12-05; `runtime-client` revision 22; `contracts/display-adapter.md`
//! section 11, "The rule in effect"): what `DisplayRuleView` answers. The Runtime settles the
//! display layout rule as it settles a Lab request's (the game root's own `display-layout.json`,
//! else the instance's rule, else none) and builds the map of a frame of the size asked with the
//! frame gate's own function, for a frame that shows itself (no producer geometry) with the insets
//! a Lab request's frame of the instance takes, for the base asked or else the one coordinate space
//! of the game's packages the Runtime holds as admitted; the answer is where the rule came from and
//! the map's kind, or the gate's refusal (`base_undeclared` or `base_not_unique` when no base was
//! asked and the admitted packages give none or several).

use crate::DisplayMapKind;
use serde::{Deserialize, Serialize};

/// Where the display layout rule a frame of the instance is judged under comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayRuleSource {
    /// The game root's own `display-layout.json`, which decides over the instance's rule.
    GameRoot,
    /// The instance's three keys `instance.<id>.display_layout.*`, for a game that declares none.
    Instance,
    /// Neither: only the identity and a pure scale map.
    None,
}

/// The gate's refusal of the frame: its code (`display_map_unresolved` for every map the gate
/// refuses) and, when the refusal carries one, its word of the vocabulary `display_problem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayRuleUnresolved {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_problem: Option<String>,
}

/// `DisplayRuleView`'s answer (`RuntimeResult::DisplayRuleViewed`): where the rule comes from
/// (`rule_source`), and either the kind of the frame's map (`map_kind`: `identity`, `scale` or
/// `translate`) when the gate takes the frame, or its refusal (`unresolved`) when it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayRuleView {
    pub rule_source: DisplayRuleSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_kind: Option<DisplayMapKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<DisplayRuleUnresolved>,
}

impl DisplayRuleView {
    /// Whether the answer holds together: exactly one of `map_kind` and `unresolved`, and a
    /// refusal names a code and no empty word.
    pub fn is_well_formed(&self) -> bool {
        match (&self.map_kind, &self.unresolved) {
            (Some(_), None) => true,
            (None, Some(unresolved)) => {
                !unresolved.code.is_empty()
                    && unresolved
                        .display_problem
                        .as_deref()
                        .is_none_or(|word| !word.is_empty())
            }
            _ => false,
        }
    }
}
