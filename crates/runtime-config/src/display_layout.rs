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
//!
//! Workflow #522 S1 (`actingd-config` revision 49; the coordinator's ruling of 12-14, item 2): a
//! rule may give its factor instead of measuring it, which only the instance knows, since the
//! factor belongs to its display's size: `scale.by` has the third word `factor`, and a fourth key,
//! `instance.<instance id>.display_layout.scale.factor_milli`, the factor in thousandths, 1000 to
//! 8000 (1 to 8). Under `factor` the factor is required and `scale.area` is refused (nothing is
//! measured, and no key is kept that nothing reads); under `height` and `width` `scale.area` is
//! required and the factor refused; `anchor_area` always. Each refusal is `section_check` for the
//! first key, in the order `scale.by`, `scale.area`, `anchor_area`, `scale.factor_milli`, that is
//! missing or must not be there.
//!
//! Workflow #522 C2b (`actingd-config` revision 62; the coordinator's rulings of 12-20 on the
//! first-run calibration, items 4, 5 and 9): `scale.by` has a fourth word, `calibrated`, a factor
//! the Runtime finds on the display by itself, and a fifth key,
//! `instance.<instance id>.display_layout.calibration.generation`, an integer, absent 0, whose
//! change asks for a new calibration. Under `calibrated` `anchor_area` is required and `scale.area`
//! and the factor are refused; the generation belongs to it alone. The word stays in this crate
//! ([`InstanceDisplaySetting::Calibrated`]): it is no word of the declaration a run maps under
//! (`DisplayScaleBy`), so no record names it.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType, instance_key,
};
use actingcommand_contract::{
    DisplayArea, DisplayLayoutCorrection, DisplayLayoutScale, DisplayScaleBy, FactScalar,
    StandardPackDisplayLayout, StandardPackDisplayLayoutVersion,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The member of an `instances[]` entry the keys live in.
pub const MEMBER: &str = "display_layout";
/// The side the scale factor is measured on (per instance only); Workflow #522 S1: or `factor`,
/// a factor given and not measured.
pub const SCALE_BY: &str = "display_layout.scale.by";
/// The area the scale factor is measured on (per instance only).
pub const SCALE_AREA: &str = "display_layout.scale.area";
/// The area the nine anchors lie on (per instance only).
pub const ANCHOR_AREA: &str = "display_layout.anchor_area";
/// Workflow #522 S1: the factor of a rule by `factor`, in thousandths (per instance only).
pub const SCALE_FACTOR_MILLI: &str = "display_layout.scale.factor_milli";
/// Workflow #522 C2b: the generation of a rule by `calibrated` (per instance only); a change of it
/// asks for a new calibration.
pub const CALIBRATION_GENERATION: &str = "display_layout.calibration.generation";
/// The words of [`SCALE_BY`]: the game file's `scale.by`, (Workflow #522 S1) `factor` and
/// (Workflow #522 C2b) `calibrated`, which only an instance writes.
pub const SCALE_BY_TOKENS: &[&str] = &["height", "width", "factor", "calibrated"];
/// The words of [`SCALE_AREA`] and [`ANCHOR_AREA`], the game file's `scale.area` and
/// `anchor_area`.
pub const AREA_TOKENS: &[&str] = &["screen", "safe_area"];
/// Workflow #522 S1: the range of [`SCALE_FACTOR_MILLI`], 1 to 8 in thousandths (the owner's 1 to 8
/// times).
pub const SCALE_FACTOR_MILLI_RANGE: KeyRange = KeyRange::Integer {
    min: 1000,
    max: 8000,
};
/// Workflow #522 C2b: the range of [`CALIBRATION_GENERATION`], 0 to the largest 32-bit unsigned
/// integer.
pub const CALIBRATION_GENERATION_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: u32::MAX as i64,
};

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
    /// Workflow #522 C2b: the calibration of a rule by `calibrated` (`generation`).
    // Interface anchor `actingd-config` revision 62: a Runtime before #522 C2b refuses an entry
    // whose `display_layout` names it (the member denies unknown members), and its word
    // `calibrated` of `scale.by` (`out_of_range`); an entry that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    calibration: Option<InstanceDisplayCalibrationFile>,
}

/// Workflow #522 C2b: the `display_layout.calibration` member of an `instances[]` entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDisplayCalibrationFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
}

/// The `display_layout.scale` member of an `instances[]` entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDisplayLayoutScaleFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    area: Option<Value>,
    /// Workflow #522 S1: the factor of a rule by `factor`, in thousandths.
    // Interface anchor `actingd-config` revision 49: a Runtime before #522 S1 refuses a `scale`
    // that names it (the member denies unknown members), and its word `factor` of `by`
    // (`out_of_range`); an entry that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    factor_milli: Option<Value>,
}

/// One of the per-instance rows: no default (an instance that names none has no rule), settable,
/// read when the host prepares a run for the instance.
const fn row(member: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::PerInstance(member),
        file_path: FilePath::InstanceMember,
        value_type,
        range,
        default: DefaultSource::None,
        settable: Settable::Yes,
        reader: "#392 DA-2b-B",
        since: "0.12.123",
    }
}

/// The five rows, which `instance.rs` lists among its own: the three of Workflow #392 DA-2b-B,
/// (Workflow #522 S1) the factor's and (Workflow #522 C2b) the calibration's generation.
pub(crate) const INSTANCE_ROWS: [KeyRow; 5] = [
    row(
        SCALE_BY,
        ValueType::String,
        KeyRange::Tokens(SCALE_BY_TOKENS),
    ),
    row(SCALE_AREA, ValueType::String, KeyRange::Tokens(AREA_TOKENS)),
    row(
        ANCHOR_AREA,
        ValueType::String,
        KeyRange::Tokens(AREA_TOKENS),
    ),
    KeyRow {
        reader: "#522 S1",
        since: "0.12.165",
        ..row(
            SCALE_FACTOR_MILLI,
            ValueType::Integer,
            SCALE_FACTOR_MILLI_RANGE,
        )
    },
    KeyRow {
        reader: "#522 C2b",
        since: "0.12.183",
        ..row(
            CALIBRATION_GENERATION,
            ValueType::Integer,
            CALIBRATION_GENERATION_RANGE,
        )
    },
];

/// An instance's display layout rule in effect: the game file's `scale.by`, `scale.area` and
/// `anchor_area`, or (Workflow #522 S1) a rule by `factor` with its factor and no scale area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstanceDisplayRule {
    pub scale_by: DisplayScaleBy,
    /// The area the factor is measured on: `Some` under `height` and `width`, `None` under
    /// `factor`.
    pub scale_area: Option<DisplayArea>,
    pub anchor_area: DisplayArea,
    /// Workflow #522 S1: the factor in thousandths, 1000 to 8000: `Some` under `factor`, `None`
    /// under `height` and `width`.
    pub factor_milli: Option<u32>,
}

impl InstanceDisplayRule {
    /// The declaration a run of `game` maps under by this rule (Workflow #392 DA-2b-B): its `scale`
    /// and `anchor_area` as the configuration gives them, the game the run's, and no nearest
    /// correction (`radius_px` 0), which no map reads. Workflow #522 S1: a rule by `factor` carries
    /// its factor (`DisplayLayoutScale::factor_milli`) and the screen as its scale area, which
    /// nothing reads under `factor`.
    pub fn layout(&self, game: &str) -> StandardPackDisplayLayout {
        StandardPackDisplayLayout {
            schema_version: StandardPackDisplayLayoutVersion::V1,
            game: game.to_owned(),
            scale: DisplayLayoutScale {
                by: self.scale_by,
                area: self.scale_area.unwrap_or(DisplayArea::Screen),
                factor_milli: self.factor_milli,
            },
            anchor_area: self.anchor_area,
            correction: DisplayLayoutCorrection { radius_px: 0 },
        }
    }
}

/// Workflow #522 C2b: an instance's rule by `calibrated`, whose factor the Runtime finds on the
/// display by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstanceCalibratedRule {
    /// The area the nine anchors lie on.
    pub anchor_area: DisplayArea,
    /// The calibration's generation, 0 when the configuration names none: a calibration made under
    /// another generation is not the instance's.
    pub generation: u32,
}

/// Workflow #522 C2b: an instance's display rule as its configuration gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceDisplaySetting {
    /// A rule by `height`, `width` or `factor`, which a run maps under as written.
    Rule(InstanceDisplayRule),
    /// A rule by `calibrated`: no declaration until the Runtime has found the factor.
    Calibrated(InstanceCalibratedRule),
}

/// The rule in effect for the instance whose registry id is `instance_id` (Workflow #522 C2b:
/// [`instance_setting`]), when it is one a run maps under as written: `None` when the instance
/// names none, and for a rule by `calibrated`.
pub(crate) fn instance_rule(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<Option<InstanceDisplayRule>, ConfigFailure> {
    Ok(match instance_setting(value, instance_id)? {
        Some(InstanceDisplaySetting::Rule(rule)) => Some(rule),
        Some(InstanceDisplaySetting::Calibrated(_)) | None => None,
    })
}

/// The setting in effect for the instance whose registry id is `instance_id`: `None` when it names
/// none of the keys; otherwise the keys its `scale.by` needs, each one of its words. One or two of
/// the three of a rule by `height` or `width` alone is `config_value_invalid` (`section_check`) for
/// the first key that is missing, a word outside a key's list `out_of_range` and another type
/// `wrong_type` for that key. Workflow #522 S1: a rule by `height` or `width` that names the factor
/// is `section_check` for the factor's key; one by `factor` is `section_check` for `scale.area`
/// when it names it, else for the first of `anchor_area` and the factor's key it is missing; a
/// factor outside 1000 to 8000 is `out_of_range`. Workflow #522 C2b: one by `calibrated` is
/// `section_check` for `scale.area` when it names it, else for `anchor_area` when it is missing,
/// else for the factor's key when it names it; a generation under any other word is
/// `section_check` for its key, one outside its range `out_of_range`; absent, 0.
pub(crate) fn instance_setting(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<Option<InstanceDisplaySetting>, ConfigFailure> {
    let keys = [SCALE_BY, SCALE_AREA, ANCHOR_AREA].map(|member| instance_key(instance_id, member));
    let factor_key = instance_key(instance_id, SCALE_FACTOR_MILLI);
    let generation_key = instance_key(instance_id, CALIBRATION_GENERATION);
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
    let factor_invalid = |problem| {
        ConfigFailure::invalid_value(factor_key.clone(), problem)
            .with_range(SCALE_FACTOR_MILLI_RANGE)
    };
    let factor = match value(&factor_key) {
        None => None,
        Some(FactScalar::Integer(number)) => Some(number),
        Some(_) => return Err(factor_invalid(ConfigValueProblem::WrongType)),
    };
    let generation_invalid = |problem| {
        ConfigFailure::invalid_value(generation_key.clone(), problem)
            .with_range(CALIBRATION_GENERATION_RANGE)
    };
    let generation = match value(&generation_key) {
        None => None,
        Some(FactScalar::Integer(number)) => Some(number),
        Some(_) => return Err(generation_invalid(ConfigValueProblem::WrongType)),
    };
    if words.iter().all(Option::is_none) && factor.is_none() && generation.is_none() {
        return Ok(None);
    }
    let section_check =
        |key: &String| ConfigFailure::invalid_value(key.clone(), ConfigValueProblem::SectionCheck);
    let out_of_range =
        |key: &String| ConfigFailure::invalid_value(key.clone(), ConfigValueProblem::OutOfRange);
    let word = |at: usize| words[at].as_deref().unwrap_or_default();
    let area = |at: usize| match word(at) {
        "screen" => Ok(DisplayArea::Screen),
        "safe_area" => Ok(DisplayArea::SafeArea),
        _ => Err(out_of_range(&keys[at])),
    };
    if words[0].is_none() {
        return Err(section_check(&keys[0]));
    }
    if word(0) == "factor" {
        if words[1].is_some() {
            return Err(section_check(&keys[1]));
        }
        if words[2].is_none() {
            return Err(section_check(&keys[2]));
        }
        let Some(factor) = factor else {
            return Err(section_check(&factor_key));
        };
        // Workflow #522 C2b: the generation belongs to a rule by `calibrated` alone.
        if generation.is_some() {
            return Err(section_check(&generation_key));
        }
        let anchor_area = area(2)?;
        let within = match SCALE_FACTOR_MILLI_RANGE {
            KeyRange::Integer { min, max } => (min..=max).contains(&factor),
            KeyRange::Any | KeyRange::Tokens(_) => true,
        };
        let factor = u32::try_from(factor)
            .ok()
            .filter(|_| within)
            .ok_or_else(|| factor_invalid(ConfigValueProblem::OutOfRange))?;
        return Ok(Some(InstanceDisplaySetting::Rule(InstanceDisplayRule {
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area,
            factor_milli: Some(factor),
        })));
    }
    // Workflow #522 C2b: a rule by `calibrated` measures nothing and is given no factor; its
    // anchors are on the area it names, and its generation is 0 unless it names one.
    if word(0) == "calibrated" {
        if words[1].is_some() {
            return Err(section_check(&keys[1]));
        }
        if words[2].is_none() {
            return Err(section_check(&keys[2]));
        }
        if factor.is_some() {
            return Err(section_check(&factor_key));
        }
        let anchor_area = area(2)?;
        let generation = match generation {
            None => 0,
            Some(number) => {
                let within = match CALIBRATION_GENERATION_RANGE {
                    KeyRange::Integer { min, max } => (min..=max).contains(&number),
                    KeyRange::Any | KeyRange::Tokens(_) => true,
                };
                u32::try_from(number)
                    .ok()
                    .filter(|_| within)
                    .ok_or_else(|| generation_invalid(ConfigValueProblem::OutOfRange))?
            }
        };
        return Ok(Some(InstanceDisplaySetting::Calibrated(
            InstanceCalibratedRule {
                anchor_area,
                generation,
            },
        )));
    }
    if let Some(missing) = keys.iter().zip(&words).find(|(_, word)| word.is_none()) {
        return Err(section_check(missing.0));
    }
    if factor.is_some() {
        return Err(section_check(&factor_key));
    }
    if generation.is_some() {
        return Err(section_check(&generation_key));
    }
    let scale_by = match word(0) {
        "height" => DisplayScaleBy::Height,
        "width" => DisplayScaleBy::Width,
        _ => return Err(out_of_range(&keys[0])),
    };
    Ok(Some(InstanceDisplaySetting::Rule(InstanceDisplayRule {
        scale_by,
        scale_area: Some(area(1)?),
        anchor_area: area(2)?,
        factor_milli: None,
    })))
}
