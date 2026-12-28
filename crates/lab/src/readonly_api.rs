// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_device::CaptureBackendConfig;
use actingcommand_recognition::Scene;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use actingcommand_execution_kernel::{
    ColorEvaluationResponse, DetectPageCheckResponse, DetectPageOutput, DetectPageResponse,
    FrameCoordinates, IsVisibleResponse, PageDetectionResponse, PageEvaluationResponse,
    PageTargetEvaluationResponse, PointResponse, RecognitionCoverageResponse,
    RecognizeClickOnlyResponse, RecognizeEvaluatedResponse, RecognizeResponse,
    RecoveryHintResponse, RectResponse, TargetEvaluationResponse, TemplateEvaluationResponse,
};

pub struct ReadonlyRecognitionInput {
    pub resources: Arc<crate::ExternallyVerifiedBundle>,
    pub scene: Option<Scene>,
    pub scene_path: Option<PathBuf>,
    /// #411 Lab B-2: the earlier frames of an offline frame set, oldest first; `scene` (or
    /// `scene_path`) is its current frame. Empty for one frame. `recognize`, `detect-page`,
    /// `current-page` and `is-visible` evaluate over the whole set.
    pub sample_scenes: Vec<Scene>,
    pub capture_config: Option<CaptureBackendConfig>,
    pub require_fresh: bool,
    pub fresh_delay: Duration,
    /// #479 TPL-ALLOW: the template allowance the reading judges every template comparison
    /// under, so that a saved frame of an instance answers what that instance's runs see
    /// (`detect-page` and `layout probe` take it as `--template-allowance-milli`; #479
    /// TPL-OFFLINE: `recognize`, `current-page`, `is-visible`, `tap-target` and `navigate` too);
    /// `TemplateAllowance::NONE` judges as before.
    pub template_allowance: actingcommand_recognition_pack::TemplateAllowance,
    /// Workflow #522 S2 (`contracts/display-adapter.md` section 12): the display rule the caller
    /// gives `recognize`, `detect-page`, `current-page` and `is-visible` (`--factor-milli`, the
    /// anchor area and the insets), under which every frame is brought to its scale frame by the
    /// kernel's frame gate (`crate::scene_under_rule`); `None` reads every frame as before.
    pub display_rule: Option<crate::OfflineDisplayRule>,
    /// Since 0.12.199 (`contracts/runtime-config.md`, "A second comparison on a resampled frame"):
    /// whether a template short of its bar on a frame the frame gate resampled is compared a second
    /// time, both sides smoothed: what `execution.smoothed_retry.enabled` is on the Runtime asked
    /// about (`--smoothed-retry`). `false` compares once, as the Runtime ships; the evaluator's own
    /// default is not it.
    pub smoothed_retry: bool,
}

/// Workflow #522 S2 (`contracts/display-adapter.md` sections 12 and 14): the bounds, in
/// thousandths, of the factor an offline reading of a saved frame is given (`--factor-milli`):
/// those of the instance key it stands for, `instance.<instance id>.display_layout.scale.factor_milli`,
/// read from the key table's one declaration of them (`display_layout::SCALE_FACTOR_MILLI_RANGE`),
/// so that the two never part.
pub fn display_factor_bounds() -> (u32, u32) {
    match actingcommand_runtime_config::display_layout::SCALE_FACTOR_MILLI_RANGE {
        actingcommand_runtime_config::KeyRange::Integer { min, max } => (
            u32::try_from(min).unwrap_or(0),
            u32::try_from(max).unwrap_or(u32::MAX),
        ),
        actingcommand_runtime_config::KeyRange::Any
        | actingcommand_runtime_config::KeyRange::Tokens(_) => (0, u32::MAX),
    }
}

/// #479 TPL-OFFLINE (`contracts/runtime-config.md`, "Template allowance"): the bounds, in
/// thousandths, of the template allowance an offline reading of a saved frame is given
/// (`--template-allowance-milli`): those of the instance key it stands for,
/// `instance.<instance id>.execution.template_allowance_milli`, read from the key table's one
/// declaration of them (`execution::TEMPLATE_ALLOWANCE_RANGE`), so that the two never part.
pub fn template_allowance_bounds() -> (u32, u32) {
    match actingcommand_runtime_config::execution::TEMPLATE_ALLOWANCE_RANGE {
        actingcommand_runtime_config::KeyRange::Integer { min, max } => (
            u32::try_from(min).unwrap_or(0),
            u32::try_from(max).unwrap_or(u32::MAX),
        ),
        actingcommand_runtime_config::KeyRange::Any
        | actingcommand_runtime_config::KeyRange::Tokens(_) => (0, u32::MAX),
    }
}

/// #479 TPL-LIVE (`contracts/runtime-config.md`, "Template allowance", "Live"): the template
/// allowance in effect for the Runtime instance whose registry id is `instance_id`, as `facts`, a
/// snapshot of the Runtime's facts, holds it: the row of
/// `instance.<instance id>.execution.template_allowance_milli` in the instance's own
/// `config.parameters.instance.<instance id>` (Workflow #515 INSTANCE-FACTS), the
/// configuration in effect, which the Runtime records at its start and again at each instruction,
/// read by the configuration's own reading (`EffectiveConfig::template_allowance_milli`, the one the
/// Runtime prepares the instance's runs and observations with), so that the two never part. None
/// (0) where the fact holds no such row, as the instance then has none. Refused, never read as
/// none: an instance's fact that is no record list, or a row of the key that does not
/// read back as a parameter row, is `invalid_fact_snapshot_record`; a value of another type or
/// outside the key's range is `config_value_invalid` naming the key, with its problem and range.
pub fn instance_template_allowance(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
) -> Result<
    actingcommand_recognition_pack::TemplateAllowance,
    actingcommand_contract::outcome::Outcome,
> {
    let key = actingcommand_runtime_config::instance_key(
        instance_id,
        actingcommand_runtime_config::execution::TEMPLATE_ALLOWANCE_MILLI,
    );
    let parameters = instance_parameters(facts, instance_id, std::slice::from_ref(&key))?;
    actingcommand_runtime_config::EffectiveConfig::from_manifest(
        &actingcommand_contract::RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        },
    )
    .and_then(|config| config.template_allowance_milli(instance_id))
    .map(actingcommand_recognition_pack::TemplateAllowance::from_milli)
    .map_err(|failure| failure.outcome())
}

/// Workflow #392 (`contracts/runtime-config.md`, "Template variants", "Live"; the coordinator's
/// rulings of 12-06): the template variants in effect for the Runtime instance whose registry id
/// is `instance_id`, in order, as `facts`, a snapshot of the Runtime's facts, holds them: the row
/// of `instance.<instance id>.execution.template_variants` in the instance's own fact, read by
/// the configuration's own reading (`EffectiveConfig::template_variants`, the one the Runtime
/// prepares the instance's runs and observations with), as [`instance_template_allowance`] reads
/// the allowance. None (empty) where the fact holds no such row: the instance names none, or the
/// Runtime does not know the key (one before `actingd-config` 47 renders no row of it). Refused,
/// never read as none, as the allowance is: an instance's fact that is no record list,
/// or a row of the key that does not read back as a parameter row, is
/// `invalid_fact_snapshot_record`; a value the key does not take is `config_value_invalid` naming
/// the key, with its problem.
pub fn instance_template_variants(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
) -> Result<Vec<String>, actingcommand_contract::outcome::Outcome> {
    let key = actingcommand_runtime_config::instance_key(
        instance_id,
        actingcommand_runtime_config::execution::TEMPLATE_VARIANTS,
    );
    let parameters = instance_parameters(facts, instance_id, std::slice::from_ref(&key))?;
    actingcommand_runtime_config::EffectiveConfig::from_manifest(
        &actingcommand_contract::RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        },
    )
    .and_then(|config| config.template_variants(instance_id))
    .map_err(|failure| failure.outcome())
}

/// Workflow #392 DA-2b-C1b (`contracts/display-adapter.md` section 11; `contracts/runtime-config.md`,
/// "An instance's display layout"): the display layout rule the Runtime instance whose registry id
/// is `instance_id` declares in effect, as `facts`, a snapshot of the Runtime's facts, holds it: the
/// rows of its keys `instance.<instance id>.display_layout.*` (Workflow #522 S1: four, the factor of
/// a rule by `factor` among them) in the instance's own fact,
/// read by the configuration's own reading (`EffectiveConfig::display_layout_rule`, the one the
/// Runtime settles the instance's rule with), as [`instance_template_allowance`] reads the
/// allowance. None where the fact holds none of the three. Refused, never read as none: a
/// fact of the instance that is no record list, or a row of a key that does not read back
/// as a parameter row, is `invalid_fact_snapshot_record`; a rule the configuration refuses (one or
/// two of the keys, a word outside a key's list, another type) is `config_value_invalid` naming the
/// key. A game root's own `display-layout.json`, which decides over the instance's rule for a run,
/// is not read here.
pub fn instance_display_rule(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
) -> Result<
    Option<actingcommand_runtime_config::InstanceDisplayRule>,
    actingcommand_contract::outcome::Outcome,
> {
    use actingcommand_runtime_config::display_layout::{
        ANCHOR_AREA, SCALE_AREA, SCALE_BY, SCALE_FACTOR_MILLI,
    };
    // Workflow #522 S1: and the factor of a rule by `factor`, the fourth key.
    let keys = [SCALE_BY, SCALE_AREA, ANCHOR_AREA, SCALE_FACTOR_MILLI]
        .map(|member| actingcommand_runtime_config::instance_key(instance_id, member));
    let parameters = instance_parameters(facts, instance_id, &keys)?;
    actingcommand_runtime_config::EffectiveConfig::from_manifest(
        &actingcommand_contract::RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        },
    )
    .and_then(|config| config.display_layout_rule(instance_id))
    .map_err(|failure| failure.outcome())
}

/// Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled frame",
/// "Live"): whether the Runtime compares a template that did not reach its bar on a frame its frame
/// gate resampled once more, both sides smoothed, as `facts`, a snapshot of the Runtime's facts,
/// holds it: the row of `execution.smoothed_retry.enabled` in `config.parameters.execution`, the
/// configuration in effect, which the Runtime records at its start and again at each instruction,
/// read by the configuration's own reading (`EffectiveConfig::smoothed_retry_enabled`, the one the
/// Runtime prepares every package and observation with), as [`instance_template_allowance`] reads
/// the allowance. Off where the fact holds no such row: a Runtime that does not know the key (one
/// before `actingd-config` 48 renders no row of it) compares once. Refused, never read as off: a
/// `config.parameters.execution` that is no record list, or a row of the key that does not read back
/// as a parameter row, is `invalid_fact_snapshot_record`; a value that is no boolean is
/// `config_value_invalid` naming the key.
pub fn runtime_smoothed_retry(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
) -> Result<bool, actingcommand_contract::outcome::Outcome> {
    let key = actingcommand_runtime_config::execution::SMOOTHED_RETRY_ENABLED.to_owned();
    let parameters = fact_parameters(
        facts,
        &actingcommand_contract::config_parameters_fact_key(
            actingcommand_runtime_config::execution::SECTION,
        ),
        std::slice::from_ref(&key),
    )?;
    if parameters.is_empty() {
        return Ok(false);
    }
    actingcommand_runtime_config::EffectiveConfig::from_manifest(
        &actingcommand_contract::RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        },
    )
    .and_then(|config| config.smoothed_retry_enabled())
    .map_err(|failure| failure.outcome())
}

/// The parameter rows of `keys`, keys of the instance whose registry id is `instance_id`, in
/// `facts`' `config.parameters.instance.<instance id>` (Workflow #515 INSTANCE-FACTS: the
/// instance's own fact), the configuration in effect the Runtime records at its start and again
/// at each instruction; none where the fact holds none. A fact that is no record list, or a row of
/// one of the keys that does not read back as a parameter row, is `invalid_fact_snapshot_record`.
fn instance_parameters(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
    keys: &[String],
) -> Result<Vec<actingcommand_contract::ConfigParameter>, actingcommand_contract::outcome::Outcome>
{
    fact_parameters(
        facts,
        &actingcommand_contract::config_instance_parameters_fact_key(instance_id),
        keys,
    )
}

/// The parameter rows of `keys` in `facts`' configuration fact `fact_key` (Workflow #392 RM-1: the
/// one reading of [`instance_parameters`], for any `config.parameters.<fact section>`); none where
/// the fact holds none. A fact that is no record list, or a row of one of the keys that does not
/// read back as a parameter row, is `invalid_fact_snapshot_record`.
fn fact_parameters(
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    fact_key: &str,
    keys: &[String],
) -> Result<Vec<actingcommand_contract::ConfigParameter>, actingcommand_contract::outcome::Outcome>
{
    fn unreadable() -> actingcommand_contract::outcome::Outcome {
        actingcommand_contract::outcome::Outcome::new(
            actingcommand_contract::codes::SanitizationCode::InvalidFactSnapshotRecord,
        )
    }
    let mut parameters = Vec::new();
    if let Some(record) = facts.records.iter().find(|record| {
        record.scope == actingcommand_contract::RuntimeFactScope::Runtime && record.key == fact_key
    }) {
        let actingcommand_contract::FactValue::RecordList(rows) = &record.value else {
            return Err(unreadable());
        };
        for row in rows {
            if matches!(
                row.get("key"),
                Some(actingcommand_contract::FactScalar::String(named)) if keys.contains(named)
            ) {
                parameters.push(
                    actingcommand_runtime_config::performance::presets::parameter_of_row(row)
                        .ok_or_else(unreadable)?,
                );
            }
        }
    }
    Ok(parameters)
}

pub struct RecognizeRequest {
    pub input: ReadonlyRecognitionInput,
    pub target: String,
}

pub struct DetectPageRequest {
    pub input: ReadonlyRecognitionInput,
    pub check_pages: bool,
}

pub struct CurrentPageRequest {
    pub input: ReadonlyRecognitionInput,
}

pub struct IsVisibleRequest {
    pub input: ReadonlyRecognitionInput,
    pub target: String,
}
