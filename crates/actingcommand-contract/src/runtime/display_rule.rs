// SPDX-License-Identifier: AGPL-3.0-only

//! How the Runtime's own frame gate judges a frame of a size on an instance (Workflow #392, the
//! coordinator's rulings of 12-05; `runtime-client` revision 22; `contracts/display-adapter.md`
//! section 11, "The rule in effect"): what `DisplayRuleView` answers. The Runtime settles the
//! display layout rule as it settles a Lab request's (the game root's own `display-layout.json`,
//! else the instance's rule, else none) and builds the map of a frame of the size asked with the
//! frame gate's own function, for a frame that shows itself (no producer geometry) with the insets
//! a run's frame of the instance takes at the display's rotation asked (a Lab request's frame's
//! where the configuration alone gives them), for the base asked or else the one coordinate space
//! of the game's packages the Runtime holds as admitted; the answer is where the rule came from and
//! the map's kind, or the gate's refusal itself, an outcome (`display_map_unresolved` with its
//! `display_problem`, `stage` and sizes; `base_undeclared` or `base_not_unique` when no base was
//! asked and the admitted packages give none or several, `rotation_unknown` when the instance
//! declares a device model under a rule on the safe area and no known rotation of the display
//! was asked, each without a base's size). Since 0.12.198 (`runtime-client` 45) a request may name the
//! observed frame its size is of, and the Runtime takes that frame's own recorded rotation.

use crate::outcome::Outcome;
use crate::{CaptureRotationObservation, DisplayMapKind};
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

/// `DisplayRuleView`'s answer (`RuntimeResult::DisplayRuleViewed`): where the rule comes from
/// (`rule_source`), and either the kind of the frame's map (`map_kind`: `identity`, `scale` or
/// `translate`) when the gate takes the frame, or (the coordinator's rulings of 12-05, item 18)
/// the gate's refusal itself (`unresolved`), the outcome the gate gives, serialized as an outcome
/// always is (`{code, category, values}`). Since 0.12.198 (`runtime-client` 45): `frame_rotation`,
/// only in the answer to a request that names its frame (`DisplayRuleView.frame_id`), the display's
/// rotation as that frame's capture geometry records it, by which the frame was judged
/// (`not_provided_by_source`: its producer recorded none); absent when the Runtime holds no frame of
/// that identity and size of the instance, and the frame was judged with its rotation unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayRuleView {
    pub rule_source: DisplayRuleSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_kind: Option<DisplayMapKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<Outcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rotation: Option<CaptureRotationObservation>,
}

impl DisplayRuleView {
    /// Whether the answer holds together: exactly one of `map_kind` and `unresolved`.
    pub fn is_well_formed(&self) -> bool {
        self.map_kind.is_some() != self.unresolved.is_some()
    }
}
