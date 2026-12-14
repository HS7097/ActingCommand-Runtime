// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #383 register X7 (model 392 §4, §8.1, §8.3): the display map a task geometry
// observation used, carried by `TaskGeometryObservation.display_map`. Workflow #392 DA-2a is its
// first writer (the display adapter's `DisplayMap::record`).

use crate::SanitizationError;
use crate::codes::SanitizationCode;
use serde::{Deserialize, Serialize};

/// How the scale frame relates to the package's base (model 392 §4.2): the same frame, a pure
/// scale to the base size, or a frame of another size whose regions are moved by anchors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMapKind {
    Identity,
    Scale,
    Translate,
}

/// The side of the layout area the scale factor is measured on (`scale.by`, model 392 §4.1).
/// Workflow #522 S1: `factor`, a factor given and not measured, which only an instance's own rule
/// writes (`instance.<id>.display_layout.scale.factor_milli`); a game root's `display-layout.json`
/// that writes it is refused (`display_layout_invalid`). Interface anchor `ledger` revision 14 (a
/// run's geometry record may name it) and `actingd-config` revision 49.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayScaleBy {
    Height,
    Width,
    Factor,
}

/// The area a scale factor or the anchors are measured on (`scale.area`, `anchor_area`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayArea {
    Screen,
    SafeArea,
}

/// Where the insets in use came from (model 392 §4.5): the device's report, or a person's or
/// an agent's declaration (`display.safe_area.declared`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayInsetsSource {
    Reported,
    Declared,
}

/// The display map M of one observation: its kind, the scale factor `scale_num / scale_den`
/// (reduced, never below 1), the scale frame's size, the package's base size, the
/// declaration's rule, where the insets came from and whether a declaration exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskGeometryDisplayMap {
    pub kind: DisplayMapKind,
    pub scale_num: u32,
    pub scale_den: u32,
    pub scale_width: u32,
    pub scale_height: u32,
    pub base_width: u32,
    pub base_height: u32,
    pub scale_by: DisplayScaleBy,
    /// The area the factor was measured on. Workflow #522 S1: none (the member left out) under
    /// `scale_by` `factor`, whose factor, `scale_num / scale_den`, was given and not measured;
    /// present under `height` and `width`, as before.
    // Interface anchor `ledger` revision 14: a record of a rule by `factor` writes no member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_area: Option<DisplayArea>,
    pub anchor_area: DisplayArea,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insets_source: Option<DisplayInsetsSource>,
    pub declared: bool,
}

impl TaskGeometryDisplayMap {
    /// The map agrees with itself (model 392 §4.2, §4.5, §11): sizes are pixels; the scale
    /// factor is reduced and at least 1; identity is the factor 1 on the base size, a pure
    /// scale a larger factor on the base size, a translation anything else and only under a
    /// declaration; a map that measures on the safe area names its insets' source. Workflow #392
    /// DA-2a: a translation may keep the base size, since insets narrow its anchor area without
    /// changing its scale space (the display adapter's kinds, `contracts/display-adapter.md`
    /// section 2.5). Workflow #522 S1: a map of a rule by `factor` names no scale area, and a map
    /// of a rule by `height` or `width` names one.
    pub(super) fn validate(&self) -> Result<(), SanitizationError> {
        let sized = [
            self.scale_num,
            self.scale_den,
            self.scale_width,
            self.scale_height,
            self.base_width,
            self.base_height,
        ]
        .iter()
        .all(|value| *value > 0);
        let base_sized =
            self.scale_width == self.base_width && self.scale_height == self.base_height;
        let kind_agrees = match self.kind {
            DisplayMapKind::Identity => self.scale_num == self.scale_den && base_sized,
            DisplayMapKind::Scale => self.scale_num > self.scale_den && base_sized,
            DisplayMapKind::Translate => self.declared,
        };
        let safe_area = self.scale_area == Some(DisplayArea::SafeArea)
            || self.anchor_area == DisplayArea::SafeArea;
        let measured = self.scale_by != DisplayScaleBy::Factor;
        if !sized
            || greatest_common_divisor(self.scale_num, self.scale_den) != 1
            || self.scale_num < self.scale_den
            || !kind_agrees
            || measured != self.scale_area.is_some()
            || (safe_area && self.insets_source.is_none())
        {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidSanitizedPayload,
                "display_map",
            ));
        }
        Ok(())
    }
}

fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}
