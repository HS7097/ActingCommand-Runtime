// SPDX-License-Identifier: AGPL-3.0-only

//! Pure operation parsing over supplied source data and byte snapshots.
//! No resource admission or filesystem reads occur in this module.

#![forbid(unsafe_code)]
// Parsing keeps the existing LabError-by-value API.
#![allow(clippy::result_large_err)]

use crate::codes::PackContainmentCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::page_projection::{ProjectionCatalog, ProjectionMetadata};
use actingcommand_contract::{
    LabError as CliError, LabResult as CliOutcome, OcrFieldDictionary, OcrFieldType,
    OcrFieldsDeclaration, SchedulingOutcomeDeclaration, TaskSchema,
};
use actingcommand_recognition_pack::{AssetResolver, RecognitionPackError, RecognitionPackResult};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const GENERATED_BY: &str = "actinglab resource convert";
const CONVERTER_SCHEMA_VERSION: &str = "0.5";
const OUTPUT_SCHEMA_VERSION: &str = "0.6";
/// The schema `pack.json` alone is written at, and only when it uses a construct of that
/// schema: a composite, color digest or color share target, a per-target color `max_distance` or
/// `alternatives` (Workflow #411 B3), or a candidate layout.
const PACK_SCHEMA_0_7: &str = "0.7";
const FULL_FRAME_SENTINEL: &str = "full_frame";
const MAX_TASK_TIMEOUT_MS: u64 = actingcommand_contract::MAX_CONTAINED_TASK_TIMEOUT_MS;
const MAX_TASK_STEPS: u32 = 1_000;
const MAX_POST_ADMISSION_OCR_TARGETS: usize = 32;

mod declarations;
// Workflow #411 B1 (slice BT-B1): a reading mark's dictionary and agreement at the gate.
#[cfg(test)]
mod gate_411_bt_b1;
// Workflow #407 LOAD-2: a source pack's loading copy, compiled with the pack.
mod loading;
// Workflow #407 LOAD-2: the compiled loading copy and the operation-level declarations.
#[cfg(test)]
mod gate_load2;
pub(crate) use declarations::validate_loaded_declarations;
pub use declarations::{
    declaration_expected_shape, declaration_file_requests, validate_bundle_declarations,
    validate_contained_declarations, validate_control_declarations,
    validate_navigation_declarations, validate_resource_declarations,
};
pub use loading::loading_template_problem;
pub(crate) use loading::{LoadingRefusal, compile_pack_loading};

/// File data needed by parsing; metadata-only templates are not decoded.
#[derive(Debug, Clone, Copy)]
pub enum SourceRead {
    Metadata,
    Bytes,
    BoundedBytes(u64),
    /// A select step's selection-policy document, read within the given byte limit and
    /// validated as a policy, never as an OCR truth set (`contracts/selection-graph.md`,
    /// section Select step).
    SelectionPolicy(u64),
}

/// Collect dependencies without reading files. Invalid declarations are rejected by
/// the normal parsing checks, before any captured read error is consumed.
pub fn source_file_requests(bundles: &[Bundle]) -> BTreeMap<PathBuf, SourceRead> {
    let mut requests = BTreeMap::new();
    let mut add = |path: PathBuf, read: SourceRead| {
        requests
            .entry(path)
            .and_modify(|current| {
                *current = match (*current, read) {
                    (SourceRead::Bytes, _) | (_, SourceRead::Bytes) => SourceRead::Bytes,
                    (SourceRead::BoundedBytes(a), SourceRead::BoundedBytes(b)) => {
                        SourceRead::BoundedBytes(a.max(b))
                    }
                    (SourceRead::SelectionPolicy(a), SourceRead::SelectionPolicy(b)) => {
                        SourceRead::SelectionPolicy(a.max(b))
                    }
                    // A file named both as a policy and as a truth set or dictionary keeps the
                    // other read, whose validation then refuses the policy document.
                    (SourceRead::BoundedBytes(limit), SourceRead::SelectionPolicy(_))
                    | (SourceRead::SelectionPolicy(_), SourceRead::BoundedBytes(limit)) => {
                        SourceRead::BoundedBytes(limit)
                    }
                    (SourceRead::Metadata, next) => next,
                    (current, SourceRead::Metadata) => current,
                };
            })
            .or_insert(read);
    };
    for bundle in bundles {
        for key in ["anchors", "verify_templates"] {
            for declaration in array_field(&bundle.data, key) {
                let Some(template) = declaration.get("template").and_then(Value::as_str) else {
                    continue;
                };
                add(bundle.dir.join(template), SourceRead::Metadata);
            }
        }
        for operation in array_field(&bundle.data, "operations") {
            if let Some(template) = operation.get("verify_template").and_then(Value::as_str) {
                add(bundle.dir.join(template), SourceRead::Metadata);
            }
            if let Some(path) = operation
                .pointer("/select/policy/path")
                .and_then(Value::as_str)
                .filter(|path| safe_task_local_resource_path(path))
            {
                add(
                    bundle.dir.join(path),
                    SourceRead::SelectionPolicy(
                        actingcommand_selection_policy::MAX_DOCUMENT_BYTES as u64,
                    ),
                );
            }
        }
        // Workflow #428 OCR-SCALE-1: fields declarations are of task schema 0.8 or 0.9.
        if bundle.task_schema_at_least(TaskSchema::V0_8) {
            if let Some(fields) = bundle
                .data
                .get("post_admission_ocr")
                .and_then(|value| {
                    serde_json::from_value::<OcrFieldsDeclaration>(value.clone()).ok()
                })
                .filter(|fields| fields.validate().is_ok())
            {
                for field in &fields.fields {
                    if let OcrFieldType::DictionaryEntry { dictionary } = &field.value {
                        add(
                            bundle.dir.join(&dictionary.path),
                            SourceRead::BoundedBytes(fields.limits.max_total_bytes),
                        );
                    }
                }
            }
        } else if let Some(path) = bundle
            .data
            .pointer("/post_admission_ocr/truth_set/path")
            .and_then(Value::as_str)
            .filter(|path| safe_task_local_resource_path(path))
        {
            add(bundle.dir.join(path), SourceRead::Bytes);
        }
    }
    requests
}

#[derive(Debug, Clone)]
pub struct SourceFile {
    pub is_file: bool,
    pub length: Result<u64, String>,
    pub bytes: Result<Vec<u8>, String>,
}
#[derive(Debug, Clone)]
pub struct ParseFiles {
    pub files: Arc<BTreeMap<PathBuf, SourceFile>>,
    pub projection_bytes: Result<Option<Vec<u8>>, String>,
    pub projection_exists: Result<bool, String>,
}
impl ParseFiles {
    fn is_file(&self, path: &Path) -> bool {
        self.files.get(path).is_some_and(|file| file.is_file)
    }
    fn length(&self, path: &Path) -> Result<u64, String> {
        self.files
            .get(path)
            .ok_or_else(|| format!("source metadata not supplied: {}", path.display()))?
            .length
            .clone()
    }
    fn read(&self, path: &Path) -> Result<&[u8], String> {
        self.files
            .get(path)
            .ok_or_else(|| format!("source bytes not supplied: {}", path.display()))?
            .bytes
            .as_deref()
            .map_err(Clone::clone)
    }
}
#[derive(Debug)]
struct SourceAssetResolver {
    root: PathBuf,
    files: ParseFiles,
}
impl AssetResolver for SourceAssetResolver {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        self.files
            .read(&self.root.join(path))
            .map(<[u8]>::to_vec)
            .map_err(|error| {
                RecognitionPackError::fatal(format!("failed to read asset '{path}': {error}"))
            })
    }
    fn contains_asset(&self, path: &str) -> bool {
        self.files.is_file(&self.root.join(path))
    }
}

pub fn canonical_game(value: &str) -> CliOutcome<String> {
    canonical_resource_identifier("game", value)
}

pub fn canonical_server(value: &str) -> CliOutcome<String> {
    canonical_resource_identifier("server", value)
}

pub fn canonical_resource_identifier(label: &str, value: &str) -> CliOutcome<String> {
    let normalized = value.trim().to_ascii_lowercase();
    if normalized.is_empty()
        || normalized.len() > 128
        || !normalized
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(CliError::usage(format!(
            "invalid {label} selector: {value}"
        )));
    }
    Ok(normalized)
}

pub fn canonical_locale(value: &str) -> CliOutcome<String> {
    let normalized = value.trim();
    if normalized.is_empty()
        || normalized.len() > 128
        || !normalized
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(CliError::usage(format!("invalid locale: {value}")));
    }
    Ok(normalized.to_string())
}

#[derive(Debug)]
pub struct OperationParser {
    pub root: PathBuf,
    pub game: String,
    pub server: String,
    pub locale: String,
    pub coordinate_space: Value,
    pub defaults: Value,
    pub resource_ids: HashSet<String>,
    pub bundles: Vec<Bundle>,
    pub existing_navigation: Option<Value>,
    pub maa_task_overlays: HashMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub task_id: String,
    pub dir: PathBuf,
    pub data: Value,
}

#[derive(Debug)]
pub struct ParseOutputs {
    pub pack: Value,
    pub pages: Value,
    pub navigation: Value,
    pub index: Value,
    pub primitives: Value,
    pub projection_metadata: Option<Value>,
}

impl OperationParser {
    fn enrich_template_source(&self, source: &Value, source_task_id: &str) -> CliOutcome<Value> {
        if self.maa_task_overlays.is_empty() {
            return Ok(source.clone());
        }
        let explicit_task_id =
            string_field(source, "maa_task").or_else(|| string_field(source, "maa_task_id"));
        let task_id = explicit_task_id.or_else(|| {
            self.maa_task_overlays
                .contains_key(source_task_id)
                .then(|| source_task_id.to_string())
        });
        let Some(task_id) = task_id else {
            return Ok(source.clone());
        };
        let Some(compiled) = self.maa_task_overlays.get(&task_id) else {
            return Err(CliError::package_invalid(format!(
                "MAA task overlay '{task_id}' was requested but was not found"
            )));
        };
        let mut out = source.as_object().cloned().ok_or_else(|| {
            CliError::package_invalid(format!(
                "resource template source for MAA task '{task_id}' must be a JSON object"
            ))
        })?;
        copy_maa_template_field(
            &mut out,
            compiled,
            "threshold",
            &["threshold", "templThreshold"],
        )?;
        copy_maa_template_field(
            &mut out,
            compiled,
            "method",
            &["method", "matchMethod", "match_method"],
        )?;
        copy_maa_template_field(&mut out, compiled, "mask", &["mask", "maskRange"])?;
        copy_maa_template_field(&mut out, compiled, "rect_move", &["rect_move", "rectMove"])?;
        Ok(Value::Object(out))
    }

    pub fn build_all(&self, files: &ParseFiles) -> CliOutcome<ParseOutputs> {
        let mut outputs = self.build_resources(files)?;
        let path = self
            .root
            .join("navigation")
            .join(format!("{}.{}.projection.json", self.game, self.server));
        let bytes = match &files.projection_bytes {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(outputs),
            Err(error) => {
                return Err(CliError::package_invalid(format!(
                    "failed to read {}: {error}",
                    path.display()
                )));
            }
        };
        let declaration =
            ProjectionMetadata::parse_at(&path.to_string_lossy().replace('\\', "/"), bytes)?;
        declaration
            .clone()
            .validate(self.projection_catalog(&outputs)?)?;
        outputs.projection_metadata = Some(
            serde_json::to_value(declaration)
                .map_err(|e| CliError::package_invalid(e.to_string()))?,
        );
        Ok(outputs)
    }

    fn projection_catalog(&self, outputs: &ParseOutputs) -> CliOutcome<ProjectionCatalog> {
        let mut catalog =
            ProjectionCatalog::from_resources(&outputs.pack, &outputs.pages, &outputs.navigation)?;
        for bundle in &self.bundles {
            catalog.add_operation_fields(&bundle.data)?;
        }
        Ok(catalog)
    }

    fn build_resources(&self, files: &ParseFiles) -> CliOutcome<ParseOutputs> {
        self.build_resources_with_dependencies(&[], files)
    }

    fn build_resources_with_dependencies(
        &self,
        dependencies: &[Bundle],
        files: &ParseFiles,
    ) -> CliOutcome<ParseOutputs> {
        let pack = if dependencies.is_empty() {
            self.build_pack(files)?
        } else {
            self.build_pack_with_dependencies(dependencies, files)?
        };
        validate_pack_targets_exist(&self.root, &pack, files)?;
        let pages = self.build_pages()?;
        validate_page_rule_targets(&pack, &self.bundles)?;
        validate_field_list_targets(&pack, &self.bundles)?;
        let navigation = self.build_navigation()?;
        let index = self.build_index()?;
        let primitives = self.build_primitives()?;
        validate_parsed_guard_references(&pack, &pages, &primitives)?;
        Ok(ParseOutputs {
            pages,
            navigation,
            index,
            primitives,
            pack,
            projection_metadata: None,
        })
    }

    pub fn build_selected(
        &self,
        task_ids: &[String],
        files: &ParseFiles,
    ) -> CliOutcome<ParseOutputs> {
        let selected = self
            .bundles
            .iter()
            .filter(|bundle| task_ids.iter().any(|task_id| task_id == &bundle.task_id))
            .cloned()
            .collect::<Vec<_>>();
        if selected.is_empty() {
            return Err(CliError::package_invalid(format!(
                "none of the selected tasks exist: {}",
                task_ids.join(", ")
            )));
        }
        let dependencies = self.relative_ocr_dependencies(&selected)?;
        let selected = self.prune_page_rules_for_selected_build(selected, &dependencies)?;
        let subset = Self {
            root: self.root.clone(),
            game: self.game.clone(),
            server: self.server.clone(),
            locale: self.locale.clone(),
            coordinate_space: self.coordinate_space.clone(),
            defaults: self.defaults.clone(),
            resource_ids: self.resource_ids.clone(),
            bundles: selected,
            existing_navigation: self.existing_navigation.clone(),
            maa_task_overlays: self.maa_task_overlays.clone(),
        };
        subset.validate_bundles(files)?;
        let mut outputs = subset.build_resources_with_dependencies(&dependencies, files)?;
        let annotation_path = self
            .root
            .join("navigation")
            .join(format!("{}.{}.projection.json", self.game, self.server));
        if !*files.projection_exists.as_ref().map_err(|e| {
            CliError::package_invalid(format!(
                "failed to inspect {}: {e}",
                annotation_path.display()
            ))
        })? {
            return Ok(outputs);
        }
        let full = self.build_all(files)?;
        if let Some(declaration) = &full.projection_metadata {
            let metadata = ProjectionMetadata::parse(
                &serde_json::to_vec(declaration)
                    .map_err(|e| CliError::package_invalid(e.to_string()))?,
            )?
            .validate(self.projection_catalog(&full)?)?;
            outputs.projection_metadata = Some(
                serde_json::to_value(metadata.select(subset.projection_catalog(&outputs)?)?)
                    .map_err(|e| CliError::package_invalid(e.to_string()))?,
            );
        }
        Ok(outputs)
    }

    pub fn canonical_task(&self, task_id: &str) -> CliOutcome<Value> {
        let bundle = self
            .bundles
            .iter()
            .find(|bundle| bundle.task_id == task_id)
            .ok_or_else(|| {
                CliError::package_invalid(format!("missing task operations/{task_id}/task.json"))
            })?;
        let mut task = bundle.data.clone();
        if let Some(target_pages) = declared_terminal_page_ids(bundle)? {
            task.as_object_mut()
                .expect("validated task bundle is an object")
                .insert(
                    "target_page".to_string(),
                    normalized_page_set_value(&target_pages),
                );
        }
        let operations = task
            .get_mut("operations")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| {
                CliError::package_invalid(format!("task '{task_id}' operations must be an array"))
            })?;
        for operation in operations {
            let normalized_to = match operation.get("to") {
                Some(Value::Null) => Some(Value::Null),
                Some(value) => Some(normalized_page_set_value(&parse_page_declaration(
                    &bundle.task_json_path(),
                    "operation to",
                    value,
                )?)),
                None => None,
            };
            let normalized_expect_after =
                normalized_expect_after(&bundle.task_json_path(), operation)?;
            let (click, guard, application, select) = self.operation_effect(bundle, operation)?;
            let trusted_coordinate = operation
                .get("unguarded_trusted_coordinate")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // #411 B36/B19 (A35-S3): a wait step keeps its `wait`; no click is inferred.
            let wait_step = is_wait_step(operation);
            // Workflow #428 S168-4: a list reading keeps its `read_list` and its declared guard;
            // no click is inferred, and it is never a trusted coordinate, so the sealed task
            // carries no such member for it.
            let read_list_step = is_read_list_step(operation);
            // Workflow #463 KP-1: a key step ([`is_key_step`]) keeps its `key` and its declared
            // guard; no click is inferred. Workflow #501 S3: so does an external step
            // ([`is_external_step`]) its `external`.
            let key_step = is_key_step(operation) || is_external_step(operation);
            let object = operation.as_object_mut().ok_or_else(|| {
                CliError::package_invalid(format!("task '{task_id}' operation must be an object"))
            })?;
            if key_step {
                // Its effects stay as declared, for Runtime admission to judge: no click is
                // added and none is taken away.
            } else if !select.is_null() || wait_step || read_list_step {
                // A select step keeps its select and its declared guard; no click is inferred.
                object.remove("click");
            } else if application.is_null() {
                object.insert("click".to_string(), click);
            } else {
                // The application effect stays as declared; no click and no guard are inferred.
                object.remove("click");
                object.insert("application".to_string(), application);
            }
            object.insert("guard".to_string(), guard);
            if !read_list_step {
                object.insert(
                    "unguarded_trusted_coordinate".to_string(),
                    Value::Bool(trusted_coordinate),
                );
            }
            if let Some(to) = normalized_to {
                object.insert("to".to_string(), to);
            }
            if let Some(expect_after) = normalized_expect_after {
                object.insert("expect_after".to_string(), expect_after);
            }
        }
        Ok(task)
    }

    fn relative_ocr_dependencies(&self, selected: &[Bundle]) -> CliOutcome<Vec<Bundle>> {
        let available = selected_available_target_ids(selected)?;
        let mut required = BTreeSet::new();
        for bundle in selected {
            for target in ocr_target_declarations(bundle)? {
                let anchors = match target.pointer("/region/mode").and_then(Value::as_str) {
                    Some("template_relative") => {
                        vec![required_string(&target["region"], "anchor_target_id")?]
                    }
                    // A region between two templates needs both of its anchors.
                    Some("between_templates") => vec![
                        required_string(&target["region"]["left"], "anchor_target_id")?,
                        required_string(&target["region"]["right"], "anchor_target_id")?,
                    ],
                    _ => Vec::new(),
                };
                for anchor in anchors {
                    if !available.contains(&anchor) {
                        required.insert(anchor);
                    }
                }
            }
        }
        let mut dependencies = Vec::new();
        for bundle in &self.bundles {
            let mut dependency = bundle.clone();
            let anchors = array_field(&bundle.data, "anchors")
                .iter()
                .filter(|row| {
                    row["id"]
                        .as_str()
                        .is_some_and(|id| required.contains(&anchor_target_id(id)))
                })
                .cloned()
                .collect::<Vec<_>>();
            let templates = array_field(&bundle.data, "verify_templates")
                .iter()
                .filter(|row| row["id"].as_str().is_some_and(|id| required.contains(id)))
                .cloned()
                .collect::<Vec<_>>();
            let operations = array_field(&bundle.data, "operations")
                .iter()
                .filter(|row| {
                    row["verify_template"]
                        .as_str()
                        .is_some_and(|path| required.contains(&template_target_id(path)))
                })
                .cloned()
                .collect::<Vec<_>>();
            if anchors.is_empty() && templates.is_empty() && operations.is_empty() {
                continue;
            }
            // Only direct template declarations enter the pack; no donor task/page/OCR is selected.
            dependency.data =
                json!({"anchors":anchors,"verify_templates":templates,"operations":operations});
            if let Some(defaults) = bundle.data.get("defaults") {
                dependency.data["defaults"] = defaults.clone();
            }
            dependencies.push(dependency);
        }
        Ok(dependencies)
    }

    pub fn prune_page_rules_for_selected_build(
        &self,
        bundles: Vec<Bundle>,
        dependencies: &[Bundle],
    ) -> CliOutcome<Vec<Bundle>> {
        let available_pages = selected_available_page_ids(&self.game, &bundles)?;
        let mut available_targets = selected_available_target_ids(&bundles)?;
        available_targets.extend(selected_available_target_ids(dependencies)?);
        Ok(bundles
            .into_iter()
            .map(|mut bundle| {
                bundle.data = prune_selected_page_rules(
                    &self.game,
                    bundle.data,
                    &available_pages,
                    &available_targets,
                );
                bundle
            })
            .collect())
    }

    pub fn validate_bundles(&self, files: &ParseFiles) -> CliOutcome<()> {
        for bundle in &self.bundles {
            validate_bundle_declarations(bundle, files)?;
        }
        self.validate_error_page_anchor_definitions()?;
        let declared_anchor_ids = self.declared_anchor_ids();
        let page_rule_ids = self.explicit_positive_page_ids();
        let mut errors = Vec::new();
        for bundle in &self.bundles {
            if let Err(error) = validate_phases_bundle(bundle) {
                errors.push(error.message);
            }
            validate_resource_readings_bundle(bundle, &self.game, &mut errors);
            validate_resource_adjustments_bundle(bundle, &mut errors);
            if let Err(error) = validate_task_timeout_bundle(bundle) {
                errors.push(error.message);
            }
            if let Err(error) = validate_task_max_steps_bundle(bundle) {
                errors.push(error.message);
            }
            if let Err(error) = validate_post_admission_ocr_bundle(bundle, files) {
                errors.push(error.message);
            }
            if let Some(declaration) = bundle
                .data
                .get("post_admission_ocr")
                .and_then(Value::as_object)
                && let Ok(page_ids) = post_admission_ocr_page_ids(declaration)
            {
                validate_declared_page_set(
                    &bundle.task_json_path(),
                    "post_admission_ocr page declaration",
                    &page_ids.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                    &self.game,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut errors,
                );
            }
            match declared_terminal_page_ids(bundle) {
                Ok(Some(target_pages)) => validate_declared_page_set(
                    &bundle.task_json_path(),
                    "target_page",
                    &target_pages,
                    &self.game,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut errors,
                ),
                Ok(None) => {}
                Err(error) => errors.push(error.message),
            }
            match declared_scheduling_outcome_page_ids(bundle) {
                Ok(pages) => validate_declared_page_set(
                    &bundle.task_json_path(),
                    "scheduling_outcome mappings",
                    &pages,
                    &self.game,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut errors,
                ),
                Err(error) => errors.push(error.message),
            }
            match required_string(&bundle.data, "game").and_then(|value| canonical_game(&value)) {
                Ok(game) if game == self.game => {}
                Ok(game) => errors.push(format!(
                    "{}: game '{}' does not match selected game '{}'",
                    bundle.task_json_path().display(),
                    game,
                    self.game
                )),
                Err(error) => errors.push(format!(
                    "{}: {}",
                    bundle.task_json_path().display(),
                    error.message
                )),
            }
            match bundle.data.get("server_scope").and_then(Value::as_array) {
                Some(servers) if !servers.is_empty() => {
                    let mut selected = false;
                    for server in servers {
                        match server.as_str().map(canonical_server) {
                            Some(Ok(server)) if server == self.server => selected = true,
                            Some(Ok(_)) => {}
                            Some(Err(error)) => errors.push(format!(
                                "{}: {}",
                                bundle.task_json_path().display(),
                                error.message
                            )),
                            None => errors.push(format!(
                                "{}: server_scope entries must be strings",
                                bundle.task_json_path().display()
                            )),
                        }
                    }
                    if !selected {
                        errors.push(format!(
                            "{}: server_scope does not include selected server '{}'",
                            bundle.task_json_path().display(),
                            self.server
                        ));
                    }
                }
                _ => errors.push(format!(
                    "{}: server_scope must be a non-empty string array",
                    bundle.task_json_path().display()
                )),
            }
            if let Some(locale) = string_field(&bundle.data, "locale") {
                match canonical_locale(&locale) {
                    Ok(locale) if locale == self.locale => {}
                    Ok(locale) => errors.push(format!(
                        "{}: locale '{}' does not match selected locale '{}'",
                        bundle.task_json_path().display(),
                        locale,
                        self.locale
                    )),
                    Err(error) => errors.push(format!(
                        "{}: {}",
                        bundle.task_json_path().display(),
                        error.message
                    )),
                }
            }
            if TaskSchema::of(bundle.data.get("schema_version").and_then(Value::as_str)).is_none() {
                errors.push(format!(
                    "{}: unsupported schema_version, expected 0.3 through 0.9",
                    bundle.task_json_path().display()
                ));
            }
            if let Some(metric) = bundle
                .data
                .get("defaults")
                .and_then(|defaults| defaults.get("match_metric"))
                .and_then(Value::as_str)
                && !matches!(metric, "ccorr_normed" | "ccoeff_normed")
            {
                errors.push(format!(
                    "{}: defaults.match_metric unsupported: {metric:?}",
                    bundle.task_json_path().display()
                ));
            }
            for anchor in array_field(&bundle.data, "anchors") {
                let template = string_field(anchor, "template").unwrap_or_default();
                if !files.is_file(&bundle.dir.join(&template)) {
                    errors.push(format!(
                        "{}: anchor {:?} template missing on disk: {}",
                        bundle.task_json_path().display(),
                        anchor.get("id").and_then(Value::as_str),
                        bundle.dir.join(&template).display()
                    ));
                }
            }
            for verify_template in array_field(&bundle.data, "verify_templates") {
                let template = string_field(verify_template, "template").unwrap_or_default();
                if is_env_template_ref(&template) {
                    if let Err(error) = validate_env_template_ref(&template) {
                        errors.push(format!(
                            "{}: verify_template {:?} env template invalid: {}",
                            bundle.task_json_path().display(),
                            verify_template.get("id").and_then(Value::as_str),
                            error.message
                        ));
                    }
                } else if !files.is_file(&bundle.dir.join(&template)) {
                    errors.push(format!(
                        "{}: verify_template {:?} template missing on disk: {}",
                        bundle.task_json_path().display(),
                        verify_template.get("id").and_then(Value::as_str),
                        bundle.dir.join(&template).display()
                    ));
                }
            }
            for operation in array_field(&bundle.data, "operations") {
                match operation_destination_page_ids(bundle, operation) {
                    Ok(destination_pages) => validate_declared_page_set(
                        &bundle.task_json_path(),
                        &format!(
                            "operation {:?} destination",
                            operation.get("id").and_then(Value::as_str)
                        ),
                        &destination_pages,
                        &self.game,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut errors,
                    ),
                    Err(error) => errors.push(error.message),
                }
                if let Some(page) = operation_transition_page_id(operation) {
                    validate_declared_page_set(
                        &bundle.task_json_path(),
                        &format!(
                            "operation {:?} transition",
                            operation.get("id").and_then(Value::as_str)
                        ),
                        &[page.to_owned()],
                        &self.game,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut errors,
                    );
                }
                // #411 B36/B19 (A35-S3): a confirmation's wait page is a page of the task.
                if let Some(page) = operation_wait_page_id(operation) {
                    validate_declared_page_set(
                        &bundle.task_json_path(),
                        &format!(
                            "operation {:?} wait_page",
                            operation.get("id").and_then(Value::as_str)
                        ),
                        &[page.to_owned()],
                        &self.game,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut errors,
                    );
                }
                // Workflow #407 LOAD-2: so is each page its confirmation's loading adds.
                let added = operation_loading_page_ids(operation)
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                validate_declared_page_set(
                    &bundle.task_json_path(),
                    &format!(
                        "operation {:?} loading add",
                        operation.get("id").and_then(Value::as_str)
                    ),
                    &added,
                    &self.game,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut errors,
                );
                validate_click_shape(bundle, operation, &mut errors);
                if let Some(template) = operation.get("verify_template").and_then(Value::as_str) {
                    if is_env_template_ref(template) {
                        if let Err(error) = validate_env_template_ref(template) {
                            errors.push(format!(
                                "{}: op {:?} verify_template env template invalid: {}",
                                bundle.task_json_path().display(),
                                operation.get("id").and_then(Value::as_str),
                                error.message
                            ));
                        }
                    } else if !files.is_file(&bundle.dir.join(template)) {
                        errors.push(format!(
                            "{}: op {:?} verify_template missing on disk: {}",
                            bundle.task_json_path().display(),
                            operation.get("id").and_then(Value::as_str),
                            bundle.dir.join(template).display()
                        ));
                    }
                }
                for resource in operation
                    .get("consumes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .chain(
                        operation
                            .get("produces")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten(),
                    )
                {
                    let Some(resource_id) = resource.as_str() else {
                        continue;
                    };
                    if !self.resource_ids.contains(resource_id) {
                        errors.push(format!(
                            "{}: op {:?} references unknown resource id {resource_id:?}",
                            bundle.task_json_path().display(),
                            operation.get("id").and_then(Value::as_str)
                        ));
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(CliError::package_invalid(format!(
                "resource convert validation failed:\n  - {}",
                errors.join("\n  - ")
            )))
        }
    }

    pub fn build_pack(&self, files: &ParseFiles) -> CliOutcome<Value> {
        self.build_pack_with_dependencies(&[], files)
    }

    fn build_pack_with_dependencies(
        &self,
        dependencies: &[Bundle],
        files: &ParseFiles,
    ) -> CliOutcome<Value> {
        let recognition_defaults = self
            .defaults
            .as_object()
            .ok_or_else(|| CliError::package_invalid("recognition defaults must be an object"))?
            .iter()
            .filter(|(field, _)| {
                matches!(
                    field.as_str(),
                    "template_threshold" | "color_max_distance" | "match_metric"
                )
            })
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect();
        let mut targets = HashMap::<String, Value>::new();
        let mut order = Vec::<String>::new();
        for bundle in self.bundles.iter().chain(dependencies) {
            let template_threshold = |source: &Value| -> CliOutcome<Value> {
                let threshold = source.get("threshold").map(Ok).unwrap_or_else(|| {
                    let defaults = bundle
                        .data
                        .get("defaults")
                        .map(|defaults| {
                            defaults.as_object().ok_or_else(|| {
                                CliError::package_invalid(format!(
                                    "{}: defaults must be an object",
                                    bundle.task_json_path().display()
                                ))
                            })
                        })
                        .transpose()?;
                    defaults
                        .and_then(|defaults| defaults.get("template_threshold"))
                        .map(Ok)
                        .unwrap_or_else(|| required_field(&self.defaults, "template_threshold"))
                })?;
                if !threshold.is_number() {
                    return Err(CliError::package_invalid(format!(
                        "{}: template threshold must be a number",
                        bundle.task_json_path().display()
                    )));
                }
                Ok(threshold.clone())
            };
            for anchor in array_field(&bundle.data, "anchors") {
                let anchor_id = required_string(anchor, "id")?;
                let target_id = anchor_target_id(&anchor_id);
                let (source, mask) =
                    split_template_mask(bundle, self.enrich_template_source(anchor, &anchor_id)?)?;
                let template = required_string(&source, "template")?;
                let target = with_mask(
                    mask,
                    with_unique(
                        &source,
                        with_scales(
                            &source,
                            pack_target(
                                &source,
                                &target_id,
                                &template_resource_path(&self.root, &bundle.dir, &template)?,
                                region_to_pack(required_field(&source, "region")?)?,
                                template_threshold(&source)?,
                                color_check_to_pack(source.get("color_check"), &target_id)?,
                                None,
                            )?,
                        ),
                    ),
                );
                // Workflow #411 B13. Workflow #522 S4b: its display anchor.
                let target = with_display_anchor(&source, with_luma_floor(&source, target));
                add_first_target(&mut targets, &mut order, target_id, target);
            }
            for color_probe in array_field(&bundle.data, "color_probes") {
                // A digest or a share derives its own kind of target below, with the new families.
                if ["digest", "share"]
                    .iter()
                    .any(|member| color_probe.get(member).is_some())
                {
                    continue;
                }
                let target_id = required_string(color_probe, "id")?;
                let mut target = color_target(
                    &target_id,
                    region_to_pack(required_field(color_probe, "region")?)?,
                    required_field(color_probe, "expected")?.clone(),
                    None,
                );
                if let Some(max_distance) = color_probe.get("max_distance") {
                    target["max_distance"] = max_distance.clone();
                }
                // Workflow #411 B3.
                if let Some(alternatives) = color_probe.get("alternatives") {
                    target["alternatives"] = alternatives.clone();
                }
                // Workflow #522 S4b.
                let target = with_display_anchor(color_probe, target);
                add_first_target(&mut targets, &mut order, target_id, target);
            }
            for verify_template in array_field(&bundle.data, "verify_templates") {
                let target_id = required_string(verify_template, "id")?;
                let (source, mask) = split_template_mask(
                    bundle,
                    self.enrich_template_source(verify_template, &target_id)?,
                )?;
                let template = required_string(&source, "template")?;
                // Workflow #396 REC-7: a task schema 0.9 entry's `color_check`, as `anchors[]`
                // takes it.
                let target = with_mask(
                    mask,
                    with_unique(
                        &source,
                        with_scales(
                            &source,
                            pack_target(
                                &source,
                                &target_id,
                                &template_resource_path(&self.root, &bundle.dir, &template)?,
                                region_to_pack(required_field(&source, "region")?)?,
                                template_threshold(&source)?,
                                color_check_to_pack(source.get("color_check"), &target_id)?,
                                None,
                            )?,
                        ),
                    ),
                );
                // Workflow #411 B13. Workflow #522 S4b: its display anchor.
                let target = with_display_anchor(&source, with_luma_floor(&source, target));
                add_first_target(&mut targets, &mut order, target_id, target);
            }
            for operation in array_field(&bundle.data, "operations") {
                let Some(template) = operation.get("verify_template").and_then(Value::as_str)
                else {
                    continue;
                };
                let target_id = template_target_id(template);
                let operation_id = operation
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(target_id.as_str());
                let source = self.enrich_template_source(operation, operation_id)?;
                let target = pack_target(
                    &source,
                    &target_id,
                    &template_resource_path(&self.root, &bundle.dir, template)?,
                    Value::String(FULL_FRAME_SENTINEL.to_string()),
                    template_threshold(&source)?,
                    None,
                    None,
                )?;
                add_first_target(&mut targets, &mut order, target_id, target);
            }
        }
        for bundle in &self.bundles {
            for declaration in ocr_target_declarations(bundle)? {
                let target = ocr_target_to_pack(declaration)?;
                let target_id = required_string(&target, "id")?;
                add_ocr_target(&mut targets, &mut order, target_id, target)?;
            }
        }
        // Color digests, color shares and checks come after every other family, so an ID they
        // reuse is found whichever family declared it first.
        for bundle in &self.bundles {
            for (index, color_probe) in array_field(&bundle.data, "color_probes").iter().enumerate()
            {
                let target = if color_probe.get("digest").is_some() {
                    color_digest_target(color_probe, &self.coordinate_space)?
                } else if let Some(share) = color_probe.get("share") {
                    color_share_target(color_probe, share)?
                } else {
                    continue;
                };
                add_declared_target(
                    &mut targets,
                    &mut order,
                    target,
                    bundle,
                    &format!("/color_probes/{index}/id"),
                )?;
            }
        }
        for bundle in &self.bundles {
            for (index, check) in array_field(&bundle.data, "checks").iter().enumerate() {
                let (_, target) = composite_target(check)?;
                add_declared_target(
                    &mut targets,
                    &mut order,
                    target,
                    bundle,
                    &format!("/checks/{index}/id"),
                )?;
            }
        }
        validate_check_members(&targets, &self.bundles)?;
        propagate_color_checks(&mut targets, &order);
        let candidate_layouts = derive_candidate_layouts(&targets, &self.bundles, &self.game)?;
        let mut target_consensus = Map::new();
        for bundle in &self.bundles {
            if let Some(declarations) = bundle
                .data
                .get("target_consensus")
                .and_then(Value::as_object)
            {
                for (id, declaration) in declarations {
                    if !targets.contains_key(id)
                        || target_consensus
                            .get(id)
                            .is_some_and(|prior| prior != declaration)
                    {
                        return Err(CliError::package_invalid(format!(
                            "target_consensus/{id}: missing target or conflicting declaration"
                        )));
                    }
                    target_consensus.insert(id.clone(), declaration.clone());
                }
            }
        }
        let targets = order
            .iter()
            .filter_map(|id| targets.get(id).cloned())
            .collect::<Vec<_>>();
        let mut pack = ordered_object([
            (
                "schema_version",
                Value::String(pack_schema_version(&targets, &candidate_layouts).to_string()),
            ),
            ("game", Value::String(self.game.clone())),
            ("server", Value::String(self.server.clone())),
            ("locale", Value::String(self.locale.clone())),
            ("coordinate_space", self.coordinate_space.clone()),
            ("defaults", Value::Object(recognition_defaults)),
            ("targets", Value::Array(targets)),
        ]);
        // The key is written only when a layout is declared, so every other pack is unchanged.
        if !candidate_layouts.is_empty() {
            pack["candidate_layouts"] = Value::Array(candidate_layouts);
        }
        if !target_consensus.is_empty() {
            pack["schema_version"] = Value::String("0.7".into());
            pack["target_consensus"] = Value::Object(target_consensus);
        }
        validate_generated_ocr_targets(&self.root, &pack, files)?;
        Ok(pack)
    }

    pub fn build_pages(&self) -> CliOutcome<Value> {
        let declared_anchor_ids = self.declared_anchor_ids();
        let page_rule_ids = self.explicit_positive_page_ids();
        let mut pages = HashMap::<String, Value>::new();
        let mut order = Vec::<String>::new();
        for bundle in &self.bundles {
            for anchor_id in entry_page_ids(bundle) {
                add_page(
                    &self.game,
                    anchor_id,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut pages,
                    &mut order,
                );
            }
            for anchor_id in declared_terminal_page_ids(bundle)?.into_iter().flatten() {
                add_page(
                    &self.game,
                    &anchor_id,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut pages,
                    &mut order,
                );
            }
            for anchor_id in declared_error_page_ids(bundle)? {
                add_page(
                    &self.game,
                    anchor_id,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut pages,
                    &mut order,
                );
            }
            for anchor_id in declared_scheduling_outcome_page_ids(bundle)? {
                add_page(
                    &self.game,
                    &anchor_id,
                    &declared_anchor_ids,
                    &page_rule_ids,
                    &mut pages,
                    &mut order,
                );
            }
            for operation in array_field(&bundle.data, "operations") {
                if let Some(anchor_id) = operation.get("from").and_then(Value::as_str) {
                    add_page(
                        &self.game,
                        anchor_id,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut pages,
                        &mut order,
                    );
                }
                for anchor_id in operation_destination_page_ids(bundle, operation)? {
                    add_page(
                        &self.game,
                        &anchor_id,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut pages,
                        &mut order,
                    );
                }
                if let Some(anchor_id) = operation_transition_page_id(operation) {
                    add_page(
                        &self.game,
                        anchor_id,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut pages,
                        &mut order,
                    );
                }
                // #411 B36/B19 (A35-S3): a confirmation's wait page; Workflow #407 LOAD-2: and
                // each page its loading adds.
                for anchor_id in operation_wait_page_id(operation)
                    .into_iter()
                    .chain(operation_loading_page_ids(operation))
                {
                    add_page(
                        &self.game,
                        anchor_id,
                        &declared_anchor_ids,
                        &page_rule_ids,
                        &mut pages,
                        &mut order,
                    );
                }
            }
        }
        self.apply_page_rules(&mut pages)?;
        Ok(ordered_object([
            (
                "schema_version",
                Value::String(OUTPUT_SCHEMA_VERSION.to_string()),
            ),
            (
                "pages",
                Value::Array(
                    order
                        .iter()
                        .filter_map(|id| pages.get(id).cloned())
                        .collect(),
                ),
            ),
        ]))
    }

    fn apply_page_rules(&self, pages: &mut HashMap<String, Value>) -> CliOutcome<()> {
        for page_id in self.explicit_positive_page_ids() {
            if let Some(page) = pages.get_mut(&page_id).and_then(Value::as_object_mut) {
                page.remove("any_of");
            }
        }

        for bundle in &self.bundles {
            let Some(rules) = bundle.data.get("page_rules").and_then(Value::as_object) else {
                continue;
            };
            for (page_key, rule) in rules {
                let page_id = normalize_page_rule_id(&self.game, page_key);
                let page = pages.get_mut(&page_id).ok_or_else(|| {
                    CliError::package_invalid(format!(
                        "{}: page_rules references unknown page '{page_key}'",
                        bundle.task_json_path().display()
                    ))
                })?;
                for field in ["required", "optional", "forbidden"] {
                    if let Some(values) = rule.get(field) {
                        append_unique_strings(page, field, values, &bundle.task_json_path())?;
                    }
                }
                if let Some(groups) = rule.get("any_of") {
                    append_any_of_groups(page, groups, &bundle.task_json_path())?;
                }
            }
        }
        Ok(())
    }

    pub fn build_navigation(&self) -> CliOutcome<Value> {
        let control_points = self
            .existing_navigation
            .as_ref()
            .and_then(|navigation| navigation.get("control_points"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let mut edges = HashMap::<String, Value>::new();
        let mut edge_order = Vec::<String>::new();
        for bundle in &self.bundles {
            for operation in array_field(&bundle.data, "operations") {
                // Workflow #390 LAB-2 (FCM T-03): an operation whose `to` is a page set is
                // collected with every page it may reach (`to_pages`); a route never passes it,
                // since its click does not decide which page comes.
                let to_pages = match operation.get("to") {
                    Some(Value::Array(pages)) => Some(pages),
                    _ => None,
                };
                // An application effect is not a tap, and a select step taps a candidate chosen
                // at run time: neither becomes a navigation edge, so no route passes one. #411
                // B36/B19 (A35-S3): nor does a wait step, which makes no input. Workflow #428
                // S168-4: nor does a list reading, whose moves a route never passes and whose
                // `to` is its `from`. Workflow #463 KP-1: nor does a key step, a `linear_steps`
                // step that presses no point; Workflow #501 S3: nor an external step.
                if (to_pages.is_none() && !is_page_change(operation))
                    || is_application_effect(operation)
                    || is_select_effect(operation)
                    || is_wait_step(operation)
                    || is_read_list_step(operation)
                    || is_key_step(operation)
                    || is_external_step(operation)
                {
                    continue;
                }
                let edge_id = required_string(operation, "id")?;
                let provenance = operation.get("provenance").unwrap_or(&Value::Null);
                let source = provenance
                    .get("navigation_ref")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let from = required_string(operation, "from")?;
                let destination = match to_pages {
                    Some(pages) => {
                        let mut names = BTreeSet::new();
                        for page in pages {
                            let page = page.as_str().ok_or_else(|| {
                                CliError::package_invalid(format!(
                                    "{}: operation '{edge_id}' to must name pages",
                                    bundle.task_json_path().display()
                                ))
                            })?;
                            names.insert(page.to_string());
                        }
                        (
                            "to_pages",
                            Value::Array(
                                names
                                    .iter()
                                    .map(|page| page_or_any(&self.game, page))
                                    .collect(),
                            ),
                        )
                    }
                    None => (
                        "to_page",
                        page_or_any(&self.game, &required_string(operation, "to")?),
                    ),
                };
                let edge = ordered_object([
                    ("id", Value::String(edge_id.clone())),
                    ("from_page", page_or_any(&self.game, &from)),
                    destination,
                    (
                        "click",
                        click_to_navigation(required_field(operation, "click")?)?,
                    ),
                    ("source", Value::String(source.to_string())),
                ]);
                if !edges.contains_key(&edge_id) {
                    edges.insert(edge_id.clone(), edge);
                    edge_order.push(edge_id);
                }
            }
        }
        let page_operations = self.build_page_operations()?;
        Ok(ordered_object([
            (
                "schema_version",
                Value::String(OUTPUT_SCHEMA_VERSION.to_string()),
            ),
            (
                "converter_schema_version",
                Value::String(CONVERTER_SCHEMA_VERSION.to_string()),
            ),
            ("generated", Value::Bool(true)),
            ("generated_by", Value::String(GENERATED_BY.to_string())),
            ("game", Value::String(self.game.clone())),
            ("server", Value::String(self.server.clone())),
            ("coordinate_space", self.coordinate_space.clone()),
            ("control_points", control_points),
            (
                "navigation",
                Value::Array(
                    edge_order
                        .iter()
                        .filter_map(|id| edges.get(id).cloned())
                        .collect(),
                ),
            ),
            ("page_operations", Value::Array(page_operations.clone())),
            ("destructive_actions", Value::Array(page_operations)),
        ]))
    }

    fn build_page_operations(&self) -> CliOutcome<Vec<Value>> {
        let mut page_operations = Vec::new();
        for bundle in &self.bundles {
            for operation in array_field(&bundle.data, "operations") {
                // Workflow #463 KP-1: a key step is no page operation either, nor (Workflow #501
                // S3) an external step.
                if operation.get("to") != Some(&Value::Null)
                    || is_application_effect(operation)
                    || is_select_effect(operation)
                    || is_wait_step(operation)
                    || is_read_list_step(operation)
                    || is_key_step(operation)
                    || is_external_step(operation)
                {
                    continue;
                }
                let verify_template = operation
                    .get("verify_template")
                    .and_then(Value::as_str)
                    .map(template_target_id)
                    .map(Value::String)
                    .unwrap_or(Value::Null);
                page_operations.push(ordered_object([
                    ("task_id", Value::String(bundle.task_id.clone())),
                    (
                        "page",
                        page_or_any(&self.game, &required_string(operation, "from")?),
                    ),
                    ("id", Value::String(required_string(operation, "id")?)),
                    (
                        "purpose",
                        Value::String(string_field(operation, "purpose").unwrap_or_default()),
                    ),
                    (
                        "click",
                        click_to_navigation(required_field(operation, "click")?)?,
                    ),
                    (
                        "expect_after",
                        operation
                            .get("expect_after")
                            .cloned()
                            .unwrap_or(Value::Null),
                    ),
                    ("verify_template", verify_template),
                    (
                        "consumes",
                        operation
                            .get("consumes")
                            .cloned()
                            .unwrap_or_else(|| Value::Array(Vec::new())),
                    ),
                    (
                        "produces",
                        operation
                            .get("produces")
                            .cloned()
                            .unwrap_or_else(|| Value::Array(Vec::new())),
                    ),
                ]));
            }
        }
        Ok(page_operations)
    }

    fn build_index(&self) -> CliOutcome<Value> {
        let mut operations = Vec::new();
        for bundle in &self.bundles {
            operations.push(ordered_object([
                ("task_id", Value::String(bundle.task_id.clone())),
                (
                    "goal",
                    Value::String(string_field(&bundle.data, "goal").unwrap_or_default()),
                ),
                (
                    "entry_page",
                    bundle
                        .data
                        .get("entry_page")
                        .cloned()
                        .unwrap_or(Value::Null),
                ),
                (
                    "target_page",
                    declared_terminal_page_ids(bundle)?
                        .map(|pages| normalized_page_set_value(&pages))
                        .unwrap_or(Value::Null),
                ),
                (
                    "server_scope",
                    bundle
                        .data
                        .get("server_scope")
                        .cloned()
                        .unwrap_or_else(|| Value::Array(Vec::new())),
                ),
                (
                    "op_count",
                    Value::Number(array_field(&bundle.data, "operations").len().into()),
                ),
                (
                    "has_unresolved_coords",
                    Value::Bool(has_unresolved_coords(&bundle.data)),
                ),
                (
                    "bundle_path",
                    Value::String(format!("operations/{}", bundle.task_id)),
                ),
            ]));
        }
        Ok(ordered_object([
            (
                "schema_version",
                Value::String(OUTPUT_SCHEMA_VERSION.to_string()),
            ),
            (
                "converter_schema_version",
                Value::String(CONVERTER_SCHEMA_VERSION.to_string()),
            ),
            ("game", Value::String(self.game.clone())),
            ("server", Value::String(self.server.clone())),
            ("generated", Value::Bool(true)),
            ("generated_by", Value::String(GENERATED_BY.to_string())),
            ("operations", Value::Array(operations)),
        ]))
    }

    pub fn build_primitives(&self) -> CliOutcome<Value> {
        let mut seen = HashSet::<(String, String)>::new();
        let mut primitives = Vec::new();
        for bundle in &self.bundles {
            for operation in array_field(&bundle.data, "operations") {
                let operation_id = required_string(operation, "id")?;
                let normalized_to = match operation.get("to") {
                    Some(Value::Null) => Value::Null,
                    Some(value) => normalized_page_set_value(&parse_page_declaration(
                        &bundle.task_json_path(),
                        &format!("operation '{operation_id}' to"),
                        value,
                    )?),
                    None => Value::Null,
                };
                if !seen.insert((bundle.task_id.clone(), operation_id.clone())) {
                    continue;
                }
                let verify_template = operation
                    .get("verify_template")
                    .and_then(Value::as_str)
                    .map(template_target_id)
                    .map(Value::String)
                    .unwrap_or(Value::Null);
                let (click, guard, application, select) =
                    self.operation_effect(bundle, operation)?;
                let mut primitive = ordered_map([
                    ("id", Value::String(operation_id)),
                    ("task_id", Value::String(bundle.task_id.clone())),
                    (
                        "purpose",
                        Value::String(string_field(operation, "purpose").unwrap_or_default()),
                    ),
                    (
                        "from",
                        operation.get("from").cloned().unwrap_or(Value::Null),
                    ),
                    ("to", normalized_to),
                    ("click", click),
                    (
                        "expect_after",
                        normalized_expect_after(&bundle.task_json_path(), operation)?
                            .unwrap_or(Value::Null),
                    ),
                    ("verify_template", verify_template),
                    ("guard", guard),
                    (
                        "unguarded_trusted_coordinate",
                        Value::Bool(
                            operation
                                .get("unguarded_trusted_coordinate")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        ),
                    ),
                    (
                        "consumes",
                        operation
                            .get("consumes")
                            .cloned()
                            .unwrap_or_else(|| Value::Array(Vec::new())),
                    ),
                    (
                        "produces",
                        operation
                            .get("produces")
                            .cloned()
                            .unwrap_or_else(|| Value::Array(Vec::new())),
                    ),
                ]);
                // Click primitives keep their exact shape; only an application effect (slice
                // #316-B3), a select step (Workflow #308), a list reading (Workflow #428
                // S168-4) or (Workflow #463 KP-1) a key step adds its field.
                if !application.is_null() {
                    primitive.insert("application".to_string(), application);
                }
                if !select.is_null() {
                    primitive.insert("select".to_string(), select);
                }
                if let Some(read_list) = operation
                    .get(declarations::read_list_member())
                    .filter(|value| !value.is_null())
                {
                    primitive.insert(
                        declarations::read_list_member().to_string(),
                        read_list.clone(),
                    );
                }
                if let Some(key) = operation.get(KEY_MEMBER).filter(|value| !value.is_null()) {
                    primitive.insert(KEY_MEMBER.to_string(), key.clone());
                }
                // Workflow #501 S3: an external step adds its `external`.
                if let Some(external) = operation
                    .get(EXTERNAL_MEMBER)
                    .filter(|value| !value.is_null())
                {
                    primitive.insert(EXTERNAL_MEMBER.to_string(), external.clone());
                }
                primitives.push(Value::Object(primitive));
            }
        }
        Ok(ordered_object([
            (
                "schema_version",
                Value::String(OUTPUT_SCHEMA_VERSION.to_string()),
            ),
            (
                "converter_schema_version",
                Value::String(CONVERTER_SCHEMA_VERSION.to_string()),
            ),
            ("game", Value::String(self.game.clone())),
            ("server", Value::String(self.server.clone())),
            ("generated", Value::Bool(true)),
            ("generated_by", Value::String(GENERATED_BY.to_string())),
            ("primitives", Value::Array(primitives)),
        ]))
    }

    /// The canonical `(click, guard, application, select)` of one operation: a click operation
    /// gets its inferred guard and canonical click with `application` and `select` null; an
    /// `application` effect (slice #316-B3) carries no click and no guard, and refuses one that
    /// was declared; a select step (Workflow #308) carries no click, its declared guard and its
    /// `select` as declared. Workflow #463 KP-1: a key step ([`is_key_step`]) carries no click and
    /// its declared guard, canonicalized as every guard (none where it declares none); it is
    /// judged first, so that no rule of another effect is judged here for it.
    fn operation_effect(
        &self,
        bundle: &Bundle,
        operation: &Value,
    ) -> CliOutcome<(Value, Value, Value, Value)> {
        // Workflow #501 S3: an external step ([`is_external_step`]) is taken as a key step is.
        if is_key_step(operation) || is_external_step(operation) {
            let guard = canonicalize_guard_page_id(
                &self.game,
                operation.get("guard").unwrap_or(&Value::Null),
            )?;
            return Ok((Value::Null, guard, Value::Null, Value::Null));
        }
        if let Some(select) = operation.get("select").filter(|value| !value.is_null()) {
            let operation_id = required_string(operation, "id")?;
            if operation.get("click").is_some_and(|value| !value.is_null())
                || is_application_effect(operation)
            {
                return Err(CliError::package_invalid(format!(
                    "operation '{operation_id}' carries a select step and another effect"
                )));
            }
            if operation
                .get("unguarded_trusted_coordinate")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Err(CliError::package_invalid(format!(
                    "operation '{operation_id}' select step cannot be an unguarded trusted coordinate"
                )));
            }
            let guard = operation
                .get("guard")
                .filter(|value| !value.is_null())
                .ok_or_else(|| {
                    CliError::package_invalid(format!(
                        "operation '{operation_id}' select step requires a declared guard"
                    ))
                })?;
            return Ok((
                Value::Null,
                canonicalize_guard_page_id(&self.game, guard)?,
                Value::Null,
                select.clone(),
            ));
        }
        // Workflow #428 S168-4 (`contracts/resource-readings.md`, "Derived documents"): a list
        // reading carries no click and its declared guard, canonicalized as every guard; its
        // `read_list` stays as declared. It declares no other effect and is never a trusted
        // coordinate.
        if is_read_list_step(operation) {
            let operation_id = required_string(operation, "id")?;
            if ["click", "application", "wait"]
                .into_iter()
                .any(|effect| operation.get(effect).is_some_and(|value| !value.is_null()))
            {
                return Err(CliError::package_invalid(format!(
                    "operation '{operation_id}' carries a list reading and another effect"
                )));
            }
            if operation
                .get("unguarded_trusted_coordinate")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Err(CliError::package_invalid(format!(
                    "operation '{operation_id}' list reading cannot be an unguarded trusted coordinate"
                )));
            }
            let guard = operation
                .get("guard")
                .filter(|value| !value.is_null())
                .ok_or_else(|| {
                    CliError::package_invalid(format!(
                        "operation '{operation_id}' list reading requires a declared guard"
                    ))
                })?;
            return Ok((
                Value::Null,
                canonicalize_guard_page_id(&self.game, guard)?,
                Value::Null,
                Value::Null,
            ));
        }
        // #411 B36/B19 (A35-S3): a wait step makes no input: no click, no guard.
        if is_wait_step(operation) {
            return Ok((Value::Null, Value::Null, Value::Null, Value::Null));
        }
        let Some(application) = operation
            .get("application")
            .filter(|value| !value.is_null())
        else {
            let guard = self.operation_guard(bundle, operation)?;
            let click = self.operation_click(bundle, operation, &guard)?;
            return Ok((click, guard, Value::Null, Value::Null));
        };
        let operation_id = required_string(operation, "id")?;
        if operation.get("click").is_some_and(|value| !value.is_null()) {
            return Err(CliError::package_invalid(format!(
                "operation '{operation_id}' carries both click and application effects"
            )));
        }
        if operation.get("guard").is_some_and(|value| !value.is_null())
            || operation
                .get("unguarded_trusted_coordinate")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            return Err(CliError::package_invalid(format!(
                "operation '{operation_id}' application effect cannot carry guard metadata"
            )));
        }
        if !matches!(
            application.get("action").and_then(Value::as_str),
            Some("launch" | "restart" | "stop")
        ) {
            return Err(CliError::package_invalid(format!(
                "operation '{operation_id}' application.action must be launch, restart or stop"
            )));
        }
        Ok((Value::Null, Value::Null, application.clone(), Value::Null))
    }

    fn operation_click(
        &self,
        bundle: &Bundle,
        operation: &Value,
        guard: &Value,
    ) -> CliOutcome<Value> {
        let click = required_field(operation, "click")?;
        if click.get("kind").and_then(Value::as_str) == Some("offset") {
            return Ok(click.clone());
        }
        let Some(rect_move) = self.operation_rect_move(bundle, operation)? else {
            if click.get("kind").and_then(Value::as_str) == Some("drag") {
                let mut canonical = click.as_object().cloned().ok_or_else(|| {
                    CliError::package_invalid("operation drag click must be an object")
                })?;
                if canonical.contains_key("from_rect") || canonical.contains_key("to_rect") {
                    return Err(CliError::package_invalid(
                        "source drag click must use from/to, not from_rect/to_rect",
                    ));
                }
                let from = canonical
                    .remove("from")
                    .ok_or_else(|| CliError::package_invalid("source drag click missing from"))?;
                let to = canonical
                    .remove("to")
                    .ok_or_else(|| CliError::package_invalid("source drag click missing to"))?;
                canonical.insert("from_rect".to_string(), from);
                canonical.insert("to_rect".to_string(), to);
                return Ok(Value::Object(canonical));
            }
            if click.get("kind").and_then(Value::as_str)
                == Some("single_touch_drag_with_vertical_brake_v1")
            {
                let mut canonical = click.as_object().cloned().ok_or_else(|| {
                    CliError::package_invalid("segmented swipe click must be an object")
                })?;
                let from = canonical.remove("from").ok_or_else(|| {
                    CliError::package_invalid("segmented swipe click missing from")
                })?;
                let corner = canonical.remove("corner").ok_or_else(|| {
                    CliError::package_invalid("segmented swipe click missing corner")
                })?;
                canonical.insert("from_rect".to_string(), from);
                canonical.insert("corner_rect".to_string(), corner);
                return Ok(Value::Object(canonical));
            }
            // Workflow #406 T3: a path drag's `box` is compiled to `box_rect`.
            if click.get("kind").and_then(Value::as_str) == Some(PATH_DRAG_KIND) {
                let mut canonical = click.as_object().cloned().ok_or_else(|| {
                    CliError::package_invalid("path drag click must be an object")
                })?;
                let rect = canonical
                    .remove("box")
                    .ok_or_else(|| CliError::package_invalid("path drag click missing box"))?;
                canonical.insert("box_rect".to_string(), rect);
                return Ok(Value::Object(canonical));
            }
            return Ok(click.clone());
        };
        // Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): the
        // click becomes an offset from the box its template finds, which follows that box, so an
        // anchor of the click's own would be dropped; it is refused instead.
        if click
            .get(actingcommand_contract::DISPLAY_ANCHOR_MEMBER)
            .is_some()
        {
            return Err(CliError::package_invalid(format!(
                "operation '{}' has rect_move, so its click follows the box its template finds and \
                 names no display_anchor of its own",
                required_string(operation, "id").unwrap_or_else(|_| "<unknown>".to_string())
            )));
        }
        let target_id = guard
            .get("target_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                CliError::package_invalid(format!(
                    "operation '{}' has rect_move but cannot resolve a template guard target",
                    required_string(operation, "id").unwrap_or_else(|_| "<unknown>".to_string())
                ))
            })?;
        Ok(ordered_object([
            ("kind", Value::String("offset".to_string())),
            ("target_id", Value::String(target_id.to_string())),
            ("offset", rect_move),
        ]))
    }

    fn operation_rect_move(&self, bundle: &Bundle, operation: &Value) -> CliOutcome<Option<Value>> {
        if let Some(rect_move) = operation.get("rect_move") {
            return Ok(Some(rect_move.clone()));
        }
        let operation_id = required_string(operation, "id")?;
        let source = self.enrich_template_source(operation, &operation_id)?;
        if let Some(rect_move) = source.get("rect_move") {
            return Ok(Some(rect_move.clone()));
        }
        if let Some(verify_template) = operation
            .get("verify_template")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
        {
            if let Some(verify) =
                array_field(&bundle.data, "verify_templates")
                    .iter()
                    .find(|entry| {
                        entry.get("template").and_then(Value::as_str) == Some(verify_template)
                    })
            {
                let target_id = required_string(verify, "id")?;
                let source = self.enrich_template_source(verify, &target_id)?;
                if let Some(rect_move) = source.get("rect_move") {
                    return Ok(Some(rect_move.clone()));
                }
            }
            if let Some(anchor) = array_field(&bundle.data, "anchors").iter().find(|entry| {
                entry.get("template").and_then(Value::as_str) == Some(verify_template)
            }) {
                let anchor_id = required_string(anchor, "id")?;
                let source = self.enrich_template_source(anchor, &anchor_id)?;
                if let Some(rect_move) = source.get("rect_move") {
                    return Ok(Some(rect_move.clone()));
                }
            }
        }
        let from = required_string(operation, "from")?;
        if let Some(anchor) = array_field(&bundle.data, "anchors")
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(from.as_str()))
        {
            let source = self.enrich_template_source(anchor, &from)?;
            if let Some(rect_move) = source.get("rect_move") {
                return Ok(Some(rect_move.clone()));
            }
        }
        Ok(None)
    }

    fn operation_guard(&self, bundle: &Bundle, operation: &Value) -> CliOutcome<Value> {
        if let Some(guard) = operation.get("guard") {
            return canonicalize_guard_page_id(&self.game, guard);
        }
        if operation
            .get("unguarded_trusted_coordinate")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(Value::Null);
        }
        let operation_id = required_string(operation, "id")?;
        if let Some(verify_template) = operation
            .get("verify_template")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
        {
            if let Some(verify) =
                array_field(&bundle.data, "verify_templates")
                    .iter()
                    .find(|entry| {
                        entry.get("template").and_then(Value::as_str) == Some(verify_template)
                    })
            {
                return self.operation_guard_from_verify_template(
                    operation,
                    verify,
                    verify_template,
                );
            }
            if let Some(anchor) = array_field(&bundle.data, "anchors").iter().find(|entry| {
                entry.get("template").and_then(Value::as_str) == Some(verify_template)
            }) {
                return self.operation_guard_from_anchor(operation, anchor, verify_template);
            }
            return self.operation_guard_from_operation_verify_template(operation, verify_template);
        }
        self.operation_guard_from_source_anchor(bundle, operation, &operation_id)
    }

    fn operation_guard_from_verify_template(
        &self,
        operation: &Value,
        verify: &Value,
        verify_template: &str,
    ) -> CliOutcome<Value> {
        let target_id = required_string(verify, "id")?;
        let expected_rect =
            region_to_guard_rect(required_field(verify, "region")?, &self.coordinate_space)?;
        Ok(ordered_object([
            (
                "page_id",
                page_or_any(&self.game, &required_string(operation, "from")?),
            ),
            ("target_id", Value::String(target_id)),
            ("expected_rect", expected_rect),
            (
                "verify_template",
                Value::String(verify_template.to_string()),
            ),
        ]))
    }

    fn operation_guard_from_anchor(
        &self,
        operation: &Value,
        anchor: &Value,
        verify_template: &str,
    ) -> CliOutcome<Value> {
        let target_id = anchor_target_id(&required_string(anchor, "id")?);
        let expected_rect =
            region_to_guard_rect(required_field(anchor, "region")?, &self.coordinate_space)?;
        Ok(ordered_object([
            (
                "page_id",
                page_or_any(&self.game, &required_string(operation, "from")?),
            ),
            ("target_id", Value::String(target_id)),
            ("expected_rect", expected_rect),
            (
                "verify_template",
                Value::String(verify_template.to_string()),
            ),
        ]))
    }

    fn operation_guard_from_operation_verify_template(
        &self,
        operation: &Value,
        verify_template: &str,
    ) -> CliOutcome<Value> {
        Ok(ordered_object([
            (
                "page_id",
                page_or_any(&self.game, &required_string(operation, "from")?),
            ),
            (
                "target_id",
                Value::String(template_target_id(verify_template)),
            ),
            (
                "expected_rect",
                click_to_guard_rect(required_field(operation, "click")?)?,
            ),
            (
                "verify_template",
                Value::String(verify_template.to_string()),
            ),
        ]))
    }

    fn operation_guard_from_source_anchor(
        &self,
        bundle: &Bundle,
        operation: &Value,
        operation_id: &str,
    ) -> CliOutcome<Value> {
        // A source-page anchor can become the C0.c guard only when it has a
        // template and rect; otherwise coordinate operations must opt in or fail.
        let from = required_string(operation, "from")?;
        let anchor = array_field(&bundle.data, "anchors")
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(from.as_str()))
            .ok_or_else(|| {
                CliError::package_invalid(format!(
                    "operation '{operation_id}' cannot synthesize guard without verify_template or a matching source anchor; add guard or set unguarded_trusted_coordinate"
                ))
            })?;
        let template = required_string(anchor, "template")?;
        self.operation_guard_from_anchor(operation, anchor, &template)
    }

    fn declared_anchor_ids(&self) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        for bundle in &self.bundles {
            for anchor in array_field(&bundle.data, "anchors") {
                if let Some(id) = anchor.get("id").and_then(Value::as_str) {
                    ids.insert(id.to_string());
                }
            }
        }
        ids
    }

    /// Pages declared by a `page_rules` entry with a non-empty `required`, `optional` or
    /// `any_of`, as normalized page ids. Such a page needs no template anchor.
    fn explicit_positive_page_ids(&self) -> BTreeSet<String> {
        self.bundles
            .iter()
            .filter_map(|bundle| bundle.data.get("page_rules").and_then(Value::as_object))
            .flat_map(|rules| rules.iter())
            .filter(|(_, rule)| has_explicit_positive_page_rule(rule))
            .map(|(page_key, _)| normalize_page_rule_id(&self.game, page_key))
            .collect()
    }

    fn validate_error_page_anchor_definitions(&self) -> CliOutcome<()> {
        let page_rule_ids = self.explicit_positive_page_ids();
        let mut anchor_counts = HashMap::<String, usize>::new();
        for bundle in &self.bundles {
            for anchor in array_field(&bundle.data, "anchors") {
                if let Some(id) = anchor.get("id").and_then(Value::as_str) {
                    *anchor_counts.entry(id.to_string()).or_default() += 1;
                }
            }
        }

        let mut errors = Vec::new();
        for bundle in &self.bundles {
            for error_page in declared_error_page_ids(bundle)? {
                let exact_count = anchor_counts.get(error_page).copied().unwrap_or(0);
                if exact_count > 1 {
                    errors.push(format!(
                        "{}: error_pages identifier '{error_page}' resolves to {exact_count} duplicate anchors",
                        bundle.task_json_path().display()
                    ));
                    continue;
                }
                if exact_count == 1 {
                    continue;
                }

                let prefix = format!("{error_page}_");
                let variants = anchor_counts
                    .iter()
                    .filter(|(anchor, _)| anchor.starts_with(&prefix))
                    .collect::<Vec<_>>();
                if variants.is_empty() {
                    if page_rule_ids.contains(&page_id(&self.game, error_page)) {
                        continue;
                    }
                    errors.push(format!(
                        "{}: error_pages identifier '{error_page}' has no matching anchor definition and no page_rules entry declares it",
                        bundle.task_json_path().display()
                    ));
                    continue;
                }
                for (anchor, count) in variants {
                    if *count > 1 {
                        errors.push(format!(
                            "{}: error_pages identifier '{error_page}' resolves through duplicate anchor variant '{anchor}'",
                            bundle.task_json_path().display()
                        ));
                    }
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(CliError::package_invalid(format!(
                "resource convert error page validation failed:\n  - {}",
                errors.join("\n  - ")
            )))
        }
    }
}

fn canonicalize_guard_page_id(game: &str, guard: &Value) -> CliOutcome<Value> {
    let mut guard = guard.clone();
    let Some(object) = guard.as_object_mut() else {
        return Ok(guard);
    };
    let Some(page_id_value) = object.get_mut("page_id") else {
        return Ok(guard);
    };
    let Some(page_id_value_str) = page_id_value.as_str() else {
        return Ok(guard);
    };
    if page_id_value_str == "any" || page_id_value_str.contains('/') {
        return Ok(guard);
    }
    *page_id_value = Value::String(page_id(game, page_id_value_str));
    Ok(guard)
}

impl Bundle {
    pub fn task_json_path(&self) -> PathBuf {
        self.dir.join("task.json")
    }

    /// Workflow #392 DA-5a: whether the task's `schema_version` names `minimum` or a later task
    /// schema.
    fn task_schema_at_least(&self, minimum: TaskSchema) -> bool {
        TaskSchema::at_least(
            self.data.get("schema_version").and_then(Value::as_str),
            minimum,
        )
    }
}

pub fn resource_ids(resources: &Value) -> CliOutcome<HashSet<String>> {
    let mut ids = HashSet::new();
    for resource in array_field(resources, "resources") {
        ids.insert(required_string(resource, "id")?);
    }
    Ok(ids)
}

/// Whether the operation declares the `application` effect (slice #316-B3) instead of a click.
fn is_application_effect(operation: &Value) -> bool {
    operation
        .get("application")
        .is_some_and(|value| !value.is_null())
}

/// Whether the operation is a select step (Workflow #308) instead of a click.
fn is_select_effect(operation: &Value) -> bool {
    operation
        .get("select")
        .is_some_and(|value| !value.is_null())
}

/// #411 B36/B19 (A35-S3): a wait step, which declares `wait` and no other effect; its shape is
/// the declaration gate's, its rules Runtime admission's.
fn is_wait_step(operation: &Value) -> bool {
    operation.get("wait").is_some_and(|value| !value.is_null())
        && ["click", "application", "select"]
            .into_iter()
            .all(|effect| operation.get(effect).is_none_or(Value::is_null))
}

/// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings"): a list reading, an
/// operation that declares `read_list`; its shape is the declaration gate's (it declares no other
/// effect), its rules Runtime admission's.
fn is_read_list_step(operation: &Value) -> bool {
    operation
        .get(declarations::read_list_member())
        .is_some_and(|value| !value.is_null())
}

/// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): the operation member that
/// declares a key step.
const KEY_MEMBER: &str = "key";

/// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): a key step, an operation that
/// declares `key`. Its shape is the declaration gate's; every rule of its form (its word, an
/// effect beside it, its guard, its retry, its mode) is Runtime admission's alone
/// (`TaskOperation::validate`, `TaskProgram::validate_linear`). So the parser judges none of them
/// and the two cannot disagree: it keeps the step's declared guard, canonicalized as every guard,
/// infers no click, keeps every other member as declared and hands the step on as it is.
fn is_key_step(operation: &Value) -> bool {
    operation
        .get(KEY_MEMBER)
        .is_some_and(|value| !value.is_null())
}

/// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): the operation member that
/// declares an external step.
const EXTERNAL_MEMBER: &str = "external";

/// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): an external step, an operation
/// that declares `external`. As a key step ([`is_key_step`]), its shape is the declaration gate's
/// and every rule of its form Runtime admission's alone: the parser keeps its declared guard
/// (none, which admission holds), infers no click, keeps every other member as declared and hands
/// the step on as it is.
fn is_external_step(operation: &Value) -> bool {
    operation
        .get(EXTERNAL_MEMBER)
        .is_some_and(|value| !value.is_null())
}

/// #411 B36/B19 (A35-S3): the page a confirmation's wait page names, which no other operation
/// field names.
fn operation_wait_page_id(operation: &Value) -> Option<&str> {
    operation
        .pointer("/expect_after/wait_page/page_id")
        .and_then(Value::as_str)
}

/// Workflow #407 LOAD-2: the pages a confirmation's `expect_after.loading.add` names, which no
/// other operation field names.
fn operation_loading_page_ids(operation: &Value) -> impl Iterator<Item = &str> {
    operation
        .pointer("/expect_after/loading/add")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn validate_click_shape(bundle: &Bundle, operation: &Value, errors: &mut Vec<String>) {
    let task_json_path = bundle.task_json_path();
    let path = task_json_path.as_path();
    // #411 B36/B19 (A35-S3): a wait step has no click; Workflow #428 S168-4: nor has a list
    // reading, whose shape is the declaration gate's. Workflow #463 KP-1: nor has a key step,
    // whose form is Runtime admission's alone ([`is_key_step`]); Workflow #501 S3: nor has an
    // external step ([`is_external_step`]).
    if is_wait_step(operation)
        || is_read_list_step(operation)
        || is_key_step(operation)
        || is_external_step(operation)
    {
        return;
    }
    // A select step's shape is the declaration gate's; it carries no other effect.
    if is_select_effect(operation) {
        if operation.get("click").is_some_and(|value| !value.is_null())
            || is_application_effect(operation)
        {
            errors.push(format!(
                "{}: op {:?} carries a select step and another effect",
                path.display(),
                operation.get("id").and_then(Value::as_str)
            ));
        }
        return;
    }
    if let Some(application) = operation
        .get("application")
        .filter(|value| !value.is_null())
    {
        let operation_id = operation.get("id").and_then(Value::as_str);
        if operation.get("click").is_some_and(|value| !value.is_null()) {
            errors.push(format!(
                "{}: op {operation_id:?} carries both click and application effects",
                path.display()
            ));
        }
        let keys = application
            .as_object()
            .map(|object| object.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        if keys != ["action"]
            || !matches!(
                application.get("action").and_then(Value::as_str),
                Some("launch" | "restart" | "stop")
            )
        {
            errors.push(format!(
                "{}: op {operation_id:?} application must be {{\"action\": launch | restart | stop}}",
                path.display()
            ));
        }
        return;
    }
    let Some(click) = operation.get("click").and_then(Value::as_object) else {
        errors.push(format!(
            "{}: op {:?} missing click object",
            path.display(),
            operation.get("id").and_then(Value::as_str)
        ));
        return;
    };
    match click.get("kind").and_then(Value::as_str) {
        Some("point") => require_click_keys(path, operation, click, &["x", "y"], errors, "click"),
        Some("long_press") | Some("long_tap") => {
            require_click_keys(
                path,
                operation,
                click,
                &["x", "y", "duration_ms"],
                errors,
                "click",
            );
            // Workflow #390 lpbox: a long press's click box takes both `width` and `height`.
            if click.contains_key("width") || click.contains_key("height") {
                require_click_keys(
                    path,
                    operation,
                    click,
                    &["width", "height"],
                    errors,
                    "click",
                );
            }
        }
        Some("rect") | Some("specific_rect") => require_click_keys(
            path,
            operation,
            click,
            &["x", "y", "width", "height"],
            errors,
            "click",
        ),
        Some("offset") => {
            require_click_keys(path, operation, click, &["offset"], errors, "click");
            let Some(offset) = click.get("offset").and_then(Value::as_object) else {
                errors.push(format!(
                    "{}: op {:?} click.offset must be a rect object",
                    path.display(),
                    operation.get("id").and_then(Value::as_str)
                ));
                return;
            };
            require_click_keys(
                path,
                operation,
                offset,
                &["x", "y", "width", "height"],
                errors,
                "click.offset",
            );
        }
        Some("target") | Some("target_center") => {
            require_click_keys(path, operation, click, &["target_id"], errors, "click");
            if let Some(offset) = click.get("offset").and_then(Value::as_object) {
                require_click_keys(
                    path,
                    operation,
                    offset,
                    &["x", "y", "width", "height"],
                    errors,
                    "click.offset",
                );
            }
        }
        Some("drag") => {
            for canonical_key in ["from_rect", "to_rect"] {
                if click.contains_key(canonical_key) {
                    errors.push(format!(
                        "{}: op {:?} source drag click must use from/to, not {canonical_key}",
                        path.display(),
                        operation.get("id").and_then(Value::as_str)
                    ));
                }
            }
            require_click_keys(
                path,
                operation,
                click,
                &["from", "to", "duration_ms"],
                errors,
                "click",
            );
            for endpoint in ["from", "to"] {
                let Some(rect) = click.get(endpoint).and_then(Value::as_object) else {
                    errors.push(format!(
                        "{}: op {:?} click.{endpoint} must be a rect object",
                        path.display(),
                        operation.get("id").and_then(Value::as_str)
                    ));
                    continue;
                };
                require_click_keys(
                    path,
                    operation,
                    rect,
                    &["x", "y", "width", "height"],
                    errors,
                    &format!("click.{endpoint}"),
                );
            }
        }
        Some("single_touch_drag_with_vertical_brake_v1") => {
            if let Err(error) = validate_segmented_swipe_source(bundle, click) {
                errors.push(format!(
                    "{}: op {:?} {error}",
                    path.display(),
                    operation.get("id").and_then(Value::as_str)
                ));
            }
        }
        // Workflow #406 T3: a source path drag names its `box`; the declaration gate checks the
        // members' bounds and the box against the coordinate space.
        Some(PATH_DRAG_KIND) => {
            if click.contains_key("box_rect") {
                errors.push(format!(
                    "{}: op {:?} source path drag click must use box, not box_rect",
                    path.display(),
                    operation.get("id").and_then(Value::as_str)
                ));
            }
            require_click_keys(
                path,
                operation,
                click,
                &[
                    "box",
                    "turns",
                    "min_segment_px",
                    "duration_ms",
                    "corner_hold_ms",
                ],
                errors,
                "click",
            );
        }
        other => errors.push(format!(
            "{}: op {:?} unknown click kind {other:?}",
            path.display(),
            operation.get("id").and_then(Value::as_str)
        )),
    }
}

fn validate_segmented_swipe_source(bundle: &Bundle, click: &Map<String, Value>) -> CliOutcome<()> {
    if !bundle.task_schema_at_least(TaskSchema::V0_7) {
        return Err(CliError::package_invalid(
            "single_touch_drag_with_vertical_brake_v1 requires schema_version '0.7'",
        ));
    }
    require_exact_object(
        &Value::Object(click.clone()),
        &[
            "kind",
            "from",
            "corner",
            "horizontal_duration_ms",
            "corner_hold_ms",
            "brake_distance_px",
            "brake_duration_ms",
        ],
        "single_touch_drag_with_vertical_brake_v1 click",
    )?;
    if click.get("horizontal_duration_ms").and_then(Value::as_u64) != Some(200)
        || click.get("corner_hold_ms").and_then(Value::as_u64) != Some(150)
        || click.get("brake_distance_px").and_then(Value::as_i64) != Some(100)
        || click.get("brake_duration_ms").and_then(Value::as_u64) != Some(200)
    {
        return Err(CliError::package_invalid(
            "single_touch_drag_with_vertical_brake_v1 requires durations 200/150/200 ms and brake_distance_px 100",
        ));
    }
    let coordinate_space = bundle
        .data
        .get("coordinate_space")
        .ok_or_else(|| CliError::package_invalid("task coordinate_space is missing"))?;
    let frame_width = coordinate_space
        .get("width")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
        .ok_or_else(|| CliError::package_invalid("task coordinate_space width is invalid"))?;
    let frame_height = coordinate_space
        .get("height")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
        .ok_or_else(|| CliError::package_invalid("task coordinate_space height is invalid"))?;
    let mut corner_y = None;
    for field in ["from", "corner"] {
        let rect = require_exact_object(
            click.get(field).ok_or_else(|| {
                CliError::package_invalid(format!("segmented swipe click missing {field}"))
            })?,
            &["x", "y", "width", "height"],
            &format!("segmented swipe click.{field}"),
        )?;
        let x = rect.get("x").and_then(Value::as_i64).ok_or_else(|| {
            CliError::package_invalid(format!("segmented swipe click.{field}.x is invalid"))
        })?;
        let y = rect.get("y").and_then(Value::as_i64).ok_or_else(|| {
            CliError::package_invalid(format!("segmented swipe click.{field}.y is invalid"))
        })?;
        let width = rect.get("width").and_then(Value::as_i64).ok_or_else(|| {
            CliError::package_invalid(format!("segmented swipe click.{field}.width is invalid"))
        })?;
        let height = rect.get("height").and_then(Value::as_i64).ok_or_else(|| {
            CliError::package_invalid(format!("segmented swipe click.{field}.height is invalid"))
        })?;
        if x < 0
            || y < 0
            || width <= 0
            || height <= 0
            || x.checked_add(width).is_none_or(|end| end > frame_width)
            || y.checked_add(height).is_none_or(|end| end > frame_height)
        {
            return Err(CliError::package_invalid(format!(
                "segmented swipe click.{field} is empty, overflowing, or out of bounds"
            )));
        }
        if field == "corner" {
            corner_y = Some(y);
        }
    }
    if corner_y.is_none_or(|y| y < 100) {
        return Err(CliError::package_invalid(
            "segmented swipe corner cannot keep every derived brake endpoint in bounds",
        ));
    }
    Ok(())
}

fn require_click_keys(
    path: &Path,
    operation: &Value,
    object: &Map<String, Value>,
    keys: &[&str],
    errors: &mut Vec<String>,
    label: &str,
) {
    for key in keys {
        if !object.contains_key(*key) {
            errors.push(format!(
                "{}: op {:?} {label} missing {key:?}",
                path.display(),
                operation.get("id").and_then(Value::as_str)
            ));
        }
    }
}

fn copy_maa_template_field(
    out: &mut Map<String, Value>,
    compiled: &Value,
    output_key: &str,
    input_keys: &[&str],
) -> CliOutcome<()> {
    if out.contains_key(output_key) {
        return Ok(());
    }
    let Some((input_key, value)) = input_keys
        .iter()
        .find_map(|key| compiled.get(*key).map(|value| (*key, value)))
    else {
        return Ok(());
    };
    let value = match output_key {
        "method" => normalize_maa_method(value)?,
        "mask" if input_key == "maskRange" => normalize_maa_mask_range(value)?,
        "rect_move" if input_key == "rectMove" => normalize_maa_rect(value)?,
        _ => value.clone(),
    };
    out.insert(output_key.to_string(), value);
    Ok(())
}

fn normalize_maa_method(value: &Value) -> CliOutcome<Value> {
    let method = value.as_str().ok_or_else(|| {
        CliError::package_invalid("MAA template method must be a string when provided")
    })?;
    let normalized = match method {
        "ncc" | "NCC" | "MatchTemplate" | "match_template" | "TemplateMatch" => "ncc",
        "rgb_count" | "RGBCount" | "rgbCount" => "rgb_count",
        "hsv_count" | "HSVCount" | "hsvCount" => "hsv_count",
        other => other,
    };
    Ok(Value::String(normalized.to_string()))
}

fn normalize_maa_mask_range(value: &Value) -> CliOutcome<Value> {
    if let Some(object) = value.as_object() {
        if object.contains_key("type") {
            return Ok(value.clone());
        }
        let lower = required_u8_field(value, "lower")?;
        let upper = required_u8_field(value, "upper")?;
        return Ok(json!({"type":"range","lower":lower,"upper":upper}));
    }
    let values = value.as_array().ok_or_else(|| {
        CliError::package_invalid("MAA maskRange must be [lower, upper] or an object")
    })?;
    if values.len() != 2 {
        return Err(CliError::package_invalid(
            "MAA maskRange must contain exactly two values",
        ));
    }
    let lower = value_to_u8(&values[0], "MAA maskRange lower")?;
    let upper = value_to_u8(&values[1], "MAA maskRange upper")?;
    Ok(json!({"type":"range","lower":lower,"upper":upper}))
}

fn normalize_maa_rect(value: &Value) -> CliOutcome<Value> {
    if let Some(object) = value.as_object() {
        let x = required_i64_field(value, "x")?;
        let y = required_i64_field(value, "y")?;
        let width = object
            .get("width")
            .or_else(|| object.get("w"))
            .ok_or_else(|| CliError::package_invalid("MAA rectMove object missing width"))?
            .as_i64()
            .ok_or_else(|| CliError::package_invalid("MAA rectMove width must be an integer"))?;
        let height = object
            .get("height")
            .or_else(|| object.get("h"))
            .ok_or_else(|| CliError::package_invalid("MAA rectMove object missing height"))?
            .as_i64()
            .ok_or_else(|| CliError::package_invalid("MAA rectMove height must be an integer"))?;
        return Ok(json!({"x":x,"y":y,"width":width,"height":height}));
    }
    let values = value.as_array().ok_or_else(|| {
        CliError::package_invalid("MAA rectMove must be [x, y, width, height] or an object")
    })?;
    if values.len() != 4 {
        return Err(CliError::package_invalid(
            "MAA rectMove must contain exactly four values",
        ));
    }
    Ok(json!({
        "x": value_to_i64(&values[0], "MAA rectMove x")?,
        "y": value_to_i64(&values[1], "MAA rectMove y")?,
        "width": value_to_i64(&values[2], "MAA rectMove width")?,
        "height": value_to_i64(&values[3], "MAA rectMove height")?
    }))
}

fn pack_target(
    source: &Value,
    id: &str,
    template_path: &str,
    region: Value,
    threshold: Value,
    color_check: Option<Value>,
    click: Option<Value>,
) -> CliOutcome<Value> {
    let method = source.get("method").map(normalize_maa_method).transpose()?;
    if matches!(
        method.as_ref().and_then(Value::as_str),
        Some("rgb_count" | "hsv_count")
    ) {
        return Err(CliError::package_invalid(
            "recognition schema 0.6 deprecates rgb_count and hsv_count; migrate the source target instead of emitting an unsupported target",
        ));
    }
    if source.get("mask").is_some() || source.get("maskRange").is_some() {
        return Err(CliError::package_invalid(
            "recognition schema 0.6 deprecates template mask; migrate the source target instead of silently ignoring the mask",
        ));
    }

    let mut target = ordered_map([
        ("type", Value::String("template".to_string())),
        ("id", Value::String(id.to_string())),
        ("template_path", Value::String(template_path.to_string())),
        ("region", region),
        ("threshold", threshold),
    ]);
    if let Some(click) = click {
        target.insert("click".to_string(), click);
    }
    if let Some(method) = method {
        target.insert("method".to_string(), method);
    }
    if let Some(value) = source.get("rect_move") {
        target.insert("rect_move".to_string(), value.clone());
    }
    if let Some(color_check) = color_check {
        target.insert("color_check".to_string(), color_check);
    }
    Ok(Value::Object(target))
}

/// Workflow #396 REC-5: `scales` passes to the pack as declared (pack schema `0.7`).
fn with_scales(source: &Value, mut target: Value) -> Value {
    if let (Some(scales), Some(object)) = (source.get("scales"), target.as_object_mut()) {
        object.insert("scales".to_string(), scales.clone());
    }
    target
}

/// Workflow #411 B13: `luma_floor` passes to the pack as declared (pack schema `0.7`).
fn with_luma_floor(source: &Value, mut target: Value) -> Value {
    if let (Some(floor), Some(object)) = (source.get("luma_floor"), target.as_object_mut()) {
        object.insert("luma_floor".to_string(), floor.clone());
    }
    target
}

/// Workflow #522 S4b (`contracts/resource-declarations.md`, "A box's display anchor"): a target's
/// `display_anchor` passes to the pack as declared, on the target; a colour check keeps its own as
/// it is carried. A target without it derives the same bytes as before. Workflow #522 S4e: so does
/// a candidate layout's, on the derived layout, last.
fn with_display_anchor(source: &Value, mut target: Value) -> Value {
    if let (Some(anchor), Some(object)) = (
        source.get(actingcommand_contract::DISPLAY_ANCHOR_MEMBER),
        target.as_object_mut(),
    ) {
        object.insert(
            actingcommand_contract::DISPLAY_ANCHOR_MEMBER.to_string(),
            anchor.clone(),
        );
    }
    target
}

/// Workflow #396 REC-2: `unique` passes to the pack as declared (pack schema `0.7`).
fn with_unique(source: &Value, mut target: Value) -> Value {
    if let (Some(unique), Some(object)) = (source.get("unique"), target.as_object_mut()) {
        object.insert("unique".to_string(), unique.clone());
    }
    target
}

/// Workflow #396 REC-7: a task schema `0.9` template entry's `mask` object or MAA `maskRange`
/// pair becomes the pack's `{"type": "range", "lower", "upper"}` (pack schema `0.7`); the
/// entry is returned without them. An older task keeps them, and `pack_target` refuses them.
fn split_template_mask(bundle: &Bundle, source: Value) -> CliOutcome<(Value, Option<Value>)> {
    if !bundle.task_schema_at_least(TaskSchema::V0_9) {
        return Ok((source, None));
    }
    let mut entry = match source {
        Value::Object(entry) => entry,
        other => return Ok((other, None)),
    };
    let declared = match (entry.remove("mask"), entry.remove("maskRange")) {
        (None, None) => None,
        (Some(declared), None) | (None, Some(declared)) => Some(declared),
        (Some(_), Some(_)) => {
            return Err(CliError::package_invalid(format!(
                "{}: a template entry declares both mask and maskRange",
                bundle.task_json_path().display()
            )));
        }
    };
    let mask = declared
        .map(|declared| -> CliOutcome<Value> {
            let (lower, upper) = match &declared {
                Value::Array(range) if range.len() == 2 => (&range[0], &range[1]),
                Value::Object(mask) => (
                    mask.get("lower").unwrap_or(&Value::Null),
                    mask.get("upper").unwrap_or(&Value::Null),
                ),
                _ => {
                    return Err(CliError::package_invalid(
                        "a template mask is {\"type\": \"range\", \"lower\", \"upper\"} or [lower, upper]",
                    ));
                }
            };
            Ok(json!({
                "type": "range",
                "lower": value_to_u8(lower, "template mask lower")?,
                "upper": value_to_u8(upper, "template mask upper")?
            }))
        })
        .transpose()?;
    Ok((Value::Object(entry), mask))
}

/// Workflow #396 REC-7: the derived template target with its mask, when it declares one.
fn with_mask(mask: Option<Value>, mut target: Value) -> Value {
    if let (Some(mask), Some(object)) = (mask, target.as_object_mut()) {
        object.insert("mask".to_string(), mask);
    }
    target
}

fn color_target(id: &str, region: Value, expected: Value, click: Option<Value>) -> Value {
    let mut target = ordered_map([
        ("type", Value::String("color".to_string())),
        ("id", Value::String(id.to_string())),
        ("region", region),
        ("expected", expected),
    ]);
    if let Some(click) = click {
        target.insert("click".to_string(), click);
    }
    Value::Object(target)
}

/// The `color_digest` target of a `color_probes` entry that declares `digest`
/// (`contracts/color-digest.md`). A `full_frame` region becomes the whole coordinate space;
/// `exclude_cells` is always written and `max_cell` only when declared.
fn color_digest_target(color_probe: &Value, coordinate_space: &Value) -> CliOutcome<Value> {
    let digest = required_field(color_probe, "digest")?;
    let mut target = ordered_map([
        ("type", Value::String("color_digest".to_string())),
        ("id", Value::String(required_string(color_probe, "id")?)),
        (
            "region",
            region_to_guard_rect(required_field(color_probe, "region")?, coordinate_space)?,
        ),
        ("algorithm", required_field(digest, "algorithm")?.clone()),
        ("columns", required_field(digest, "columns")?.clone()),
        ("rows", required_field(digest, "rows")?.clone()),
        ("cells", required_field(digest, "cells")?.clone()),
        (
            "exclude_cells",
            digest
                .get("exclude_cells")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
        ),
        (
            "max_mean_milli",
            required_field(digest, "max_mean_milli")?.clone(),
        ),
    ]);
    if let Some(max_cell) = digest.get("max_cell") {
        target.insert("max_cell".to_string(), max_cell.clone());
    }
    // Workflow #522 S4b.
    Ok(with_display_anchor(color_probe, Value::Object(target)))
}

/// The `color_share` target of a `color_probes` entry that declares `share`
/// (`contracts/resource-declarations.md`, "A share of an area's pixels"): its region, a rectangle,
/// and the share's members as declared.
fn color_share_target(color_probe: &Value, share: &Value) -> CliOutcome<Value> {
    let target = ordered_object([
        ("type", Value::String("color_share".to_string())),
        ("id", Value::String(required_string(color_probe, "id")?)),
        (
            "region",
            region_to_pack(required_field(color_probe, "region")?)?,
        ),
        ("colors", required_field(share, "colors")?.clone()),
        ("tolerance", required_field(share, "tolerance")?.clone()),
        ("min_milli", required_field(share, "min_milli")?.clone()),
    ]);
    Ok(with_display_anchor(color_probe, target))
}

/// The `composite` target of one `checks` entry and the field that holds its members, or
/// (Workflow #396 REC-6) the `value_test` target of an entry that declares `value_test`, whose
/// `left`, `op` and `right` pass to the pack target as declared.
fn composite_target(check: &Value) -> CliOutcome<(&'static str, Value)> {
    let id = required_string(check, "id")?;
    if let Some(test) = check.get("value_test") {
        let mut target = ordered_map([
            ("type", Value::String("value_test".to_string())),
            ("id", Value::String(id)),
        ]);
        for field in ["left", "op", "right"] {
            if let Some(value) = test.get(field) {
                target.insert(field.to_string(), value.clone());
            }
        }
        return Ok(("value_test", Value::Object(target)));
    }
    let (mode, members) = match (check.get("all_of"), check.get("any_of")) {
        (Some(members), None) => ("all_of", members),
        (None, Some(members)) => ("any_of", members),
        _ => {
            return Err(CliError::package_invalid(format!(
                "check '{id}' must declare exactly one of all_of and any_of"
            )));
        }
    };
    Ok((
        mode,
        ordered_object([
            ("type", Value::String("composite".to_string())),
            ("id", Value::String(id)),
            ("mode", Value::String(mode.to_string())),
            ("members", members.clone()),
        ]),
    ))
}

/// Adds a color digest, color share or check target. As for OCR targets, the same ID with an identical
/// definition is kept once; any other reuse of an ID is refused at the declaring entry.
fn add_declared_target(
    targets: &mut HashMap<String, Value>,
    order: &mut Vec<String>,
    target: Value,
    bundle: &Bundle,
    pointer: &str,
) -> CliOutcome<()> {
    let id = required_string(&target, "id")?;
    if let Some(existing) = targets.get(&id) {
        if existing == &target {
            return Ok(());
        }
        return Err(declarations::task_declaration_error(
            bundle,
            pointer,
            actingcommand_contract::ResourceDeclarationReason::InvalidValue,
            &format!("target id '{id}' conflicts with an earlier recognition target"),
        ));
    }
    targets.insert(id.clone(), target);
    order.push(id);
    Ok(())
}

/// Every member of every check is an existing template, color, color digest, color share, OCR or
/// NN target or (Workflow #396 REC-6) value test of the pack; a check never nests another
/// composite check. A refusal names the member entry.
fn validate_check_members(targets: &HashMap<String, Value>, bundles: &[Bundle]) -> CliOutcome<()> {
    for bundle in bundles {
        for (index, check) in array_field(&bundle.data, "checks").iter().enumerate() {
            let (mode, composite) = composite_target(check)?;
            for (member_index, member) in array_field(&composite, "members").iter().enumerate() {
                let kind = member
                    .as_str()
                    .and_then(|member| targets.get(member))
                    .and_then(|target| target.get("type"))
                    .and_then(Value::as_str);
                let detail = match kind {
                    Some(
                        "template" | "color" | "color_digest" | "color_share" | "ocr" | "nn"
                        | "value_test",
                    ) => {
                        continue;
                    }
                    Some("composite") => "a check member cannot be another check".to_string(),
                    Some(kind) => format!("a check member cannot be a {kind} target"),
                    None => format!("check member {member} is not a recognition target"),
                };
                return Err(declarations::task_declaration_error(
                    bundle,
                    &format!("/checks/{index}/{mode}/{member_index}"),
                    actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    &detail,
                ));
            }
        }
    }
    Ok(())
}

/// The pack's `candidate_layouts` (`contracts/selection-graph.md`, section Candidate layouts),
/// derived from the declaring tasks in declaration order. The page becomes the full page-set
/// ID `<game>/<page>` that the load-site check compares exactly, and it must be a page the
/// declaring task itself declares, so every build of that task holds it. Each slot target is
/// a target of the derived pack that can be evaluated, and a `measure_milli` feature never
/// reads a composite. A feature's own target, read at an offset, is a template, color,
/// color_digest or OCR target (an `nn`, composite or color share feature cannot move), and a
/// `repeated_anchor` layout's anchor is a template. Workflow #404 FS-2: an `anchor_milli`
/// feature belongs to a `repeated_anchor` layout and reads no target. As for OCR targets, the
/// same layout ID with an identical derived definition is kept once; any other reuse of the ID
/// is refused at the reusing entry.
fn derive_candidate_layouts(
    targets: &HashMap<String, Value>,
    bundles: &[Bundle],
    game: &str,
) -> CliOutcome<Vec<Value>> {
    let mut layouts = Vec::<Value>::new();
    for bundle in bundles {
        let declared = array_field(&bundle.data, "candidate_layouts");
        if declared.is_empty() {
            continue;
        }
        // The pages `build_pages` derives from this task alone.
        let mut pages = selected_available_page_ids(game, std::slice::from_ref(bundle))?;
        for page in declared_scheduling_outcome_page_ids(bundle)? {
            insert_selected_page_id(game, &page, &mut pages);
        }
        for (index, layout) in declared.iter().enumerate() {
            let refuse = |field: &str, detail: &str| {
                declarations::task_declaration_error(
                    bundle,
                    &format!("/candidate_layouts/{index}/{field}"),
                    actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    detail,
                )
            };
            let id = required_string(layout, "id")?;
            let page_id = normalize_page_rule_id(game, &required_string(layout, "page_id")?);
            if !pages.contains(&page_id) {
                return Err(refuse(
                    "page_id",
                    &format!(
                        "candidate layout '{id}' names page '{page_id}', which this task does not declare"
                    ),
                ));
            }
            let anchored = required_string(layout, "kind")? == "repeated_anchor";
            let mut features = Vec::new();
            let mut values = HashMap::new();
            for (feature_index, feature) in array_field(layout, "features").iter().enumerate() {
                let name = required_string(feature, "name")?;
                let value = required_string(feature, "value")?;
                // Workflow #404 FS-2: an `anchor_milli` feature derives as `{name, value}`: the
                // score of a `repeated_anchor` instance's own anchor match, with no target.
                if value == "anchor_milli" {
                    if !anchored {
                        return Err(refuse(
                            &format!("features/{feature_index}/value"),
                            "an anchor_milli feature needs a repeated_anchor layout's anchor",
                        ));
                    }
                    if feature.get("target").is_some() {
                        return Err(refuse(
                            &format!("features/{feature_index}/target"),
                            "an anchor_milli feature reads no target",
                        ));
                    }
                }
                values.insert(name.clone(), value.clone());
                let mut generated = ordered_object([
                    ("name", Value::String(name)),
                    ("value", Value::String(value)),
                ]);
                if let Some(target) = feature.get("target") {
                    let target_id = target.as_str().ok_or_else(|| {
                        CliError::package_invalid(
                            "candidate layout feature target must be a string",
                        )
                    })?;
                    match targets
                        .get(target_id)
                        .and_then(|target| target.get("type"))
                        .and_then(Value::as_str)
                    {
                        Some("template" | "color" | "color_digest" | "ocr") => {}
                        Some(kind) => {
                            return Err(refuse(
                                &format!("features/{feature_index}/target"),
                                &format!(
                                    "a feature read at an offset cannot read the {kind} target '{target_id}'"
                                ),
                            ));
                        }
                        None => {
                            return Err(refuse(
                                &format!("features/{feature_index}/target"),
                                &format!(
                                    "target '{target_id}' is not a recognition target of the pack"
                                ),
                            ));
                        }
                    }
                    generated["target"] = target.clone();
                    generated["offset"] = required_field(feature, "offset")?.clone();
                }
                // Workflow #503 LIST-B: where a picture identity's pool is scored.
                if let Some(region) = feature.get("region") {
                    generated["region"] = canonical_ocr_rect(region, "candidate feature region")?;
                }
                for key in ["identity", "consensus", "integer"] {
                    if let Some(value) = feature.get(key) {
                        generated[key] = value.clone();
                    }
                }
                features.push(generated);
            }
            if anchored {
                let anchor = required_string(layout, "anchor")?;
                if targets
                    .get(&anchor)
                    .and_then(|target| target.get("type"))
                    .and_then(Value::as_str)
                    != Some("template")
                {
                    return Err(refuse(
                        "anchor",
                        &format!("anchor '{anchor}' is not a template target of the pack"),
                    ));
                }
                let mut derived = ordered_object([
                    ("id", Value::String(id.clone())),
                    ("page_id", Value::String(page_id)),
                    ("kind", required_field(layout, "kind")?.clone()),
                    ("anchor", Value::String(anchor)),
                    (
                        "max_instances",
                        required_field(layout, "max_instances")?.clone(),
                    ),
                    ("order", required_field(layout, "order")?.clone()),
                ]);
                // Since 0.12.206 the suppression of its instance rectangles too, as declared, beside
                // that of its anchor matches.
                for key in ["suppress_iou_milli", "instance_suppress_iou_milli"] {
                    if let Some(value) = layout.get(key) {
                        derived[key] = value.clone();
                    }
                }
                for (key, label) in [
                    ("instance_rect", "candidate instance rect"),
                    ("click", "candidate instance click"),
                ] {
                    derived[key] = canonical_ocr_rect(required_field(layout, key)?, label)?;
                }
                if let Some(band) = layout.get("readable_band") {
                    derived["readable_band"] = canonical_ocr_rect(band, "candidate readable band")?;
                }
                derived["features"] = Value::Array(features);
                for key in ["unknown_identity", "sample_interval_ms"] {
                    if let Some(value) = layout.get(key) {
                        derived[key] = value.clone();
                    }
                }
                // Workflow #463 SEL-2L: the shared read, last, as a `fixed_slots` layout's.
                if let Some(shared) = derived_shared_ocr(layout)? {
                    derived["shared_ocr"] = shared;
                }
                // Workflow #503 LIST-B: the pools of its picture identity features, as declared,
                // after the shared read; each entry's target a template of the pack.
                if let Some(pools) = layout.get("identity_templates") {
                    for template in pools
                        .as_object()
                        .into_iter()
                        .flat_map(|pools| pools.values())
                        .flat_map(|pool| pool.as_array().into_iter().flatten())
                    {
                        let target = required_string(template, "target_id")?;
                        if targets
                            .get(&target)
                            .and_then(|target| target["type"].as_str())
                            != Some("template")
                        {
                            return Err(refuse(
                                "identity_templates",
                                &format!("picture target '{target}' is not a declared template"),
                            ));
                        }
                    }
                    derived["identity_templates"] = pools.clone();
                }
                // Workflow #503 LIST-D: the layout's own budget of evaluations, as declared, last.
                if let Some(evaluations) = layout.get("provider_evaluations") {
                    derived["provider_evaluations"] = evaluations.clone();
                }
                // Workflow #522 S4e: the layout's display anchor, as declared, after it.
                let derived = with_display_anchor(layout, derived);
                keep_candidate_layout(&mut layouts, derived, &id, refuse)?;
                continue;
            }
            let mut slots = Vec::new();
            for (slot_index, slot) in array_field(layout, "slots").iter().enumerate() {
                let declared_targets =
                    required_field(slot, "targets")?
                        .as_object()
                        .ok_or_else(|| {
                            CliError::package_invalid(
                                "candidate layout slot targets must be an object",
                            )
                        })?;
                let mut slot_targets = Map::new();
                for (name, target_id) in declared_targets {
                    let field = format!(
                        "slots/{slot_index}/targets/{}",
                        name.replace('~', "~0").replace('/', "~1")
                    );
                    let target_id = target_id.as_str().ok_or_else(|| {
                        CliError::package_invalid("candidate layout slot target must be a string")
                    })?;
                    let kind = targets
                        .get(target_id)
                        .and_then(|target| target.get("type"))
                        .and_then(Value::as_str);
                    let detail = match (kind, values.get(name).map(String::as_str)) {
                        (_, None) => {
                            format!("'{name}' is not a feature of candidate layout '{id}'")
                        }
                        (
                            Some(
                                "template" | "color" | "color_digest" | "color_share" | "ocr"
                                | "nn",
                            ),
                            _,
                        )
                        | (Some("composite"), Some("passed")) => {
                            slot_targets.insert(name.clone(), Value::String(target_id.to_owned()));
                            continue;
                        }
                        (Some("composite"), _) => format!(
                            "check '{target_id}' has no measure; a feature that reads a check is 'passed'"
                        ),
                        (Some(kind), _) => {
                            format!(
                                "a candidate feature cannot read the {kind} target '{target_id}'"
                            )
                        }
                        (None, _) => {
                            format!("target '{target_id}' is not a recognition target of the pack")
                        }
                    };
                    return Err(refuse(&field, &detail));
                }
                let mut generated = ordered_object([
                    (
                        "rect",
                        canonical_ocr_rect(required_field(slot, "rect")?, "candidate slot rect")?,
                    ),
                    (
                        "click",
                        canonical_ocr_rect(required_field(slot, "click")?, "candidate slot click")?,
                    ),
                    ("targets", Value::Object(slot_targets)),
                ]);
                if let Some(pools) = slot.get("identity_templates") {
                    for template in pools
                        .as_object()
                        .into_iter()
                        .flat_map(|pools| pools.values())
                        .flat_map(|pool| pool.as_array().into_iter().flatten())
                    {
                        let target = required_string(template, "target_id")?;
                        if targets
                            .get(&target)
                            .and_then(|target| target["type"].as_str())
                            != Some("template")
                        {
                            return Err(refuse(
                                &format!("slots/{slot_index}/identity_templates"),
                                &format!("icon target '{target}' is not a declared template"),
                            ));
                        }
                    }
                    generated["identity_templates"] = pools.clone();
                }
                slots.push(generated);
            }
            let mut derived = ordered_object([
                ("id", Value::String(id.clone())),
                ("page_id", Value::String(page_id)),
                ("kind", required_field(layout, "kind")?.clone()),
                ("features", Value::Array(features)),
                ("slots", Value::Array(slots)),
            ]);
            for key in ["unknown_identity", "sample_interval_ms"] {
                if let Some(value) = layout.get(key) {
                    derived[key] = value.clone();
                }
            }
            // Workflow #396 REC-8: the shared read with its region in the pack's form.
            if let Some(shared) = derived_shared_ocr(layout)? {
                derived["shared_ocr"] = shared;
            }
            // Workflow #503 LIST-D: the layout's own budget of evaluations, as declared, last.
            if let Some(evaluations) = layout.get("provider_evaluations") {
                derived["provider_evaluations"] = evaluations.clone();
            }
            // Workflow #522 S4e: the layout's display anchor, as declared, after it.
            let derived = with_display_anchor(layout, derived);
            keep_candidate_layout(&mut layouts, derived, &id, refuse)?;
        }
    }
    Ok(layouts)
}

/// Workflow #396 REC-8: a source layout's shared read as the pack writes it, its region in the
/// pack's form (a rectangle or `full_frame`) and its other members as declared, in the order of
/// the contract's example; `None` for a layout without one. Workflow #463 SEL-2L: of a layout of
/// either kind.
fn derived_shared_ocr(layout: &Value) -> CliOutcome<Option<Value>> {
    let Some(shared) = layout.get("shared_ocr") else {
        return Ok(None);
    };
    let mut generated = ordered_object([(
        "region",
        ocr_region_to_pack(required_field(shared, "region")?)?,
    )]);
    for key in [
        "languages",
        "timeout_ms",
        "model_ref",
        "model_sha256",
        "blocks",
    ] {
        generated[key] = required_field(shared, key)?.clone();
    }
    if let Some(line_merge) = shared.get("line_merge") {
        generated["line_merge"] = line_merge.clone();
    }
    // Workflow #428 CFL-2: the read's chain, as declared.
    if let Some(preprocess) = shared.get("preprocess") {
        generated["preprocess"] = preprocess.clone();
    }
    // Workflow #463 SEL-GRID G2: the lines of the read's name boxes, as declared, last; a read
    // without them derives what it derived.
    if let Some(lines) = shared.get("lines") {
        generated["lines"] = lines.clone();
    }
    Ok(Some(generated))
}

/// Keeps one derived candidate layout: the same ID with an identical definition once, any other
/// reuse of the ID refused at the reusing entry.
fn keep_candidate_layout(
    layouts: &mut Vec<Value>,
    derived: Value,
    id: &str,
    refuse: impl Fn(&str, &str) -> CliError,
) -> CliOutcome<()> {
    match layouts
        .iter()
        .find(|existing| existing["id"] == derived["id"])
    {
        Some(existing) if existing == &derived => {}
        Some(_) => {
            return Err(refuse(
                "id",
                &format!("candidate layout id '{id}' conflicts with an earlier candidate layout"),
            ));
        }
        None => layouts.push(derived),
    }
    Ok(())
}

/// `0.7` when a target uses a construct of pack schema `0.7` or a candidate layout is declared;
/// otherwise the unchanged `0.6`.
fn pack_schema_version(targets: &[Value], candidate_layouts: &[Value]) -> &'static str {
    let uses_0_7 = !candidate_layouts.is_empty()
        || targets.iter().any(|target| {
            matches!(
                target.get("type").and_then(Value::as_str),
                Some("composite" | "color_digest" | "color_share" | "value_test")
            ) || target.get("max_distance").is_some()
                || target.pointer("/color_check/max_distance").is_some()
                // Workflow #411 B3.
                || target.get("alternatives").is_some()
                || target.pointer("/color_check/alternatives").is_some()
                || target.get("locate").is_some()
                || target.get("unique").is_some()
                || target.get("mask").is_some()
                || target.get("scales").is_some()
                // Workflow #411 B13.
                || target.get("luma_floor").is_some()
                // Workflow #428 CFL-2.
                || target.get("preprocess").is_some()
        });
    if uses_0_7 {
        PACK_SCHEMA_0_7
    } else {
        OUTPUT_SCHEMA_VERSION
    }
}

fn ocr_target_declarations(bundle: &Bundle) -> CliOutcome<&[Value]> {
    let Some(value) = bundle.data.get("ocr_targets") else {
        return Ok(&[]);
    };
    if !bundle.task_schema_at_least(TaskSchema::V0_6) {
        return Err(CliError::package_invalid(format!(
            "{}: ocr_targets requires schema_version '0.6' or '0.7'",
            bundle.task_json_path().display()
        )));
    }
    value.as_array().map(Vec::as_slice).ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: ocr_targets must be an array",
            bundle.task_json_path().display()
        ))
    })
}

fn ocr_target_to_pack(source: &Value) -> CliOutcome<Value> {
    let source = require_exact_object(
        source,
        &[
            "id",
            "region",
            "languages",
            "timeout_ms",
            "match_mode",
            "expected",
            "case_sensitive",
            "minimum_confidence",
            "model_ref",
            "model_sha256",
            "click",
            "locate",
            "unique",
            "preprocess",
            // Workflow #522 S4b.
            actingcommand_contract::DISPLAY_ANCHOR_MEMBER,
            // Workflow #522 S4d.
            actingcommand_contract::CLICK_DISPLAY_ANCHOR_MEMBER,
        ],
        "ocr_targets entry",
    )?;
    let id = source
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| CliError::package_invalid("ocr_targets entry missing string field id"))?;
    let mut target = ordered_map([
        ("type", Value::String("ocr".to_string())),
        ("id", Value::String(id.to_string())),
        (
            "region",
            ocr_region_to_pack(required_map_field(source, "region")?)?,
        ),
        (
            "languages",
            required_map_field(source, "languages")?.clone(),
        ),
        (
            "timeout_ms",
            required_map_field(source, "timeout_ms")?.clone(),
        ),
        (
            "match_mode",
            required_map_field(source, "match_mode")?.clone(),
        ),
        ("expected", required_map_field(source, "expected")?.clone()),
        (
            "case_sensitive",
            required_map_field(source, "case_sensitive")?.clone(),
        ),
        (
            "minimum_confidence",
            required_map_field(source, "minimum_confidence")?.clone(),
        ),
        (
            "model_ref",
            required_map_field(source, "model_ref")?.clone(),
        ),
        (
            "model_sha256",
            required_map_field(source, "model_sha256")?.clone(),
        ),
    ]);
    if let Some(click) = source.get("click").filter(|value| !value.is_null()) {
        target.insert(
            "click".to_string(),
            canonical_ocr_rect(click, "ocr_targets entry click")?,
        );
    }
    // Workflow #396 REC-1: `locate` passes to the pack as declared (pack schema `0.7`).
    if let Some(locate) = source.get("locate") {
        target.insert("locate".to_string(), locate.clone());
    }
    // Workflow #396 REC-2: `unique` passes to the pack as declared (pack schema `0.7`).
    if let Some(unique) = source.get("unique") {
        target.insert("unique".to_string(), unique.clone());
    }
    // Workflow #428 CFL-2: `preprocess` passes to the pack as declared (pack schema `0.7`); a
    // target without it derives the same bytes as before.
    if let Some(preprocess) = source.get("preprocess") {
        target.insert("preprocess".to_string(), preprocess.clone());
    }
    // Workflow #522 S4b: `display_anchor` passes to the pack as declared.
    if let Some(anchor) = source.get(actingcommand_contract::DISPLAY_ANCHOR_MEMBER) {
        target.insert(
            actingcommand_contract::DISPLAY_ANCHOR_MEMBER.to_string(),
            anchor.clone(),
        );
    }
    // Workflow #522 S4d: and so does `click_display_anchor`; a target without it derives the same
    // bytes as before.
    if let Some(anchor) = source.get(actingcommand_contract::CLICK_DISPLAY_ANCHOR_MEMBER) {
        target.insert(
            actingcommand_contract::CLICK_DISPLAY_ANCHOR_MEMBER.to_string(),
            anchor.clone(),
        );
    }
    Ok(Value::Object(target))
}

fn ocr_region_to_pack(region: &Value) -> CliOutcome<Value> {
    if region.get("mode").and_then(Value::as_str) == Some("template_relative") {
        let object = require_exact_object(
            region,
            &["mode", "anchor_target_id", "offset", "width", "height"],
            "template_relative region",
        )?;
        for field in ["anchor_target_id", "offset", "width", "height"] {
            required_map_field(object, field)?;
        }
        require_exact_object(&object["offset"], &["x", "y"], "template_relative offset")?;
        return Ok(region.clone());
    }
    // A region between two templates passes to the pack as declared, as `template_relative` does.
    if region.get("mode").and_then(Value::as_str) == Some("between_templates") {
        let object = require_exact_object(
            region,
            &["mode", "left", "right", "top", "height", "min_width"],
            "between_templates region",
        )?;
        for field in ["left", "right", "top", "height", "min_width"] {
            required_map_field(object, field)?;
        }
        for side in ["left", "right"] {
            require_exact_object(
                &object[side],
                &["anchor_target_id", "inset"],
                "between_templates side",
            )?;
        }
        require_exact_object(&object["top"], &["from", "offset"], "between_templates top")?;
        return Ok(region.clone());
    }
    let region = require_exact_object(region, &["mode", "rect"], "ocr_targets entry region")?;
    let mode = region.get("mode").and_then(Value::as_str).ok_or_else(|| {
        CliError::package_invalid("ocr_targets entry region missing string field mode")
    })?;
    match mode {
        "full_frame" if region.len() == 1 => Ok(Value::String(FULL_FRAME_SENTINEL.to_string())),
        "full_frame" => Err(CliError::package_invalid(
            "ocr_targets entry full_frame region must not contain rect",
        )),
        "rect" if region.len() == 2 => canonical_ocr_rect(
            required_map_field(region, "rect")?,
            "ocr_targets entry region.rect",
        ),
        "rect" => Err(CliError::package_invalid(
            "ocr_targets entry rect region requires exactly mode and rect",
        )),
        other => Err(CliError::package_invalid(format!(
            "ocr_targets entry has unknown region mode '{other}'"
        ))),
    }
}

fn canonical_ocr_rect(value: &Value, label: &str) -> CliOutcome<Value> {
    let rect = require_exact_object(value, &["x", "y", "width", "height"], label)?;
    Ok(ordered_object([
        ("x", required_map_field(rect, "x")?.clone()),
        ("y", required_map_field(rect, "y")?.clone()),
        ("width", required_map_field(rect, "width")?.clone()),
        ("height", required_map_field(rect, "height")?.clone()),
    ]))
}

fn require_exact_object<'a>(
    value: &'a Value,
    allowed: &[&str],
    label: &str,
) -> CliOutcome<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .ok_or_else(|| CliError::package_invalid(format!("{label} must be an object")))?;
    if let Some(field) = object
        .keys()
        .find(|field| !allowed.contains(&field.as_str()))
    {
        return Err(CliError::package_invalid(format!(
            "{label} contains unsupported field '{field}'"
        )));
    }
    Ok(object)
}

pub fn validate_phases_bundle(bundle: &Bundle) -> CliOutcome<()> {
    let Some(value) = bundle.data.get("phases") else {
        return Ok(());
    };
    if !bundle.task_schema_at_least(TaskSchema::V0_9) {
        return Err(CliError::package_invalid(
            "phases require operation schema_version '0.9'",
        ));
    }
    let phases: Vec<actingcommand_contract::TaskPhase> = serde_json::from_value(value.clone())
        .map_err(|error| CliError::package_invalid(error.to_string()))?;
    let scheduling: SchedulingOutcomeDeclaration =
        serde_json::from_value(bundle.data["scheduling_outcome"].clone())
            .map_err(|error| CliError::package_invalid(error.to_string()))?;
    let mut operations = Vec::new();
    for operation in array_field(&bundle.data, "operations") {
        operations.push(actingcommand_contract::TaskPhaseOperation {
            id: operation["id"]
                .as_str()
                .ok_or_else(|| CliError::package_invalid("phase operation id missing"))?,
            from: operation["from"]
                .as_str()
                .ok_or_else(|| CliError::package_invalid("phase operation from missing"))?,
            destinations: operation_destination_page_ids(bundle, operation)?,
            retryable: operation
                .get("retryable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            // Workflow #390 EXEC-1: a candidate the page's next one may run instead of (a `when`,
            // or `on_guard_refused: next_candidate`; #411 B22: its keyed form ends the run).
            may_be_passed_over: operation.get("when").is_some_and(|value| !value.is_null())
                || operation
                    .get("on_guard_refused")
                    .and_then(Value::as_str)
                    .is_some(),
            // Workflow #308 SEL-L4b (S0 §1.4 (c)): a select step that may end the run empty.
            on_empty_key: operation
                .pointer("/select/on_empty/outcome_key")
                .and_then(Value::as_str),
            // Workflow #482 K1-S2: and its second key, an uncertain end on the same page.
            on_empty_passed_over_key: operation
                .pointer("/select/on_empty/passed_over_key")
                .and_then(Value::as_str),
            // #411 B16 part 1: a per-run cap; a keyed `on_max_runs` may end the run.
            max_runs: operation
                .get("max_runs")
                .and_then(Value::as_u64)
                .and_then(|limit| u32::try_from(limit).ok())
                .map(move |limit| actingcommand_contract::TaskPhaseRunCap {
                    limit,
                    outcome_key: operation
                        .pointer("/on_max_runs/outcome_key")
                        .and_then(Value::as_str),
                }),
            // #411 B22: a keyed `on_guard_refused` may end the run.
            on_guard_refused_key: operation
                .pointer("/on_guard_refused/outcome_key")
                .and_then(Value::as_str),
            // #411 B36/B19 (A35-S3): a wait step's `on_timeout` may end the run, still busy.
            on_timeout_key: operation
                .pointer("/wait/on_timeout")
                .and_then(Value::as_str),
        });
    }
    let game = bundle.data["game"].as_str().unwrap_or_default();
    // Workflow #373 NAV-3b: each page of an entry page set starts the one stage it is mapped to;
    // a single entry page starts the first stage.
    let entries = match &bundle.data["entry_page"] {
        Value::Array(_) => {
            let pages = entry_page_ids(bundle);
            let declared = pages
                .iter()
                .map(|page| (*page).to_owned())
                .collect::<Vec<_>>();
            let refused = |problem: actingcommand_contract::EntryProblem| {
                CliError::package_invalid(format!("entry_problem={problem}"))
            };
            if declared.len() != bundle.data["entry_page"].as_array().map_or(0, Vec::len) {
                return Err(CliError::package_invalid(
                    "entry_page entries must be strings",
                ));
            }
            actingcommand_contract::validate_entry_page_set(game, &declared).map_err(refused)?;
            // #411 A17: a refused stage start names the page and, when more than one stage
            // starts it, those stages, as the Runtime's admission refusal does.
            let refused_start = |problem: actingcommand_contract::EntryProblem, page: &str| {
                let starts =
                    actingcommand_contract::phase_entry_starts(game, page, &phases, &operations);
                CliError::package_invalid(match problem {
                    actingcommand_contract::EntryProblem::PhaseStartAmbiguous => format!(
                        "entry_problem={problem} page_id={page} phase_ids={}",
                        starts
                            .iter()
                            .map(|index| phases[*index].id.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    _ => format!("entry_problem={problem} page_id={page}"),
                })
            };
            pages
                .into_iter()
                .map(|page| {
                    actingcommand_contract::phase_entry_start(game, page, &phases, &operations)
                        .map(|phase| actingcommand_contract::TaskPhaseEntry { phase, page })
                        .map_err(|problem| refused_start(problem, page))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
        value => vec![actingcommand_contract::TaskPhaseEntry {
            phase: 0,
            page: value.as_str().unwrap_or_default(),
        }],
    };
    // #411 A20: a located refusal names the refused member with the detail of the Runtime's
    // admission refusal; any other refusal stays its bare code.
    let refused = |refusal: actingcommand_contract::TaskPhaseRefusal| {
        CliError::package_invalid(match &refusal.location {
            Some(location) => format!("{}: {}", refusal.code.as_str(), location.detail()),
            None => refusal.code.as_str().to_owned(),
        })
    };
    // #411 B5: no stage's end page is an error page.
    let error_pages = array_field(&bundle.data, "error_pages")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    actingcommand_contract::validate_phase_end_pages_located(game, &phases, &error_pages)
        .map_err(refused)?;
    actingcommand_contract::validate_phased_route_located(
        game,
        &entries,
        &phases,
        &declared_terminal_page_ids(bundle)?.unwrap_or_default(),
        &operations,
        &scheduling,
    )
    .map_err(refused)
}

/// The pages a task's `entry_page` names: one page, or each page of an entry page set
/// (Workflow #373 NAV-3b).
fn entry_page_ids(bundle: &Bundle) -> Vec<&str> {
    match bundle.data.get("entry_page") {
        Some(Value::String(page)) => vec![page.as_str()],
        Some(Value::Array(pages)) => pages.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// Cross-references of operation `resource_readings` (`contracts/resource-readings.md`). The
/// declaration gate has already checked each entry; this adds the pages and targets it names:
/// a reading's page is a page the task declares (Workflow #384 D2-S2: any page, not only a
/// terminal one) and its target is one of the task's own `ocr_targets`, which a page gate may
/// also name (Workflow #396 REC-6). Each error names the entry's field pointer.
fn validate_resource_readings_bundle(bundle: &Bundle, game: &str, errors: &mut Vec<String>) {
    let Some(value) = bundle.data.get("resource_readings") else {
        return;
    };
    let path = bundle.task_json_path();
    let readings: Vec<actingcommand_contract::ResourceReadingDeclaration> =
        match serde_json::from_value(value.clone()) {
            Ok(readings) => readings,
            Err(error) => {
                errors.push(format!(
                    "{}: /resource_readings is invalid: {error}",
                    path.display()
                ));
                return;
            }
        };
    // Workflow #384 D2-S2 (D2 model §3.2): a mark may stand on any page the task declares. An
    // invalid page declaration is reported by its own check.
    let Ok(task_pages) = declared_task_page_ids(bundle, game) else {
        return;
    };
    let targets = match ocr_target_declarations(bundle) {
        Ok(targets) => targets,
        Err(error) => {
            errors.push(error.message);
            return;
        }
    };
    for (index, reading) in readings.iter().enumerate() {
        if !task_pages.contains(&normalize_page_rule_id(game, &reading.page_id)) {
            errors.push(format!(
                "{}: /resource_readings/{index}/page_id '{}' is not a page the task declares",
                path.display(),
                reading.page_id
            ));
        }
        let declared = targets
            .iter()
            .filter(|target| {
                target.get("id").and_then(Value::as_str) == Some(reading.target_id.as_str())
            })
            .count();
        if declared != 1 {
            errors.push(format!(
                "{}: /resource_readings/{index}/target_id '{}' is not one declared ocr_targets entry",
                path.display(),
                reading.target_id
            ));
        }
    }
}

/// Workflow #384 D2-S3: the cross-reference of operation `resource_adjustments`. The declaration
/// gate has already checked each entry, its operation and its reading mark; this adds the
/// amount's target, one of the task's own `ocr_targets`. Each error names the entry's field
/// pointer.
fn validate_resource_adjustments_bundle(bundle: &Bundle, errors: &mut Vec<String>) {
    let Some(value) = bundle.data.get("resource_adjustments") else {
        return;
    };
    let path = bundle.task_json_path();
    let adjustments: Vec<actingcommand_contract::ResourceAdjustmentDeclaration> =
        match serde_json::from_value(value.clone()) {
            Ok(adjustments) => adjustments,
            Err(error) => {
                errors.push(format!(
                    "{}: /resource_adjustments is invalid: {error}",
                    path.display()
                ));
                return;
            }
        };
    let targets = match ocr_target_declarations(bundle) {
        Ok(targets) => targets,
        Err(error) => {
            errors.push(error.message);
            return;
        }
    };
    for (index, adjustment) in adjustments.iter().enumerate() {
        let Some(amount) = &adjustment.amount else {
            continue;
        };
        let declared = targets
            .iter()
            .filter(|target| {
                target.get("id").and_then(Value::as_str) == Some(amount.target_id.as_str())
            })
            .count();
        if declared != 1 {
            errors.push(format!(
                "{}: /resource_adjustments/{index}/amount/target_id '{}' is not one declared ocr_targets entry",
                path.display(),
                amount.target_id
            ));
        }
    }
}

/// Workflow #384 D2-S2: every page a task declares, normalized: its entry, target, error and
/// scheduling outcome pages and each page its operations leave, reach or pass through.
fn declared_task_page_ids(bundle: &Bundle, game: &str) -> CliOutcome<BTreeSet<String>> {
    let mut pages = BTreeSet::new();
    for page in entry_page_ids(bundle) {
        pages.insert(normalize_page_rule_id(game, page));
    }
    for page in declared_terminal_page_ids(bundle)?.into_iter().flatten() {
        pages.insert(normalize_page_rule_id(game, &page));
    }
    for page in declared_error_page_ids(bundle)? {
        pages.insert(normalize_page_rule_id(game, page));
    }
    for page in declared_scheduling_outcome_page_ids(bundle)? {
        pages.insert(normalize_page_rule_id(game, &page));
    }
    for operation in array_field(&bundle.data, "operations") {
        if let Some(page) = operation.get("from").and_then(Value::as_str) {
            pages.insert(normalize_page_rule_id(game, page));
        }
        for page in operation_destination_page_ids(bundle, operation)? {
            pages.insert(normalize_page_rule_id(game, &page));
        }
        if let Some(page) = operation_transition_page_id(operation) {
            pages.insert(normalize_page_rule_id(game, page));
        }
        // #411 B36/B19 (A35-S3): a confirmation's wait page; Workflow #407 LOAD-2: and each page
        // its loading adds.
        for page in operation_wait_page_id(operation)
            .into_iter()
            .chain(operation_loading_page_ids(operation))
        {
            pages.insert(normalize_page_rule_id(game, page));
        }
    }
    Ok(pages)
}

fn validate_task_timeout_bundle(bundle: &Bundle) -> CliOutcome<Option<u64>> {
    let Some(value) = bundle.data.get("timeout_ms") else {
        return Ok(None);
    };
    if !bundle.task_schema_at_least(TaskSchema::V0_7) {
        return Err(CliError::package_invalid(format!(
            "{}: timeout_ms requires schema_version '0.7'",
            bundle.task_json_path().display()
        )));
    }
    value
        .as_u64()
        .filter(|timeout_ms| (1..=MAX_TASK_TIMEOUT_MS).contains(timeout_ms))
        .map(Some)
        .ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: timeout_ms must be an integer in 1..={MAX_TASK_TIMEOUT_MS}",
                bundle.task_json_path().display()
            ))
        })
}

fn validate_task_max_steps_bundle(bundle: &Bundle) -> CliOutcome<Option<u32>> {
    let Some(value) = bundle.data.get("max_steps") else {
        return Ok(None);
    };
    if !bundle.task_schema_at_least(TaskSchema::V0_7) {
        return Err(CliError::package_invalid(format!(
            "{}: max_steps requires schema_version '0.7'",
            bundle.task_json_path().display()
        )));
    }
    let max_steps = value
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| (1..=MAX_TASK_STEPS).contains(value))
        .ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: max_steps must be an integer in 1..={MAX_TASK_STEPS}",
                bundle.task_json_path().display()
            ))
        })?;
    if let Some(stability) = bundle
        .data
        .get("stability_termination")
        .filter(|value| !value.is_null())
    {
        let stability_max_steps = stability
            .get("max_steps")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| {
                CliError::package_invalid(format!(
                    "{}: stability_termination max_steps is invalid",
                    bundle.task_json_path().display()
                ))
            })?;
        if stability_max_steps != max_steps {
            return Err(CliError::package_invalid(format!(
                "{}: max_steps must match stability_termination max_steps",
                bundle.task_json_path().display()
            )));
        }
    }
    Ok(Some(max_steps))
}

fn post_admission_ocr_page_ids(declaration: &Map<String, Value>) -> CliOutcome<Vec<&str>> {
    match (declaration.get("page_id"), declaration.get("page_ids")) {
        (Some(page_id), None) => page_id
            .as_str()
            .filter(|page_id| !page_id.trim().is_empty())
            .map(|page_id| vec![page_id])
            .ok_or_else(|| {
                CliError::package_invalid("post_admission_ocr.page_id must be a non-empty string")
            }),
        (None, Some(page_ids)) => {
            let page_ids = page_ids.as_array().ok_or_else(|| {
                CliError::package_invalid("post_admission_ocr.page_ids must be an array")
            })?;
            if page_ids.len() != 2
                && !(declaration.get("mode").and_then(Value::as_str) == Some("fields_v1")
                    && page_ids.len() == 1)
            {
                return Err(CliError::package_invalid(
                    "post_admission_ocr.page_ids must contain exactly two entries",
                ));
            }
            let mut unique = BTreeSet::new();
            let mut ordered = Vec::with_capacity(page_ids.len());
            for page_id in page_ids {
                let page_id = page_id
                    .as_str()
                    .filter(|page_id| !page_id.trim().is_empty())
                    .ok_or_else(|| {
                        CliError::package_invalid(
                            "post_admission_ocr.page_ids entries must be non-empty strings",
                        )
                    })?;
                if !unique.insert(page_id) {
                    return Err(CliError::package_invalid(format!(
                        "post_admission_ocr.page_ids contains duplicate '{page_id}'"
                    )));
                }
                ordered.push(page_id);
            }
            Ok(ordered)
        }
        _ => Err(CliError::package_invalid(
            "post_admission_ocr requires exactly one of page_id or page_ids",
        )),
    }
}

fn post_admission_ocr_target_ids(declaration: &Map<String, Value>) -> CliOutcome<Vec<&str>> {
    match (declaration.get("target_id"), declaration.get("target_ids")) {
        (Some(target_id), None) => target_id
            .as_str()
            .filter(|target_id| !target_id.trim().is_empty())
            .map(|target_id| vec![target_id])
            .ok_or_else(|| {
                CliError::package_invalid("post_admission_ocr.target_id must be a non-empty string")
            }),
        (None, Some(target_ids)) => {
            let target_ids = target_ids.as_array().ok_or_else(|| {
                CliError::package_invalid("post_admission_ocr.target_ids must be an array")
            })?;
            if target_ids.is_empty() || target_ids.len() > MAX_POST_ADMISSION_OCR_TARGETS {
                return Err(CliError::package_invalid(format!(
                    "post_admission_ocr.target_ids must contain 1..={MAX_POST_ADMISSION_OCR_TARGETS} entries"
                )));
            }
            let mut unique = BTreeSet::new();
            let mut ordered = Vec::with_capacity(target_ids.len());
            for target_id in target_ids {
                let target_id = target_id
                    .as_str()
                    .filter(|target_id| !target_id.trim().is_empty())
                    .ok_or_else(|| {
                        CliError::package_invalid(
                            "post_admission_ocr.target_ids entries must be non-empty strings",
                        )
                    })?;
                if !unique.insert(target_id) {
                    return Err(CliError::package_invalid(format!(
                        "post_admission_ocr.target_ids contains duplicate '{target_id}'"
                    )));
                }
                ordered.push(target_id);
            }
            Ok(ordered)
        }
        _ => Err(CliError::package_invalid(
            "post_admission_ocr requires exactly one of target_id or target_ids",
        )),
    }
}

fn validate_post_admission_ocr_target_region(
    bundle: &Bundle,
    target_id: &str,
    target: &Value,
) -> CliOutcome<()> {
    if target.pointer("/region/mode").and_then(Value::as_str) == Some("template_relative") {
        let region = ocr_region_to_pack(required_field(target, "region")?)?;
        let _: actingcommand_recognition_pack::PackRegion = serde_json::from_value(region.clone())
            .map_err(|error| {
                CliError::package_invalid(format!("invalid relative OCR region: {error}"))
            })?;
        for dimension in ["width", "height"] {
            let value = region[dimension].as_i64().ok_or_else(|| {
                CliError::package_invalid("relative OCR dimension must be an integer")
            })?;
            let bound = bundle.data["coordinate_space"][dimension]
                .as_u64()
                .ok_or_else(|| CliError::package_invalid("task coordinate_space is invalid"))?;
            if value <= 0 || value as u64 > bound {
                return Err(CliError::package_invalid(
                    "relative OCR dimensions exceed coordinate space",
                ));
            }
        }
        // The complete generated pack validates direct template identity and assets.
        return Ok(());
    }
    // A region between two templates: its height and its least width within the coordinate
    // space; the complete generated pack validates its anchors.
    if target.pointer("/region/mode").and_then(Value::as_str) == Some("between_templates") {
        let region = ocr_region_to_pack(required_field(target, "region")?)?;
        let _: actingcommand_recognition_pack::PackRegion = serde_json::from_value(region.clone())
            .map_err(|error| {
                CliError::package_invalid(format!("invalid between_templates OCR region: {error}"))
            })?;
        for (field, dimension) in [("height", "height"), ("min_width", "width")] {
            let value = region[field].as_i64().ok_or_else(|| {
                CliError::package_invalid("between_templates OCR length must be an integer")
            })?;
            let bound = bundle.data["coordinate_space"][dimension]
                .as_u64()
                .ok_or_else(|| CliError::package_invalid("task coordinate_space is invalid"))?;
            if value <= 0 || value as u64 > bound {
                return Err(CliError::package_invalid(
                    "between_templates OCR lengths exceed coordinate space",
                ));
            }
        }
        return Ok(());
    }
    let region = require_exact_object(
        required_map_field(
            target.as_object().ok_or_else(|| {
                CliError::package_invalid(format!(
                    "post_admission_ocr target '{target_id}' must be an object"
                ))
            })?,
            "region",
        )?,
        &["mode", "rect"],
        "post_admission_ocr OCR target region",
    )?;
    let mode = region.get("mode").and_then(Value::as_str).ok_or_else(|| {
        CliError::package_invalid(format!(
            "post_admission_ocr target '{target_id}' region mode is invalid"
        ))
    })?;
    if mode == "full_frame" && region.len() == 1 {
        return Ok(());
    }
    if mode != "rect" || region.len() != 2 {
        return Err(CliError::package_invalid(format!(
            "post_admission_ocr target '{target_id}' region is invalid"
        )));
    }
    let rect = require_exact_object(
        required_map_field(region, "rect")?,
        &["x", "y", "width", "height"],
        "post_admission_ocr OCR target rect",
    )?;
    let coordinate_space = bundle
        .data
        .get("coordinate_space")
        .and_then(Value::as_object)
        .ok_or_else(|| CliError::package_invalid("task coordinate_space is invalid"))?;
    let bounded = |object: &Map<String, Value>, field: &str| -> CliOutcome<u64> {
        object.get(field).and_then(Value::as_u64).ok_or_else(|| {
            CliError::package_invalid(format!(
                "post_admission_ocr target '{target_id}' {field} must be a non-negative integer"
            ))
        })
    };
    let x = bounded(rect, "x")?;
    let y = bounded(rect, "y")?;
    let width = bounded(rect, "width")?;
    let height = bounded(rect, "height")?;
    let frame_width = coordinate_space
        .get("width")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| CliError::package_invalid("task coordinate_space width is invalid"))?;
    let frame_height = coordinate_space
        .get("height")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| CliError::package_invalid("task coordinate_space height is invalid"))?;
    if width == 0
        || height == 0
        || x.checked_add(width).is_none_or(|end| end > frame_width)
        || y.checked_add(height).is_none_or(|end| end > frame_height)
    {
        return Err(CliError::package_invalid(format!(
            "post_admission_ocr target '{target_id}' region exceeds the declared page bounds"
        )));
    }
    Ok(())
}

pub fn validate_post_admission_ocr_bundle(bundle: &Bundle, files: &ParseFiles) -> CliOutcome<()> {
    let schema = bundle
        .data
        .get("schema_version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let declaration = bundle.data.get("post_admission_ocr");
    // Workflow #428 OCR-SCALE-1: task schema 0.8 requires the fields declaration; task schema
    // 0.9 may make it, and then under the same checks.
    if TaskSchema::of(schema) == Some(TaskSchema::V0_9) && declaration.is_none() {
        return Ok(());
    }
    if bundle.task_schema_at_least(TaskSchema::V0_8) {
        let value = declaration.ok_or_else(|| {
            CliError::package_invalid(SharedCode::OcrFieldsDeclarationMissing.as_str())
        })?;
        validate_ocr_fields_mode_declaration(schema, value, bundle.data.get("scheduling_outcome"))?;
        let fields: OcrFieldsDeclaration = serde_json::from_value(value.clone())
            .map_err(|e| CliError::package_invalid(e.to_string()))?;
        let targets = ocr_target_declarations(bundle)?;
        let mut dictionary_bytes = 0_u64;
        for field in &fields.fields {
            let matching = targets
                .iter()
                .filter(|t| t.get("id").and_then(Value::as_str) == Some(&field.target_id))
                .collect::<Vec<_>>();
            let [target] = matching.as_slice() else {
                return Err(CliError::package_invalid(
                    PackContainmentCode::OcrFieldsTargetMissingOrDuplicate.as_str(),
                ));
            };
            validate_post_admission_ocr_target_region(bundle, &field.target_id, target)?;
            if let OcrFieldType::DictionaryEntry { dictionary } = &field.value {
                let path = bundle.dir.join(&dictionary.path);
                let size = files.length(&path).map_err(CliError::package_invalid)?;
                dictionary_bytes = dictionary_bytes.checked_add(size).ok_or_else(|| {
                    CliError::package_invalid(SharedCode::OcrFieldsDictionaryLimitExceeded.as_str())
                })?;
                if dictionary_bytes > fields.limits.max_total_bytes {
                    return Err(CliError::package_invalid(
                        SharedCode::OcrFieldsDictionaryLimitExceeded.as_str(),
                    ));
                }
                let bytes = files.read(&path).map_err(CliError::package_invalid)?;
                // Workflow #336 PKG-S2: a declared `sha256` is ignored; the bytes read must
                // still be the length the file had when it was measured.
                if bytes.len() as u64 != size {
                    return Err(CliError::package_invalid(
                        PackContainmentCode::OcrFieldsDictionaryHashMismatch.as_str(),
                    ));
                }
                let parsed: OcrFieldDictionary = serde_json::from_slice(bytes)
                    .map_err(|e| CliError::package_invalid(e.to_string()))?;
                parsed
                    .validate(&fields.limits)
                    .map_err(|code| CliError::package_invalid(code.as_str()))?;
            }
        }
        return Ok(());
    }
    match (TaskSchema::of(schema), declaration) {
        (Some(TaskSchema::V0_7), Some(Value::Null) | None) => {
            return Err(CliError::package_invalid(format!(
                "{}: schema 0.7 requires post_admission_ocr",
                bundle.task_json_path().display()
            )));
        }
        (Some(schema), Some(_)) if !matches!(schema, TaskSchema::V0_7 | TaskSchema::V0_8) => {
            return Err(CliError::package_invalid(format!(
                "{}: post_admission_ocr requires schema_version '0.7'",
                bundle.task_json_path().display()
            )));
        }
        (_, None) => return Ok(()),
        (_, Some(Value::Null)) => {
            return Err(CliError::package_invalid(format!(
                "{}: post_admission_ocr must not be null",
                bundle.task_json_path().display()
            )));
        }
        (_, Some(_)) => {}
    }
    let declaration = require_exact_object(
        declaration.expect("matched declaration"),
        &[
            "page_id",
            "page_ids",
            "target_id",
            "target_ids",
            "truth_set",
            "normalization",
            "comparison",
            "limits",
            "outcome_key",
        ],
        "post_admission_ocr",
    )?;
    let required_string = |field: &str| -> CliOutcome<&str> {
        declaration
            .get(field)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                CliError::package_invalid(format!(
                    "post_admission_ocr.{field} must be a non-empty string"
                ))
            })
    };
    post_admission_ocr_page_ids(declaration)?;
    let target_ids = post_admission_ocr_target_ids(declaration)?;
    let outcome_key = required_string("outcome_key")?;
    if required_string("normalization")? != "trim_lowercase_v1"
        || required_string("comparison")? != "exact_set_v1"
    {
        return Err(CliError::package_invalid(
            "post_admission_ocr uses an unsupported normalization or comparison",
        ));
    }
    let truth = require_exact_object(
        required_map_field(declaration, "truth_set")?,
        &["path", "sha256"],
        "post_admission_ocr.truth_set",
    )?;
    // Workflow #336 PKG-S2 (option 丙, D5): a `sha256` the truth set may still carry is
    // optional and ignored, whatever its value.
    let truth_path = truth
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| safe_task_local_resource_path(path))
        .ok_or_else(|| CliError::package_invalid("post_admission_ocr.truth_set.path is unsafe"))?;
    let limits = require_exact_object(
        required_map_field(declaration, "limits")?,
        &[
            "max_frames",
            "max_items",
            "max_string_bytes",
            "max_total_bytes",
            "max_truth_entries",
        ],
        "post_admission_ocr.limits",
    )?;
    let bounded = |field: &str, maximum: u64| -> CliOutcome<u64> {
        limits
            .get(field)
            .and_then(Value::as_u64)
            .filter(|value| *value > 0 && *value <= maximum)
            .ok_or_else(|| {
                CliError::package_invalid(format!(
                    "post_admission_ocr.limits.{field} must be in 1..={maximum}"
                ))
            })
    };
    bounded("max_frames", 256)?;
    bounded("max_items", 4_096)?;
    let max_string_bytes = bounded("max_string_bytes", 4_096)?;
    let max_total_bytes = bounded("max_total_bytes", 4 * 1024 * 1024)?;
    let max_truth_entries = bounded("max_truth_entries", 4_096)?;
    let declared_targets = ocr_target_declarations(bundle)?;
    for target_id in target_ids {
        let matching = declared_targets
            .iter()
            .filter(|target| target.get("id").and_then(Value::as_str) == Some(target_id))
            .collect::<Vec<_>>();
        let [target] = matching.as_slice() else {
            return Err(CliError::package_invalid(format!(
                "post_admission_ocr target '{target_id}' is not one declared OCR target"
            )));
        };
        validate_post_admission_ocr_target_region(bundle, target_id, target)?;
    }
    let scheduling: SchedulingOutcomeDeclaration =
        serde_json::from_value(bundle.data.get("scheduling_outcome").cloned().ok_or_else(
            || CliError::package_invalid("post_admission_ocr requires scheduling_outcome"),
        )?)
        .map_err(|_| {
            CliError::package_invalid("post_admission_ocr scheduling_outcome is invalid")
        })?;
    scheduling.validate().map_err(|_| {
        CliError::package_invalid("post_admission_ocr scheduling_outcome is invalid")
    })?;
    if scheduling
        .mappings()
        .iter()
        .filter(|mapping| mapping.outcome_key() == outcome_key)
        .count()
        != 1
    {
        return Err(CliError::package_invalid(format!(
            "post_admission_ocr outcome_key '{outcome_key}' is not one scheduling mapping"
        )));
    }
    let truth_bytes = files.read(&bundle.dir.join(truth_path)).map_err(|error| {
        CliError::package_invalid(format!(
            "failed to read post_admission_ocr truth set {}: {error}",
            bundle.dir.join(truth_path).display()
        ))
    })?;
    // Workflow #336 PKG-S2: a declared `sha256` is ignored; only the size bound applies to the
    // bytes.
    if u64::try_from(truth_bytes.len()).map_or(true, |size| size > max_total_bytes) {
        return Err(CliError::package_invalid(
            "post_admission_ocr truth set exceeds max_total_bytes",
        ));
    }
    let truth_json: Value = serde_json::from_slice(truth_bytes).map_err(|error| {
        CliError::package_invalid(format!(
            "post_admission_ocr truth set is invalid JSON: {error}"
        ))
    })?;
    let truth_object = require_exact_object(
        &truth_json,
        &["schema_version", "items", "aliases"],
        "post_admission_ocr truth set",
    )?;
    let schema_v2 = match (
        truth_object.get("schema_version").and_then(Value::as_str),
        truth_object.get("aliases"),
    ) {
        (Some("actingcommand.ocr-truth-set.v1"), None) => false,
        (Some("actingcommand.ocr-truth-set.v2"), None | Some(Value::Array(_))) => true,
        _ => {
            return Err(CliError::package_invalid(
                "post_admission_ocr truth set schema_version or aliases is invalid",
            ));
        }
    };
    let items = truth_object
        .get("items")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty() && items.len() as u64 <= max_truth_entries)
        .ok_or_else(|| CliError::package_invalid("post_admission_ocr truth items are invalid"))?;
    let mut normalized = BTreeSet::new();
    for item in items {
        let item = item.as_str().ok_or_else(|| {
            CliError::package_invalid("post_admission_ocr truth items must be strings")
        })?;
        let value = item.trim().to_lowercase();
        if item.len() as u64 > max_string_bytes
            || value.is_empty()
            || value.len() as u64 > max_string_bytes
            || !normalized.insert(value)
        {
            return Err(CliError::package_invalid(
                "post_admission_ocr truth items are empty, oversized, or duplicated",
            ));
        }
    }
    if schema_v2 {
        let aliases = truth_object
            .get("aliases")
            .map(|aliases| {
                aliases
                    .as_array()
                    .filter(|aliases| aliases.len() <= 1_024)
                    .ok_or_else(|| {
                        CliError::package_invalid(
                            "post_admission_ocr truth aliases must contain at most 1024 entries",
                        )
                    })
            })
            .transpose()?
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut observed_aliases = BTreeMap::new();
        for alias in aliases {
            let alias = require_exact_object(
                alias,
                &["observed", "canonical"],
                "post_admission_ocr truth alias",
            )?;
            let observed_raw = alias
                .get("observed")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    CliError::package_invalid("post_admission_ocr alias observed must be a string")
                })?;
            let canonical_raw =
                alias
                    .get("canonical")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        CliError::package_invalid(
                            "post_admission_ocr alias canonical must be a string",
                        )
                    })?;
            let observed = observed_raw.trim().to_lowercase();
            let canonical = canonical_raw.trim().to_lowercase();
            if observed_raw.len() as u64 > max_string_bytes
                || canonical_raw.len() as u64 > max_string_bytes
                || observed.is_empty()
                || canonical.is_empty()
                || observed.len() as u64 > max_string_bytes
                || canonical.len() as u64 > max_string_bytes
                || normalized.contains(&observed)
                || !normalized.contains(&canonical)
                || observed_aliases.insert(observed, canonical).is_some()
            {
                return Err(CliError::package_invalid(
                    "post_admission_ocr truth aliases are empty, duplicated, conflicting, oversized, or noncanonical",
                ));
            }
        }
    }
    Ok(())
}

fn safe_task_local_resource_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn required_map_field<'a>(object: &'a Map<String, Value>, field: &str) -> CliOutcome<&'a Value> {
    object
        .get(field)
        .ok_or_else(|| CliError::package_invalid(format!("missing field {field}")))
}

fn add_ocr_target(
    targets: &mut HashMap<String, Value>,
    order: &mut Vec<String>,
    id: String,
    target: Value,
) -> CliOutcome<()> {
    if let Some(existing) = targets.get(&id) {
        if existing == &target {
            return Ok(());
        }
        return Err(CliError::package_invalid(format!(
            "ocr target id '{id}' conflicts with an earlier recognition target"
        )));
    }
    targets.insert(id.clone(), target);
    order.push(id);
    Ok(())
}

fn validate_generated_ocr_targets(root: &Path, pack: &Value, files: &ParseFiles) -> CliOutcome<()> {
    let mut ocr_targets = array_field(pack, "targets")
        .iter()
        .filter(|target| target.get("type").and_then(Value::as_str) == Some("ocr"))
        .cloned()
        .collect::<Vec<_>>();
    if ocr_targets.is_empty() {
        return Ok(());
    }
    // A `template_relative` region's anchor, and both anchors of a region between two templates.
    let anchors = ocr_targets
        .iter()
        .flat_map(|target| {
            [
                "/region/anchor_target_id",
                "/region/left/anchor_target_id",
                "/region/right/anchor_target_id",
            ]
            .into_iter()
            .filter_map(move |pointer| target.pointer(pointer).and_then(Value::as_str))
        })
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    ocr_targets.extend(
        array_field(pack, "targets")
            .iter()
            .filter(|target| {
                target["id"].as_str().is_some_and(|id| anchors.contains(id))
                    && target["type"].as_str() != Some("ocr")
            })
            .cloned(),
    );
    // The subset keeps the generated pack's schema, so a relative anchor keeps its color check
    // as written (`max_distance` included).
    let validation_pack = ordered_object([
        (
            "schema_version",
            required_field(pack, "schema_version")?.clone(),
        ),
        (
            "coordinate_space",
            required_field(pack, "coordinate_space")?.clone(),
        ),
        ("defaults", required_field(pack, "defaults")?.clone()),
        ("targets", Value::Array(ocr_targets)),
    ]);
    let pack_json = serde_json::to_string(&validation_pack).map_err(|error| {
        CliError::package_invalid(format!(
            "failed to serialize generated OCR validation pack: {error}"
        ))
    })?;
    let pages_json = r#"{"schema_version":"0.6","pages":[]}"#;
    crate::validate_recognition_metadata(
        "recognition/generated-ocr.pack.json",
        &pack_json,
        "recognition/generated-ocr.pages.json",
        pages_json,
        Arc::new(SourceAssetResolver {
            root: root.to_path_buf(),
            files: files.clone(),
        }),
    )
    .map_err(|error| {
        CliError::package_invalid(format!(
            "generated ocr_targets failed recognition validation: {error}"
        ))
    })?;
    Ok(())
}

fn add_first_target(
    targets: &mut HashMap<String, Value>,
    order: &mut Vec<String>,
    id: String,
    target: Value,
) {
    if targets.contains_key(&id) {
        return;
    }
    targets.insert(id.clone(), target);
    order.push(id);
}

fn propagate_color_checks(targets: &mut HashMap<String, Value>, order: &[String]) {
    let mut by_basename = HashMap::<String, Value>::new();
    for id in order {
        let Some(target) = targets.get(id).and_then(Value::as_object) else {
            continue;
        };
        if !id.starts_with("page/") {
            continue;
        }
        let Some(color_check) = target.get("color_check") else {
            continue;
        };
        if let Some(template_path) = target.get("template_path").and_then(Value::as_str)
            && let Some(name) = Path::new(template_path)
                .file_name()
                .and_then(|name| name.to_str())
        {
            by_basename
                .entry(name.to_string())
                .or_insert_with(|| color_check.clone());
        }
    }
    for id in order {
        if !id.starts_with("template/") {
            continue;
        }
        let Some(target) = targets.get_mut(id).and_then(Value::as_object_mut) else {
            continue;
        };
        if target.contains_key("color_check") {
            continue;
        }
        let Some(template_path) = target.get("template_path").and_then(Value::as_str) else {
            continue;
        };
        let Some(name) = Path::new(template_path)
            .file_name()
            .and_then(|name| name.to_str())
        else {
            continue;
        };
        if let Some(color_check) = by_basename.get(name) {
            let mut color_check = color_check.clone();
            if color_check.pointer("/region/mode").and_then(Value::as_str)
                == Some("template_relative")
            {
                // A propagated check remains relative to this alias's candidate.
                color_check["region"]["anchor_target_id"] = Value::String(id.clone());
            }
            target.insert("color_check".to_string(), color_check);
        }
    }
}

fn add_page(
    game: &str,
    anchor_id: &str,
    declared_anchor_ids: &BTreeSet<String>,
    page_rule_ids: &BTreeSet<String>,
    pages: &mut HashMap<String, Value>,
    order: &mut Vec<String>,
) {
    if anchor_id.is_empty() || anchor_id == "any" {
        return;
    }
    let page_id = page_id(game, anchor_id);
    if pages.contains_key(&page_id) {
        return;
    }
    // A page declared only by its page rule gets no implicit `page/<id>` template target:
    // its requirements are exactly the rule's targets, of whichever recognition backends.
    let requirements =
        if !has_page_anchor(anchor_id, declared_anchor_ids) && page_rule_ids.contains(&page_id) {
            PageRequirements {
                required: Vec::new(),
                any_of: Vec::new(),
            }
        } else {
            resolve_page_requirements(anchor_id, declared_anchor_ids)
        };
    let required = requirements
        .required
        .into_iter()
        .map(Value::String)
        .collect();
    let any_of = requirements
        .any_of
        .into_iter()
        .map(|group| Value::Array(group.into_iter().map(Value::String).collect()))
        .collect::<Vec<_>>();
    let mut page = ordered_map([
        ("id", Value::String(page_id.clone())),
        ("required", Value::Array(required)),
        ("optional", Value::Array(Vec::new())),
        ("forbidden", Value::Array(Vec::new())),
    ]);
    if !any_of.is_empty() {
        page.insert("any_of".to_string(), Value::Array(any_of));
    }
    pages.insert(page_id.clone(), Value::Object(page));
    order.push(page_id);
}

fn declared_error_page_ids(bundle: &Bundle) -> CliOutcome<Vec<&str>> {
    let Some(error_pages) = bundle.data.get("error_pages") else {
        return Ok(Vec::new());
    };
    let values = error_pages.as_array().ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: error_pages must be an array of page identifiers",
            bundle.task_json_path().display()
        ))
    })?;
    let mut seen = BTreeSet::new();
    let mut pages = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let page = value.as_str().ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: error_pages[{index}] must be a string",
                bundle.task_json_path().display()
            ))
        })?;
        if page.trim().is_empty() || page.trim() != page || page == "any" {
            return Err(CliError::package_invalid(format!(
                "{}: error_pages[{index}] must be a non-empty, exact page identifier",
                bundle.task_json_path().display()
            )));
        }
        if !seen.insert(page) {
            return Err(CliError::package_invalid(format!(
                "{}: duplicate error_pages identifier '{page}'",
                bundle.task_json_path().display()
            )));
        }
        pages.push(page);
    }
    Ok(pages)
}

fn declared_terminal_page_ids(bundle: &Bundle) -> CliOutcome<Option<Vec<String>>> {
    bundle
        .data
        .get("target_page")
        .map(|value| parse_page_declaration(&bundle.task_json_path(), "target_page", value))
        .transpose()
}

fn declared_scheduling_outcome_page_ids(bundle: &Bundle) -> CliOutcome<Vec<String>> {
    let Some(value) = bundle.data.get("scheduling_outcome") else {
        return Ok(Vec::new());
    };
    let declaration: SchedulingOutcomeDeclaration =
        serde_json::from_value(value.clone()).map_err(|_| {
            CliError::package_invalid(format!(
                "{}: scheduling_outcome declaration is invalid",
                bundle.task_json_path().display()
            ))
        })?;
    declaration.validate().map_err(|_| {
        CliError::package_invalid(format!(
            "{}: scheduling_outcome declaration is invalid",
            bundle.task_json_path().display()
        ))
    })?;
    Ok(declaration
        .mappings()
        .iter()
        .flat_map(|mapping| mapping.terminal_pages().iter().cloned())
        .collect())
}

fn operation_destination_page_ids(bundle: &Bundle, operation: &Value) -> CliOutcome<Vec<String>> {
    let operation_id = operation
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("<unknown>");
    let to = match operation.get("to") {
        Some(Value::Null) | None => None,
        Some(value) => Some(parse_page_declaration(
            &bundle.task_json_path(),
            &format!("operation '{operation_id}' to destination"),
            value,
        )?),
    };
    let expected = normalized_expect_after(&bundle.task_json_path(), operation)?
        .map(|expect_after| {
            parse_page_declaration(
                &bundle.task_json_path(),
                &format!("operation '{operation_id}' expect_after.page_id destination"),
                expect_after
                    .get("page_id")
                    .expect("normalized expect_after has page_id"),
            )
        })
        .transpose()?;
    match (to, expected) {
        (Some(to), Some(expected)) if to != expected => Err(CliError::package_invalid(format!(
            "{}: operation '{operation_id}' has conflicting to and expect_after destinations",
            bundle.task_json_path().display()
        ))),
        (Some(to), _) => Ok(to),
        (None, Some(expected)) => Ok(expected),
        (None, None) => Ok(Vec::new()),
    }
}

fn normalized_expect_after(path: &Path, operation: &Value) -> CliOutcome<Option<Value>> {
    let operation_id = operation
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("<unknown>");
    let Some(expect_after) = operation.get("expect_after") else {
        return Ok(None);
    };
    if expect_after.is_null() {
        return Ok(None);
    }
    let mut expect_after = expect_after.as_object().cloned().ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: operation '{operation_id}' expect_after must be an object",
            path.display()
        ))
    })?;
    let page_id = expect_after.get("page_id").ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: operation '{operation_id}' expect_after missing page_id",
            path.display()
        ))
    })?;
    let pages = parse_page_declaration(
        path,
        &format!("operation '{operation_id}' expect_after.page_id"),
        page_id,
    )?;
    expect_after.insert("page_id".to_string(), normalized_page_set_value(&pages));
    Ok(Some(Value::Object(expect_after)))
}

fn parse_page_declaration(path: &Path, label: &str, value: &Value) -> CliOutcome<Vec<String>> {
    let mut pages = match value {
        Value::String(page) => vec![page.clone()],
        Value::Array(pages) => pages
            .iter()
            .enumerate()
            .map(|(index, page)| {
                page.as_str().map(str::to_string).ok_or_else(|| {
                    CliError::package_invalid(format!(
                        "{}: {label}[{index}] must be a string page identifier",
                        path.display()
                    ))
                })
            })
            .collect::<CliOutcome<Vec<_>>>()?,
        _ => {
            return Err(CliError::package_invalid(format!(
                "{}: {label} must be a string or non-empty array of page identifiers",
                path.display()
            )));
        }
    };
    if pages.is_empty() {
        return Err(CliError::package_invalid(format!(
            "{}: {label} must be a non-empty page set",
            path.display()
        )));
    }
    if let Some(page) = pages
        .iter()
        .find(|page| page.trim().is_empty() || page.trim() != page.as_str() || *page == "any")
    {
        return Err(CliError::package_invalid(format!(
            "{}: {label} contains invalid exact page identifier '{page}'",
            path.display()
        )));
    }
    let unique = pages.iter().collect::<BTreeSet<_>>();
    if unique.len() != pages.len() {
        return Err(CliError::package_invalid(format!(
            "{}: {label} contains a duplicate page identifier",
            path.display()
        )));
    }
    pages.sort();
    Ok(pages)
}

fn normalized_page_set_value(pages: &[String]) -> Value {
    match pages {
        [page] => Value::String(page.clone()),
        pages => Value::Array(pages.iter().cloned().map(Value::String).collect()),
    }
}

fn validate_declared_page_set(
    path: &Path,
    label: &str,
    pages: &[String],
    game: &str,
    declared_anchor_ids: &BTreeSet<String>,
    page_rule_ids: &BTreeSet<String>,
    errors: &mut Vec<String>,
) {
    for page in pages {
        if !has_page_anchor(page, declared_anchor_ids)
            && !page_rule_ids.contains(&page_id(game, page))
        {
            errors.push(format!(
                "{}: {label} references missing page anchor '{page}' and no page_rules entry declares it",
                path.display()
            ));
        }
    }
}

/// A template anchor with the page's id, or `<page>_*` anchor variants, declares the page.
fn has_page_anchor(page: &str, declared_anchor_ids: &BTreeSet<String>) -> bool {
    let prefix = format!("{page}_");
    declared_anchor_ids.contains(page)
        || declared_anchor_ids
            .iter()
            .any(|anchor| anchor.starts_with(&prefix))
}

fn selected_available_page_ids(game: &str, bundles: &[Bundle]) -> CliOutcome<BTreeSet<String>> {
    let mut pages = BTreeSet::new();
    for bundle in bundles {
        for page in entry_page_ids(bundle) {
            insert_selected_page_id(game, page, &mut pages);
        }
        for page in declared_terminal_page_ids(bundle)?.into_iter().flatten() {
            insert_selected_page_id(game, &page, &mut pages);
        }
        for page in declared_error_page_ids(bundle)? {
            insert_selected_page_id(game, page, &mut pages);
        }
        for operation in array_field(&bundle.data, "operations") {
            if let Some(page) = operation.get("from").and_then(Value::as_str) {
                insert_selected_page_id(game, page, &mut pages);
            }
            for page in operation_destination_page_ids(bundle, operation)? {
                insert_selected_page_id(game, &page, &mut pages);
            }
            if let Some(page) = operation_transition_page_id(operation) {
                insert_selected_page_id(game, page, &mut pages);
            }
            // #411 B36/B19 (A35-S3): a confirmation's wait page; Workflow #407 LOAD-2: and each
            // page its loading adds.
            for page in operation_wait_page_id(operation)
                .into_iter()
                .chain(operation_loading_page_ids(operation))
            {
                insert_selected_page_id(game, page, &mut pages);
            }
        }
    }
    Ok(pages)
}

/// Workflow #336 (`linear_steps`): the page of an operation's recognizable intermediate state,
/// which no other operation field names.
fn operation_transition_page_id(operation: &Value) -> Option<&str> {
    let transition = operation.get("transition")?;
    if transition.get("kind").and_then(Value::as_str) == Some("page") {
        transition.get("page_id").and_then(Value::as_str)
    } else {
        None
    }
}

fn insert_selected_page_id(game: &str, page: &str, pages: &mut BTreeSet<String>) {
    if page.is_empty() || page == "any" {
        return;
    }
    pages.insert(normalize_page_rule_id(game, page));
}

fn selected_available_target_ids(bundles: &[Bundle]) -> CliOutcome<BTreeSet<String>> {
    let mut targets = BTreeSet::new();
    for bundle in bundles {
        for anchor in array_field(&bundle.data, "anchors") {
            if let Some(anchor_id) = anchor.get("id").and_then(Value::as_str) {
                targets.insert(anchor_target_id(anchor_id));
            }
        }
        for field in ["color_probes", "verify_templates", "checks"] {
            for declaration in array_field(&bundle.data, field) {
                targets.insert(required_string(declaration, "id")?);
            }
        }
        for operation in array_field(&bundle.data, "operations") {
            if let Some(template) = operation.get("verify_template").and_then(Value::as_str) {
                targets.insert(template_target_id(template));
            }
        }
        for declaration in ocr_target_declarations(bundle)? {
            targets.insert(required_string(declaration, "id")?);
        }
    }
    Ok(targets)
}

fn prune_selected_page_rules(
    game: &str,
    mut data: Value,
    available_pages: &BTreeSet<String>,
    available_targets: &BTreeSet<String>,
) -> Value {
    let Some(object) = data.as_object_mut() else {
        return data;
    };
    let Some(rules_value) = object.remove("page_rules") else {
        return data;
    };
    let Value::Object(rules) = rules_value else {
        object.insert("page_rules".to_string(), rules_value);
        return data;
    };
    let mut filtered = Map::new();
    for (page_key, mut rule) in rules {
        if !available_pages.contains(&normalize_page_rule_id(game, &page_key)) {
            continue;
        }
        filter_selected_rule_targets(&mut rule, available_targets);
        filtered.insert(page_key, rule);
    }
    if !filtered.is_empty() {
        object.insert("page_rules".to_string(), Value::Object(filtered));
    }
    data
}

fn filter_selected_rule_targets(rule: &mut Value, available_targets: &BTreeSet<String>) {
    let Some(object) = rule.as_object_mut() else {
        return;
    };
    for field in ["optional", "forbidden"] {
        if let Some(values) = object.get_mut(field).and_then(Value::as_array_mut) {
            values.retain(|value| {
                value
                    .as_str()
                    .is_some_and(|target| available_targets.contains(target))
            });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PageRequirements {
    required: Vec<String>,
    any_of: Vec<Vec<String>>,
}

fn resolve_page_requirements(
    anchor_id: &str,
    declared_anchor_ids: &BTreeSet<String>,
) -> PageRequirements {
    if declared_anchor_ids.contains(anchor_id) {
        return PageRequirements {
            required: vec![anchor_target_id(anchor_id)],
            any_of: Vec::new(),
        };
    }
    let prefix = format!("{anchor_id}_");
    let variants = declared_anchor_ids
        .iter()
        .filter(|id| id.starts_with(&prefix))
        .map(|id| anchor_target_id(id))
        .collect::<Vec<_>>();
    if variants.is_empty() {
        PageRequirements {
            required: vec![anchor_target_id(anchor_id)],
            any_of: Vec::new(),
        }
    } else {
        PageRequirements {
            required: Vec::new(),
            any_of: vec![variants],
        }
    }
}

fn is_page_change(operation: &Value) -> bool {
    let Some(to) = operation.get("to").and_then(Value::as_str) else {
        return false;
    };
    let from = operation.get("from").and_then(Value::as_str);
    if from == Some(to) {
        return false;
    }
    from != Some("any") || to != "any"
}

fn has_unresolved_coords(bundle: &Value) -> bool {
    array_field(bundle, "operations").iter().any(|operation| {
        let Some(click) = operation.get("click") else {
            return false;
        };
        click.get("kind").and_then(Value::as_str) == Some("point")
            && click.get("x").and_then(Value::as_i64) == Some(0)
            && click.get("y").and_then(Value::as_i64) == Some(0)
    })
}

fn region_to_pack(region: &Value) -> CliOutcome<Value> {
    match region.get("mode").and_then(Value::as_str) {
        Some("full_frame") => Ok(Value::String(FULL_FRAME_SENTINEL.to_string())),
        Some("rect") => {
            let rect = required_field(region, "rect")?;
            Ok(ordered_object([
                ("x", required_field(rect, "x")?.clone()),
                ("y", required_field(rect, "y")?.clone()),
                ("width", required_field(rect, "width")?.clone()),
                ("height", required_field(rect, "height")?.clone()),
            ]))
        }
        other => Err(CliError::package_invalid(format!(
            "unknown region mode: {other:?}"
        ))),
    }
}

fn region_to_guard_rect(region: &Value, coordinate_space: &Value) -> CliOutcome<Value> {
    match region.get("mode").and_then(Value::as_str) {
        Some("rect") => {
            let rect = required_field(region, "rect")?;
            Ok(ordered_object([
                ("x", required_field(rect, "x")?.clone()),
                ("y", required_field(rect, "y")?.clone()),
                ("width", required_field(rect, "width")?.clone()),
                ("height", required_field(rect, "height")?.clone()),
            ]))
        }
        Some("full_frame") => Ok(ordered_object([
            ("x", Value::Number(0.into())),
            ("y", Value::Number(0.into())),
            ("width", required_field(coordinate_space, "width")?.clone()),
            (
                "height",
                required_field(coordinate_space, "height")?.clone(),
            ),
        ])),
        other => Err(CliError::package_invalid(format!(
            "unknown guard region mode: {other:?}"
        ))),
    }
}

fn color_check_to_pack(color_check: Option<&Value>, target_id: &str) -> CliOutcome<Option<Value>> {
    let Some(color_check) = color_check else {
        return Ok(None);
    };
    if color_check.is_null() {
        return Ok(None);
    }
    let mut output = color_check.clone();
    if let Some(object) = output.as_object_mut()
        && let Some(region) = color_check.get("region")
    {
        if region.get("mode").and_then(Value::as_str) == Some("template_relative") {
            require_exact_object(
                color_check,
                &["region", "expected", "max_distance", "alternatives"],
                "relative color check",
            )?;
            object.insert("region".to_string(), ocr_region_to_pack(region)?);
            let check: actingcommand_recognition_pack::ColorCheck =
                serde_json::from_value(output.clone()).map_err(|error| {
                    CliError::package_invalid(format!("invalid relative color check: {error}"))
                })?;
            check
                .validate_for_template(target_id)
                .map_err(|error| CliError::package_invalid(error.message()))?;
        } else {
            object.insert("region".to_string(), region_to_pack(region)?);
        }
    }
    Ok(Some(output))
}

fn click_to_navigation(click: &Value) -> CliOutcome<Value> {
    // Workflow #522 S4d: a click with a box or a point of its own keeps its `display_anchor`.
    match click.get("kind").and_then(Value::as_str) {
        Some("point") => Ok(with_click_anchor(
            click,
            ordered_object([
                ("kind", Value::String("point".to_string())),
                (
                    "point",
                    Value::String(format!(
                        "{},{}",
                        required_field(click, "x")?,
                        required_field(click, "y")?
                    )),
                ),
            ]),
        )),
        // Workflow #390 lpbox: a long press keeps its click box.
        Some("long_press") | Some("long_tap") if long_press_has_box(click) => {
            Ok(with_click_anchor(
                click,
                ordered_object([
                    ("kind", Value::String("long_press".to_string())),
                    ("x", required_field(click, "x")?.clone()),
                    ("y", required_field(click, "y")?.clone()),
                    ("width", required_field(click, "width")?.clone()),
                    ("height", required_field(click, "height")?.clone()),
                    ("duration_ms", required_field(click, "duration_ms")?.clone()),
                ]),
            ))
        }
        Some("long_press") | Some("long_tap") => Ok(with_click_anchor(
            click,
            ordered_object([
                ("kind", Value::String("long_press".to_string())),
                ("x", required_field(click, "x")?.clone()),
                ("y", required_field(click, "y")?.clone()),
                ("duration_ms", required_field(click, "duration_ms")?.clone()),
            ]),
        )),
        Some("rect") | Some("specific_rect") => Ok(with_click_anchor(
            click,
            ordered_object([
                ("kind", Value::String("rect".to_string())),
                ("x", required_field(click, "x")?.clone()),
                ("y", required_field(click, "y")?.clone()),
                ("width", required_field(click, "width")?.clone()),
                ("height", required_field(click, "height")?.clone()),
            ]),
        )),
        Some("offset") => Ok(ordered_object([
            ("kind", Value::String("offset".to_string())),
            (
                "target_id",
                click.get("target_id").cloned().unwrap_or(Value::Null),
            ),
            ("offset", required_field(click, "offset")?.clone()),
        ])),
        Some("target") | Some("target_center") => Ok(ordered_object([
            (
                "kind",
                Value::String(
                    click
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("target_center")
                        .to_string(),
                ),
            ),
            (
                "target_id",
                click.get("target_id").cloned().unwrap_or(Value::Null),
            ),
        ])),
        Some("drag") => Ok(with_click_anchor(
            click,
            ordered_object([
                ("kind", Value::String("drag".to_string())),
                ("from", required_field(click, "from")?.clone()),
                ("to", required_field(click, "to")?.clone()),
                ("duration_ms", required_field(click, "duration_ms")?.clone()),
            ]),
        )),
        Some("single_touch_drag_with_vertical_brake_v1") => Ok(ordered_object([
            (
                "kind",
                Value::String("single_touch_drag_with_vertical_brake_v1".to_string()),
            ),
            ("from_rect", required_field(click, "from")?.clone()),
            ("corner_rect", required_field(click, "corner")?.clone()),
            (
                "horizontal_duration_ms",
                required_field(click, "horizontal_duration_ms")?.clone(),
            ),
            (
                "corner_hold_ms",
                required_field(click, "corner_hold_ms")?.clone(),
            ),
            (
                "brake_distance_px",
                required_field(click, "brake_distance_px")?.clone(),
            ),
            (
                "brake_duration_ms",
                required_field(click, "brake_duration_ms")?.clone(),
            ),
        ])),
        // Workflow #406 T3: a path drag keeps its box, as `box_rect`, and its numbers.
        Some(PATH_DRAG_KIND) => Ok(ordered_object([
            ("kind", Value::String(PATH_DRAG_KIND.to_string())),
            ("box_rect", required_field(click, "box")?.clone()),
            ("turns", required_field(click, "turns")?.clone()),
            (
                "min_segment_px",
                required_field(click, "min_segment_px")?.clone(),
            ),
            ("duration_ms", required_field(click, "duration_ms")?.clone()),
            (
                "corner_hold_ms",
                required_field(click, "corner_hold_ms")?.clone(),
            ),
        ])),
        other => Err(CliError::package_invalid(format!(
            "unknown click kind: {other:?}"
        ))),
    }
}

/// Workflow #406 T3 (plan Q17): the click kind of the path drag the kernel generates in a box.
const PATH_DRAG_KIND: &str = "single_touch_path_drag_v1";

/// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): `navigation`,
/// the navigation click made of the operation's `click`, with that click's `display_anchor` when it
/// names one, so the Lab places and presses it with the anchor a run takes; the same bytes as
/// before otherwise. A segmented drag's navigation click keeps none: the Lab never presses it.
fn with_click_anchor(click: &Value, mut navigation: Value) -> Value {
    if let (Some(anchor), Some(members)) = (
        click.get(actingcommand_contract::DISPLAY_ANCHOR_MEMBER),
        navigation.as_object_mut(),
    ) {
        members.insert(
            actingcommand_contract::DISPLAY_ANCHOR_MEMBER.to_string(),
            anchor.clone(),
        );
    }
    navigation
}

/// Workflow #390 lpbox: a long press click that declares a click box (`width` or `height`).
fn long_press_has_box(click: &Value) -> bool {
    click.get("width").is_some() || click.get("height").is_some()
}

fn click_to_guard_rect(click: &Value) -> CliOutcome<Value> {
    match click.get("kind").and_then(Value::as_str) {
        // Workflow #390 lpbox: a long press's click box.
        Some("long_press") | Some("long_tap") if long_press_has_box(click) => Ok(ordered_object([
            ("x", required_field(click, "x")?.clone()),
            ("y", required_field(click, "y")?.clone()),
            ("width", required_field(click, "width")?.clone()),
            ("height", required_field(click, "height")?.clone()),
        ])),
        Some("point") | Some("long_press") | Some("long_tap") => Ok(ordered_object([
            ("x", required_field(click, "x")?.clone()),
            ("y", required_field(click, "y")?.clone()),
            ("width", Value::Number(1.into())),
            ("height", Value::Number(1.into())),
        ])),
        Some("rect") | Some("specific_rect") => Ok(ordered_object([
            ("x", required_field(click, "x")?.clone()),
            ("y", required_field(click, "y")?.clone()),
            ("width", required_field(click, "width")?.clone()),
            ("height", required_field(click, "height")?.clone()),
        ])),
        Some("drag") => {
            let rect = required_field(click, "from")?;
            Ok(ordered_object([
                ("x", required_field(rect, "x")?.clone()),
                ("y", required_field(rect, "y")?.clone()),
                ("width", required_field(rect, "width")?.clone()),
                ("height", required_field(rect, "height")?.clone()),
            ]))
        }
        Some("single_touch_drag_with_vertical_brake_v1") => {
            let rect = required_field(click, "from")?;
            Ok(ordered_object([
                ("x", required_field(rect, "x")?.clone()),
                ("y", required_field(rect, "y")?.clone()),
                ("width", required_field(rect, "width")?.clone()),
                ("height", required_field(rect, "height")?.clone()),
            ]))
        }
        // Workflow #406 T3: a path drag's box.
        Some(PATH_DRAG_KIND) => {
            let rect = required_field(click, "box")?;
            Ok(ordered_object([
                ("x", required_field(rect, "x")?.clone()),
                ("y", required_field(rect, "y")?.clone()),
                ("width", required_field(rect, "width")?.clone()),
                ("height", required_field(rect, "height")?.clone()),
            ]))
        }
        other => Err(CliError::package_invalid(format!(
            "cannot synthesize guard expected_rect from click kind: {other:?}"
        ))),
    }
}

fn page_or_any(game: &str, anchor_id: &str) -> Value {
    if anchor_id == "any" {
        Value::String("any".to_string())
    } else {
        Value::String(page_id(game, anchor_id))
    }
}

fn page_id(game: &str, anchor_id: &str) -> String {
    format!("{game}/{anchor_id}")
}

fn normalize_page_rule_id(game: &str, page_key: &str) -> String {
    if page_key.contains('/') {
        page_key.to_string()
    } else {
        page_id(game, page_key)
    }
}

fn anchor_target_id(anchor_id: &str) -> String {
    format!("page/{anchor_id}")
}

fn template_target_id(template_rel: &str) -> String {
    let stem = Path::new(template_rel)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(template_rel);
    let upper = stem.to_ascii_uppercase();
    for (prefix, namespace) in [
        ("BUTTON_", "button"),
        ("POPUP_", "popup"),
        ("PAGE_", "page"),
    ] {
        if upper.starts_with(prefix) {
            return format!("{namespace}/{}", stem[prefix.len()..].to_ascii_lowercase());
        }
    }
    format!("template/{}", stem.to_ascii_lowercase())
}

fn validate_pack_targets_exist(root: &Path, pack: &Value, files: &ParseFiles) -> CliOutcome<()> {
    let mut errors = Vec::new();
    for target in array_field(pack, "targets") {
        let Some(path) = target.get("template_path").and_then(Value::as_str) else {
            continue;
        };
        if is_env_template_ref(path) {
            continue;
        }
        if !files.is_file(&root.join(path)) {
            errors.push(format!(
                "pack target {:?} template_path missing on disk: {path}",
                target.get("id").and_then(Value::as_str)
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::package_invalid(format!(
            "resource convert validation failed:\n  - {}",
            errors.join("\n  - ")
        )))
    }
}

fn validate_page_rule_targets(pack: &Value, bundles: &[Bundle]) -> CliOutcome<()> {
    let targets = array_field(pack, "targets")
        .iter()
        .filter_map(|target| target.get("id").and_then(Value::as_str).map(str::to_string))
        .collect::<HashSet<_>>();
    let mut errors = Vec::new();
    for bundle in bundles {
        let Some(rules) = bundle.data.get("page_rules").and_then(Value::as_object) else {
            continue;
        };
        let source = bundle.task_json_path();
        for field in ["required", "optional", "forbidden"] {
            for (page_key, rule) in rules {
                for target in array_field(rule, field) {
                    let target_id = target.as_str().unwrap_or("");
                    if targets.contains(target_id) {
                        continue;
                    }
                    errors.push(format!(
                        "{}: page_rules.{page_key}.{field} target '{target_id}' does not exist in pack",
                        source.display()
                    ));
                }
            }
        }
        for (page_key, rule) in rules {
            for group in array_field(rule, "any_of") {
                for target in group.as_array().into_iter().flatten() {
                    let target_id = target.as_str().unwrap_or("");
                    if targets.contains(target_id) {
                        continue;
                    }
                    errors.push(format!(
                        "{}: page_rules.{page_key}.any_of target '{target_id}' does not exist in pack",
                        source.display()
                    ));
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::package_invalid(format!(
            "resource convert page rule validation failed:\n  - {}",
            errors.join("\n  - ")
        )))
    }
}

/// Workflow #450 FL-1b (`contracts/resource-readings.md`, "Lists from fields", "Declaration"): the
/// cross-reference of each field list's `start` and `end`: every target they require or forbid is
/// one template, colour or colour share target of the derived recognition pack, so a condition
/// makes no provider call. The declaration gate has already checked each entry; each error names the
/// target's pointer.
fn validate_field_list_targets(pack: &Value, bundles: &[Bundle]) -> CliOutcome<()> {
    let kinds = array_field(pack, "targets")
        .iter()
        .filter_map(|target| {
            Some((
                target.get("id").and_then(Value::as_str)?,
                target.get("type").and_then(Value::as_str)?,
            ))
        })
        .collect::<HashMap<_, _>>();
    let mut errors = Vec::new();
    for bundle in bundles {
        let source = bundle.task_json_path();
        for (index, list) in array_field(&bundle.data, "field_lists").iter().enumerate() {
            for condition in ["start", "end"] {
                for member in ["required", "forbidden"] {
                    let declared = list
                        .get(condition)
                        .map(|value| array_field(value, member))
                        .unwrap_or_default();
                    for (target_index, target) in declared.iter().enumerate() {
                        let target_id = target.as_str().unwrap_or("");
                        if matches!(
                            kinds.get(target_id),
                            Some(&("template" | "color" | "color_share"))
                        ) {
                            continue;
                        }
                        errors.push(format!(
                            "{}: /field_lists/{index}/{condition}/{member}/{target_index} target \
                             '{target_id}' is not a template, colour or colour share target of the \
                             pack",
                            source.display()
                        ));
                    }
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::package_invalid(format!(
            "resource convert field list validation failed:\n  - {}",
            errors.join("\n  - ")
        )))
    }
}

fn validate_parsed_guard_references(
    pack: &Value,
    pages: &Value,
    primitives: &Value,
) -> CliOutcome<()> {
    let game = pack.get("game").and_then(Value::as_str).unwrap_or("");
    let targets = array_field(pack, "targets")
        .iter()
        .filter_map(|target| {
            target
                .get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_string(), target))
        })
        .collect::<HashMap<_, _>>();
    let page_ids = array_field(pages, "pages")
        .iter()
        .filter_map(|page| page.get("id").and_then(Value::as_str).map(str::to_string))
        .collect::<HashSet<_>>();
    let mut errors = Vec::new();
    for operation in array_field(primitives, "primitives") {
        let operation_id = operation
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("<unknown>");
        let Some(guard) = operation.get("guard").filter(|guard| !guard.is_null()) else {
            continue;
        };
        let page_id = guard.get("page_id").and_then(Value::as_str).unwrap_or("");
        if !parsed_page_id_exists(game, &page_ids, page_id) {
            errors.push(format!(
                "operation '{operation_id}' guard.page_id '{page_id}' does not exist in pages"
            ));
        }
        let target_id = guard.get("target_id").and_then(Value::as_str).unwrap_or("");
        let Some(target) = targets.get(target_id) else {
            errors.push(format!(
                "operation '{operation_id}' guard.target_id '{target_id}' does not exist in pack"
            ));
            continue;
        };
        if guard
            .get("verify_template")
            .and_then(Value::as_str)
            .is_some()
            && target.get("type").and_then(Value::as_str) != Some("template")
        {
            errors.push(format!(
                "operation '{operation_id}' guard.verify_template points to non-template target '{target_id}'"
            ));
        }
        if guard.get("color_probe").and_then(Value::as_str).is_some()
            && !matches!(
                target.get("type").and_then(Value::as_str),
                Some("color" | "color_digest" | "color_share")
            )
        {
            errors.push(format!(
                "operation '{operation_id}' guard.color_probe points to non-color target '{target_id}'"
            ));
        }
        // Workflow #396 REC-6: a value test guards the input as a check does.
        if guard.get("check").and_then(Value::as_str).is_some()
            && !matches!(
                target.get("type").and_then(Value::as_str),
                Some("composite" | "value_test")
            )
        {
            errors.push(format!(
                "operation '{operation_id}' guard.check points to target '{target_id}', which is no check"
            ));
        }
        // Workflow #396 REC-1: `verify_text` names the guard target, a locate OCR target.
        let text_guard = guard.get("verify_text").and_then(Value::as_str);
        if let Some(verify_text) = text_guard
            && (verify_text != target_id
                || target.get("type").and_then(Value::as_str) != Some("ocr")
                || target.get("locate").is_none())
        {
            errors.push(format!(
                "operation '{operation_id}' guard.verify_text '{verify_text}' must name the guard target, a locate OCR target"
            ));
        }
        if operation.pointer("/click/kind").and_then(Value::as_str) == Some("offset") {
            if guard
                .get("verify_template")
                .and_then(Value::as_str)
                .is_none()
                && text_guard.is_none()
            {
                errors.push(format!(
                    "operation '{operation_id}' offset click requires a template guard that can produce matched_rect"
                ));
            }
            if target.get("type").and_then(Value::as_str) != Some("template")
                && text_guard.is_none()
            {
                errors.push(format!(
                    "operation '{operation_id}' offset click guard target '{target_id}' must be a template target"
                ));
            }
        }
        if operation.pointer("/click/kind").and_then(Value::as_str) == Some("target_center")
            && text_guard.is_some()
        {
            errors.push(format!(
                "operation '{operation_id}' a located-text guard takes a target or offset click, never target_center"
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::package_invalid(format!(
            "resource convert guard validation failed:\n  - {}",
            errors.join("\n  - ")
        )))
    }
}

fn parsed_page_id_exists(game: &str, page_ids: &HashSet<String>, guard_page_id: &str) -> bool {
    guard_page_id == "any"
        || page_ids.contains(guard_page_id)
        || (!game.is_empty() && page_ids.contains(&page_id(game, guard_page_id)))
}

fn repo_rel(root: &Path, path: &Path) -> CliOutcome<String> {
    let rel = path.strip_prefix(root).map_err(|err| {
        CliError::package_invalid(format!(
            "path {} is outside repo {}: {err}",
            path.display(),
            root.display()
        ))
    })?;
    Ok(rel
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/"))
}

fn template_resource_path(root: &Path, bundle_dir: &Path, template: &str) -> CliOutcome<String> {
    if is_env_template_ref(template) {
        validate_env_template_ref(template)?;
        return Ok(template.to_string());
    }
    repo_rel(root, &bundle_dir.join(template))
}

fn is_env_template_ref(template: &str) -> bool {
    template.contains("{env:")
}

fn validate_env_template_ref(template: &str) -> CliOutcome<()> {
    if template.contains('\\') || Path::new(template).is_absolute() {
        return Err(CliError::package_invalid(format!(
            "env template_path '{template}' is not a safe resource path"
        )));
    }
    for part in template.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(CliError::package_invalid(format!(
                "env template_path '{template}' is not a safe resource path"
            )));
        }
    }
    Ok(())
}

fn has_explicit_positive_page_rule(rule: &Value) -> bool {
    ["required", "optional", "any_of"].iter().any(|field| {
        rule.get(*field)
            .and_then(Value::as_array)
            .is_some_and(|values| !values.is_empty())
    })
}

fn ordered_object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(ordered_map(fields))
}

fn ordered_map<const N: usize>(fields: [(&str, Value); N]) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in fields {
        map.insert(key.to_string(), value);
    }
    map
}

pub fn array_field<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn append_unique_strings(
    page: &mut Value,
    field: &str,
    values: &Value,
    source: &Path,
) -> CliOutcome<()> {
    let values = values.as_array().ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: page_rules.{field} must be an array",
            source.display()
        ))
    })?;
    let Some(page_object) = page.as_object_mut() else {
        return Err(CliError::package_invalid(format!(
            "{}: generated page is not an object",
            source.display()
        )));
    };
    let target_list = page_object
        .get_mut(field)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: generated page missing {field} array",
                source.display()
            ))
        })?;
    let mut seen = target_list
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    for value in values {
        let Some(id) = value.as_str() else {
            return Err(CliError::package_invalid(format!(
                "{}: page_rules.{field} entries must be strings",
                source.display()
            )));
        };
        if seen.insert(id.to_string()) {
            target_list.push(Value::String(id.to_string()));
        }
    }
    Ok(())
}

fn append_any_of_groups(page: &mut Value, groups: &Value, source: &Path) -> CliOutcome<()> {
    let groups = groups.as_array().ok_or_else(|| {
        CliError::package_invalid(format!(
            "{}: page_rules.any_of must be an array",
            source.display()
        ))
    })?;
    let Some(page_object) = page.as_object_mut() else {
        return Err(CliError::package_invalid(format!(
            "{}: generated page is not an object",
            source.display()
        )));
    };
    page_object
        .entry("any_of")
        .or_insert_with(|| Value::Array(Vec::new()));
    let target_groups = page_object
        .get_mut("any_of")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: generated page missing any_of array",
                source.display()
            ))
        })?;
    let mut seen_groups = target_groups
        .iter()
        .map(canonical_group_key)
        .collect::<CliOutcome<BTreeSet<_>>>()?;
    for group in groups {
        let group_values = group.as_array().ok_or_else(|| {
            CliError::package_invalid(format!(
                "{}: page_rules.any_of entries must be arrays",
                source.display()
            ))
        })?;
        let mut group_ids = Vec::new();
        for value in group_values {
            let Some(id) = value.as_str() else {
                return Err(CliError::package_invalid(format!(
                    "{}: page_rules.any_of target entries must be strings",
                    source.display()
                )));
            };
            group_ids.push(id.to_string());
        }
        let key = group_ids.join("\u{1f}");
        if seen_groups.insert(key) {
            target_groups.push(Value::Array(
                group_ids.into_iter().map(Value::String).collect(),
            ));
        }
    }
    Ok(())
}

fn canonical_group_key(group: &Value) -> CliOutcome<String> {
    let values = group
        .as_array()
        .ok_or_else(|| CliError::package_invalid("generated page any_of group is not an array"))?;
    let mut ids = Vec::new();
    for value in values {
        let Some(id) = value.as_str() else {
            return Err(CliError::package_invalid(
                "generated page any_of target is not a string",
            ));
        };
        ids.push(id.to_string());
    }
    Ok(ids.join("\u{1f}"))
}

fn required_field<'a>(value: &'a Value, key: &str) -> CliOutcome<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| CliError::package_invalid(format!("missing field {key}")))
}

pub fn required_string(value: &Value, key: &str) -> CliOutcome<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| CliError::package_invalid(format!("missing string field {key}")))
}

fn required_i64_field(value: &Value, key: &str) -> CliOutcome<i64> {
    value
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| CliError::package_invalid(format!("missing integer field {key}")))
}

fn required_u8_field(value: &Value, key: &str) -> CliOutcome<u8> {
    let raw = value
        .get(key)
        .ok_or_else(|| CliError::package_invalid(format!("missing integer field {key}")))?;
    value_to_u8(raw, key)
}

fn value_to_i64(value: &Value, label: &str) -> CliOutcome<i64> {
    value
        .as_i64()
        .ok_or_else(|| CliError::package_invalid(format!("{label} must be an integer")))
}

fn value_to_u8(value: &Value, label: &str) -> CliOutcome<u8> {
    let raw = value_to_i64(value, label)?;
    u8::try_from(raw).map_err(|_| {
        CliError::package_invalid(format!("{label} must be an integer between 0 and 255"))
    })
}

pub fn string_field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

pub fn first_server_scope(bundle: &Value) -> Option<String> {
    bundle
        .get("server_scope")
        .and_then(Value::as_array)
        .and_then(|values| values.first())
        .and_then(Value::as_str)
        .map(str::to_string)
}

pub fn validate_ocr_fields_mode_declaration(
    schema: &str,
    value: &Value,
    scheduling: Option<&Value>,
) -> CliOutcome<()> {
    if !TaskSchema::at_least(schema, TaskSchema::V0_8) {
        return Err(CliError::package_invalid(
            PackContainmentCode::OcrModeSchemaMismatch.as_str(),
        ));
    }
    let declaration: OcrFieldsDeclaration = serde_json::from_value(value.clone())
        .map_err(|e| CliError::package_invalid(e.to_string()))?;
    declaration
        .validate()
        .map_err(|code| CliError::package_invalid(code.as_str()))?;
    let scheduling: SchedulingOutcomeDeclaration =
        serde_json::from_value(scheduling.cloned().ok_or_else(|| {
            CliError::package_invalid(PackContainmentCode::OcrFieldsOutcomeMissing.as_str())
        })?)
        .map_err(|e| CliError::package_invalid(e.to_string()))?;
    scheduling
        .validate()
        .map_err(|e| CliError::package_invalid(e.to_string()))?;
    if scheduling
        .mappings()
        .iter()
        .filter(|m| m.outcome_key() == declaration.outcome_key)
        .count()
        != 1
    {
        return Err(CliError::package_invalid(
            SharedCode::OcrFieldsOutcomeInvalid.as_str(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

// Workflow #411 B3.
#[cfg(test)]
mod gate_411_b3;

// Workflow #503 LIST-D: a layout's own budget of evaluations at the declaration gate and the parser.
#[cfg(test)]
mod gate_503_list_d;

// Workflow #392 DA-V: a source pack's template variants, admitted with the pack.
#[cfg(test)]
mod gate_392_da_v;

// An OCR region between two templates: the declaration gate, the pack and the donor anchors.
#[cfg(test)]
mod gate_ocr_between;

// Workflow #522 S4b: a box's display anchor at the declaration gate and in the derived pack.
#[cfg(test)]
mod gate_522_s4b;

// Workflow #522 S4d: an input's own display anchor at the declaration gate and in what derives from
// it.
#[cfg(test)]
mod gate_522_s4d;

// Workflow #522 S4e: a candidate layout's display anchor at the declaration gate and in the derived
// layout, and a scan that takes its layout's.
#[cfg(test)]
mod gate_522_s4e;

// The share of an area's pixels near a few colors at the declaration gate and in the derived pack.
#[cfg(test)]
mod gate_color_share;
