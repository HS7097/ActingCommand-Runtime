// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-B (`contracts/runtime-config.md`, "An instance's display layout";
//! `contracts/display-adapter.md` section 2): an instance's own display layout rule, the mapping
//! side of a game's `display-layout.json` written on the instance.
//!
//! Three keys per instance only, in the entry's `display_layout` member, the same members and the
//! same words as the game file's mapping side:
//!
//! - `instance.<instance id>.display_layout.scale.by`: `height` or `width`, the side the scale
//!   factor is measured on;
//! - `instance.<instance id>.display_layout.scale.area`: `screen` or `safe_area`, the area it is
//!   measured on;
//! - `instance.<instance id>.display_layout.anchor_area`: `screen` or `safe_area`, the area the
//!   nine anchors lie on.
//!
//! No default row and no section key: an instance that names none has no rule. The three come
//! together or not at all (the whole-instance check, `section_check` for the first one set while
//! another is not). Settable: the host reads them when it prepares a run for the instance, so an
//! instruction takes effect at the instance's next run. A game root that holds its own
//! `display-layout.json` decides for its runs; the instance's rule is read only for a game that
//! declares none.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType, instance_key,
};
use actingcommand_contract::{DisplayArea, DisplayScaleBy, FactScalar};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The member of an `instances[]` entry the three keys live in.
pub const MEMBER: &str = "display_layout";
/// The side the scale factor is measured on (per instance only).
pub const SCALE_BY: &str = "display_layout.scale.by";
/// The area the scale factor is measured on (per instance only).
pub const SCALE_AREA: &str = "display_layout.scale.area";
/// The area the nine anchors lie on (per instance only).
pub const ANCHOR_AREA: &str = "display_layout.anchor_area";
/// The words of [`SCALE_BY`], the game file's `scale.by`.
pub const SCALE_BY_TOKENS: &[&str] = &["height", "width"];
/// The words of [`SCALE_AREA`] and [`ANCHOR_AREA`], the game file's `scale.area` and
/// `anchor_area`.
pub const AREA_TOKENS: &[&str] = &["screen", "safe_area"];

/// The `display_layout` member of an `instances[]` entry: the mapping side of a game's display
/// declaration, every member optional to the file and none unknown.
// Interface anchor `actingd-config` revision 42 (contracts/component-interfaces.md): a Runtime
// before DA-2b-B refuses an entry that names it, because the entry denies unknown members; an
// entry that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDisplayLayoutFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<InstanceDisplayLayoutScaleFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor_area: Option<Value>,
}

/// The `display_layout.scale` member of an `instances[]` entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDisplayLayoutScaleFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    area: Option<Value>,
}

/// One of the three per-instance rows: no default (an instance that names none has no rule),
/// settable, read when the host prepares a run for the instance.
const fn row(member: &'static str, tokens: &'static [&'static str]) -> KeyRow {
    KeyRow {
        name: KeyName::PerInstance(member),
        file_path: FilePath::InstanceMember,
        value_type: ValueType::String,
        range: KeyRange::Tokens(tokens),
        default: DefaultSource::None,
        settable: Settable::Yes,
        reader: "#392 DA-2b-B",
        since: "0.12.123",
    }
}

/// The three rows, which `instance.rs` lists among its own.
pub(crate) const INSTANCE_ROWS: [KeyRow; 3] = [
    row(SCALE_BY, SCALE_BY_TOKENS),
    row(SCALE_AREA, AREA_TOKENS),
    row(ANCHOR_AREA, AREA_TOKENS),
];

/// An instance's display layout rule in effect: the game file's `scale.by`, `scale.area` and
/// `anchor_area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstanceDisplayRule {
    pub scale_by: DisplayScaleBy,
    pub scale_area: DisplayArea,
    pub anchor_area: DisplayArea,
}

/// The rule in effect for the instance whose registry id is `instance_id`: `None` when it names
/// none of the three keys; otherwise all three, each one of its words. One or two of them alone
/// is `config_value_invalid` (`section_check`) for the first key that is missing, a word outside
/// a key's list `out_of_range` and another type `wrong_type` for that key.
pub(crate) fn instance_rule(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<Option<InstanceDisplayRule>, ConfigFailure> {
    let keys = [SCALE_BY, SCALE_AREA, ANCHOR_AREA].map(|member| instance_key(instance_id, member));
    let words = keys
        .iter()
        .map(|key| match value(key) {
            None => Ok(None),
            Some(FactScalar::String(word)) => Ok(Some(word)),
            Some(_) => Err(ConfigFailure::invalid_value(
                key.clone(),
                ConfigValueProblem::WrongType,
            )),
        })
        .collect::<Result<Vec<_>, ConfigFailure>>()?;
    if words.iter().all(Option::is_none) {
        return Ok(None);
    }
    if let Some(missing) = keys.iter().zip(&words).find(|(_, word)| word.is_none()) {
        return Err(ConfigFailure::invalid_value(
            missing.0.clone(),
            ConfigValueProblem::SectionCheck,
        ));
    }
    let out_of_range =
        |key: &String| ConfigFailure::invalid_value(key.clone(), ConfigValueProblem::OutOfRange);
    let word = |at: usize| words[at].as_deref().unwrap_or_default();
    let scale_by = match word(0) {
        "height" => DisplayScaleBy::Height,
        "width" => DisplayScaleBy::Width,
        _ => return Err(out_of_range(&keys[0])),
    };
    let area = |at: usize| match word(at) {
        "screen" => Ok(DisplayArea::Screen),
        "safe_area" => Ok(DisplayArea::SafeArea),
        _ => Err(out_of_range(&keys[at])),
    };
    Ok(Some(InstanceDisplayRule {
        scale_by,
        scale_area: area(1)?,
        anchor_area: area(2)?,
    }))
}
