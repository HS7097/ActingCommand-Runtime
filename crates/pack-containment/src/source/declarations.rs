// SPDX-License-Identifier: AGPL-3.0-only

use super::{Bundle, CliError, CliOutcome, ParseFiles, SourceRead};
use crate::ExpectedShape;
use actingcommand_contract::candidate_projection::{
    CANDIDATE_PROJECTION_MAX_CANDIDATES, CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS,
    CANDIDATE_PROJECTION_MAX_FEATURES, CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS,
    validate_candidate_feature_name, validate_candidate_layout_id,
};
use actingcommand_contract::codes::{SharedCode, TaskflowCode};
use actingcommand_contract::{
    CLICK_DISPLAY_ANCHOR_MEMBER, DISPLAY_ANCHOR_MEMBER, DisplayAnchor, ResourceDeclarationIssue,
    ResourceDeclarationReason, TaskSchema,
};
use actingcommand_recognition::color_area::{ColorAreaError, ShareRule, ShareRuleError};
use actingcommand_recognition::color_digest::{
    self, ColorDigest, ColorDigestAlgorithm, ColorDigestGrid, MAX_GRID_AXIS,
};
use actingcommand_selection_policy::{SelectionPolicy, ValueType};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Members of a select step's `scan` (Workflow #308 SEL-L4b, frozen selector model S0 §2.1).
const SCAN_MEMBERS: &[&str] = &[
    "identity_feature",
    "axis",
    "advance",
    "reposition",
    "settle",
    "track",
    "start",
    "end",
    "bounds",
    "early_stop",
];

/// Workflow #503 LIST-C (`package` revision 30): the optional member of a scan's `end` that makes
/// the coverage also wait for the list to have stopped moving; it is written only `true`.
const SCAN_END_STATIONARY: &str = "require_stationary";

/// Workflow #503 LIST-D (`package` revision 31): the optional member of a candidate layout, of
/// either kind, that raises the OCR and NN evaluations one projection of it may perform.
const LAYOUT_PROVIDER_EVALUATIONS: &str = "provider_evaluations";

/// Since 0.12.206 (`package` revision 60): the optional member of a `repeated_anchor` layout by
/// which its instances are also suppressed by the overlap of their instance rectangles.
const LAYOUT_INSTANCE_SUPPRESS: &str = "instance_suppress_iou_milli";

/// Workflow #406 T3 (plan Q17): the click kind of the path drag the kernel generates in a box.
const PATH_DRAG_KIND: &str = "single_touch_path_drag_v1";

/// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): the click
/// kinds with boxes or a point of their own, which a click's `display_anchor` moves: a point, a long
/// press, a box, a drag and a drag with a vertical brake. A click that follows a found box (`target`,
/// `target_center`, `offset`) takes the anchor of what it follows, and a path drag none.
const OWN_BOX_CLICK_KINDS: &[&str] = &[
    "point",
    "long_press",
    "long_tap",
    "rect",
    "specific_rect",
    "drag",
    "single_touch_drag_with_vertical_brake_v1",
];

/// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings"): the operation member
/// that declares a list reading. Its spelling is the kernel's stage location `read_list` (register
/// §1.291 S168C-3), so pack-containment spells it here only.
pub(crate) fn read_list_member() -> &'static str {
    "read_list"
}

/// Workflow #428 S168-4: the members of a `read_list` object, every one required.
const READ_LIST_MEMBERS: &[&str] = &[
    "layout_id",
    "key_feature",
    "key_column",
    "columns",
    "fact_key",
    "valid_for_ms",
    "scan",
];

/// Workflow #503 LIST-A (`package` revision 27): the optional member of a `read_list` object, and
/// the one word of its closed vocabulary. Workflow #482 K1-S1 (`package` revision 38): the same
/// member of a `select` object, with the same one word.
const READ_LIST_OTHERS: &str = "others";
const READ_LIST_PASS_OVER: &str = "pass_over";

/// Workflow #482 K1-S2 (`package` revision 39): the optional second key of a select step's
/// `on_empty`, and the optional member of a `scheduling_outcome` mapping that marks its key's end
/// uncertain.
const ON_EMPTY_PASSED_OVER_KEY: &str = "passed_over_key";
const MAPPING_UNCERTAIN: &str = "uncertain";

/// Workflow #482 K1-L and 6b (`package` revision 39): the optional members of a `read_list`
/// object that name the key its count of positions passed over is written under, and what a list
/// that gives no reading does to its run, with the words of its closed vocabulary: `fail`, and
/// (READ-LOUD, `package` revision 46) `warn`. READ-LOUD: a field list's member of the same name
/// takes the same words.
const READ_LIST_PASSED_OVER_FACT_KEY: &str = "passed_over_fact_key";
const READ_LIST_ON_UNRESOLVED: &str = "on_unresolved";
const READ_LIST_FAIL: &str = "fail";
const READ_LIST_WARN: &str = "warn";

/// The members a `read_list` object may hold: [`READ_LIST_MEMBERS`], [`READ_LIST_OTHERS`],
/// [`READ_LIST_PASSED_OVER_FACT_KEY`] and [`READ_LIST_ON_UNRESOLVED`].
const READ_LIST_DECLARED: &[&str] = &[
    "layout_id",
    "key_feature",
    "key_column",
    "columns",
    "fact_key",
    "valid_for_ms",
    "scan",
    READ_LIST_OTHERS,
    READ_LIST_PASSED_OVER_FACT_KEY,
    READ_LIST_ON_UNRESOLVED,
];

/// Workflow #428 S168-4 ("Members of a `read_list` step"): the operation members a `read_list`
/// step refuses with `UnknownField` (a retry, a recovery, a trusted coordinate, a confirmation
/// after its moves, a cap of its own, and the `linear_steps` members).
const READ_LIST_REFUSED_MEMBERS: &[&str] = &[
    "max_attempts",
    "retry_interval_ms",
    "on_error",
    "unguarded_trusted_coordinate",
    "verify_template",
    "expect_after",
    "post_delay_ms",
    "input_recheck",
    "observation_window",
    "on_guard_refused",
    "max_runs",
    "on_max_runs",
    "transition",
    "optional",
];

/// Workflow #428 S168-4: the effects a `read_list` step never declares beside it. Workflow #428
/// S168-LK: a key step's `key` among them, in a task of either execution mode (the gate reads no
/// mode), since a step plan admits a list reading; and (Workflow #501 S3) an external step's.
const READ_LIST_OTHER_EFFECTS: &[&str] = &[
    "click",
    "application",
    "select",
    "wait",
    "key",
    EXTERNAL_MEMBER,
];

/// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): the operation member that
/// declares an external step, and its members.
const EXTERNAL_MEMBER: &str = "external";
const EXTERNAL_MEMBERS: &[&str] = &["runner", "args", "max_ms"];

/// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"): the operation member
/// that declares how often a press step presses on its page, and the members of its parameter
/// form.
const PRESSES_MEMBER: &str = "presses";
const PRESSES_PARAMETER_MEMBERS: &[&str] = &["fact_key", "minus"];
/// Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): the one member of the third form
/// of `presses`, `{"maximum": true}`.
const PRESSES_MAXIMUM_MEMBER: &str = "maximum";
/// Workflow #477 LR-1: the click kinds that press a control once (a point, a box, an offset from a
/// target, a target); a drag, a swipe and a long press press no count.
const PRESS_CLICK_KINDS: &[&str] = &[
    "point",
    "rect",
    "specific_rect",
    "offset",
    "target",
    "target_center",
];
/// Workflow #477 LR-1: the effects beside which a press count is refused (a list reading's too,
/// [`read_list_member`]).
const PRESS_OTHER_EFFECTS: &[&str] = &["application", "select", "wait", "key", EXTERNAL_MEMBER];
/// Workflow #477 LR-1: the `from` of an application entry, any screen, which is no page.
const ANY_PAGE: &str = "any";

/// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the members of a
/// `resource_bookings` entry, every one required.
const BOOKING_MEMBERS: &[&str] = &[
    "id",
    "fact_key",
    "direction",
    "amount",
    "per",
    "on_outcomes",
    "max_runs",
];

/// Workflow #450 FL-1b: the members of a `field_lists` entry, every one required.
const FIELD_LIST_MEMBERS: &[&str] = &[
    "id",
    "group",
    "key_field",
    "key_column",
    "columns",
    "minimum_confidence_milli",
    "fact_key",
    "valid_for_ms",
    "start",
    "end",
];

/// The members a `field_lists` entry may hold: [`FIELD_LIST_MEMBERS`] and (READ-LOUD, `package`
/// revision 46) the optional [`READ_LIST_ON_UNRESOLVED`].
const FIELD_LIST_DECLARED: &[&str] = &[
    "id",
    "group",
    "key_field",
    "key_column",
    "columns",
    "minimum_confidence_milli",
    "fact_key",
    "valid_for_ms",
    "start",
    "end",
    READ_LIST_ON_UNRESOLVED,
];

/// Workflow #450 FL-1b: the members a field list's `start` or `end` may declare.
const FIELD_LIST_CONDITION_MEMBERS: &[&str] = &["page_ids", "required", "forbidden"];

/// Workflow #428 S168-4: the `value` of the feature `name` of a task's candidate layout, when
/// the layout declares it.
fn layout_feature_value<'v>(layout: &'v Value, name: &str) -> Option<&'v str> {
    super::array_field(layout, "features")
        .iter()
        .find(|feature| feature.get("name").and_then(Value::as_str) == Some(name))
        .and_then(|feature| feature.get("value").and_then(Value::as_str))
}

/// Members of one `checks` entry (`contracts/selection-graph.md`, section Checks).
const CHECK_MEMBERS: std::ops::RangeInclusive<usize> = 2..=8;
/// Workflow #390 EXEC-2: an operation's `observation_window`, by its `until`, with its required
/// unsigned members.
const OBSERVATION_WINDOW_MEMBERS: &[(&str, &[&str])] = &[
    ("window_end", &["window_ms"]),
    ("stable", &["window_ms", "frames"]),
];
/// Workflow #390 EXEC-2: an operation's `input_recheck`, by its `kind`, with its required unsigned
/// members (`still_frames`: Workflow #411 B12).
const INPUT_RECHECK_MEMBERS: &[(&str, &[&str])] = &[
    ("fresh_frame", &[]),
    ("stable_frames", &["frames"]),
    ("still_frames", &["frames"]),
];
/// Workflow #411 B12: the optional members of an `input_recheck` kind: its unsigned members, then
/// its rectangles (`{x, y, width, height}`).
const INPUT_RECHECK_OPTIONAL: &[(&str, &[&str], &[&str])] =
    &[("still_frames", &["max_distance_milli"], &["region"])];
/// Workflow #390 EXEC-1: an operation's `when` names its target under exactly one of these.
const WHEN_MEMBERS: &[&str] = &["present", "absent"];
/// Workflow #506 S1: the members of a task's `loop`; Workflow #506 S2 (package revision 34) adds
/// `reads`.
const LOOP_MEMBERS: &[&str] = &["first", "last", "rounds", "round_ms", "continue", "reads"];
/// Workflow #506 S2: how many reading marks a loop's `reads` names, at most (and at least one).
const MAX_LOOP_READS: usize = 16;
/// LINEAR-AGAIN: the members of a task's `again`, every one required.
const AGAIN_MEMBERS: &[&str] = &["first", "last", "at_most", "settle_ms"];
/// LINEAR-AGAIN: the rounds an `again` may ask for, and its longest settle.
const AGAIN_ROUNDS: std::ops::RangeInclusive<u64> = 2..=10;
const MAX_AGAIN_SETTLE_MS: u64 = 60_000;
/// Workflow #390 EXEC-1: the one value of an operation's `on_guard_refused`.
const GUARD_REFUSAL_NEXT_CANDIDATE: &str = "next_candidate";
/// Workflow #407 LOAD-2: the value of `expect_after.loading` that takes no loading page.
const LOADING_OFF: &str = "off";
/// Workflow #407 LOAD-2: the task schema a pack's loading copy declares its targets in.
const LOADING_TARGET_SCHEMA: &str = "0.9";
/// The match metric a recognition pack uses when its defaults name none.
const DEFAULT_MATCH_METRIC: &str = "ccorr_normed";

struct Declaration<'a> {
    file: &'a Path,
    schema: Option<&'a str>,
}

/// A refusal of `bundle`'s `task.json` at `pointer`, for a rule the parser checks while it
/// derives the pack, where the referenced targets may come from other tasks.
pub(super) fn task_declaration_error(
    bundle: &Bundle,
    pointer: &str,
    reason: ResourceDeclarationReason,
    detail: &str,
) -> CliError {
    let file = bundle.task_json_path();
    let mut error = Declaration {
        file: &file,
        schema: bundle.data.get("schema_version").and_then(Value::as_str),
    }
    .error(pointer, reason);
    error.message = format!("{}; {detail}", error.message);
    error
}

/// Where a source `region` stands, which decides the modes it takes: a static one (`full_frame`
/// or `rect`) anywhere, `template_relative` in a template's color check or an OCR target, and a
/// region between two templates in an OCR target only, checked against the task's coordinate
/// space `[width, height]`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RegionUse {
    Static,
    ColorCheck,
    OcrTarget([u64; 2]),
}

/// Workflow #428 CFL-2 (design CF v2 §5.12): whether an OCR target's source `region` is the whole
/// frame: `full_frame`, or a `rect` or `template_relative` region the size of `frame` (the
/// declared `coordinate_space`).
fn whole_frame_region(region: &Value, frame: [u64; 2]) -> bool {
    let size = |object: &Value| {
        [
            object.get("width").and_then(Value::as_u64),
            object.get("height").and_then(Value::as_u64),
        ]
    };
    let frame = [Some(frame[0]), Some(frame[1])];
    match region.get("mode").and_then(Value::as_str) {
        Some("full_frame") => true,
        Some("rect") => region.get("rect").is_some_and(|rect| size(rect) == frame),
        Some("template_relative") => size(region) == frame,
        _ => false,
    }
}

impl Declaration<'_> {
    /// Task schema `0.6` and later, which accept the declarations of pack schema `0.7`
    /// (`checks`, color digests, per-target `max_distance`, `guard.check` and
    /// `candidate_layouts`).
    fn schema_0_6_or_later(&self) -> bool {
        TaskSchema::at_least(self.schema, TaskSchema::V0_6)
    }

    /// Workflow #392 DA-5a: whether the declaration's schema names no task schema at or after
    /// `schema`, where a member `schema` introduces is unconsumed.
    fn schema_before(&self, schema: TaskSchema) -> bool {
        !TaskSchema::at_least(self.schema, schema)
    }

    fn control(&self, value: &Value) -> CliOutcome<()> {
        let object = self.object(
            value,
            "",
            &[
                "schema_version",
                "package_id",
                "execution_mode",
                "game",
                "server",
                "resolution",
                "entry_task_id",
                "resource_root",
                "phases",
                "capture_interval_ms",
                "timeout_ms",
                "step_timeout_ms",
                "max_steps",
                "stop_on_confirmation",
                "stability_termination",
                "prerequisite_package_id",
                "provides",
                "store_update",
                // Workflow #463 V1 (contracts/package-variables.md).
                "variables",
            ],
        )?;
        if object.contains_key("phases")
            && self.schema != Some(actingcommand_contract::PHASED_CONTROL_SCHEMA)
        {
            return Err(self.error("/phases", ResourceDeclarationReason::UnconsumedField));
        }
        if let Some(provides) = object.get("provides") {
            self.provides(provides)?;
        }
        if let Some(store_update) = object.get("store_update") {
            self.store_update(store_update)?;
        }
        if let Some(variables) = object.get("variables") {
            self.variables(variables, object.get("provides"))?;
        }
        for (field, value) in object {
            let pointer = child("", field);
            match field.as_str() {
                "resolution" => {
                    let resolution = self.object(value, &pointer, &["width", "height"])?;
                    for field in ["width", "height"] {
                        self.unsigned(
                            self.required(resolution, &pointer, field)?,
                            &child(&pointer, field),
                        )?;
                    }
                }
                "phases" => self.phases(value, &pointer)?,
                "stability_termination" => self.stability(value, &pointer)?,
                "stop_on_confirmation" if !value.is_null() => self.boolean(value, &pointer)?,
                "capture_interval_ms" | "timeout_ms" | "step_timeout_ms" | "max_steps"
                    if !value.is_null() =>
                {
                    self.unsigned(value, &pointer)?
                }
                "schema_version"
                | "package_id"
                | "execution_mode"
                | "game"
                | "server"
                | "entry_task_id"
                | "prerequisite_package_id" => self.string(value, &pointer)?,
                "resource_root" if !value.is_null() => self.string(value, &pointer)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn manifest(&self, value: &Value) -> CliOutcome<()> {
        let object = self.object(
            value,
            "",
            &["schema_version", "entry_task_id", "hashes", "files"],
        )?;
        for (field, value) in object {
            let pointer = child("", field);
            match field.as_str() {
                "schema_version" | "entry_task_id" => self.string(value, &pointer)?,
                "hashes" => {
                    let hashes = value.as_object().ok_or_else(|| {
                        self.error(&pointer, ResourceDeclarationReason::InvalidType)
                    })?;
                    for (path, hash) in hashes {
                        self.string(hash, &child(&pointer, path))?;
                    }
                }
                "files" => {
                    for (index, file) in self.array(value, &pointer)?.iter().enumerate() {
                        let pointer = child(&pointer, &index.to_string());
                        let file =
                            self.object(file, &pointer, &["path", "sha256", "hash", "bytes"])?;
                        self.string(
                            self.required(file, &pointer, "path")?,
                            &child(&pointer, "path"),
                        )?;
                        for (field, value) in file {
                            if field == "bytes" {
                                // PackageValidationResponse preserves the declared manifest metadata.
                                self.unsigned(value, &child(&pointer, field))?;
                            } else if !value.is_null() {
                                self.string(value, &child(&pointer, field))?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn navigation_coordinate(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let coordinate = value
            .as_i64()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        i32::try_from(coordinate)
            .map(|_| ())
            .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))
    }

    fn point(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if let Some(point) = value.as_str() {
            let parts: Vec<_> = point.split(',').collect();
            if parts.len() != 2 || parts.iter().any(|part| part.trim().parse::<i32>().is_err()) {
                return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
            }
        } else if let Some(point) = value.as_array() {
            if point.len() != 2 {
                return Err(self.error(pointer, ResourceDeclarationReason::InvalidType));
            }
            for (index, value) in point.iter().enumerate() {
                self.navigation_coordinate(value, &child(pointer, &index.to_string()))?;
            }
        } else {
            let object = self.object(value, pointer, &["x", "y"])?;
            for field in ["x", "y"] {
                self.navigation_coordinate(
                    self.required(object, pointer, field)?,
                    &child(pointer, field),
                )?;
            }
        }
        Ok(())
    }

    fn navigation_click(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let kind = value.get("kind").and_then(Value::as_str);
        // Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): a
        // navigation click with a box or a point of its own may name the anchor it moves with, as
        // an operation's click does; one that follows a target, a segmented drag and a path drag,
        // which the Lab presses no other way, take none.
        if let Some(anchor) = value.get(DISPLAY_ANCHOR_MEMBER) {
            let anchor_pointer = child(pointer, DISPLAY_ANCHOR_MEMBER);
            self.anchor_word(anchor, &anchor_pointer)?;
            if matches!(
                kind,
                Some(
                    "target"
                        | "target_center"
                        | "offset"
                        | "single_touch_drag_with_vertical_brake_v1"
                        | PATH_DRAG_KIND
                )
            ) {
                return Err(self.error(&anchor_pointer, ResourceDeclarationReason::UnconsumedField));
            }
        }
        let fields: &[&str] = match kind {
            // Workflow #522 S4d: `display_anchor`, checked above.
            Some("point") => &["kind", "point", "x", "y", DISPLAY_ANCHOR_MEMBER],
            Some("rect") | None => &["kind", "x", "y", "width", "height", DISPLAY_ANCHOR_MEMBER],
            Some("target" | "target_center") => {
                if value.get("offset").is_some() {
                    return Err(self.error(
                        &child(pointer, "offset"),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
                &["kind", "target_id"]
            }
            Some("drag") => &["kind", "from", "to", "duration_ms", DISPLAY_ANCHOR_MEMBER],
            // Generated task metadata preserves this supported contained-task action.
            // Workflow #406 T3: and the path drag, with its `box_rect`.
            Some("single_touch_drag_with_vertical_brake_v1" | "single_touch_path_drag_v1") => {
                return self.click(value, pointer, true);
            }
            Some("long_press" | "long_tap" | "offset" | "specific_rect") => {
                return self.click(value, pointer, false);
            }
            _ => {
                return Err(self.error(
                    &child(pointer, "kind"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        };
        let object = self.object(value, pointer, fields)?;
        let required: &[&str] = match kind {
            Some("point") if object.contains_key("point") => &["point"],
            Some("point") => &["x", "y"],
            Some("rect") | None => &["x", "y", "width", "height"],
            Some("target" | "target_center") => &["target_id"],
            Some("drag") => &["from", "to"],
            _ => &[],
        };
        for field in required {
            self.required(object, pointer, field)?;
        }
        for (field, value) in object {
            let pointer = child(pointer, field);
            match field.as_str() {
                "kind" | "target_id" => self.string(value, &pointer)?,
                "point" => self.point(value, &pointer)?,
                // Workflow #522 S4d: a drag's anchor stands on the drag, never on one of its ends.
                "from" | "to" if value.get(DISPLAY_ANCHOR_MEMBER).is_some() => {
                    return Err(self.error(
                        &child(&pointer, DISPLAY_ANCHOR_MEMBER),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
                "from" | "to" => self.navigation_click(value, &pointer)?,
                "duration_ms" => self.unsigned(value, &pointer)?,
                "x" | "y" | "width" | "height" => {
                    self.navigation_coordinate(value, &pointer)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn navigation(&self, value: &Value) -> CliOutcome<()> {
        let object = self.object(
            value,
            "",
            &[
                "schema_version",
                "converter_schema_version",
                "generated",
                "generated_by",
                "game",
                "server",
                "coordinate_space",
                "control_points",
                "navigation",
                "page_operations",
                "destructive_actions",
            ],
        )?;
        // Source metadata may contain only control points; generated edges are
        // validated when declared.
        for (field, value) in object {
            let pointer = child("", field);
            match field.as_str() {
                "schema_version"
                | "converter_schema_version"
                | "generated_by"
                | "game"
                | "server" => self.string(value, &pointer)?,
                "generated" => self.boolean(value, &pointer)?,
                "coordinate_space" => {
                    let object = self.object(value, &pointer, &["width", "height"])?;
                    for field in ["width", "height"] {
                        self.unsigned(
                            self.required(object, &pointer, field)?,
                            &child(&pointer, field),
                        )?;
                    }
                }
                "control_points" => {
                    for (index, point) in self.array(value, &pointer)?.iter().enumerate() {
                        self.control_point(point, &child(&pointer, &index.to_string()))?;
                    }
                }
                "navigation" | "page_operations" | "destructive_actions" => {
                    for (index, entry) in self.array(value, &pointer)?.iter().enumerate() {
                        let pointer = child(&pointer, &index.to_string());
                        let fields: &[&str] = if field == "navigation" {
                            &["id", "from_page", "to_page", "to_pages", "click", "source"]
                        } else {
                            &[
                                "task_id",
                                "page",
                                "id",
                                "purpose",
                                "click",
                                "expect_after",
                                "verify_template",
                                "consumes",
                                "produces",
                            ]
                        };
                        let entry = self.object(entry, &pointer, fields)?;
                        if field == "navigation" {
                            for name in ["id", "from_page"] {
                                self.string(
                                    self.required(entry, &pointer, name)?,
                                    &child(&pointer, name),
                                )?;
                            }
                            // Workflow #390 LAB-2: an edge has one destination (`to_page`) or,
                            // for an operation whose `to` is a page set, every page it may
                            // reach (`to_pages`, at least one), never both.
                            match (entry.get("to_page"), entry.get("to_pages")) {
                                (Some(_), Some(_)) => {
                                    return Err(self.error(
                                        &child(&pointer, "to_pages"),
                                        ResourceDeclarationReason::UnknownField,
                                    ));
                                }
                                (None, Some(pages)) => {
                                    let pages_pointer = child(&pointer, "to_pages");
                                    let pages = self.array(pages, &pages_pointer)?;
                                    if pages.is_empty() {
                                        return Err(self.error(
                                            &pages_pointer,
                                            ResourceDeclarationReason::InvalidValue,
                                        ));
                                    }
                                    for (index, page) in pages.iter().enumerate() {
                                        self.string(
                                            page,
                                            &child(&pages_pointer, &index.to_string()),
                                        )?;
                                    }
                                }
                                _ => {
                                    self.string(
                                        self.required(entry, &pointer, "to_page")?,
                                        &child(&pointer, "to_page"),
                                    )?;
                                }
                            }
                        }
                        if field == "navigation" || field == "destructive_actions" {
                            self.required(entry, &pointer, "click")?;
                        }
                        for (field, value) in entry {
                            let pointer = child(&pointer, field);
                            match field.as_str() {
                                "click" => self.navigation_click(value, &pointer)?,
                                // Workflow #390 LAB-2: checked above.
                                "to_pages" => {}
                                "consumes" | "produces" => self.strings(value, &pointer)?,
                                "expect_after" if !value.is_null() => {
                                    let expected = self.object(
                                        value,
                                        &pointer,
                                        &["page_id", "timeout_ms", "interval_ms"],
                                    )?;
                                    self.page(
                                        self.required(expected, &pointer, "page_id")?,
                                        &child(&pointer, "page_id"),
                                    )?;
                                    for field in ["timeout_ms", "interval_ms"] {
                                        if let Some(value) =
                                            expected.get(field).filter(|value| !value.is_null())
                                        {
                                            self.unsigned(value, &child(&pointer, field))?;
                                        }
                                    }
                                }
                                "expect_after" => {}
                                _ if !value.is_null() => self.string(value, &pointer)?,
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn operation(&self, value: &Value, pointer: &str, canonical: bool) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &[
                "id",
                "from",
                "to",
                "expect_after",
                "click",
                "application",
                "select",
                "on_error",
                "retryable",
                "max_attempts",
                "retry_interval_ms",
                "timeout_ms",
                "pre_delay_ms",
                "post_delay_ms",
                "pre_wait_freezes_ms",
                "post_wait_freezes_ms",
                "effect",
                "destructive",
                "guard",
                "unguarded_trusted_coordinate",
                "verify_template",
                "consumes",
                "produces",
                "purpose",
                "verified_live",
                "provenance",
                "threshold",
                "method",
                "mask",
                "maskRange",
                "rect_move",
                "maa_task",
                "maa_task_id",
                "transition",
                "optional",
                "observation_window",
                "input_recheck",
                "when",
                "on_guard_refused",
                "max_runs",
                "on_max_runs",
                "wait",
                read_list_member(),
                // Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): a key step.
                "key",
                // Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page").
                PRESSES_MEMBER,
                // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps").
                EXTERNAL_MEMBER,
            ],
        )?;
        if object.get("verify_template").is_none_or(Value::is_null) {
            for field in [
                "threshold",
                "method",
                "mask",
                "maskRange",
                "rect_move",
                "maa_task",
                "maa_task_id",
            ] {
                if object.contains_key(field) {
                    return Err(self.error(
                        &child(pointer, field),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
            }
        }
        // Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): a
        // `rect_move` makes the click an offset from the box its template finds, which follows that
        // box, so the click names no anchor of its own.
        if declares(object, "rect_move")
            && object
                .get("click")
                .is_some_and(|click| click.get(DISPLAY_ANCHOR_MEMBER).is_some())
        {
            return Err(self.error(
                &child(&child(pointer, "click"), DISPLAY_ANCHOR_MEMBER),
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        for field in ["id", "from"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        // Exactly one effect: `click`, the `application` effect of slice #316-B3, or a select
        // step (Workflow #308; task schema `0.6` and later). #411 B36/B19 (A35-S3): or a wait
        // step (task schema `0.9`), which makes no input; Runtime admission refuses a wait step
        // that declares another effect (`wait_member_refused`).
        if object.contains_key("select") && !self.schema_0_6_or_later() {
            return Err(self.error(
                &child(pointer, "select"),
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        let wait = object.get("wait").filter(|value| !value.is_null());
        if let Some(wait) = wait {
            self.wait(wait, &child(pointer, "wait"))?;
        }
        // Workflow #428 S168-4: or a list reading (task schema `0.9`), the step's only effect;
        // the task-level rules and its references are `list_readings`'.
        let read_list = object
            .get(read_list_member())
            .filter(|value| !value.is_null());
        if let Some(read_list) = read_list {
            self.read_list_step(object, read_list, pointer)?;
        }
        // Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): or a key step, `{"key":
        // "<word>"}` (its shape below); Runtime admission holds its word to the vocabulary, its
        // mode to `linear_steps` and a key beside another effect to `operation_effect`.
        let key = object.get("key").filter(|value| !value.is_null());
        // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): or an external step
        // (its shape below); Runtime admission holds its values, its mode to `linear_steps` and
        // another effect beside it to `operation_effect`.
        let external = object.get(EXTERNAL_MEMBER).filter(|value| !value.is_null());
        match (
            object.get("click").filter(|value| !value.is_null()),
            object.get("application").filter(|value| !value.is_null()),
            object.get("select").filter(|value| !value.is_null()),
        ) {
            (Some(click), None, None) => self.click(click, &child(pointer, "click"), canonical)?,
            (None, Some(application), None) => {
                self.application(application, &child(pointer, "application"))?;
            }
            (None, None, Some(select)) => self.select_step(object, select, pointer)?,
            (Some(_), Some(_), None) => {
                return Err(self.error(
                    &child(pointer, "application"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            (_, _, Some(_)) => {
                return Err(self.error(
                    &child(pointer, "select"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            (None, None, None)
                if wait.is_some() || read_list.is_some() || key.is_some() || external.is_some() => {
            }
            (None, None, None) => {
                let click = self.required(object, pointer, "click")?;
                self.click(click, &child(pointer, "click"), canonical)?;
            }
        }
        for (field, value) in object {
            let pointer = child(pointer, field);
            match field.as_str() {
                "to" if !value.is_null() => self.page(value, &pointer)?,
                "expect_after" if !value.is_null() => {
                    let expected = self.object(
                        value,
                        &pointer,
                        &[
                            "page_id",
                            "timeout_ms",
                            "interval_ms",
                            "expect_identity",
                            "wait_page",
                            "target_present",
                            "target_gone",
                            "loading",
                        ],
                    )?;
                    // #411 B36/B19 (A35-S3): `{page_id, max_ms}`, task schema `0.9` only.
                    if let Some(wait_page) =
                        expected.get("wait_page").filter(|value| !value.is_null())
                    {
                        self.wait_page(wait_page, &child(&pointer, "wait_page"))?;
                    }
                    // Workflow #407 LOAD-2: `"off"` or `{except?, add?, max_ms?}`, task schema
                    // `0.9` only.
                    if let Some(loading) = expected.get("loading").filter(|value| !value.is_null())
                    {
                        self.loading(loading, &child(&pointer, "loading"))?;
                    }
                    // ACT-4 (Workflow #407): arrays of target names, task schema `0.9` only.
                    for member in ["target_present", "target_gone"] {
                        if let Some(targets) = expected.get(member).filter(|value| !value.is_null())
                        {
                            self.expected_targets(targets, &child(&pointer, member))?;
                        }
                    }
                    self.page(
                        self.required(expected, &pointer, "page_id")?,
                        &child(&pointer, "page_id"),
                    )?;
                    for field in ["timeout_ms", "interval_ms"] {
                        if let Some(value) = expected.get(field).filter(|value| !value.is_null()) {
                            self.unsigned(value, &child(&pointer, field))?;
                        }
                    }
                    // Workflow #308 SEL-L4b (S0 §1.3): `{target_id, choice_of}`, both strings;
                    // SEL-L4b-T adds the template path `templates`, an array of `{id,
                    // target_id}` strings. Runtime admission checks that exactly one path is
                    // declared, its targets and the step it names.
                    if let Some(identity) = expected
                        .get("expect_identity")
                        .filter(|value| !value.is_null())
                    {
                        let identity_pointer = child(&pointer, "expect_identity");
                        let identity = self.object(
                            identity,
                            &identity_pointer,
                            &["target_id", "choice_of", "templates"],
                        )?;
                        self.string(
                            self.required(identity, &identity_pointer, "choice_of")?,
                            &child(&identity_pointer, "choice_of"),
                        )?;
                        if let Some(target) =
                            identity.get("target_id").filter(|value| !value.is_null())
                        {
                            self.string(target, &child(&identity_pointer, "target_id"))?;
                        }
                        if let Some(templates) =
                            identity.get("templates").filter(|value| !value.is_null())
                        {
                            let templates_pointer = child(&identity_pointer, "templates");
                            for (index, entry) in self
                                .array(templates, &templates_pointer)?
                                .iter()
                                .enumerate()
                            {
                                let entry_pointer = child(&templates_pointer, &index.to_string());
                                let entry =
                                    self.object(entry, &entry_pointer, &["id", "target_id"])?;
                                for field in ["id", "target_id"] {
                                    self.string(
                                        self.required(entry, &entry_pointer, field)?,
                                        &child(&entry_pointer, field),
                                    )?;
                                }
                            }
                        }
                    }
                }
                "on_error" | "effect" | "verify_template" | "purpose" | "maa_task"
                | "maa_task_id"
                    if !value.is_null() =>
                {
                    self.string(value, &pointer)?
                }
                "retryable" | "verified_live" if !value.is_null() => {
                    self.boolean(value, &pointer)?
                }
                "unguarded_trusted_coordinate" => self.boolean(value, &pointer)?,
                "max_attempts"
                | "retry_interval_ms"
                | "timeout_ms"
                | "pre_delay_ms"
                | "post_delay_ms"
                | "pre_wait_freezes_ms"
                | "post_wait_freezes_ms"
                    if !value.is_null() =>
                {
                    self.unsigned(value, &pointer)?
                }
                "destructive" => {
                    return Err(self.error(&pointer, ResourceDeclarationReason::UnconsumedField));
                }
                "consumes" | "produces" => self.strings(value, &pointer)?,
                "guard" if !value.is_null() => self.guard(value, &pointer)?,
                "provenance" if !value.is_null() => {
                    // Authoring/package output and Lab records preserve the original JSON;
                    // navigation_ref also feeds the generated navigation source.
                    let provenance = value.as_object().ok_or_else(|| {
                        self.error(&pointer, ResourceDeclarationReason::InvalidType)
                    })?;
                    if let Some(value) = provenance.get("navigation_ref") {
                        self.string(value, &child(&pointer, "navigation_ref"))?;
                    }
                }
                "threshold" => self.number(value, &pointer)?,
                "method" => self.method(value, &pointer)?,
                "mask" | "maskRange" => {
                    return Err(self.error(&pointer, ResourceDeclarationReason::UnconsumedField));
                }
                "rect_move" => self.rect_move(value, &pointer)?,
                "transition" if !value.is_null() => self.transition(value, &pointer)?,
                "optional" if !value.is_null() => self.optional(value, &pointer)?,
                "observation_window" if !value.is_null() => {
                    self.tagged(value, &pointer, "until", OBSERVATION_WINDOW_MEMBERS, &[])?;
                }
                "input_recheck" if !value.is_null() => {
                    self.tagged(
                        value,
                        &pointer,
                        "kind",
                        INPUT_RECHECK_MEMBERS,
                        INPUT_RECHECK_OPTIONAL,
                    )?;
                }
                "when" if !value.is_null() => self.when(value, &pointer)?,
                "on_guard_refused" if !value.is_null() => {
                    self.on_guard_refused(value, &pointer)?;
                }
                "max_runs" if !value.is_null() => self.max_runs(value, &pointer)?,
                "on_max_runs" if !value.is_null() => self.on_max_runs(value, &pointer)?,
                "key" if !value.is_null() => self.key_effect(value, &pointer)?,
                EXTERNAL_MEMBER if !value.is_null() => self.external_effect(value, &pointer)?,
                _ => {}
            }
        }
        // Workflow #477 LR-1: a press count, once the step's effect and its pages are checked.
        if let Some(presses) = object.get(PRESSES_MEMBER).filter(|value| !value.is_null()) {
            self.presses(object, presses, pointer)?;
        }
        Ok(())
    }

    /// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"; the coordinator's
    /// ruling 6): the `presses` of the operation `operation` at `pointer`. It stands only on a
    /// press, a click of a kind that presses once ([`PRESS_CLICK_KINDS`]) and no other effect, and
    /// only on a step that stays on its page ([`stays_on_its_page`]): `InvalidValue` at the member
    /// otherwise; and a press step declares no retry (`retryable` `true` is `InvalidValue` at it),
    /// since a retry would press again after a press it cannot tell was taken. Its value is a whole
    /// number from 1 to 1000 (another type `InvalidType`, a number out of that range
    /// `InvalidValue`), or `{"fact_key": <key>, "minus"?: <1 to 1000>}`, `<key>` a key a page
    /// graph's fact cap takes (fix round 1: `actingcommand_contract::validate_fact_cap_key`, the
    /// one definition, `session.dispatch.schedule.run_cap` and `session.dispatch.parameter.<name>`
    /// among them; another key `InvalidValue` at `fact_key`, a `minus` out of range `InvalidValue`
    /// at it; `UnknownField`, `MissingField` and `InvalidType` at their members). Where the step
    /// stands in its task is [`Self::presses_entered`]'s. Runtime admission holds the mode and
    /// takes the step into its plan. Workflow #506 S4: or `{"maximum": true}`, an object that
    /// writes `maximum` and no other member (another member beside it `UnknownField` at that
    /// member, a value that is no Boolean `InvalidType` at `maximum`, `false` `InvalidValue` at it:
    /// the member is written only to ask for the maximum).
    fn presses(
        &self,
        operation: &Map<String, Value>,
        value: &Value,
        pointer: &str,
    ) -> CliOutcome<()> {
        let presses_pointer = child(pointer, PRESSES_MEMBER);
        let invalid = |at: &str| self.error(at, ResourceDeclarationReason::InvalidValue);
        let other_effect = PRESS_OTHER_EFFECTS
            .iter()
            .copied()
            .chain([read_list_member()])
            .any(|effect| declares(operation, effect));
        let press = operation
            .get("click")
            .and_then(|click| click.get("kind"))
            .and_then(Value::as_str)
            .is_some_and(|kind| PRESS_CLICK_KINDS.contains(&kind));
        if other_effect || !press || !stays_on_its_page(operation) {
            return Err(invalid(&presses_pointer));
        }
        if operation.get("retryable") == Some(&Value::Bool(true)) {
            return Err(invalid(&child(pointer, "retryable")));
        }
        let most = u64::from(actingcommand_contract::MAX_DESIGNATED_EFFECT_REPEATS);
        let in_range = |count: u64| (1..=most).contains(&count);
        if !value.is_object() {
            self.unsigned(value, &presses_pointer)?;
            if !value.as_u64().is_some_and(in_range) {
                return Err(invalid(&presses_pointer));
            }
            return Ok(());
        }
        // Workflow #506 S4: the third form, `{"maximum": true}`, alone.
        if let Some(maximum) = value.get(PRESSES_MAXIMUM_MEMBER) {
            self.object(value, &presses_pointer, &[PRESSES_MAXIMUM_MEMBER])?;
            let maximum_pointer = child(&presses_pointer, PRESSES_MAXIMUM_MEMBER);
            self.boolean(maximum, &maximum_pointer)?;
            if maximum.as_bool() != Some(true) {
                return Err(invalid(&maximum_pointer));
            }
            return Ok(());
        }
        let parameter = self.object(value, &presses_pointer, PRESSES_PARAMETER_MEMBERS)?;
        let fact_pointer = child(&presses_pointer, "fact_key");
        let fact_key = self.required(parameter, &presses_pointer, "fact_key")?;
        self.string(fact_key, &fact_pointer)?;
        // Fix round 1 (the coordinator's ruling): the keys a page graph's fact cap takes, by the
        // one definition of that check (`session.dispatch.schedule.run_cap` among them).
        if !fact_key
            .as_str()
            .is_some_and(|key| actingcommand_contract::validate_fact_cap_key(key).is_ok())
        {
            return Err(invalid(&fact_pointer));
        }
        if let Some(minus) = parameter.get("minus").filter(|value| !value.is_null()) {
            let minus_pointer = child(&presses_pointer, "minus");
            self.unsigned(minus, &minus_pointer)?;
            if !minus.as_u64().is_some_and(in_range) {
                return Err(invalid(&minus_pointer));
            }
        }
        Ok(())
    }

    /// Workflow #477 LR-1 fix round 1 (`contracts/linear-steps.md`, "Pressing on one page"; the
    /// coordinator's ruling on the review of the slice): a press step's presses add to the number
    /// its page shows when the step begins, so the run opens that page itself before it presses: a
    /// step that declares `presses` stands after a step of the same task, `operations` at
    /// `pointer`, that leads into its page from another page (its declared destination, `to` or
    /// `expect_after.page_id`, that page and its `from` another, as written); never first. A page
    /// left open by an earlier run is then never pressed on again. `InvalidValue` at the member
    /// otherwise.
    fn presses_entered(&self, operations: &[Value], pointer: &str) -> CliOutcome<()> {
        for (index, operation) in operations.iter().enumerate() {
            let Some(page) = operation
                .as_object()
                .filter(|object| declares(object, PRESSES_MEMBER))
                .and_then(|object| object.get("from"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let entered = operations[..index]
                .iter()
                .filter_map(Value::as_object)
                .any(|earlier| {
                    earlier.get("from").and_then(Value::as_str) != Some(page)
                        && declared_destinations(earlier).any(|declared| names_page(declared, page))
                });
            if !entered {
                return Err(self.error(
                    &child(&child(pointer, &index.to_string()), PRESSES_MEMBER),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    /// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): a key step's `key`, `{"key":
    /// "<word>"}`, the word a string, nothing else. Runtime admission holds the word to the
    /// vocabulary (`reason=key_unknown`), so a word it does not know is no shape error here.
    fn key_effect(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["key"])?;
        self.string(
            self.required(object, pointer, "key")?,
            &child(pointer, "key"),
        )
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): an external step's
    /// `external`, `{"runner": "<id>", "args"?: ["<text>", ...], "max_ms": <unsigned>}`, nothing
    /// else (`UnknownField`, `MissingField`, `InvalidType` at their members). Runtime admission holds
    /// the runner's form, the limit's range and each argument's spelling, so none of them is a
    /// shape error here.
    fn external_effect(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, EXTERNAL_MEMBERS)?;
        self.string(
            self.required(object, pointer, "runner")?,
            &child(pointer, "runner"),
        )?;
        self.unsigned(
            self.required(object, pointer, "max_ms")?,
            &child(pointer, "max_ms"),
        )?;
        if let Some(args) = object.get("args").filter(|value| !value.is_null()) {
            self.strings(args, &child(pointer, "args"))?;
        }
        Ok(())
    }

    /// #411 B36/B19 (A35-S3): a wait step's `wait`, task schema `0.9` only (`UnconsumedField`
    /// before it): `{"max_ms": <unsigned>, "on_timeout"?: "<key>"}`, nothing else. Runtime
    /// admission checks the values and the operation's other members.
    fn wait(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, &["max_ms", "on_timeout"])?;
        self.unsigned(
            self.required(object, pointer, "max_ms")?,
            &child(pointer, "max_ms"),
        )?;
        if let Some(key) = object.get("on_timeout").filter(|value| !value.is_null()) {
            self.string(key, &child(pointer, "on_timeout"))?;
        }
        Ok(())
    }

    /// #411 B36/B19 (A35-S3): a confirmation's `expect_after.wait_page`, task schema `0.9` only
    /// (`UnconsumedField` before it): `{"page_id": "<page>", "max_ms": <unsigned>}`, nothing
    /// else. Runtime admission checks the page and the value.
    fn wait_page(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, &["page_id", "max_ms"])?;
        self.string(
            self.required(object, pointer, "page_id")?,
            &child(pointer, "page_id"),
        )?;
        self.unsigned(
            self.required(object, pointer, "max_ms")?,
            &child(pointer, "max_ms"),
        )
    }

    /// Workflow #407 LOAD-2: a confirmation's `expect_after.loading`, task schema `0.9` only
    /// (`UnconsumedField` before it): the string `off` (`InvalidValue` for another string), or an
    /// object with the optional members `except` and `add` (arrays of strings) and `max_ms` (an
    /// unsigned integer), nothing else. Runtime admission checks the pages and the value.
    fn loading(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        match value {
            Value::String(text) if text == LOADING_OFF => Ok(()),
            Value::String(_) => Err(self.error(pointer, ResourceDeclarationReason::InvalidValue)),
            Value::Object(_) => {
                let object = self.object(value, pointer, &["except", "add", "max_ms"])?;
                for member in ["except", "add"] {
                    if let Some(pages) = object.get(member).filter(|value| !value.is_null()) {
                        self.strings(pages, &child(pointer, member))?;
                    }
                }
                if let Some(max_ms) = object.get("max_ms").filter(|value| !value.is_null()) {
                    self.unsigned(max_ms, &child(pointer, "max_ms"))?;
                }
                Ok(())
            }
            _ => Err(self.error(pointer, ResourceDeclarationReason::InvalidType)),
        }
    }

    /// ACT-4 (Workflow #407): a confirmation's `expect_after.target_present` or `target_gone`,
    /// task schema `0.9` only (`UnconsumedField` before it): an array of target names (strings).
    /// Runtime admission checks the targets.
    fn expected_targets(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        self.strings(value, pointer)
    }

    /// #411 B16 part 1: an operation's `max_runs`, task schema `0.9` only (`UnconsumedField`
    /// before it): an unsigned integer. Runtime admission checks 1..=1000 and that `on_max_runs`
    /// comes with it.
    fn max_runs(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        self.unsigned(value, pointer)
    }

    /// #411 B16 part 1: an operation's `on_max_runs`, task schema `0.9` only (`UnconsumedField`
    /// before it): the string `next_candidate` or `{"outcome_key": "<key>"}`, nothing else.
    fn on_max_runs(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        self.keyed_end(value, pointer, &["outcome_key"])
    }

    /// #411 B16 part 1 and B22: the string `next_candidate`, or an object with a string
    /// `outcome_key` and, among `members`, other optional string members.
    fn keyed_end(&self, value: &Value, pointer: &str, members: &[&str]) -> CliOutcome<()> {
        match value {
            Value::String(text) if text == GUARD_REFUSAL_NEXT_CANDIDATE => Ok(()),
            Value::String(_) => Err(self.error(pointer, ResourceDeclarationReason::InvalidValue)),
            Value::Object(_) => {
                let object = self.object(value, pointer, members)?;
                self.string(
                    self.required(object, pointer, "outcome_key")?,
                    &child(pointer, "outcome_key"),
                )?;
                for member in members.iter().filter(|member| **member != "outcome_key") {
                    if let Some(value) = object.get(*member).filter(|value| !value.is_null()) {
                        self.string(value, &child(pointer, member))?;
                    }
                }
                Ok(())
            }
            _ => Err(self.error(pointer, ResourceDeclarationReason::InvalidType)),
        }
    }

    /// An optional operation (Workflow #339, `linear_steps` only): `{"settle_ms"}`, nothing
    /// else. Runtime admission checks the value.
    fn optional(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["settle_ms"])?;
        self.unsigned(
            self.required(object, pointer, "settle_ms")?,
            &child(pointer, "settle_ms"),
        )
    }

    /// Workflow #390 EXEC-2: an operation's `observation_window` or `input_recheck`, task schema
    /// `0.9` only (`UnconsumedField` before it): an object whose `tag` names one of `variants`,
    /// with that variant's unsigned members, all required, the optional members `optional`
    /// gives it (Workflow #411 B12: unsigned members, then rectangles), and nothing else. Runtime
    /// admission checks the values.
    fn tagged(
        &self,
        value: &Value,
        pointer: &str,
        tag: &str,
        variants: &[(&str, &[&str])],
        optional: &[(&str, &[&str], &[&str])],
    ) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = value
            .as_object()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        let tag_pointer = child(pointer, tag);
        let name = self
            .required(object, pointer, tag)?
            .as_str()
            .ok_or_else(|| self.error(&tag_pointer, ResourceDeclarationReason::InvalidType))?;
        let members = variants
            .iter()
            .find(|(variant, _)| *variant == name)
            .map(|(_, members)| *members)
            .ok_or_else(|| self.error(&tag_pointer, ResourceDeclarationReason::InvalidValue))?;
        let (unsigned, rects) = optional
            .iter()
            .find(|(variant, _, _)| *variant == name)
            .map_or((&[][..], &[][..]), |(_, unsigned, rects)| {
                (*unsigned, *rects)
            });
        let allowed = std::iter::once(tag)
            .chain(members.iter().copied())
            .chain(unsigned.iter().copied())
            .chain(rects.iter().copied())
            .collect::<Vec<_>>();
        let object = self.object(value, pointer, &allowed)?;
        for member in members {
            self.unsigned(
                self.required(object, pointer, member)?,
                &child(pointer, member),
            )?;
        }
        let declared = |member: &str| object.get(member).filter(|value| !value.is_null());
        for &member in unsigned {
            if let Some(value) = declared(member) {
                self.unsigned(value, &child(pointer, member))?;
            }
        }
        for &member in rects {
            if let Some(value) = declared(member) {
                self.rect(value, &child(pointer, member))?;
            }
        }
        Ok(())
    }

    /// Workflow #390 EXEC-1: an operation's `when`, task schema `0.9` only (`UnconsumedField`
    /// before it): `{"present": "<target>"}` or `{"absent": "<target>"}`, one member naming a
    /// target, nothing else. Runtime admission checks the target.
    fn when(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, WHEN_MEMBERS)?;
        let mut declared = WHEN_MEMBERS
            .iter()
            .filter_map(|member| object.get(*member).map(|target| (*member, target)));
        match (declared.next(), declared.next()) {
            (Some((member, target)), None) => self.string(target, &child(pointer, member)),
            (None, _) => Err(self.error(pointer, ResourceDeclarationReason::MissingField)),
            (Some(_), Some(_)) => Err(self.error(pointer, ResourceDeclarationReason::InvalidValue)),
        }
    }

    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): a task's `loop` at
    /// `pointer`, task schema `0.9` only (`UnconsumedField` before it): an object of `first` and
    /// `last` (strings, the ids of operations), `rounds` (`{"at_most": <1 to 1000>}`), `round_ms`
    /// (a whole number from 1) and the optional `continue`, of the form of an operation's `when`
    /// ([`Self::when`]); `UnknownField`, `MissingField` and `InvalidType` at their members, a
    /// number out of its range `InvalidValue` at it. Runtime admission holds the mode, the ids, the
    /// pages, the steps and the bounds. Workflow #506 S2: and the optional `reads`, an array of 1
    /// to [`MAX_LOOP_READS`] strings, the ids of reading marks (`InvalidType` at an entry that is no
    /// string or at a member that is no array, `InvalidValue` at an array of no entry or of more);
    /// runtime admission holds that each names a reading mark of the loop page, once.
    fn task_loop(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let invalid = |at: &str| self.error(at, ResourceDeclarationReason::InvalidValue);
        let object = self.object(value, pointer, LOOP_MEMBERS)?;
        for field in ["first", "last"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        let rounds_pointer = child(pointer, "rounds");
        let rounds = self.object(
            self.required(object, pointer, "rounds")?,
            &rounds_pointer,
            &["at_most"],
        )?;
        let at_most_pointer = child(&rounds_pointer, "at_most");
        let at_most = self.required(rounds, &rounds_pointer, "at_most")?;
        self.unsigned(at_most, &at_most_pointer)?;
        // The most rounds, the most repeats a step or an effect set may make.
        let most = u64::from(actingcommand_contract::MAX_DESIGNATED_EFFECT_REPEATS);
        if !at_most
            .as_u64()
            .is_some_and(|count| (1..=most).contains(&count))
        {
            return Err(invalid(&at_most_pointer));
        }
        let round_ms_pointer = child(pointer, "round_ms");
        let round_ms = self.required(object, pointer, "round_ms")?;
        self.unsigned(round_ms, &round_ms_pointer)?;
        if round_ms.as_u64() == Some(0) {
            return Err(invalid(&round_ms_pointer));
        }
        if let Some(condition) = object.get("continue").filter(|value| !value.is_null()) {
            self.when(condition, &child(pointer, "continue"))?;
        }
        if let Some(reads) = object.get("reads").filter(|value| !value.is_null()) {
            let reads_pointer = child(pointer, "reads");
            self.strings(reads, &reads_pointer)?;
            if !(1..=MAX_LOOP_READS).contains(&self.array(reads, &reads_pointer)?.len()) {
                return Err(invalid(&reads_pointer));
            }
        }
        Ok(())
    }

    /// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"): a task's `again` at `pointer`,
    /// task schema `0.9` only (`UnconsumedField` before it): an object of `first` and `last`
    /// (strings, the ids of operations), `at_most` (a whole number from 2 to 10) and `settle_ms`
    /// (a whole number from 0 to 60000), each required; `UnknownField`, `MissingField` and
    /// `InvalidType` at their members, a number out of its range `InvalidValue` at it. Runtime
    /// admission holds the mode, the ids, the pages, the steps and the step bound.
    fn task_again(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, AGAIN_MEMBERS)?;
        for field in ["first", "last"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        for (field, range) in [
            ("at_most", AGAIN_ROUNDS),
            ("settle_ms", 0..=MAX_AGAIN_SETTLE_MS),
        ] {
            let field_pointer = child(pointer, field);
            let number = self.required(object, pointer, field)?;
            self.unsigned(number, &field_pointer)?;
            if !number
                .as_u64()
                .is_some_and(|number| range.contains(&number))
            {
                return Err(self.error(&field_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        Ok(())
    }

    /// Workflow #390 EXEC-1: an operation's `on_guard_refused`, task schema `0.9` only
    /// (`UnconsumedField` before it): the string `next_candidate`, or (#411 B22) its keyed form
    /// `{"outcome_key": "<key>", "failed"?: "<target>"}`, nothing else. Runtime admission checks
    /// the guard and the target.
    fn on_guard_refused(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        self.keyed_end(value, pointer, &["outcome_key", "failed"])
    }

    /// An operation's intermediate state (Workflow #336, `linear_steps` only):
    /// `{"kind":"page","page_id","timeout_ms"?,"interval_ms"?}` or
    /// `{"kind":"window","min_ms","max_ms"}`. Runtime admission checks the values.
    fn transition(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = value
            .as_object()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        let kind_pointer = child(pointer, "kind");
        match self.required(object, pointer, "kind")?.as_str() {
            Some("page") => {
                let object = self.object(
                    value,
                    pointer,
                    &["kind", "page_id", "timeout_ms", "interval_ms"],
                )?;
                self.string(
                    self.required(object, pointer, "page_id")?,
                    &child(pointer, "page_id"),
                )?;
                for field in ["timeout_ms", "interval_ms"] {
                    if let Some(value) = object.get(field).filter(|value| !value.is_null()) {
                        self.unsigned(value, &child(pointer, field))?;
                    }
                }
            }
            Some("window") => {
                let object = self.object(value, pointer, &["kind", "min_ms", "max_ms"])?;
                for field in ["min_ms", "max_ms"] {
                    self.unsigned(
                        self.required(object, pointer, field)?,
                        &child(pointer, field),
                    )?;
                }
            }
            Some(_) => {
                return Err(self.error(&kind_pointer, ResourceDeclarationReason::InvalidValue));
            }
            None => {
                return Err(self.error(&kind_pointer, ResourceDeclarationReason::InvalidType));
            }
        }
        Ok(())
    }

    /// The `application` effect (slice #316-B3): `{ "action": "launch" | "restart" | "stop" }`,
    /// nothing else. The package name is never declared here; it is the instance's pointer.
    fn application(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["action"])?;
        let action = self.required(object, pointer, "action")?;
        let pointer = child(pointer, "action");
        self.string(action, &pointer)?;
        if !matches!(action.as_str(), Some("launch" | "restart" | "stop")) {
            return Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// A select step (`contracts/selection-graph.md`, section Select step):
    /// `{"layout_id", "policy": {"path"}}`, where the layout ID has the candidate layout grammar
    /// and the policy is a task-local `policies/<name>.json` document (a `sha256` the policy may
    /// still carry is ignored, Workflow #336 PKG-S2). The step is guarded and confirmed: it
    /// declares its `guard` and its `expect_after`, and is never an unguarded trusted
    /// coordinate. Whether the layout and the policy fit the task is checked with the policy
    /// document (`select_policy`). It may also declare `scan`, `on_empty`, (Workflow #411 B4)
    /// `confirm`, (Workflow #404 FS-3) `track_px` and (Workflow #482 K1-S1) `others`.
    fn select_step(
        &self,
        operation: &Map<String, Value>,
        value: &Value,
        pointer: &str,
    ) -> CliOutcome<()> {
        let select_pointer = child(pointer, "select");
        let select = self.object(
            value,
            &select_pointer,
            &[
                "layout_id",
                "policy",
                "scan",
                "on_empty",
                "confirm",
                "track_px",
                READ_LIST_OTHERS,
            ],
        )?;
        let layout_pointer = child(&select_pointer, "layout_id");
        let layout_id = self.required(select, &select_pointer, "layout_id")?;
        self.string(layout_id, &layout_pointer)?;
        if validate_candidate_layout_id(layout_id.as_str().unwrap_or_default()).is_err() {
            return Err(self.error(&layout_pointer, ResourceDeclarationReason::InvalidValue));
        }
        let policy_pointer = child(&select_pointer, "policy");
        let policy = self.required(select, &select_pointer, "policy")?;
        self.json_reference(policy, &policy_pointer)?;
        if !policy["path"]
            .as_str()
            .is_some_and(|path| path.starts_with("policies/") && path.ends_with(".json"))
        {
            return Err(self.error(
                &child(&policy_pointer, "path"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        for field in ["guard", "expect_after"] {
            if operation.get(field).is_none_or(Value::is_null) {
                return Err(self.error(
                    &child(pointer, field),
                    ResourceDeclarationReason::MissingField,
                ));
            }
        }
        if operation.get("unguarded_trusted_coordinate") == Some(&Value::Bool(true)) {
            return Err(self.error(
                &child(pointer, "unguarded_trusted_coordinate"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        // Workflow #308 SEL-L4b (S0 §2.1): a scan holds its members, every one required but
        // `early_stop`; Runtime admission reads their values and runs the static checks.
        // Workflow #463 K-c (package revision 18): `end` may be left out beside `early_stop`, and
        // such a scan never covers its list, so it takes no `on_empty`.
        if let Some(scan) = select.get("scan").filter(|value| !value.is_null()) {
            let scan_pointer = child(&select_pointer, "scan");
            let scan = self.object(scan, &scan_pointer, SCAN_MEMBERS)?;
            for member in SCAN_MEMBERS
                .iter()
                .filter(|member| **member != "early_stop")
            {
                if *member == "end" {
                    self.scan_end(select, scan, &select_pointer)?;
                } else {
                    self.required(scan, &scan_pointer, member)?;
                }
            }
            self.scan_end_stationary(scan, &scan_pointer)?;
            self.scan_takes_its_layouts_anchor(scan, &scan_pointer)?;
        }
        // Workflow #308 SEL-L4b (S0 §1.4): `{outcome_key}`, a string; Runtime admission checks
        // the mode, the scheduling outcome and the route's terminal.
        if let Some(on_empty) = select.get("on_empty").filter(|value| !value.is_null()) {
            let on_empty_pointer = child(&select_pointer, "on_empty");
            let on_empty = self.object(
                on_empty,
                &on_empty_pointer,
                &["outcome_key", ON_EMPTY_PASSED_OVER_KEY],
            )?;
            let outcome_key = self.required(on_empty, &on_empty_pointer, "outcome_key")?;
            self.string(outcome_key, &child(&on_empty_pointer, "outcome_key"))?;
            // Workflow #482 K1-S2 (package revision 39): `passed_over_key`, when declared (a
            // `null` is an absent one), a string beside `others` (a step that passes over nothing
            // never ends there) and another than `outcome_key` (the two ends are told apart by
            // it); Runtime admission checks its route's terminal among the `uncertain` mappings.
            if let Some(passed_over_key) = on_empty
                .get(ON_EMPTY_PASSED_OVER_KEY)
                .filter(|value| !value.is_null())
            {
                let passed_over_pointer = child(&on_empty_pointer, ON_EMPTY_PASSED_OVER_KEY);
                self.string(passed_over_key, &passed_over_pointer)?;
                if !declares(select, READ_LIST_OTHERS) || passed_over_key == outcome_key {
                    return Err(self.error(
                        &passed_over_pointer,
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
            }
        }
        // Workflow #411 B4 (b-plan §2.4; package revision 6): how a single-frame select
        // confirms, `candidate_set` (the default) or `decision`; Runtime admission refuses
        // `decision` beside `scan` (D3). Workflow #404 FS-3 (package revision 7): or `track`.
        if let Some(confirm) = select.get("confirm").filter(|value| !value.is_null()) {
            let confirm_pointer = child(&select_pointer, "confirm");
            self.string(confirm, &confirm_pointer)?;
            if !matches!(
                confirm.as_str(),
                Some("candidate_set" | "decision" | "track")
            ) {
                return Err(self.error(&confirm_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        // Workflow #404 FS-3 (package revision 7): `track`'s distance, an unsigned integer;
        // Runtime admission checks its range and that it comes with `track` on a single-frame
        // select over a `repeated_anchor` layout.
        if let Some(track_px) = select.get("track_px").filter(|value| !value.is_null()) {
            self.unsigned(track_px, &child(&select_pointer, "track_px"))?;
        }
        // Workflow #482 K1-S1 (package revision 38): `others`, when declared (a `null` is an absent
        // one), is the word `pass_over`, as a list reading's is; Runtime admission checks the
        // step it stands on.
        if declares(select, READ_LIST_OTHERS) {
            let others_pointer = child(&select_pointer, READ_LIST_OTHERS);
            let others = &select[READ_LIST_OTHERS];
            self.string(others, &others_pointer)?;
            if others.as_str() != Some(READ_LIST_PASS_OVER) {
                return Err(self.error(&others_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        Ok(())
    }

    /// Workflow #463 K-c (`contracts/selection-graph.md`, "Declaration"; package revision 18): a
    /// select step's `scan` declares `end` unless it declares `early_stop`, the scan of a select
    /// that scrolls straight to the item it wants and never reaches the list's end. Without either
    /// the scan could only fail: `MissingField` at `scan/end`, where a missing `end` was always
    /// refused. A scan without `end` never covers its list, so `on_empty` beside it could never
    /// take effect: `InvalidValue` at `select/on_empty`. A `null` member is an absent one, as the
    /// Runtime reads it. A list reading's scan keeps requiring `end` ([`Self::read_list_step`]).
    fn scan_end(
        &self,
        select: &Map<String, Value>,
        scan: &Map<String, Value>,
        select_pointer: &str,
    ) -> CliOutcome<()> {
        if declares(scan, "end") {
            return Ok(());
        }
        if !declares(scan, "early_stop") {
            return Err(self.error(
                &child(&child(select_pointer, "scan"), "end"),
                ResourceDeclarationReason::MissingField,
            ));
        }
        if declares(select, "on_empty") {
            return Err(self.error(
                &child(select_pointer, "on_empty"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        Ok(())
    }

    /// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", "Declaration"): a
    /// `read_list` step's structure, on task schema `0.9` only (`UnconsumedField` before it), as
    /// the step's only effect (`InvalidValue` at `read_list` beside another). The step declares
    /// its `guard`, is never retried and takes none of [`READ_LIST_REFUSED_MEMBERS`] (that it
    /// stays on its page is [`Self::list_readings`]', which knows the task's game). Its
    /// `read_list` holds every one of [`READ_LIST_MEMBERS`] and may hold [`READ_LIST_OTHERS`],
    /// (Workflow #482 K1-L) [`READ_LIST_PASSED_OVER_FACT_KEY`] beside it and (Workflow #482 6b)
    /// [`READ_LIST_ON_UNRESOLVED`]: a
    /// candidate layout id, a key feature, a key column and 0..=63 distinct columns that are
    /// tokens, a `fact_key` under `inventory.list.`, a `valid_for_ms` of a fact's lifetime and a
    /// scan with every member but `early_stop`, which is refused. The task-level rules and the
    /// references are [`Self::list_readings`]'; Runtime admission reads the scan's values.
    fn read_list_step(
        &self,
        operation: &Map<String, Value>,
        value: &Value,
        pointer: &str,
    ) -> CliOutcome<()> {
        let read_pointer = child(pointer, read_list_member());
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(&read_pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let declared = |member: &str| operation.get(member).is_some_and(|value| !value.is_null());
        if READ_LIST_OTHER_EFFECTS.iter().copied().any(declared) {
            return Err(self.error(&read_pointer, ResourceDeclarationReason::InvalidValue));
        }
        if let Some(member) = READ_LIST_REFUSED_MEMBERS
            .iter()
            .copied()
            .find(|&member| declared(member))
        {
            return Err(self.error(
                &child(pointer, member),
                ResourceDeclarationReason::UnknownField,
            ));
        }
        if operation.get("retryable") == Some(&Value::Bool(true)) {
            return Err(self.error(
                &child(pointer, "retryable"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        if !declared("guard") {
            return Err(self.error(
                &child(pointer, "guard"),
                ResourceDeclarationReason::MissingField,
            ));
        }
        let read = self.object(value, &read_pointer, READ_LIST_DECLARED)?;
        for member in READ_LIST_MEMBERS {
            self.required(read, &read_pointer, member)?;
        }
        let member_pointer = |member: &str| child(&read_pointer, member);
        let layout_id = &read["layout_id"];
        self.string(layout_id, &member_pointer("layout_id"))?;
        if validate_candidate_layout_id(layout_id.as_str().unwrap_or_default()).is_err() {
            return Err(self.error(
                &member_pointer("layout_id"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        self.string(&read["key_feature"], &member_pointer("key_feature"))?;
        let key_column = &read["key_column"];
        self.string(key_column, &member_pointer("key_column"))?;
        let key_column = key_column.as_str().unwrap_or_default();
        if !actingcommand_contract::list_reading_column_valid(key_column) {
            return Err(self.error(
                &member_pointer("key_column"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        let columns_pointer = member_pointer("columns");
        let columns = self.array(&read["columns"], &columns_pointer)?;
        if columns.len() > actingcommand_contract::MAX_LIST_READING_COLUMNS {
            return Err(self.error(&columns_pointer, ResourceDeclarationReason::InvalidValue));
        }
        let mut names = BTreeSet::from([key_column]);
        for (index, column) in columns.iter().enumerate() {
            let column_pointer = child(&columns_pointer, &index.to_string());
            let column = self.object(column, &column_pointer, &["column", "feature"])?;
            let name = self.required(column, &column_pointer, "column")?;
            let name_pointer = child(&column_pointer, "column");
            self.string(name, &name_pointer)?;
            let name = name.as_str().unwrap_or_default();
            if !actingcommand_contract::list_reading_column_valid(name) || !names.insert(name) {
                return Err(self.error(&name_pointer, ResourceDeclarationReason::InvalidValue));
            }
            self.string(
                self.required(column, &column_pointer, "feature")?,
                &child(&column_pointer, "feature"),
            )?;
        }
        let fact_key = &read["fact_key"];
        self.string(fact_key, &member_pointer("fact_key"))?;
        if !actingcommand_contract::list_reading_fact_key_valid(
            fact_key.as_str().unwrap_or_default(),
        ) {
            return Err(self.error(
                &member_pointer("fact_key"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        let valid_for_ms = &read["valid_for_ms"];
        self.unsigned(valid_for_ms, &member_pointer("valid_for_ms"))?;
        if !valid_for_ms.as_u64().is_some_and(|valid_for_ms| {
            (actingcommand_contract::MIN_FACT_TTL_MS..=actingcommand_contract::MAX_FACT_TTL_MS)
                .contains(&valid_for_ms)
        }) {
            return Err(self.error(
                &member_pointer("valid_for_ms"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        // Workflow #503 LIST-A: `others`, when declared (a `null` is an absent one), is the word
        // `pass_over`.
        if declares(read, READ_LIST_OTHERS) {
            let others_pointer = member_pointer(READ_LIST_OTHERS);
            let others = &read[READ_LIST_OTHERS];
            self.string(others, &others_pointer)?;
            if others.as_str() != Some(READ_LIST_PASS_OVER) {
                return Err(self.error(&others_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        // Workflow #482 K1-L: `passed_over_fact_key`, when declared (a `null` is an absent one), is
        // a key of a mark's key rule (never under `inventory.list.`), beside `others: pass_over`;
        // that it is unique among the task's keys is [`Self::list_readings`]'.
        if declares(read, READ_LIST_PASSED_OVER_FACT_KEY) {
            let key_pointer = member_pointer(READ_LIST_PASSED_OVER_FACT_KEY);
            let key = &read[READ_LIST_PASSED_OVER_FACT_KEY];
            self.string(key, &key_pointer)?;
            if !declares(read, READ_LIST_OTHERS)
                || !actingcommand_contract::list_reading_passed_over_fact_key_valid(
                    key.as_str().unwrap_or_default(),
                )
            {
                return Err(self.error(&key_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        // Workflow #482 6b: `on_unresolved`, when declared (a `null` is an absent one), is the
        // word `fail`, or (READ-LOUD) `warn`.
        self.on_unresolved(read, &read_pointer)?;
        // Every position is read: the scan declares every member of a select step's but
        // `early_stop`; Runtime admission reads their values and runs a select step's static
        // checks.
        let scan_pointer = member_pointer("scan");
        let scan = &read["scan"];
        if scan
            .get("early_stop")
            .is_some_and(|early_stop| !early_stop.is_null())
        {
            return Err(self.error(
                &child(&scan_pointer, "early_stop"),
                ResourceDeclarationReason::UnknownField,
            ));
        }
        let scan = self.object(scan, &scan_pointer, SCAN_MEMBERS)?;
        for member in SCAN_MEMBERS
            .iter()
            .filter(|member| **member != "early_stop")
        {
            // Workflow #463 K-c fix round 1: a `null` `end` is a missing one, as a select's is.
            if *member == "end" && !declares(scan, member) {
                return Err(self.error(
                    &child(&scan_pointer, member),
                    ResourceDeclarationReason::MissingField,
                ));
            }
            self.required(scan, &scan_pointer, member)?;
        }
        self.scan_end_stationary(scan, &scan_pointer)?;
        self.scan_takes_its_layouts_anchor(scan, &scan_pointer)
    }

    /// Workflow #522 S4e (`contracts/resource-declarations.md`, "A box's display anchor"; the
    /// coordinator's rulings of 12-20 on anchored scans, items 1 and 2): a scan's tracking area and
    /// its drags move with the anchor its candidate layout declares, so its `track`, its `advance`,
    /// its `reposition` and a seek's `within_page` (`advance.page_order.seek.within_page`) name none
    /// of their own: `display_anchor` on any of them, whatever it holds, is `UnconsumedField` at the
    /// member. The rest of each is admission's, as before.
    fn scan_takes_its_layouts_anchor(
        &self,
        scan: &Map<String, Value>,
        scan_pointer: &str,
    ) -> CliOutcome<()> {
        let advance = child(scan_pointer, "advance");
        let within = scan
            .get("advance")
            .and_then(|advance| advance.get("page_order"))
            .and_then(|order| order.get("seek"))
            .and_then(|seek| seek.get("within_page"));
        for (holder, pointer) in [
            (scan.get("track"), child(scan_pointer, "track")),
            (scan.get("advance"), advance.clone()),
            (scan.get("reposition"), child(scan_pointer, "reposition")),
            (
                within,
                child(
                    &child(&child(&advance, "page_order"), "seek"),
                    "within_page",
                ),
            ),
        ] {
            if holder
                .and_then(Value::as_object)
                .is_some_and(|holder| holder.contains_key(DISPLAY_ANCHOR_MEMBER))
            {
                return Err(self.error(
                    &child(&pointer, DISPLAY_ANCHOR_MEMBER),
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
        }
        Ok(())
    }

    /// Workflow #482 6b and READ-LOUD (`contracts/resource-readings.md`, "A list that must be read
    /// whole"): the `on_unresolved` of a `read_list` object or (READ-LOUD, `package` revision 46)
    /// of a field list, `object`, at `pointer`: when declared (a `null` is an absent one), the word
    /// `fail` or `warn`; another word is `InvalidValue` and another type `InvalidType`, at
    /// `<pointer>/on_unresolved`.
    fn on_unresolved(&self, object: &Map<String, Value>, pointer: &str) -> CliOutcome<()> {
        if !declares(object, READ_LIST_ON_UNRESOLVED) {
            return Ok(());
        }
        let member_pointer = child(pointer, READ_LIST_ON_UNRESOLVED);
        let word = &object[READ_LIST_ON_UNRESOLVED];
        self.string(word, &member_pointer)?;
        if word
            .as_str()
            .is_some_and(|word| word == READ_LIST_FAIL || word == READ_LIST_WARN)
        {
            Ok(())
        } else {
            Err(self.error(&member_pointer, ResourceDeclarationReason::InvalidValue))
        }
    }

    /// Workflow #503 LIST-C (`contracts/selection-graph.md`, "Declaration"; `package` revision 30):
    /// a scan's `end` object, of a select step or of a list reading, that writes
    /// [`SCAN_END_STATIONARY`] writes it `true`, as a layout pool's entry writes `other`: `false` is
    /// `InvalidValue` and any other value `InvalidType`, at `…/scan/end/require_stationary`. The
    /// rest of `end` is admission's, as before: its reader refuses any other member.
    fn scan_end_stationary(&self, scan: &Map<String, Value>, scan_pointer: &str) -> CliOutcome<()> {
        let Some(member) = scan
            .get("end")
            .and_then(Value::as_object)
            .and_then(|end| end.get(SCAN_END_STATIONARY))
        else {
            return Ok(());
        };
        let pointer = child(&child(scan_pointer, "end"), SCAN_END_STATIONARY);
        match member {
            Value::Bool(true) => Ok(()),
            Value::Bool(false) => {
                Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue))
            }
            _ => Err(self.error(&pointer, ResourceDeclarationReason::InvalidType)),
        }
    }

    /// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", "Declaration"):
    /// the task-level rules of its `read_list` steps, once each step's structure passed: at most
    /// 16 of them (`InvalidValue` at `/operations` for the 17th), a task that declares
    /// `scheduling_outcome`, each step's `to` its `from` page (`InvalidValue` at `to`), each
    /// `fact_key` (Workflow #482 K1-L: and each `passed_over_fact_key`) unique among every key the
    /// task writes (each mark's keys and each other list), and the references in the task's own
    /// `candidate_layouts`: a
    /// `repeated_anchor` layout on the step's `from` page whose `unknown_identity` is `reject`, a
    /// key feature that is one of its `identity` features and the scan's `identity_feature`, and
    /// columns that read other features of it, each at most once, of value `passed`,
    /// `ocr_integer` or `identity`.
    fn list_readings(&self, task: &Map<String, Value>) -> CliOutcome<()> {
        let steps = task
            .get("operations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, operation)| {
                operation
                    .get(read_list_member())
                    .filter(|read| !read.is_null())
                    .map(|read| (index, operation, read))
            })
            .collect::<Vec<_>>();
        if steps.is_empty() {
            return Ok(());
        }
        if steps.len() > actingcommand_contract::MAX_LIST_READINGS {
            return Err(self.error("/operations", ResourceDeclarationReason::InvalidValue));
        }
        if task.get("scheduling_outcome").is_none_or(Value::is_null) {
            return Err(self.error(
                "/scheduling_outcome",
                ResourceDeclarationReason::MissingField,
            ));
        }
        let game = task.get("game").and_then(Value::as_str).unwrap_or_default();
        let layouts = task
            .get("candidate_layouts")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut written = task
            .get("resource_readings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|mark| {
                ["fact_key", "capacity_fact_key"]
                    .into_iter()
                    .filter_map(move |member| mark.get(member).and_then(Value::as_str))
            })
            .collect::<BTreeSet<_>>();
        for (index, operation, read) in steps {
            let read_pointer = format!("/operations/{index}/{}", read_list_member());
            let refuse = |member: &str| {
                self.error(
                    &child(&read_pointer, member),
                    ResourceDeclarationReason::InvalidValue,
                )
            };
            let text = |value: &Value, member: &str| {
                value
                    .get(member)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let from = operation
                .get("from")
                .and_then(Value::as_str)
                .unwrap_or_default();
            // The step stays on its page: `to` names its `from` page, as a string or a set of
            // one.
            let to_page = match operation.get("to") {
                Some(Value::String(page)) => Some(page.as_str()),
                Some(Value::Array(pages)) => match pages.as_slice() {
                    [page] => page.as_str(),
                    _ => None,
                },
                _ => None,
            };
            if to_page.is_none_or(|page| {
                super::normalize_page_rule_id(game, page)
                    != super::normalize_page_rule_id(game, from)
            }) {
                return Err(self.error(
                    &format!("/operations/{index}/to"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            let layout_id = text(read, "layout_id");
            let layout = layouts
                .iter()
                .find(|layout| {
                    layout.get("id").and_then(Value::as_str) == Some(layout_id.as_str())
                        && layout
                            .get("page_id")
                            .and_then(Value::as_str)
                            .is_some_and(|page| {
                                super::normalize_page_rule_id(game, page)
                                    == super::normalize_page_rule_id(game, from)
                            })
                        && layout.get("kind").and_then(Value::as_str) == Some("repeated_anchor")
                        && layout
                            .get("unknown_identity")
                            .and_then(Value::as_str)
                            .is_none_or(|handling| handling == "reject")
                })
                .ok_or_else(|| refuse("layout_id"))?;
            let feature_value = |name: &str| layout_feature_value(layout, name);
            let key_feature = text(read, "key_feature");
            let scan_identity = read
                .pointer("/scan/identity_feature")
                .and_then(Value::as_str);
            if feature_value(&key_feature) != Some("identity")
                || scan_identity != Some(key_feature.as_str())
            {
                return Err(refuse("key_feature"));
            }
            let mut read_features = BTreeSet::from([key_feature]);
            for (column_index, column) in super::array_field(read, "columns").iter().enumerate() {
                let feature = text(column, "feature");
                let readable = matches!(
                    feature_value(&feature),
                    Some("passed" | "ocr_integer" | "identity")
                );
                if !readable || !read_features.insert(feature) {
                    // The pointer's segments one by one: `columns`, the index, `feature`.
                    let column_pointer =
                        child(&child(&read_pointer, "columns"), &column_index.to_string());
                    return Err(self.error(
                        &child(&column_pointer, "feature"),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
            }
            if !written.insert(
                read.get("fact_key")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ) {
                return Err(refuse("fact_key"));
            }
            // Workflow #482 K1-L: the key a count of positions passed over is written under is one
            // more key the task writes.
            if let Some(key) = read
                .get(READ_LIST_PASSED_OVER_FACT_KEY)
                .and_then(Value::as_str)
                && !written.insert(key)
            {
                return Err(refuse(READ_LIST_PASSED_OVER_FACT_KEY));
            }
        }
        Ok(())
    }

    /// Workflow #450 FL-1b (`contracts/resource-readings.md`, "Lists from fields",
    /// "Declaration"): the structure of a task's `field_lists`, entry by entry: an array, each
    /// entry an object of [`FIELD_LIST_MEMBERS`] (`UnknownField` for a member
    /// [`FIELD_LIST_DECLARED`] does not hold, `MissingField` for a missing one), its names strings,
    /// its `columns` an array of `{column, field}` strings, `minimum_confidence_milli` and
    /// `valid_for_ms` unsigned (`InvalidValue` for a floor beyond 16 bits), and `start` and `end`
    /// objects of [`FIELD_LIST_CONDITION_MEMBERS`], each an array of strings. READ-LOUD
    /// (`package` revision 46): beside them the optional `on_unresolved`, [`Self::on_unresolved`]'s
    /// word. The rules of the values, of the whole task and of the references are
    /// [`Self::field_list_rules`]'.
    fn field_lists(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        for (index, entry) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(entry, &pointer, FIELD_LIST_DECLARED)?;
            for member in FIELD_LIST_MEMBERS {
                self.required(object, &pointer, member)?;
            }
            self.on_unresolved(object, &pointer)?;
            for member in ["id", "group", "key_field", "key_column", "fact_key"] {
                self.string(&object[member], &child(&pointer, member))?;
            }
            let columns_pointer = child(&pointer, "columns");
            for (column_index, column) in self
                .array(&object["columns"], &columns_pointer)?
                .iter()
                .enumerate()
            {
                let column_pointer = child(&columns_pointer, &column_index.to_string());
                let column = self.object(column, &column_pointer, &["column", "field"])?;
                for member in ["column", "field"] {
                    self.string(
                        self.required(column, &column_pointer, member)?,
                        &child(&column_pointer, member),
                    )?;
                }
            }
            for member in ["minimum_confidence_milli", "valid_for_ms"] {
                self.unsigned(&object[member], &child(&pointer, member))?;
            }
            if object["minimum_confidence_milli"]
                .as_u64()
                .is_none_or(|value| u16::try_from(value).is_err())
            {
                return Err(self.error(
                    &child(&pointer, "minimum_confidence_milli"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            for member in ["start", "end"] {
                let condition_pointer = child(&pointer, member);
                let condition = self.object(
                    &object[member],
                    &condition_pointer,
                    FIELD_LIST_CONDITION_MEMBERS,
                )?;
                for (name, targets) in condition {
                    self.strings(targets, &child(&condition_pointer, name))?;
                }
            }
        }
        Ok(())
    }

    /// Workflow #450 FL-1b: the rule of a task's `field_lists` once each entry's structure passed,
    /// the contract crate's [`actingcommand_contract::validate_field_lists`]: against the task's
    /// `post_admission_ocr` (`fields_v1`), its `scheduling_outcome`, the ids of its operations
    /// and reading marks, and every key its marks and its `read_list` steps write. Each refusal is
    /// at the pointer the rule names, with its reason. The targets of each `start` and `end`
    /// belong to the parser's package validation, which knows the derived recognition pack.
    fn field_list_rules(&self, task: &Map<String, Value>) -> CliOutcome<()> {
        let Some(value) = task.get("field_lists") else {
            return Ok(());
        };
        let lists: Vec<actingcommand_contract::FieldListDeclaration> =
            serde_json::from_value(value.clone())
                .map_err(|_| self.error("/field_lists", ResourceDeclarationReason::InvalidValue))?;
        let declared = |member: &str| task.get(member).filter(|value| !value.is_null());
        let fields = declared("post_admission_ocr").and_then(|value| {
            serde_json::from_value::<actingcommand_contract::OcrFieldsDeclaration>(value.clone())
                .ok()
        });
        let scheduling = declared("scheduling_outcome").and_then(|value| {
            serde_json::from_value::<actingcommand_contract::SchedulingOutcomeDeclaration>(
                value.clone(),
            )
            .ok()
        });
        let entries = |member: &str| {
            task.get(member)
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
        };
        let (operations, marks) = (entries("operations"), entries("resource_readings"));
        let taken_ids = operations
            .iter()
            .chain(marks)
            .filter_map(|entry| entry.get("id").and_then(Value::as_str))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let written_keys = marks
            .iter()
            .flat_map(|mark| {
                ["fact_key", "capacity_fact_key"]
                    .into_iter()
                    .filter_map(move |member| mark.get(member).and_then(Value::as_str))
            })
            .chain(operations.iter().filter_map(|operation| {
                operation
                    .get(read_list_member())
                    .and_then(|read| read.get("fact_key"))
                    .and_then(Value::as_str)
            }))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        actingcommand_contract::validate_field_lists(
            &lists,
            actingcommand_contract::FieldListTask {
                game: task.get("game").and_then(Value::as_str).unwrap_or_default(),
                schema_version: self.schema.unwrap_or_default(),
                fields: fields.as_ref(),
                scheduling: scheduling.as_ref(),
                taken_ids: &taken_ids,
                written_keys: &written_keys,
            },
        )
        .map_err(|refusal| self.error(&refusal.pointer(), refusal.reason))
    }

    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings", "Declaration"; the
    /// coordinator's rulings of 12-20): the structure of a task's `resource_bookings`, entry by
    /// entry: an array, each entry an object of [`BOOKING_MEMBERS`] (`UnknownField` for another
    /// member, `MissingField` for a missing one), `id`, `fact_key` and `direction` strings (a
    /// `direction` other than `consume` or `gain` is `InvalidValue`), `amount` an unsigned integer
    /// (a constant only: an object's members are unknown, any other type `InvalidType`, a negative
    /// integer `InvalidValue`), `per` the word `run` (another word `InvalidValue`) or an object of
    /// `operation_id`, a string, `on_outcomes` an array of strings and `max_runs` an unsigned
    /// integer (`InvalidValue` beyond 32 bits). The rules of the values, of the whole task and of
    /// the references are [`Self::resource_booking_rules`]'.
    fn resource_bookings(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        for (index, entry) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(entry, &pointer, BOOKING_MEMBERS)?;
            for member in BOOKING_MEMBERS {
                self.required(object, &pointer, member)?;
            }
            for member in ["id", "fact_key", "direction"] {
                self.string(&object[member], &child(&pointer, member))?;
            }
            if serde_json::from_value::<actingcommand_contract::ResourceAdjustmentDirection>(
                object["direction"].clone(),
            )
            .is_err()
            {
                return Err(self.error(
                    &child(&pointer, "direction"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            let amount_pointer = child(&pointer, "amount");
            let amount = &object["amount"];
            if amount.as_u64().is_none() {
                if amount.is_object() {
                    self.object(amount, &amount_pointer, &[])?;
                }
                let reason = if amount.as_i64().is_some() {
                    ResourceDeclarationReason::InvalidValue
                } else {
                    ResourceDeclarationReason::InvalidType
                };
                return Err(self.error(&amount_pointer, reason));
            }
            let per_pointer = child(&pointer, "per");
            match &object["per"] {
                Value::String(word) if word == "run" => {}
                Value::String(_) => {
                    return Err(self.error(&per_pointer, ResourceDeclarationReason::InvalidValue));
                }
                per @ Value::Object(_) => {
                    let per = self.object(per, &per_pointer, &["operation_id"])?;
                    self.string(
                        self.required(per, &per_pointer, "operation_id")?,
                        &child(&per_pointer, "operation_id"),
                    )?;
                }
                _ => {
                    return Err(self.error(&per_pointer, ResourceDeclarationReason::InvalidType));
                }
            }
            self.strings(&object["on_outcomes"], &child(&pointer, "on_outcomes"))?;
            let max_runs_pointer = child(&pointer, "max_runs");
            self.unsigned(&object["max_runs"], &max_runs_pointer)?;
            if object["max_runs"]
                .as_u64()
                .is_none_or(|value| u32::try_from(value).is_err())
            {
                return Err(self.error(&max_runs_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        Ok(())
    }

    /// Workflow #522 BOOK-B2: the rule of a task's `resource_bookings` once each entry's structure
    /// passed, the contract crate's [`actingcommand_contract::validate_resource_bookings`], which
    /// admission applies too: against the task's schema, its `scheduling_outcome`, its operations
    /// (a `read_list` or `wait` step counts no confirmation), the ids of its reading marks,
    /// adjustments and list readings, the keys of its completion-time marks and its adjustments.
    /// Each refusal is at the pointer the rule names, with its reason.
    fn resource_booking_rules(&self, task: &Map<String, Value>) -> CliOutcome<()> {
        let Some(value) = task.get("resource_bookings") else {
            return Ok(());
        };
        let bookings: Vec<actingcommand_contract::ResourceBookingDeclaration> =
            serde_json::from_value(value.clone()).map_err(|_| {
                self.error(
                    "/resource_bookings",
                    ResourceDeclarationReason::InvalidValue,
                )
            })?;
        let scheduling = task
            .get("scheduling_outcome")
            .filter(|value| !value.is_null())
            .and_then(|value| {
                serde_json::from_value::<actingcommand_contract::SchedulingOutcomeDeclaration>(
                    value.clone(),
                )
                .ok()
            });
        let entries = |member: &str| {
            task.get(member)
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
        };
        let operations = entries("operations")
            .iter()
            .filter_map(|operation| {
                let id = operation.get("id").and_then(Value::as_str)?;
                let counted =
                    operation.get(read_list_member()).is_none() && operation.get("wait").is_none();
                Some((id, counted))
            })
            .collect::<Vec<_>>();
        let taken_ids = entries("resource_readings")
            .iter()
            .chain(entries("resource_adjustments"))
            .chain(entries("field_lists"))
            .filter_map(|entry| entry.get("id").and_then(Value::as_str))
            .chain(entries("operations").iter().filter_map(|operation| {
                operation
                    .get(read_list_member())
                    .and(operation.get("id"))
                    .and_then(Value::as_str)
            }))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let completion_keys = entries("resource_readings")
            .iter()
            .filter(|mark| {
                mark.get("value")
                    .and_then(|value| value.get("type"))
                    .and_then(Value::as_str)
                    == Some("timestamp_ms")
            })
            .flat_map(|mark| {
                ["fact_key", "capacity_fact_key"]
                    .into_iter()
                    .filter_map(move |member| mark.get(member).and_then(Value::as_str))
            })
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let adjusted = entries("resource_adjustments")
            .iter()
            .filter_map(|adjustment| {
                Some((
                    adjustment.get("operation_id")?.as_str()?.to_owned(),
                    adjustment.get("fact_key")?.as_str()?.to_owned(),
                ))
            })
            .collect::<BTreeSet<_>>();
        actingcommand_contract::validate_resource_bookings(
            &bookings,
            actingcommand_contract::ResourceBookingTask {
                schema_version: self.schema.unwrap_or_default(),
                scheduling: scheduling.as_ref(),
                operations: &operations,
                taken_ids: &taken_ids,
                completion_keys: &completion_keys,
                adjusted: &adjusted,
            },
        )
        .map_err(|refusal| self.error(&refusal.pointer(), refusal.reason))
    }

    fn click(&self, value: &Value, pointer: &str, canonical: bool) -> CliOutcome<()> {
        let kind = value.get("kind").and_then(Value::as_str).ok_or_else(|| {
            self.error(
                &child(pointer, "kind"),
                ResourceDeclarationReason::InvalidType,
            )
        })?;
        let fields: &[&str] = match kind {
            "point" => &["kind", "x", "y", DISPLAY_ANCHOR_MEMBER],
            "long_press" | "long_tap" => &[
                "kind",
                "x",
                "y",
                "width",
                "height",
                "duration_ms",
                DISPLAY_ANCHOR_MEMBER,
            ],
            "rect" | "specific_rect" => {
                &["kind", "x", "y", "width", "height", DISPLAY_ANCHOR_MEMBER]
            }
            "offset" => &["kind", "target_id", "offset"],
            "target" | "target_center" => &["kind", "target_id", "offset"],
            "drag" if canonical && value.get("from").is_none() && value.get("to").is_none() => &[
                "kind",
                "from_rect",
                "to_rect",
                "duration_ms",
                DISPLAY_ANCHOR_MEMBER,
            ],
            "drag" => &["kind", "from", "to", "duration_ms", DISPLAY_ANCHOR_MEMBER],
            "single_touch_drag_with_vertical_brake_v1" if canonical => &[
                "kind",
                "from_rect",
                "corner_rect",
                "horizontal_duration_ms",
                "corner_hold_ms",
                "brake_distance_px",
                "brake_duration_ms",
                DISPLAY_ANCHOR_MEMBER,
            ],
            "single_touch_drag_with_vertical_brake_v1" => &[
                "kind",
                "from",
                "corner",
                "horizontal_duration_ms",
                "corner_hold_ms",
                "brake_distance_px",
                "brake_duration_ms",
                DISPLAY_ANCHOR_MEMBER,
            ],
            // Workflow #406 T3 (plan Q17): the path drag, its box `box` in the task file and
            // `box_rect` once compiled.
            PATH_DRAG_KIND if canonical => &[
                "kind",
                "box_rect",
                "turns",
                "min_segment_px",
                "duration_ms",
                "corner_hold_ms",
            ],
            PATH_DRAG_KIND => &[
                "kind",
                "box",
                "turns",
                "min_segment_px",
                "duration_ms",
                "corner_hold_ms",
            ],
            _ => {
                return Err(self.error(
                    &child(pointer, "kind"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        };
        // Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): a click
        // with boxes or a point of its own may name the one anchor they all move with
        // (`display_anchor`, one of the nine words); a click that follows a found box and a path
        // drag take none (`UnconsumedField`).
        if let Some(anchor) = value.get(DISPLAY_ANCHOR_MEMBER) {
            let anchor_pointer = child(pointer, DISPLAY_ANCHOR_MEMBER);
            self.anchor_word(anchor, &anchor_pointer)?;
            if !OWN_BOX_CLICK_KINDS.contains(&kind) {
                return Err(self.error(&anchor_pointer, ResourceDeclarationReason::UnconsumedField));
            }
        }
        let object = self.object(value, pointer, fields)?;
        // Workflow #522 S4d: `display_anchor` is optional and checked above.
        for field in fields
            .iter()
            .filter(|field| **field != "kind" && **field != DISPLAY_ANCHOR_MEMBER)
        {
            // Workflow #390 lpbox: a long press's click box, `width` and `height` together; a
            // long press without either holds its point.
            if matches!(kind, "long_press" | "long_tap")
                && matches!(*field, "width" | "height")
                && !object.contains_key("width")
                && !object.contains_key("height")
            {
                continue;
            }
            if (*field == "target_id" && kind == "offset")
                || (*field == "offset" && kind != "offset")
            {
                if let Some(value) = object.get(*field).filter(|value| !value.is_null()) {
                    if *field == "target_id" {
                        self.string(value, &child(pointer, field))?;
                    } else {
                        self.rect(value, &child(pointer, field))?;
                    }
                }
                continue;
            }
            let value = self.required(object, pointer, field)?;
            let pointer = child(pointer, field);
            match *field {
                "from" | "to" | "corner" | "from_rect" | "to_rect" | "corner_rect" | "offset"
                | "box" | "box_rect" => self.rect(value, &pointer)?,
                "target_id" => self.string(value, &pointer)?,
                "x" | "y" | "width" | "height" | "brake_distance_px" => {
                    if value.as_i64().is_none() {
                        return Err(self.error(&pointer, ResourceDeclarationReason::InvalidType));
                    }
                }
                _ => self.unsigned(value, &pointer)?,
            }
        }
        if kind == PATH_DRAG_KIND {
            self.path_drag_bounds(object, pointer, if canonical { "box_rect" } else { "box" })?;
        }
        Ok(())
    }

    /// Workflow #406 T3 (plan Q17; `contracts/resource-declarations.md`, "The path drag"): a
    /// path drag's numbers within their bounds, each refused `InvalidValue` at its member: the
    /// box at `x`, `y` at least 0 and `width`, `height` at least 1; `turns` 1..=30 (its points,
    /// `turns + 2`, at most `MAX_PATH_DRAG_POINTS`); `min_segment_px`
    /// 1..=⌊(max(width, height) − 1) / 2⌋; `duration_ms` `turns + 1 ..= (turns + 1) × 60 000`;
    /// `corner_hold_ms` at most 60 000. Its members' types are checked before.
    fn path_drag_bounds(
        &self,
        object: &Map<String, Value>,
        pointer: &str,
        box_field: &str,
    ) -> CliOutcome<()> {
        let invalid = |field: &str| {
            self.error(
                &child(pointer, field),
                ResourceDeclarationReason::InvalidValue,
            )
        };
        let number = |field: &str| object.get(field).and_then(Value::as_u64).unwrap_or(0);
        let box_pointer = child(pointer, box_field);
        let rect = |field: &str| {
            object
                .get(box_field)
                .and_then(|rect| rect.get(field))
                .and_then(Value::as_i64)
                .unwrap_or(0)
        };
        for (field, least) in [("x", 0), ("y", 0), ("width", 1), ("height", 1)] {
            if rect(field) < least {
                return Err(self.error(
                    &child(&box_pointer, field),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        let turns = number("turns");
        let max_turns =
            u64::try_from(actingcommand_contract::MAX_PATH_DRAG_POINTS - 2).unwrap_or(u64::MAX);
        if !(1..=max_turns).contains(&turns) {
            return Err(invalid("turns"));
        }
        let longest = u64::try_from(rect("width").max(rect("height"))).unwrap_or(0);
        if !(1..=longest.saturating_sub(1) / 2).contains(&number("min_segment_px")) {
            return Err(invalid("min_segment_px"));
        }
        let segments = turns + 1;
        if !(segments..=segments * actingcommand_contract::MAX_INPUT_DURATION_MS)
            .contains(&number("duration_ms"))
        {
            return Err(invalid("duration_ms"));
        }
        if number("corner_hold_ms") > actingcommand_contract::MAX_INPUT_DURATION_MS {
            return Err(invalid("corner_hold_ms"));
        }
        Ok(())
    }

    /// Workflow #406 T3: a task operation's path drag box lies inside the task's resolution
    /// `frame` (`coordinate_space`), refused `InvalidValue` at the box otherwise.
    fn path_drag_in_frame(
        &self,
        operation: &Value,
        pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        let Some(click) = operation
            .get("click")
            .filter(|click| click.get("kind").and_then(Value::as_str) == Some(PATH_DRAG_KIND))
        else {
            return Ok(());
        };
        let click_pointer = child(pointer, "click");
        for box_field in ["box", "box_rect"] {
            let Some(rect) = click.get(box_field) else {
                continue;
            };
            let number = |field: &str| rect.get(field).and_then(Value::as_i64).unwrap_or(0);
            let ends = [
                number("x").checked_add(number("width")),
                number("y").checked_add(number("height")),
            ];
            let inside = ends.iter().zip(frame).all(|(end, bound)| {
                end.is_some_and(|end| u64::try_from(end).is_ok_and(|end| end <= bound))
            });
            if !inside {
                return Err(self.error(
                    &child(&click_pointer, box_field),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    fn guard(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &[
                "page_id",
                "target_id",
                "expected_rect",
                "verify_template",
                "color_probe",
                "check",
                "verify_text",
            ],
        )?;
        if object.contains_key("check") && !self.schema_0_6_or_later() {
            return Err(self.error(
                &child(pointer, "check"),
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        // Workflow #396 REC-1: a locate OCR target guards the input from task schema `0.9`.
        if object.contains_key("verify_text") && self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(
                &child(pointer, "verify_text"),
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        for field in ["page_id", "target_id"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        self.rect(
            self.required(object, pointer, "expected_rect")?,
            &child(pointer, "expected_rect"),
        )?;
        for field in ["verify_template", "color_probe", "check", "verify_text"] {
            if let Some(value) = object.get(field).filter(|value| !value.is_null()) {
                self.string(value, &child(pointer, field))?;
            }
        }
        Ok(())
    }

    /// Workflow #396 REC-8: `candidate_layouts[].shared_ocr` of task schema `0.9`, a
    /// `fixed_slots` layout's (Workflow #463 SEL-2L: or a `repeated_anchor` layout's) one shared
    /// detection read: a `rect` or `full_frame` region, the OCR request's `languages`,
    /// `timeout_ms`, `model_ref` and `model_sha256`, `blocks` and an optional `line_merge`. Its
    /// shape is checked here; its values with the derived recognition pack
    /// (`contracts/selection-graph.md`, section Shared OCR read), but for the cover of a
    /// `repeated_anchor` layout's band, which the layout's check makes here.
    fn shared_ocr(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(
            value,
            pointer,
            &[
                "region",
                "languages",
                "timeout_ms",
                "model_ref",
                "model_sha256",
                "blocks",
                "line_merge",
                // Workflow #428 CFL-2.
                "preprocess",
                // Workflow #463 SEL-GRID G2.
                "lines",
            ],
        )?;
        self.source_region(
            self.required(object, pointer, "region")?,
            &child(pointer, "region"),
            RegionUse::Static,
        )?;
        // Workflow #463 SEL-GRID G2: `{"max": m, "line_height": h}`, both unsigned; their values
        // are the derived recognition pack's (`contracts/selection-graph.md`, "The lines of a name
        // box"). OCR-BAND: and an optional `band_height`, unsigned when it is written.
        if let Some(lines) = object.get("lines") {
            let lines_pointer = child(pointer, "lines");
            let lines = self.object(
                lines,
                &lines_pointer,
                &["max", "line_height", "band_height"],
            )?;
            for field in ["max", "line_height"] {
                self.unsigned(
                    self.required(lines, &lines_pointer, field)?,
                    &child(&lines_pointer, field),
                )?;
            }
            if let Some(band_height) = lines.get("band_height") {
                self.unsigned(band_height, &child(&lines_pointer, "band_height"))?;
            }
        }
        if let Some(preprocess) = object.get("preprocess") {
            self.preprocess(preprocess, &child(pointer, "preprocess"), true)?;
        }
        self.strings(
            self.required(object, pointer, "languages")?,
            &child(pointer, "languages"),
        )?;
        self.unsigned(
            self.required(object, pointer, "timeout_ms")?,
            &child(pointer, "timeout_ms"),
        )?;
        for field in ["model_ref", "model_sha256", "blocks"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        if let Some(line_merge) = object.get("line_merge") {
            let line_merge_pointer = child(pointer, "line_merge");
            if line_merge.is_object() {
                let factor = self.object(line_merge, &line_merge_pointer, &["gap_factor"])?;
                self.unsigned(
                    self.required(factor, &line_merge_pointer, "gap_factor")?,
                    &child(&line_merge_pointer, "gap_factor"),
                )?;
            } else {
                self.string(line_merge, &line_merge_pointer)?;
            }
        }
        Ok(())
    }

    /// Workflow #396 REC-1: `ocr_targets[].locate` of task schema `0.9`. Its shape is checked
    /// here; its values with the derived recognition pack (`contracts/ocr-fields.md`).
    fn locate(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        const CELLS: [&str; 8] = [
            "x", "y", "width", "height", "pitch_x", "pitch_y", "columns", "rows",
        ];
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(
            value,
            pointer,
            &["normalize", "blocks", "line_merge", "cells"],
        )?;
        for field in ["normalize", "blocks"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        if let Some(line_merge) = object.get("line_merge") {
            let line_merge_pointer = child(pointer, "line_merge");
            if line_merge.is_object() {
                let factor = self.object(line_merge, &line_merge_pointer, &["gap_factor"])?;
                self.unsigned(
                    self.required(factor, &line_merge_pointer, "gap_factor")?,
                    &child(&line_merge_pointer, "gap_factor"),
                )?;
            } else {
                self.string(line_merge, &line_merge_pointer)?;
            }
        }
        if let Some(cells) = object.get("cells") {
            let cells_pointer = child(pointer, "cells");
            let cells = self.object(cells, &cells_pointer, &CELLS)?;
            for field in CELLS {
                if self
                    .required(cells, &cells_pointer, field)?
                    .as_i64()
                    .is_none()
                {
                    return Err(self.error(
                        &child(&cells_pointer, field),
                        ResourceDeclarationReason::InvalidType,
                    ));
                }
            }
        }
        Ok(())
    }

    /// Workflow #396 REC-2: `unique` of an `anchors[]`, `verify_templates[]` or `ocr_targets[]`
    /// entry of task schema `0.9`. Its shape is checked here; its value with the derived
    /// recognition pack.
    fn unique(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, &["margin_milli"])?;
        self.unsigned(
            self.required(object, pointer, "margin_milli")?,
            &child(pointer, "margin_milli"),
        )
    }

    /// Workflow #428 CFL-2: `preprocess` of an `ocr_targets[]` entry or a layout's `shared_ocr`
    /// of task schema `0.9`, the chain of `contracts/recognition-preprocess.md`: its shape,
    /// members and chain are checked here by the recognition pack's own parser, a refusal at its
    /// own pointer. With `per_pixel` (a shared read's), a `threshold` of `"otsu"` is refused.
    fn preprocess(&self, value: &Value, pointer: &str, per_pixel: bool) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let refused = |refusal: actingcommand_recognition_pack::PreprocessRefusal| {
            self.error(&format!("{pointer}{}", refusal.pointer), refusal.reason)
        };
        let preprocess =
            actingcommand_recognition_pack::OcrPreprocess::from_json(value).map_err(refused)?;
        if per_pixel && let Some(step) = preprocess.otsu_step() {
            return Err(refused(
                actingcommand_recognition_pack::shared_otsu_refusal(step),
            ));
        }
        Ok(())
    }

    /// Workflow #396 REC-5: `scales` of an `anchors[]` or `verify_templates[]` entry of task
    /// schema `0.9`: `{"factors_milli": [...]}` of integers. Its values are checked with the
    /// derived recognition pack.
    fn scales(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, &["factors_milli"])?;
        let factors_pointer = child(pointer, "factors_milli");
        let factors = self.array(
            self.required(object, pointer, "factors_milli")?,
            &factors_pointer,
        )?;
        for (position, factor) in factors.iter().enumerate() {
            self.unsigned(factor, &child(&factors_pointer, &position.to_string()))?;
        }
        Ok(())
    }

    /// Workflow #411 B13: `luma_floor` of an `anchors[]` or `verify_templates[]` entry of task
    /// schema `0.9`: `{"mean_ratio_milli"?, "contrast_ratio_milli"?}` of integers. Its values are
    /// checked with the derived recognition pack.
    fn luma_floor(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(
            value,
            pointer,
            &["mean_ratio_milli", "contrast_ratio_milli"],
        )?;
        for (field, value) in object {
            self.unsigned(value, &child(pointer, field))?;
        }
        Ok(())
    }

    /// Workflow #396 REC-7: the `mask` (`{"type": "range", "lower", "upper"}`) or MAA
    /// `maskRange` (`[lower, upper]`) of an `anchors[]` or `verify_templates[]` entry of task
    /// schema `0.9`: integer gray bounds in 0..=255 with `lower <= upper`, one of the two forms.
    fn mask(
        &self,
        entry: &Map<String, Value>,
        field: &str,
        value: &Value,
        pointer: &str,
    ) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        if field == "maskRange" && entry.contains_key("mask") {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        let (lower, upper) = if field == "mask" {
            let mask = self.object(value, pointer, &["type", "lower", "upper"])?;
            let kind_pointer = child(pointer, "type");
            let kind = self.required(mask, pointer, "type")?;
            self.string(kind, &kind_pointer)?;
            if kind.as_str() != Some("range") {
                return Err(self.error(&kind_pointer, ResourceDeclarationReason::InvalidValue));
            }
            (
                (
                    self.required(mask, pointer, "lower")?,
                    child(pointer, "lower"),
                ),
                (
                    self.required(mask, pointer, "upper")?,
                    child(pointer, "upper"),
                ),
            )
        } else {
            let range = self.array(value, pointer)?;
            if range.len() != 2 {
                return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
            }
            (
                (&range[0], child(pointer, "0")),
                (&range[1], child(pointer, "1")),
            )
        };
        let bound = |(value, pointer): (&Value, String)| match value.as_u64() {
            Some(gray) if gray <= u64::from(u8::MAX) => Ok(gray),
            _ if value.is_i64() || value.is_u64() => {
                Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue))
            }
            _ => Err(self.error(&pointer, ResourceDeclarationReason::InvalidType)),
        };
        if bound(lower)? > bound(upper)? {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    fn method(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_string() || value.as_i64().is_some() {
            super::normalize_maa_method(value)
                .map(|_| ())
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidType))
        }
    }

    fn rect_move(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if let Some(values) = value.as_array() {
            if values.len() != 4 {
                return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
            }
            for (index, value) in values.iter().enumerate() {
                if value.as_i64().is_none() {
                    return Err(self.error(
                        &child(pointer, &index.to_string()),
                        ResourceDeclarationReason::InvalidType,
                    ));
                }
            }
            Ok(())
        } else {
            self.rect(value, pointer)
        }
    }

    fn source_region(&self, value: &Value, pointer: &str, used: RegionUse) -> CliOutcome<()> {
        let relative = used != RegionUse::Static;
        let mode = value.get("mode").and_then(Value::as_str).ok_or_else(|| {
            self.error(
                &child(pointer, "mode"),
                ResourceDeclarationReason::InvalidType,
            )
        })?;
        // An OCR target's region between two templates (`contracts/ocr-fields.md`, "A region
        // between two templates"), within the task's coordinate space; any other use refuses its
        // mode below.
        if mode == "between_templates"
            && let RegionUse::OcrTarget(frame) = used
        {
            return self.between_region(value, pointer, frame);
        }
        match mode {
            "full_frame" => {
                self.object(value, pointer, &["mode"])?;
            }
            "rect" => {
                let object = self.object(value, pointer, &["mode", "rect"])?;
                self.rect(
                    self.required(object, pointer, "rect")?,
                    &child(pointer, "rect"),
                )?;
            }
            "template_relative" if relative => {
                let object = self.object(
                    value,
                    pointer,
                    &["mode", "anchor_target_id", "offset", "width", "height"],
                )?;
                self.string(
                    self.required(object, pointer, "anchor_target_id")?,
                    &child(pointer, "anchor_target_id"),
                )?;
                for field in ["width", "height"] {
                    self.unsigned(
                        self.required(object, pointer, field)?,
                        &child(pointer, field),
                    )?;
                }
                let offset = self.object(
                    self.required(object, pointer, "offset")?,
                    &child(pointer, "offset"),
                    &["x", "y"],
                )?;
                for field in ["x", "y"] {
                    if self
                        .required(offset, &child(pointer, "offset"), field)?
                        .as_i64()
                        .is_none()
                    {
                        return Err(self.error(
                            &child(&child(pointer, "offset"), field),
                            ResourceDeclarationReason::InvalidType,
                        ));
                    }
                }
            }
            _ => {
                return Err(self.error(
                    &child(pointer, "mode"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    /// An OCR target's region between two templates: exactly `mode`, `left`, `right`, `top`,
    /// `height` and `min_width`, each required; each side exactly `anchor_target_id` (a string)
    /// and `inset` (`0..=` the frame's width), the two anchors distinct; `top` exactly `from`
    /// (`left` or `right`) and `offset` (an integer in `-height..=height` of the frame); `height`
    /// in `1..=` the frame's height and `min_width` in `1..=` its width. A member missing is
    /// `MissingField`, one of the wrong type `InvalidType`, one not of the region `UnknownField`,
    /// and a value out of its range `InvalidValue`, each at its own pointer.
    fn between_region(&self, value: &Value, pointer: &str, frame: [u64; 2]) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &["mode", "left", "right", "top", "height", "min_width"],
        )?;
        let mut anchors = Vec::new();
        for side in ["left", "right"] {
            let side_pointer = child(pointer, side);
            let edge = self.object(
                self.required(object, pointer, side)?,
                &side_pointer,
                &["anchor_target_id", "inset"],
            )?;
            let anchor = self.required(edge, &side_pointer, "anchor_target_id")?;
            self.string(anchor, &child(&side_pointer, "anchor_target_id"))?;
            let inset = self.required(edge, &side_pointer, "inset")?;
            self.unsigned(inset, &child(&side_pointer, "inset"))?;
            if inset.as_u64().is_some_and(|inset| inset > frame[0]) {
                return Err(self.error(
                    &child(&side_pointer, "inset"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            anchors.push(anchor);
        }
        if anchors[0] == anchors[1] {
            return Err(self.error(
                &child(&child(pointer, "right"), "anchor_target_id"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        let top_pointer = child(pointer, "top");
        let top = self.object(
            self.required(object, pointer, "top")?,
            &top_pointer,
            &["from", "offset"],
        )?;
        let from = self.required(top, &top_pointer, "from")?;
        self.string(from, &child(&top_pointer, "from"))?;
        if !matches!(from.as_str(), Some("left" | "right")) {
            return Err(self.error(
                &child(&top_pointer, "from"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        let offset = self.required(top, &top_pointer, "offset")?;
        let Some(offset) = offset.as_i64() else {
            return Err(self.error(
                &child(&top_pointer, "offset"),
                ResourceDeclarationReason::InvalidType,
            ));
        };
        if i32::try_from(offset).is_err() || offset.unsigned_abs() > frame[1] {
            return Err(self.error(
                &child(&top_pointer, "offset"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        for (field, bound) in [("height", frame[1]), ("min_width", frame[0])] {
            let length = self.required(object, pointer, field)?;
            self.unsigned(length, &child(pointer, field))?;
            if length
                .as_u64()
                .is_some_and(|length| length == 0 || length > bound)
            {
                return Err(self.error(
                    &child(pointer, field),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    fn target(
        &self,
        value: &Value,
        pointer: &str,
        family: &str,
        canonical: bool,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        let fields: &[&str] = match family {
            "anchors" => &[
                "id",
                "template",
                "region",
                "threshold",
                "method",
                "mask",
                "maskRange",
                "rect_move",
                "color_check",
                "maa_task",
                "maa_task_id",
                "provenance",
                "unique",
                "scales",
                "luma_floor",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
            ],
            "verify_templates" => &[
                "id",
                "template",
                "region",
                "threshold",
                "method",
                "mask",
                "maskRange",
                "rect_move",
                "color_check",
                "maa_task",
                "maa_task_id",
                "provenance",
                "unique",
                "scales",
                "luma_floor",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
            ],
            "color_probes" => &[
                "id",
                "region",
                "expected",
                "max_distance",
                "alternatives",
                "digest",
                "share",
                "provenance",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
            ],
            "ocr_targets" => &[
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
                DISPLAY_ANCHOR_MEMBER,
                // Workflow #522 S4d: the anchor of its `click`.
                CLICK_DISPLAY_ANCHOR_MEMBER,
            ],
            _ => unreachable!("fixed declaration family"),
        };
        let object = self.object(value, pointer, fields)?;
        self.string(self.required(object, pointer, "id")?, &child(pointer, "id"))?;
        if let Some(region) = object.get("region") {
            let used = if family == "ocr_targets" {
                RegionUse::OcrTarget(frame)
            } else {
                RegionUse::Static
            };
            self.source_region(region, &child(pointer, "region"), used)?;
        } else if !canonical || family != "anchors" {
            self.required(object, pointer, "region")?;
        }
        if matches!(family, "anchors" | "verify_templates") {
            self.string(
                self.required(object, pointer, "template")?,
                &child(pointer, "template"),
            )?;
        }
        for (field, value) in object {
            let pointer = child(pointer, field);
            match field.as_str() {
                "maa_task" | "maa_task_id" | "match_mode" | "model_ref" | "model_sha256" => {
                    self.string(value, &pointer)?
                }
                "threshold" | "minimum_confidence" => self.number(value, &pointer)?,
                "timeout_ms" => self.unsigned(value, &pointer)?,
                "case_sensitive" => self.boolean(value, &pointer)?,
                "provenance" if !value.is_null() && !value.is_object() => {
                    return Err(self.error(&pointer, ResourceDeclarationReason::InvalidType));
                }
                "languages" => self.strings(value, &pointer)?,
                "expected" if family == "ocr_targets" => self.strings(value, &pointer)?,
                "expected" => self.color(value, &pointer)?,
                "max_distance" => self.max_distance(value, &pointer)?,
                // Workflow #411 B3.
                "alternatives" => {
                    self.color_alternatives(value, &pointer, object.get("expected"))?
                }
                "click" if !value.is_null() => self.rect(value, &pointer)?,
                "locate" => self.locate(value, &pointer)?,
                "unique" => self.unique(value, &pointer)?,
                // Workflow #428 CFL-2.
                "preprocess" => self.preprocess(value, &pointer, false)?,
                // Workflow #396 REC-5.
                "scales" => self.scales(value, &pointer)?,
                // Workflow #411 B13.
                "luma_floor" => self.luma_floor(value, &pointer)?,
                "rect_move" => self.rect_move(value, &pointer)?,
                "method" => self.method(value, &pointer)?,
                // Workflow #396 REC-7: a gray-range mask of task schema 0.9.
                "mask" | "maskRange" => self.mask(object, field, value, &pointer)?,
                // Workflow #396 REC-7: `verify_templates[]` takes `color_check` from task
                // schema 0.9 on.
                "color_check"
                    if family == "verify_templates" && self.schema_before(TaskSchema::V0_9) =>
                {
                    return Err(self.error(&pointer, ResourceDeclarationReason::UnconsumedField));
                }
                "color_check" if !value.is_null() => {
                    let check = self.object(
                        value,
                        &pointer,
                        &[
                            "region",
                            "expected",
                            "max_distance",
                            "alternatives",
                            // Workflow #522 S4b.
                            DISPLAY_ANCHOR_MEMBER,
                        ],
                    )?;
                    let region = self.required(check, &pointer, "region")?;
                    if region.get("mode").is_some() {
                        self.source_region(
                            region,
                            &child(&pointer, "region"),
                            RegionUse::ColorCheck,
                        )?;
                    } else {
                        self.rect(region, &child(&pointer, "region"))?;
                    }
                    self.color(
                        self.required(check, &pointer, "expected")?,
                        &child(&pointer, "expected"),
                    )?;
                    if let Some(distance) = check.get("max_distance") {
                        self.max_distance(distance, &child(&pointer, "max_distance"))?;
                    }
                    // Workflow #411 B3.
                    if let Some(alternatives) = check.get("alternatives") {
                        self.color_alternatives(
                            alternatives,
                            &child(&pointer, "alternatives"),
                            check.get("expected"),
                        )?;
                    }
                }
                _ => {}
            }
        }
        // Workflow #522 S4b: a display anchor beside the target's own box, and its colour check's.
        self.display_anchor(object, pointer)?;
        if let Some(check) = object.get("color_check").and_then(Value::as_object) {
            self.display_anchor(check, &child(pointer, "color_check"))?;
        }
        // Workflow #522 S4d: and beside its own `click`.
        self.click_display_anchor(object, pointer)?;
        if family == "ocr_targets" {
            for field in [
                "languages",
                "timeout_ms",
                "match_mode",
                "expected",
                "case_sensitive",
                "minimum_confidence",
                "model_ref",
                "model_sha256",
            ] {
                self.required(object, pointer, field)?;
            }
            // Workflow #428 CFL-2 (design CF v2 §5.12): a chain over the whole frame reads with
            // `locate`, whose block mode is explicit.
            if object.contains_key("preprocess")
                && !object.contains_key("locate")
                && object
                    .get("region")
                    .is_some_and(|region| whole_frame_region(region, frame))
            {
                return Err(self.error(
                    &child(pointer, "preprocess"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        } else if family == "color_probes" {
            self.color_probe(object, pointer, frame)?;
        }
        Ok(())
    }

    /// What a `color_probes[]` entry `object` judges, exactly one of three: a mean color
    /// (`expected`), a digest (`digest`) or the share of its pixels near a few colors (`share`).
    /// The later of two is `InvalidValue` at itself; `max_distance` and `alternatives` belong to
    /// `expected` alone. Its region lies inside the task's coordinate space `frame`.
    fn color_probe(
        &self,
        object: &Map<String, Value>,
        pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        let region = self.required(object, pointer, "region")?;
        let region_pointer = child(pointer, "region");
        let judged = ["digest", "share"]
            .into_iter()
            .filter_map(|member| object.get(member).map(|value| (member, value)))
            .collect::<Vec<_>>();
        let Some((member, value)) = judged.last().copied() else {
            self.required(object, pointer, "expected")?;
            // Before `package` 58 a region past the coordinate space was admitted: its evaluation
            // failed on a frame of base pixels, and on a translated one it was read, cut to the
            // frame.
            self.digest_region(region, &region_pointer, frame)?;
            return Ok(());
        };
        let member_pointer = child(pointer, member);
        if judged.len() > 1 || object.contains_key("expected") {
            return Err(self.error(&member_pointer, ResourceDeclarationReason::InvalidValue));
        }
        // Workflow #411 B3: nor `alternatives`.
        for field in ["max_distance", "alternatives"] {
            if object.contains_key(field) {
                return Err(self.error(
                    &child(pointer, field),
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
        }
        if member == "digest" {
            self.color_digest(value, &member_pointer, region, &region_pointer, frame)
        } else {
            self.color_share(value, &member_pointer, region, &region_pointer, frame)
        }
    }

    /// Workflow #522 S4b (`contracts/resource-declarations.md`, "A box's display anchor"): the
    /// member `display_anchor` of a recognition target or of its `color_check`, `object`, at
    /// `pointer`: one of the nine anchor words, beside the object's own box, a `region` of the mode
    /// `rect` (a colour check's given as four numbers too). A value that is no text is
    /// `InvalidType`, a text outside the nine `InvalidValue`, and the member beside a `full_frame`
    /// region, one relative to a match, one between two templates or none `UnconsumedField`, each
    /// at the member.
    fn display_anchor(&self, object: &Map<String, Value>, pointer: &str) -> CliOutcome<()> {
        let Some(anchor) = object.get(DISPLAY_ANCHOR_MEMBER) else {
            return Ok(());
        };
        let pointer = child(pointer, DISPLAY_ANCHOR_MEMBER);
        let word = anchor
            .as_str()
            .ok_or_else(|| self.error(&pointer, ResourceDeclarationReason::InvalidType))?;
        if DisplayAnchor::from_word(word).is_none() {
            return Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue));
        }
        let own_box = object
            .get("region")
            .is_some_and(|region| match region.get("mode") {
                Some(mode) => mode.as_str() == Some("rect"),
                None => region.is_object(),
            });
        if !own_box {
            return Err(self.error(&pointer, ResourceDeclarationReason::UnconsumedField));
        }
        Ok(())
    }

    /// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): an
    /// anchor word at `pointer`, one of the nine: a value that is no text is `InvalidType`, a text
    /// outside the nine `InvalidValue`, each at the member.
    fn anchor_word(&self, anchor: &Value, pointer: &str) -> CliOutcome<()> {
        let word = anchor
            .as_str()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        if DisplayAnchor::from_word(word).is_none() {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): the
    /// member `click_display_anchor` of a recognition target `object` at `pointer`, the anchor its
    /// own `click` moves with in place of the target's: one of the nine words
    /// ([`Self::anchor_word`]), beside a `click` that is not `null`, else `UnconsumedField` at the
    /// member.
    fn click_display_anchor(&self, object: &Map<String, Value>, pointer: &str) -> CliOutcome<()> {
        let Some(anchor) = object.get(CLICK_DISPLAY_ANCHOR_MEMBER) else {
            return Ok(());
        };
        let pointer = child(pointer, CLICK_DISPLAY_ANCHOR_MEMBER);
        self.anchor_word(anchor, &pointer)?;
        if !declares(object, "click") {
            return Err(self.error(&pointer, ResourceDeclarationReason::UnconsumedField));
        }
        Ok(())
    }

    /// A per-target color threshold of pack schema `0.7`: a finite number `>= 0`.
    fn max_distance(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if !self.schema_0_6_or_later() {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let distance = value
            .as_f64()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        if distance < 0.0 || !(distance as f32).is_finite() {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// A `color_digest.v1` declaration (`contracts/color-digest.md`): an absolute region
    /// inside the coordinate space, a grid that fits it, and cells, exclusions and thresholds
    /// that parse. Nothing is defaulted, clipped or normalized.
    fn color_digest(
        &self,
        value: &Value,
        pointer: &str,
        region: &Value,
        region_pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        if !self.schema_0_6_or_later() {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(
            value,
            pointer,
            &[
                "algorithm",
                "columns",
                "rows",
                "cells",
                "exclude_cells",
                "max_mean_milli",
                "max_cell",
            ],
        )?;
        let extent = self.digest_region(region, region_pointer, frame)?;
        let algorithm_pointer = child(pointer, "algorithm");
        let algorithm = self
            .required(object, pointer, "algorithm")?
            .as_str()
            .ok_or_else(|| {
                self.error(&algorithm_pointer, ResourceDeclarationReason::InvalidType)
            })?;
        ColorDigestAlgorithm::parse(algorithm)
            .map_err(|_| self.error(&algorithm_pointer, ResourceDeclarationReason::InvalidValue))?;
        let mut axes = [0_u32; 2];
        for ((axis, field), length) in axes.iter_mut().zip(["columns", "rows"]).zip(extent) {
            let field_pointer = child(pointer, field);
            let count = self.digest_u32(self.required(object, pointer, field)?, &field_pointer)?;
            if !(1..=MAX_GRID_AXIS).contains(&count) || u64::from(count) > length {
                return Err(self.error(&field_pointer, ResourceDeclarationReason::InvalidValue));
            }
            *axis = count;
        }
        let grid = ColorDigestGrid::new(axes[0], axes[1])
            .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        let cells_pointer = child(pointer, "cells");
        let cells = self
            .required(object, pointer, "cells")?
            .as_str()
            .ok_or_else(|| self.error(&cells_pointer, ResourceDeclarationReason::InvalidType))?;
        ColorDigest::from_hex(grid, cells)
            .map_err(|_| self.error(&cells_pointer, ResourceDeclarationReason::InvalidValue))?;
        if let Some(exclude) = object.get("exclude_cells") {
            let exclude_pointer = child(pointer, "exclude_cells");
            let mut excluded = Vec::new();
            for (index, cell) in self.array(exclude, &exclude_pointer)?.iter().enumerate() {
                excluded.push(self.digest_u32(cell, &child(&exclude_pointer, &index.to_string()))?);
            }
            color_digest::validate_exclude_cells(grid, &excluded).map_err(|_| {
                self.error(&exclude_pointer, ResourceDeclarationReason::InvalidValue)
            })?;
        }
        self.digest_u32(
            self.required(object, pointer, "max_mean_milli")?,
            &child(pointer, "max_mean_milli"),
        )?;
        if let Some(max_cell) = object.get("max_cell") {
            self.digest_u32(max_cell, &child(pointer, "max_cell"))?;
        }
        Ok(())
    }

    /// A `share` (`contracts/resource-declarations.md`, "A share of an area's pixels"), task
    /// schema `0.9` only (`UnconsumedField` before it): a `rect` region inside the coordinate
    /// space, and exactly `colors`, `tolerance` and `min_milli`, each required, held to the one rule
    /// of a declared share ([`ShareRule`]), which the recognition pack's reader holds them to as
    /// well. Nothing is defaulted.
    fn color_share(
        &self,
        value: &Value,
        pointer: &str,
        region: &Value,
        region_pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let object = self.object(value, pointer, &["colors", "tolerance", "min_milli"])?;
        if region.get("mode").and_then(Value::as_str) != Some("rect") {
            return Err(self.error(
                &child(region_pointer, "mode"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        let extent = self.digest_region(region, region_pointer, frame)?;
        let [width, height] = extent.map(|length| u32::try_from(length).unwrap_or(u32::MAX));
        let colors_pointer = child(pointer, "colors");
        let mut colors = Vec::new();
        let declared = self.array(self.required(object, pointer, "colors")?, &colors_pointer)?;
        for (index, color) in declared.iter().enumerate() {
            let color_pointer = child(&colors_pointer, &index.to_string());
            self.color(color, &color_pointer)?;
            colors.push(
                serde_json::from_value::<[u8; 3]>(color.clone()).map_err(|_| {
                    self.error(&color_pointer, ResourceDeclarationReason::InvalidValue)
                })?,
            );
        }
        let tolerance_pointer = child(pointer, "tolerance");
        let tolerance = self.digest_u32(
            self.required(object, pointer, "tolerance")?,
            &tolerance_pointer,
        )?;
        let tolerance = u8::try_from(tolerance)
            .map_err(|_| self.error(&tolerance_pointer, ResourceDeclarationReason::InvalidValue))?;
        let min_pointer = child(pointer, "min_milli");
        let min_milli =
            self.digest_u32(self.required(object, pointer, "min_milli")?, &min_pointer)?;
        ShareRule::new(colors, tolerance, min_milli, (width, height)).map_err(|refusal| {
            let at = match refusal {
                ShareRuleError::Near(ColorAreaError::ToleranceOutOfRange { .. }) => {
                    &tolerance_pointer
                }
                ShareRuleError::Near(_) => &colors_pointer,
                ShareRuleError::MinMilliOutOfRange { .. } | ShareRuleError::LostByAPixel { .. } => {
                    &min_pointer
                }
            };
            self.error(at, ResourceDeclarationReason::InvalidValue)
        })?;
        Ok(())
    }

    /// The width and height of the rectangle a color probe reads. A `rect` region lies entirely
    /// inside the coordinate space with a non-negative origin and a positive size; a
    /// `full_frame` region is the whole coordinate space. Template-relative regions were
    /// already refused for color probes.
    fn digest_region(
        &self,
        region: &Value,
        pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<[u64; 2]> {
        if region.get("mode").and_then(Value::as_str) == Some("full_frame") {
            return Ok(frame);
        }
        let rect_pointer = child(pointer, "rect");
        let mut values = [0_u64; 4];
        for (slot, field) in values.iter_mut().zip(["x", "y", "width", "height"]) {
            let field_pointer = child(&rect_pointer, field);
            let value = region
                .pointer(&format!("/rect/{field}"))
                .and_then(Value::as_i64)
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidType)
                })?;
            *slot = u64::try_from(value)
                .ok()
                .filter(|value| *value > 0 || matches!(field, "x" | "y"))
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidValue)
                })?;
        }
        let [x, y, width, height] = values;
        if x.checked_add(width).is_none_or(|end| end > frame[0])
            || y.checked_add(height).is_none_or(|end| end > frame[1])
        {
            return Err(self.error(&rect_pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok([width, height])
    }

    fn digest_u32(&self, value: &Value, pointer: &str) -> CliOutcome<u32> {
        let value = value
            .as_u64()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        u32::try_from(value)
            .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))
    }

    /// The `checks` family (`contracts/selection-graph.md`, section Checks): each check names
    /// 2..=8 distinct member targets under exactly one of `all_of` and `any_of`, or (task
    /// schema `0.9`, Workflow #396 REC-6) declares one `value_test`. Whether each member exists,
    /// and is not itself a check, is checked against the derived pack; a value test's sides and
    /// values are checked with the derived pack's declaration rules.
    fn checks(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        for (index, check) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(check, &pointer, &["id", "all_of", "any_of", "value_test"])?;
            self.string(
                self.required(object, &pointer, "id")?,
                &child(&pointer, "id"),
            )?;
            if object.contains_key("value_test") {
                let value_test_pointer = child(&pointer, "value_test");
                if self.schema_before(TaskSchema::V0_9) {
                    return Err(self.error(
                        &value_test_pointer,
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
                if let Some(field) = ["all_of", "any_of"]
                    .into_iter()
                    .find(|field| object.contains_key(*field))
                {
                    return Err(self.error(
                        &child(&pointer, field),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
                let test = self.object(
                    &object["value_test"],
                    &value_test_pointer,
                    &["left", "op", "right"],
                )?;
                // Workflow #411 B1: a side may declare an `agreement` (its rules are the derived
                // pack's, as for every value).
                self.object(
                    self.required(test, &value_test_pointer, "left")?,
                    &child(&value_test_pointer, "left"),
                    &["target_id", "trim", "value", "part", "agreement"],
                )?;
                self.string(
                    self.required(test, &value_test_pointer, "op")?,
                    &child(&value_test_pointer, "op"),
                )?;
                if let Some(right) = test.get("right") {
                    self.object(
                        right,
                        &child(&value_test_pointer, "right"),
                        &[
                            "const",
                            "target_id",
                            "trim",
                            "value",
                            "part",
                            "mul",
                            "add",
                            "agreement",
                        ],
                    )?;
                }
                continue;
            }
            let mode = match (object.contains_key("all_of"), object.contains_key("any_of")) {
                (true, false) => "all_of",
                (false, true) => "any_of",
                (true, true) => {
                    return Err(self.error(
                        &child(&pointer, "any_of"),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
                (false, false) => {
                    return Err(self.error(
                        &child(&pointer, "all_of"),
                        ResourceDeclarationReason::MissingField,
                    ));
                }
            };
            let members_pointer = child(&pointer, mode);
            let members = self.array(&object[mode], &members_pointer)?;
            if !CHECK_MEMBERS.contains(&members.len()) {
                return Err(self.error(&members_pointer, ResourceDeclarationReason::InvalidValue));
            }
            let mut seen = BTreeSet::new();
            for (member_index, member) in members.iter().enumerate() {
                let member_pointer = child(&members_pointer, &member_index.to_string());
                let member = member.as_str().ok_or_else(|| {
                    self.error(&member_pointer, ResourceDeclarationReason::InvalidType)
                })?;
                if !seen.insert(member) {
                    return Err(
                        self.error(&member_pointer, ResourceDeclarationReason::InvalidValue)
                    );
                }
            }
        }
        Ok(())
    }

    /// The `candidate_layouts` family (`contracts/selection-graph.md`, section Candidate
    /// layouts): each layout has an ID, a page, the kind `fixed_slots` or `repeated_anchor`, and
    /// 1..=8 distinct features; a feature may read its own `target` at an `offset` (both or
    /// neither). A `fixed_slots` layout has 1..=64 slots, whose `rect` and `click` lie inside
    /// the coordinate space and whose `targets` keys are declared features that read no target
    /// of their own. A `repeated_anchor` layout names its anchor, 1..=64 `max_instances`, an
    /// `order`, an optional `suppress_iou_milli` of 0..=999 and (since 0.12.206) an optional
    /// `instance_suppress_iou_milli` of 0..=999, an `instance_rect` and a `click`
    /// relative to the anchor match (a signed origin and a positive size), and an optional
    /// `readable_band` inside the coordinate space; each of its features reads a target at an
    /// offset, except (Workflow #404 FS-2) an `anchor_milli` feature, which only a
    /// `repeated_anchor` layout declares and which names no `target` or `offset`. A field of the
    /// other kind is unknown. Workflow #463 SEL-2L: a layout of either kind may declare
    /// `shared_ocr`; a `repeated_anchor` layout's covers its `readable_band`, or the whole frame
    /// without one (`InvalidValue` at `/candidate_layouts/<i>/shared_ocr/region` otherwise).
    /// Workflow #503 LIST-D: a layout of either kind may declare `provider_evaluations`, an
    /// unsigned integer of 17..=64. Workflow #522 S4e: and `display_anchor`, one of the nine anchor
    /// words. Whether the page is one the task declares, and whether each target exists in the derived
    /// pack with a kind the feature can read, is checked while the pack is derived.
    fn candidate_layouts(&self, value: &Value, pointer: &str, frame: [u64; 2]) -> CliOutcome<()> {
        for (index, layout) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(
                layout,
                &pointer,
                &[
                    "id",
                    "page_id",
                    "kind",
                    "anchor",
                    "max_instances",
                    "order",
                    "suppress_iou_milli",
                    LAYOUT_INSTANCE_SUPPRESS,
                    "instance_rect",
                    "click",
                    "readable_band",
                    "features",
                    "slots",
                    "unknown_identity",
                    "sample_interval_ms",
                    "shared_ocr",
                    // Workflow #503 LIST-B.
                    "identity_templates",
                    // Workflow #503 LIST-D.
                    LAYOUT_PROVIDER_EVALUATIONS,
                    // Workflow #522 S4e.
                    DISPLAY_ANCHOR_MEMBER,
                ],
            )?;
            let id_pointer = child(&pointer, "id");
            let id = self.required(object, &pointer, "id")?;
            self.string(id, &id_pointer)?;
            if validate_candidate_layout_id(id.as_str().unwrap_or_default()).is_err() {
                return Err(self.error(&id_pointer, ResourceDeclarationReason::InvalidValue));
            }
            self.string(
                self.required(object, &pointer, "page_id")?,
                &child(&pointer, "page_id"),
            )?;
            let kind_pointer = child(&pointer, "kind");
            let kind = self.required(object, &pointer, "kind")?;
            self.string(kind, &kind_pointer)?;
            let anchored = match kind.as_str() {
                Some("fixed_slots") => false,
                Some("repeated_anchor") => true,
                _ => {
                    return Err(self.error(&kind_pointer, ResourceDeclarationReason::InvalidValue));
                }
            };
            // Workflow #463 SEL-2L: a `repeated_anchor` layout declares `shared_ocr` too.
            // Workflow #503 LIST-B: a `repeated_anchor` layout declares `identity_templates`.
            let other_kind: &[&str] = if anchored {
                &["slots"]
            } else {
                &[
                    "anchor",
                    "max_instances",
                    "order",
                    "suppress_iou_milli",
                    LAYOUT_INSTANCE_SUPPRESS,
                    "instance_rect",
                    "click",
                    "readable_band",
                    "identity_templates",
                ]
            };
            if let Some(field) = other_kind.iter().find(|field| object.contains_key(**field)) {
                return Err(self.error(
                    &child(&pointer, field),
                    ResourceDeclarationReason::UnknownField,
                ));
            }
            // Workflow #522 S4e (`contracts/resource-declarations.md`, "A box's display anchor"): a
            // layout of either kind may name the anchor its boxes, and the tracking area and the
            // drags of every scan of it, move with: one of the nine words.
            if let Some(anchor) = object.get(DISPLAY_ANCHOR_MEMBER) {
                self.anchor_word(anchor, &child(&pointer, DISPLAY_ANCHOR_MEMBER))?;
            }
            if let Some(shared) = object.get("shared_ocr") {
                self.shared_ocr(shared, &child(&pointer, "shared_ocr"))?;
            }
            // Workflow #503 LIST-D (`contracts/selection-graph.md`, "Source declaration"): a layout
            // of either kind may raise the OCR and NN evaluations one projection of it may perform,
            // as `max_instances` is bounded: an unsigned integer, 17..=64 (it never lowers them).
            if let Some(declared) = object.get(LAYOUT_PROVIDER_EVALUATIONS) {
                let declared_pointer = child(&pointer, LAYOUT_PROVIDER_EVALUATIONS);
                self.unsigned(declared, &declared_pointer)?;
                let raised = (CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS as u64 + 1)
                    ..=CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS as u64;
                if !declared
                    .as_u64()
                    .is_some_and(|evaluations| raised.contains(&evaluations))
                {
                    return Err(
                        self.error(&declared_pointer, ResourceDeclarationReason::InvalidValue)
                    );
                }
            }
            let features_pointer = child(&pointer, "features");
            let features = self.array(
                self.required(object, &pointer, "features")?,
                &features_pointer,
            )?;
            if !(1..=CANDIDATE_PROJECTION_MAX_FEATURES).contains(&features.len()) {
                return Err(self.error(&features_pointer, ResourceDeclarationReason::InvalidValue));
            }
            let mut names = BTreeSet::new();
            let mut placed = BTreeSet::new();
            for (feature_index, feature) in features.iter().enumerate() {
                let feature_pointer = child(&features_pointer, &feature_index.to_string());
                let feature = self.object(
                    feature,
                    &feature_pointer,
                    &[
                        "name",
                        "value",
                        "identity",
                        "consensus",
                        "integer",
                        "target",
                        "offset",
                        // Workflow #503 LIST-B.
                        "region",
                    ],
                )?;
                let name_pointer = child(&feature_pointer, "name");
                let name = self.required(feature, &feature_pointer, "name")?;
                self.string(name, &name_pointer)?;
                let name = name.as_str().unwrap_or_default();
                if validate_candidate_feature_name(name).is_err() || !names.insert(name) {
                    return Err(self.error(&name_pointer, ResourceDeclarationReason::InvalidValue));
                }
                let value_pointer = child(&feature_pointer, "value");
                let value = self.required(feature, &feature_pointer, "value")?;
                self.string(value, &value_pointer)?;
                if !matches!(
                    value.as_str(),
                    Some("passed" | "measure_milli" | "identity" | "ocr_integer" | "anchor_milli")
                ) {
                    return Err(self.error(&value_pointer, ResourceDeclarationReason::InvalidValue));
                }
                if value.as_str() == Some("anchor_milli") {
                    // Workflow #404 FS-2: the score of a `repeated_anchor` instance's own anchor
                    // match; a `fixed_slots` layout has no anchor, and the feature reads no
                    // target.
                    if !anchored {
                        return Err(
                            self.error(&value_pointer, ResourceDeclarationReason::InvalidValue)
                        );
                    }
                    if let Some(field) = ["target", "offset", "region"]
                        .into_iter()
                        .find(|field| feature.contains_key(*field))
                    {
                        return Err(self.error(
                            &child(&feature_pointer, field),
                            ResourceDeclarationReason::UnknownField,
                        ));
                    }
                } else if let Some(region) = feature.get("region") {
                    // Workflow #503 LIST-B: a picture identity of a `repeated_anchor` layout is
                    // scored in a region relative to its instance, from the layout's pool, and
                    // reads no target at an offset; a `fixed_slots` feature declares none.
                    if !anchored {
                        return Err(self.error(
                            &child(&feature_pointer, "region"),
                            ResourceDeclarationReason::UnknownField,
                        ));
                    }
                    if let Some(field) = ["target", "offset"]
                        .into_iter()
                        .find(|field| feature.contains_key(*field))
                    {
                        return Err(self.error(
                            &child(&feature_pointer, field),
                            ResourceDeclarationReason::UnknownField,
                        ));
                    }
                    self.relative_rect(region, &child(&feature_pointer, "region"))?;
                } else if anchored
                    || feature.contains_key("target")
                    || feature.contains_key("offset")
                {
                    self.string(
                        self.required(feature, &feature_pointer, "target")?,
                        &child(&feature_pointer, "target"),
                    )?;
                    self.offset_point(
                        self.required(feature, &feature_pointer, "offset")?,
                        &child(&feature_pointer, "offset"),
                    )?;
                    placed.insert(name);
                }
            }
            if anchored {
                self.string(
                    self.required(object, &pointer, "anchor")?,
                    &child(&pointer, "anchor"),
                )?;
                let max_pointer = child(&pointer, "max_instances");
                let max = self.required(object, &pointer, "max_instances")?;
                self.unsigned(max, &max_pointer)?;
                if !max.as_u64().is_some_and(|max| {
                    (1..=CANDIDATE_PROJECTION_MAX_CANDIDATES as u64).contains(&max)
                }) {
                    return Err(self.error(&max_pointer, ResourceDeclarationReason::InvalidValue));
                }
                let order_pointer = child(&pointer, "order");
                let order = self.required(object, &pointer, "order")?;
                self.string(order, &order_pointer)?;
                if !matches!(order.as_str(), Some("top_to_bottom" | "left_to_right")) {
                    return Err(self.error(&order_pointer, ResourceDeclarationReason::InvalidValue));
                }
                // Since 0.12.206 the suppression of its instance rectangles, bounded as that of its
                // anchor matches.
                for field in ["suppress_iou_milli", LAYOUT_INSTANCE_SUPPRESS] {
                    let Some(suppress) = object.get(field) else {
                        continue;
                    };
                    let suppress_pointer = child(&pointer, field);
                    self.unsigned(suppress, &suppress_pointer)?;
                    if suppress.as_u64().is_none_or(|milli| milli > 999) {
                        return Err(
                            self.error(&suppress_pointer, ResourceDeclarationReason::InvalidValue)
                        );
                    }
                }
                for field in ["instance_rect", "click"] {
                    self.relative_rect(
                        self.required(object, &pointer, field)?,
                        &child(&pointer, field),
                    )?;
                }
                if let Some(band) = object.get("readable_band") {
                    self.frame_rect(band, &child(&pointer, "readable_band"), frame)?;
                }
                // Workflow #463 SEL-2L: the shared read covers the readable band.
                if let Some(shared) = object.get("shared_ocr") {
                    self.shared_read_covers_band(
                        shared,
                        object.get("readable_band"),
                        &child(&child(&pointer, "shared_ocr"), "region"),
                        frame,
                    )?;
                }
                // Workflow #503 LIST-B: the pools of its picture identity features.
                if let Some(pools) = object.get("identity_templates") {
                    self.layout_pools(pools, &child(&pointer, "identity_templates"))?;
                }
            }
            let slots_pointer = child(&pointer, "slots");
            let slots: &[Value] = if anchored {
                &[]
            } else {
                self.array(self.required(object, &pointer, "slots")?, &slots_pointer)?
            };
            if !anchored && !(1..=CANDIDATE_PROJECTION_MAX_CANDIDATES).contains(&slots.len()) {
                return Err(self.error(&slots_pointer, ResourceDeclarationReason::InvalidValue));
            }
            for (slot_index, slot) in slots.iter().enumerate() {
                let slot_pointer = child(&slots_pointer, &slot_index.to_string());
                let slot = self.object(
                    slot,
                    &slot_pointer,
                    &["rect", "click", "targets", "identity_templates"],
                )?;
                for field in ["rect", "click"] {
                    self.frame_rect(
                        self.required(slot, &slot_pointer, field)?,
                        &child(&slot_pointer, field),
                        frame,
                    )?;
                }
                let targets_pointer = child(&slot_pointer, "targets");
                let targets = self
                    .required(slot, &slot_pointer, "targets")?
                    .as_object()
                    .ok_or_else(|| {
                        self.error(&targets_pointer, ResourceDeclarationReason::InvalidType)
                    })?;
                for (name, target) in targets {
                    let target_pointer = child(&targets_pointer, name);
                    if !names.contains(name.as_str()) || placed.contains(name.as_str()) {
                        return Err(
                            self.error(&target_pointer, ResourceDeclarationReason::InvalidValue)
                        );
                    }
                    self.string(target, &target_pointer)?;
                }
                // Workflow #503 LIST-B: a slot's pool holds the pictures of keys only; an `other`
                // entry is a `repeated_anchor` layout's. Nothing else of it is checked here.
                let pools = slot.get("identity_templates").and_then(Value::as_object);
                for (name, pool) in pools.into_iter().flatten() {
                    let entries = pool.as_array().map_or(&[][..], Vec::as_slice);
                    for (index, entry) in entries.iter().enumerate() {
                        if entry.get("other").is_some() {
                            let entry_pointer = child(
                                &child(&child(&slot_pointer, "identity_templates"), name),
                                &index.to_string(),
                            );
                            return Err(self.error(
                                &child(&entry_pointer, "other"),
                                ResourceDeclarationReason::UnknownField,
                            ));
                        }
                    }
                }
            }
            // Workflow #396 REC-8: `shared_ocr` holds a source region, checked above; the
            // features are checked on the pack shape without it.
            let mut layout = layout.clone();
            if let Some(object) = layout.as_object_mut() {
                object.remove("shared_ocr");
            }
            let typed: actingcommand_recognition_pack::CandidateLayout =
                serde_json::from_value(layout).map_err(|error| {
                    self.refuse(
                        &pointer,
                        ResourceDeclarationReason::InvalidType,
                        &error.to_string(),
                    )
                })?;
            for feature in &typed.features {
                if (feature.value
                    == actingcommand_recognition_pack::CandidateFeatureValue::OcrInteger)
                    != feature.integer.is_some()
                {
                    return Err(self.refuse(
                        &pointer,
                        ResourceDeclarationReason::InvalidValue,
                        "ocr_integer value and declaration must appear together",
                    ));
                }
                if let Some(integer) = &feature.integer {
                    integer.validate().map_err(|error| {
                        self.refuse(&pointer, ResourceDeclarationReason::InvalidValue, error)
                    })?;
                }
                if (feature.value
                    == actingcommand_recognition_pack::CandidateFeatureValue::Identity)
                    != feature.identity.is_some()
                {
                    return Err(self.refuse(
                        &pointer,
                        ResourceDeclarationReason::InvalidValue,
                        "identity value and declaration must appear together",
                    ));
                }
                if let Some(identity) = &feature.identity {
                    identity.validate().map_err(|error| {
                        self.refuse(&pointer, ResourceDeclarationReason::InvalidValue, &error)
                    })?;
                }
                if let Some(consensus) = &feature.consensus {
                    consensus.validate(feature.value).map_err(|error| {
                        self.refuse(&pointer, ResourceDeclarationReason::InvalidValue, &error)
                    })?;
                }
            }
            // Workflow #506 S5: each check an integer's `when_seen` names is a `passed` feature of
            // the same layout declared before the integer, (fix round 1) named once and not one
            // that reads the integer's own target, refused at the entry's `feature` with why.
            if let Some((feature_index, entry, why)) = typed.misplaced_seen_feature() {
                return Err(self.refuse(
                    &format!(
                        "{features_pointer}/{feature_index}/integer/when_seen/{entry}/feature"
                    ),
                    ResourceDeclarationReason::InvalidValue,
                    why,
                ));
            }
        }
        Ok(())
    }

    /// Workflow #503 LIST-B (`contracts/selection-graph.md`, "Rules"): a `repeated_anchor`
    /// layout's `identity_templates`, an object whose every member is an array of entries, each
    /// an object of `id`, `variant`, `other` and `target_id` at most: `target_id` a string; an
    /// entry that writes `other` writes it `true` and names no `id` and no `variant`; any other
    /// names its `id`, a string, and may name a `variant`, a string. Its bounds, its keys and its
    /// targets are the recognition pack's rules, checked while the pack is derived.
    fn layout_pools(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let pools = value
            .as_object()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        for (name, pool) in pools {
            let pool_pointer = child(pointer, name);
            for (index, entry) in self.array(pool, &pool_pointer)?.iter().enumerate() {
                let entry_pointer = child(&pool_pointer, &index.to_string());
                let entry = self.object(
                    entry,
                    &entry_pointer,
                    &["id", "variant", "other", "target_id"],
                )?;
                self.string(
                    self.required(entry, &entry_pointer, "target_id")?,
                    &child(&entry_pointer, "target_id"),
                )?;
                match entry.get("other") {
                    Some(Value::Bool(true)) => {
                        if let Some(field) = ["id", "variant"]
                            .into_iter()
                            .find(|field| entry.contains_key(*field))
                        {
                            return Err(self.error(
                                &child(&entry_pointer, field),
                                ResourceDeclarationReason::UnknownField,
                            ));
                        }
                    }
                    Some(Value::Bool(false)) => {
                        return Err(self.error(
                            &child(&entry_pointer, "other"),
                            ResourceDeclarationReason::InvalidValue,
                        ));
                    }
                    Some(_) => {
                        return Err(self.error(
                            &child(&entry_pointer, "other"),
                            ResourceDeclarationReason::InvalidType,
                        ));
                    }
                    None => {
                        self.string(
                            self.required(entry, &entry_pointer, "id")?,
                            &child(&entry_pointer, "id"),
                        )?;
                        if let Some(variant) = entry.get("variant") {
                            self.string(variant, &child(&entry_pointer, "variant"))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// A rectangle relative to an anchor match: integers within the range of a recognition
    /// pack rectangle, a signed origin and a positive size.
    fn relative_rect(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["x", "y", "width", "height"])?;
        for field in ["x", "y", "width", "height"] {
            let field_pointer = child(pointer, field);
            let value = self
                .required(object, pointer, field)?
                .as_i64()
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidType)
                })?;
            if i32::try_from(value)
                .ok()
                .filter(|value| *value > 0 || matches!(field, "x" | "y"))
                .is_none()
            {
                return Err(self.error(&field_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        Ok(())
    }

    /// An offset `{x, y}` of integers within the range of a recognition pack coordinate.
    fn offset_point(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["x", "y"])?;
        for field in ["x", "y"] {
            let field_pointer = child(pointer, field);
            let value = self
                .required(object, pointer, field)?
                .as_i64()
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidType)
                })?;
            if i32::try_from(value).is_err() {
                return Err(self.error(&field_pointer, ResourceDeclarationReason::InvalidValue));
            }
        }
        Ok(())
    }

    /// A rectangle of integers with a non-negative origin and a positive size, each within the
    /// range of a recognition pack rectangle, that lies entirely inside the coordinate space.
    fn frame_rect(&self, value: &Value, pointer: &str, frame: [u64; 2]) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["x", "y", "width", "height"])?;
        let mut values = [0_u64; 4];
        for (slot, field) in values.iter_mut().zip(["x", "y", "width", "height"]) {
            let field_pointer = child(pointer, field);
            let value = self
                .required(object, pointer, field)?
                .as_i64()
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidType)
                })?;
            *slot = i32::try_from(value)
                .ok()
                .and_then(|value| u64::try_from(value).ok())
                .filter(|value| *value > 0 || matches!(field, "x" | "y"))
                .ok_or_else(|| {
                    self.error(&field_pointer, ResourceDeclarationReason::InvalidValue)
                })?;
        }
        let [x, y, width, height] = values;
        // Each value fits an `i32`, so neither sum overflows.
        if x + width > frame[0] || y + height > frame[1] {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// Workflow #463 SEL-2L: the `shared_ocr` of a `repeated_anchor` layout, its shape and the
    /// layout's `band` checked before, covers the band, or the whole `frame` when the layout
    /// declares none: its region is `full_frame`, or a `rect` that holds the band. Otherwise it
    /// is `InvalidValue` at the region's `pointer`.
    fn shared_read_covers_band(
        &self,
        shared: &Value,
        band: Option<&Value>,
        pointer: &str,
        frame: [u64; 2],
    ) -> CliOutcome<()> {
        let region = &shared["region"];
        if region.get("mode").and_then(Value::as_str) == Some("full_frame") {
            return Ok(());
        }
        let bounds = |rect: &Value| {
            let value = |field: &str| rect.get(field).and_then(Value::as_i64).map(i128::from);
            Some([value("x")?, value("y")?, value("width")?, value("height")?])
        };
        let band = match band {
            Some(band) => bounds(band),
            None => Some([0, 0, i128::from(frame[0]), i128::from(frame[1])]),
        };
        let covers = match (region.get("rect").and_then(bounds), band) {
            (Some([x, y, width, height]), Some([left, top, band_width, band_height])) => {
                x <= left
                    && y <= top
                    && x + width >= left + band_width
                    && y + height >= top + band_height
            }
            _ => false,
        };
        if covers {
            Ok(())
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidValue))
        }
    }

    /// Workflow #411 B3: `alternatives` of a `color_probes[]` entry or a `color_check`, task
    /// schema `0.9` only (`UnconsumedField` before it): an array (`InvalidType`) of 1 to 7
    /// colors, each three integers in 0..=255, none repeated and none equal to `expected`;
    /// every other refusal is `InvalidValue` at the member.
    fn color_alternatives(
        &self,
        value: &Value,
        pointer: &str,
        expected: Option<&Value>,
    ) -> CliOutcome<()> {
        if self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(pointer, ResourceDeclarationReason::UnconsumedField));
        }
        let colors = self.array(value, pointer)?;
        let invalid = || self.error(pointer, ResourceDeclarationReason::InvalidValue);
        if !(1..=actingcommand_recognition_pack::MAX_COLOR_ALTERNATIVES).contains(&colors.len()) {
            return Err(invalid());
        }
        for (position, color) in colors.iter().enumerate() {
            self.color(color, pointer).map_err(|_| invalid())?;
            if Some(color) == expected || colors[..position].contains(color) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    fn color(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let values = self.array(value, pointer)?;
        if values.len() != 3 {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        for (index, value) in values.iter().enumerate() {
            if value.as_u64().is_none_or(|value| value > 255) {
                return Err(self.error(
                    &child(pointer, &index.to_string()),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    fn error(&self, pointer: &str, reason: ResourceDeclarationReason) -> CliError {
        let issue = ResourceDeclarationIssue {
            declaration_file: self.file.to_string_lossy().replace('\\', "/"),
            field_path: pointer.to_owned(),
            schema_version: self.schema.map(str::to_owned),
            reason,
        };
        CliError::new(
            actingcommand_contract::LabErrorClass::UsageValidation,
            SharedCode::ResourceDeclarationInvalid.as_str(),
            format!(
                "resource declaration {} field {} is not consumable: {reason:?}",
                issue.declaration_file, issue.field_path,
            ),
            &[],
        )
        .with_details(serde_json::json!(issue))
    }

    fn object<'v>(
        &self,
        value: &'v Value,
        pointer: &str,
        fields: &[&str],
    ) -> CliOutcome<&'v Map<String, Value>> {
        let object = value
            .as_object()
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))?;
        for field in object.keys() {
            if !fields.contains(&field.as_str()) {
                return Err(self.error(
                    &child(pointer, field),
                    ResourceDeclarationReason::UnknownField,
                ));
            }
        }
        Ok(object)
    }

    fn required<'v>(
        &self,
        object: &'v Map<String, Value>,
        pointer: &str,
        field: &str,
    ) -> CliOutcome<&'v Value> {
        object.get(field).ok_or_else(|| {
            self.error(
                &child(pointer, field),
                ResourceDeclarationReason::MissingField,
            )
        })
    }

    fn string(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_string() {
            Ok(())
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidType))
        }
    }

    fn number(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_number() {
            Ok(())
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidType))
        }
    }

    fn unsigned(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.as_u64().is_some() {
            Ok(())
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidType))
        }
    }

    fn boolean(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_boolean() {
            Ok(())
        } else {
            Err(self.error(pointer, ResourceDeclarationReason::InvalidType))
        }
    }

    fn array<'v>(&self, value: &'v Value, pointer: &str) -> CliOutcome<&'v [Value]> {
        value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| self.error(pointer, ResourceDeclarationReason::InvalidType))
    }

    fn strings(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        for (index, item) in self.array(value, pointer)?.iter().enumerate() {
            self.string(item, &child(pointer, &index.to_string()))?;
        }
        Ok(())
    }

    fn page(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_string() {
            self.string(value, pointer)
        } else {
            self.strings(value, pointer)
        }
    }

    fn rect(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["x", "y", "width", "height"])?;
        for field in ["x", "y", "width", "height"] {
            let value = self.required(object, pointer, field)?;
            if value.as_i64().is_none() {
                return Err(self.error(
                    &child(pointer, field),
                    ResourceDeclarationReason::InvalidType,
                ));
            }
        }
        Ok(())
    }
}

fn child(pointer: &str, field: &str) -> String {
    format!("{pointer}/{}", field.replace('~', "~0").replace('/', "~1"))
}

/// Workflow #463 K-c: whether `object` declares `member`, present and not `null`.
fn declares(object: &Map<String, Value>, member: &str) -> bool {
    object.get(member).is_some_and(|value| !value.is_null())
}

/// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"): whether the operation
/// `operation` stays on its page: its `from` is a page (not `any`), and it declares where its press
/// leads, each destination it declares (`to`, `expect_after.page_id`) naming that one page as its
/// `from` writes it. Runtime admission compares the pages it resolves as well.
fn stays_on_its_page(operation: &Map<String, Value>) -> bool {
    let Some(from) = operation
        .get("from")
        .and_then(Value::as_str)
        .filter(|from| *from != ANY_PAGE)
    else {
        return false;
    };
    let mut destinations = declared_destinations(operation).peekable();
    destinations.peek().is_some() && destinations.all(|declared| names_page(declared, from))
}

/// Workflow #477 LR-1: the destinations the operation `operation` declares, its `to` and its
/// `expect_after.page_id`, those present and not `null`.
fn declared_destinations(operation: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    [
        operation.get("to"),
        operation
            .get("expect_after")
            .and_then(|expectation| expectation.get("page_id")),
    ]
    .into_iter()
    .flatten()
    .filter(|value| !value.is_null())
}

/// Workflow #477 LR-1: whether the page declaration `declared`, a page or a list of pages, names
/// the one page `page`, as written.
fn names_page(declared: &Value, page: &str) -> bool {
    match declared {
        Value::String(written) => written == page,
        Value::Array(pages) => {
            matches!(pages.as_slice(), [Value::String(written)] if written == page)
        }
        _ => false,
    }
}

/// Workflow #411 B28: the shape the member a declaration refusal names must have, when the
/// declaration check refused the member, or an element of it, for its type (`InvalidType`) and
/// the grammar names the shape: a page rule's `any_of` (`/page_rules/<page>/any_of`) and each of
/// its entries (`/page_rules/<page>/any_of/<index>`) make an array of arrays (`page_rule`).
/// `None` for every other refusal, a target id inside a group (a string) included.
pub fn declaration_expected_shape(issue: &ResourceDeclarationIssue) -> Option<ExpectedShape> {
    if issue.reason != ResourceDeclarationReason::InvalidType {
        return None;
    }
    let segments = issue
        .field_path
        .strip_prefix('/')?
        .split('/')
        .collect::<Vec<_>>();
    match segments.as_slice() {
        ["page_rules", _, "any_of"] => Some(ExpectedShape::ArrayOfArrays),
        ["page_rules", _, "any_of", entry] if is_index(entry) => Some(ExpectedShape::ArrayOfArrays),
        _ => None,
    }
}

/// Whether a JSON pointer segment is an array index.
fn is_index(segment: &str) -> bool {
    !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
}

/// Checks the execution declarations of an already verified, contained bundle.
/// Source trees have already passed the same operation checks before canonicalization.
pub fn validate_contained_declarations(bundle: &crate::LoadedBundle) -> CliOutcome<()> {
    if let Some(control) = bundle.control() {
        validate_control_declarations(Path::new("control.json"), control)?;
    }
    let path = Path::new(bundle.operation_path());
    let declaration = Declaration {
        file: path,
        schema: bundle
            .operation()
            .get("schema_version")
            .and_then(Value::as_str),
    };
    // Runtime task preparation does not consume the Lab recovery settings.
    for field in ["max_task_retries", "on_exhausted"] {
        if bundle.operation().get(field).is_some() {
            return Err(declaration.error(
                &child("", field),
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
    }
    if let Some(defaults) = bundle.operation().get("defaults") {
        for field in [
            "timeout_ms",
            "pre_delay_ms",
            "post_delay_ms",
            "pre_wait_freezes_ms",
            "post_wait_freezes_ms",
        ] {
            if defaults.get(field).is_some() {
                return Err(declaration.error(
                    &child("/defaults", field),
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
        }
    }
    if let Some(operations) = bundle
        .operation()
        .get("operations")
        .and_then(Value::as_array)
    {
        for (index, operation) in operations.iter().enumerate() {
            for field in [
                "timeout_ms",
                "pre_delay_ms",
                "pre_wait_freezes_ms",
                "post_wait_freezes_ms",
                "effect",
            ] {
                if operation.get(field).is_some() {
                    return Err(declaration.error(
                        &child(&format!("/operations/{index}"), field),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
            }
        }
    }
    declaration.bundle(bundle.operation(), true)?;
    if let Some(control) = bundle.control() {
        validate_own_remedies(Path::new("control.json"), control, bundle.operation())?;
    }
    let operation = Bundle {
        task_id: bundle.task_id().as_str().to_owned(),
        dir: path.parent().unwrap_or_else(|| Path::new("")).to_path_buf(),
        data: bundle.operation().clone(),
    };
    for (path, read) in super::source_file_requests(std::slice::from_ref(&operation)) {
        if matches!(read, SourceRead::Metadata) {
            continue;
        }
        let name = path.to_string_lossy().replace('\\', "/");
        let mut dependency = Declaration {
            file: Path::new(&name),
            schema: None,
        };
        let bytes = bundle
            .entry(&name)
            .ok_or_else(|| dependency.error("", ResourceDeclarationReason::InvalidValue))?;
        let limit = match read {
            SourceRead::BoundedBytes(limit) | SourceRead::SelectionPolicy(limit) => limit,
            SourceRead::Bytes => operation
                .data
                .pointer("/post_admission_ocr/limits/max_total_bytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    declaration.error(
                        "/post_admission_ocr/limits/max_total_bytes",
                        ResourceDeclarationReason::InvalidType,
                    )
                })?,
            SourceRead::Metadata => unreachable!("metadata excluded above"),
        };
        if bytes.len() as u64 > limit {
            return Err(dependency.error("", ResourceDeclarationReason::InvalidValue));
        }
        if let SourceRead::SelectionPolicy(_) = read {
            select_policy(&declaration, &operation, &path, Path::new(&name), bytes)?;
            continue;
        }
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|_| dependency.error("", ResourceDeclarationReason::InvalidValue))?;
        dependency.schema = value.get("schema_version").and_then(Value::as_str);
        dependency.truth_set(&value, true)?;
    }
    Declaration {
        file: Path::new(bundle.manifest_path()),
        schema: bundle
            .manifest()
            .get("schema_version")
            .and_then(Value::as_str),
    }
    .manifest(bundle.manifest())?;
    if let (Some(path), Some(navigation)) = (bundle.navigation_path(), bundle.navigation()) {
        validate_navigation_declarations(Path::new(path), navigation)?;
    }
    Ok(())
}

/// The declaration part of navigation admission; no route planning or device access.
pub fn validate_navigation_declarations(path: &Path, navigation: &Value) -> CliOutcome<()> {
    Declaration {
        file: path,
        schema: navigation.get("schema_version").and_then(Value::as_str),
    }
    .navigation(navigation)
}

/// Workflow #407 LOAD-2 (register §1.258): the declaration gate of a pack's loading copy
/// (`resources/loading.json`, read by `parse_pack_loading`), on the targets LOAD-1 carries as
/// written: each is checked as a task schema `0.9` `task.json` declares one of its family in the
/// pack's `frame`, and a colour target that declares `digest` or `share` is refused
/// (`UnconsumedField`: a loading page reads single-frame template and colour targets only). The copy's
/// `defaults.match_metric`, when it names one, is the pack's own `pack_metric` (`InvalidValue`
/// otherwise): one recognition pack matches every template with one metric. Each refusal is
/// `resource_declaration_invalid` at its pointer in the copy.
pub(super) fn validate_pack_loading_declarations(
    copy: &actingcommand_contract::PackLoading,
    frame: [u64; 2],
    pack_metric: Option<&str>,
) -> CliOutcome<()> {
    use actingcommand_contract::{LoadingTargetFamily, PACK_LOADING_FILE};
    let declaration = Declaration {
        file: Path::new(PACK_LOADING_FILE),
        schema: Some(LOADING_TARGET_SCHEMA),
    };
    if let Some(metric) = copy
        .defaults
        .as_ref()
        .and_then(|defaults| defaults.get("match_metric"))
        .and_then(Value::as_str)
        && metric != pack_metric.unwrap_or(DEFAULT_MATCH_METRIC)
    {
        return Err(declaration.error(
            "/defaults/match_metric",
            ResourceDeclarationReason::InvalidValue,
        ));
    }
    for family in LoadingTargetFamily::ALL {
        let targets = copy
            .targets
            .iter()
            .filter(|target| target.family() == family);
        for (index, target) in targets.enumerate() {
            let pointer = format!("/{}/{index}", family.member());
            let value = Value::Object(target.declaration().clone());
            declaration.target(&value, &pointer, family.member(), false, frame)?;
            if let Some(member) = ["digest", "share"]
                .into_iter()
                .find(|member| target.declaration().contains_key(*member))
            {
                return Err(declaration.error(
                    &child(&pointer, member),
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
            // Workflow #522 S4b: a loading page's target takes no display anchor yet, neither on
            // itself nor on its colour check (a copy's `package` revision is counted by its
            // presence alone, so its members would raise none).
            let check = target
                .declaration()
                .get("color_check")
                .and_then(Value::as_object);
            for (holder, at) in [
                (Some(target.declaration()), pointer.clone()),
                (check, child(&pointer, "color_check")),
            ] {
                if holder.is_some_and(|holder| holder.contains_key(DISPLAY_ANCHOR_MEMBER)) {
                    return Err(declaration.error(
                        &child(&at, DISPLAY_ANCHOR_MEMBER),
                        ResourceDeclarationReason::UnconsumedField,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Workflow #411 B15 (contracts/remedies.md section 2.4 rule 2): a package does not provide a
/// capability one of its own remedies names (a one-package cycle). Refused at that capability of
/// the control declaration `control_file`, after both declarations passed their own grammar.
fn validate_own_remedies(control_file: &Path, control: &Value, task: &Value) -> CliOutcome<()> {
    let named = task
        .pointer("/scheduling_outcome/mappings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|mapping| {
            mapping
                .pointer("/remedy/capabilities")
                .and_then(Value::as_array)
        })
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let provided = control
        .get("provides")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate();
    for (index, entry) in provided {
        if entry
            .get("capability")
            .and_then(Value::as_str)
            .is_some_and(|capability| named.contains(capability))
        {
            return Err(Declaration {
                file: control_file,
                schema: control.get("schema_version").and_then(Value::as_str),
            }
            .refuse(
                &format!("/provides/{index}/capability"),
                ResourceDeclarationReason::InvalidValue,
                "provides_own_remedy",
            ));
        }
    }
    Ok(())
}

/// The same control declaration grammar used before contained execution, without IO.
pub fn validate_control_declarations(path: &Path, value: &Value) -> CliOutcome<()> {
    Declaration {
        file: path,
        schema: value.get("schema_version").and_then(Value::as_str),
    }
    .control(value)
}

pub(crate) fn validate_loaded_declarations(metadata: &crate::PackageMetadata) -> CliOutcome<()> {
    if let Some(control) = &metadata.control {
        validate_control_declarations(Path::new("control.json"), control)?;
    }
    Declaration {
        file: Path::new(&metadata.manifest_path),
        schema: metadata
            .manifest
            .get("schema_version")
            .and_then(Value::as_str),
    }
    .manifest(&metadata.manifest)?;
    // Generic module containment also accepts opaque operations; a versioned executable task
    // uses the declared operation grammar before projection or recognition can consume it.
    if metadata.operation.get("schema_version").is_some() {
        Declaration {
            file: Path::new(&metadata.operation_path),
            schema: metadata
                .operation
                .get("schema_version")
                .and_then(Value::as_str),
        }
        .bundle(&metadata.operation, true)?;
        if let Some(control) = &metadata.control {
            validate_own_remedies(Path::new("control.json"), control, &metadata.operation)?;
        }
    }
    if let (Some(path), Some(navigation)) = (&metadata.navigation_path, &metadata.navigation) {
        validate_navigation_declarations(Path::new(path), navigation)?;
    }
    Ok(())
}

/// Checks only the declared resource table, without reading resource material.
pub fn validate_resource_declarations(path: &Path, resources: &Value) -> CliOutcome<()> {
    let declaration = Declaration {
        file: path,
        schema: resources.get("schema_version").and_then(Value::as_str),
    };
    let object = declaration.object(
        resources,
        "",
        &[
            "schema_version",
            "resources",
            "resource_count",
            "control_points",
        ],
    )?;
    if let Some(schema) = object.get("schema_version") {
        declaration.string(schema, "/schema_version")?;
    }
    if let Some(count) = object.get("resource_count") {
        // add_resources_json preserves this metadata and derives it for selected task subsets.
        declaration.unsigned(count, "/resource_count")?;
    }
    let resources = declaration.required(object, "", "resources")?;
    for (index, resource) in declaration
        .array(resources, "/resources")?
        .iter()
        .enumerate()
    {
        let pointer = format!("/resources/{index}");
        let resource = declaration.object(resource, &pointer, &["id", "name"])?;
        declaration.string(
            declaration.required(resource, &pointer, "id")?,
            &child(&pointer, "id"),
        )?;
        // Full and selected package output retain the resource table's localized names.
        if let Some(name) = resource.get("name") {
            let pointer = child(&pointer, "name");
            if name.is_string() {
                declaration.string(name, &pointer)?;
            } else {
                let names = name.as_object().ok_or_else(|| {
                    declaration.error(&pointer, ResourceDeclarationReason::InvalidType)
                })?;
                for (locale, name) in names {
                    declaration.string(name, &child(&pointer, locale))?;
                }
            }
        }
    }
    if let Some(points) = object.get("control_points") {
        for (index, point) in declaration
            .array(points, "/control_points")?
            .iter()
            .enumerate()
        {
            declaration.control_point(point, &format!("/control_points/{index}"))?;
        }
    }
    Ok(())
}

/// Only bounded, task-local JSON dependencies belong to the declaration gate.
pub fn declaration_file_requests(bundles: &[Bundle]) -> CliOutcome<BTreeMap<PathBuf, SourceRead>> {
    let mut requests = BTreeMap::new();
    for bundle in bundles {
        let path = bundle.task_json_path();
        let declaration = Declaration {
            file: &path,
            schema: bundle.data.get("schema_version").and_then(Value::as_str),
        };
        declaration.bundle(&bundle.data, false)?;
        for (path, read) in super::source_file_requests(std::slice::from_ref(bundle)) {
            let limit = match read {
                SourceRead::Metadata => continue,
                // A policy document keeps its own read category and limit.
                SourceRead::SelectionPolicy(limit) => {
                    requests.insert(path, SourceRead::SelectionPolicy(limit));
                    continue;
                }
                SourceRead::Bytes => bundle.data["post_admission_ocr"]["limits"]["max_total_bytes"]
                    .as_u64()
                    .ok_or_else(|| {
                        declaration.error(
                            "/post_admission_ocr/limits/max_total_bytes",
                            ResourceDeclarationReason::InvalidType,
                        )
                    })?,
                SourceRead::BoundedBytes(limit) => limit,
            };
            requests
                .entry(path)
                .and_modify(|read| {
                    if let SourceRead::BoundedBytes(previous) = read {
                        *previous = (*previous).min(limit);
                    }
                })
                .or_insert(SourceRead::BoundedBytes(limit));
        }
    }
    Ok(requests)
}

/// Declaration validation never reads template metadata, images or models.
pub fn validate_bundle_declarations(bundle: &Bundle, files: &ParseFiles) -> CliOutcome<()> {
    let requests = declaration_file_requests(std::slice::from_ref(bundle))?;
    let task_file = bundle.task_json_path();
    let task = Declaration {
        file: &task_file,
        schema: bundle.data.get("schema_version").and_then(Value::as_str),
    };
    for (path, read) in requests {
        let mut declaration = Declaration {
            file: &path,
            schema: None,
        };
        let bytes = files
            .read(&path)
            .map_err(|_| declaration.error("", ResourceDeclarationReason::InvalidValue))?;
        if let SourceRead::BoundedBytes(limit) | SourceRead::SelectionPolicy(limit) = read
            && bytes.len() as u64 > limit
        {
            return Err(declaration.error("", ResourceDeclarationReason::InvalidValue));
        }
        if let SourceRead::SelectionPolicy(_) = read {
            select_policy(&task, bundle, &path, &path, bytes)?;
            continue;
        }
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|_| declaration.error("", ResourceDeclarationReason::InvalidValue))?;
        declaration.schema = value.get("schema_version").and_then(Value::as_str);
        declaration.truth_set(
            &value,
            // Workflow #428 OCR-SCALE-1: a fields dictionary, of task schema 0.8 or 0.9.
            bundle.task_schema_at_least(TaskSchema::V0_8),
        )?;
    }
    Ok(())
}

/// The policy document `file` that select steps of `bundle` name at `requested`
/// (`contracts/selection-graph.md`, section Select step). It is read as the selection-policy
/// crate reads a document: decoded, refused when its canonical form would be ambiguous
/// (floats, unsafe integers, duplicate keys), then validated. Each select step that names it
/// must name a candidate layout its own task declares on the step's `from` page (a
/// `policy.sha256` it may still carry is ignored, Workflow #336 PKG-S2); the document must
/// apply to that layout, read only features the layout declares with their type (`passed` as
/// boolean, `measure_milli` as integer), and require exactly one candidate. A document that
/// declares a record list, which `keyed_fact` reads by the candidate's identity, needs a layout
/// whose `unknown_identity` is `reject`. Workflow #357 DB-2 (K3): so does a document that
/// declares a shared table, and each `table` read keys its rows by the layout's identity field.
/// The parser's declaration gate and contained task admission
/// both run this check, so an author sees the refusal before a package is built.
fn select_policy(
    task: &Declaration<'_>,
    bundle: &Bundle,
    requested: &Path,
    file: &Path,
    bytes: &[u8],
) -> CliOutcome<()> {
    let refuse_document = |pointer: &str, detail: String| {
        Declaration { file, schema: None }.refuse(
            pointer,
            ResourceDeclarationReason::InvalidValue,
            &detail,
        )
    };
    if bytes.len() > actingcommand_selection_policy::MAX_DOCUMENT_BYTES {
        return Err(refuse_document(
            "",
            format!(
                "{} bytes exceed the {}-byte policy document limit",
                bytes.len(),
                actingcommand_selection_policy::MAX_DOCUMENT_BYTES
            ),
        ));
    }
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| refuse_document("", format!("not JSON: {error}")))?;
    let document = Declaration {
        file,
        schema: value.get("schema_version").and_then(Value::as_str),
    };
    let refuse = |pointer: &str, detail: String| {
        document.refuse(pointer, ResourceDeclarationReason::InvalidValue, &detail)
    };
    let policy: SelectionPolicy = serde_json::from_value(value.clone())
        .map_err(|error| refuse("", format!("not a selection policy document: {error}")))?;
    actingcommand_selection_policy::parse_canonical_json(bytes)
        .map_err(|error| refuse("", format!("not canonical: {error}")))?;
    policy
        .validate()
        .map_err(|error| refuse("", format!("invalid selection policy: {error}")))?;
    // A gate or term id becomes a selection reason's `rule_id` (a token), so one the evaluator
    // could not record is refused here, at admission, rather than met during a run.
    for (index, gate) in policy.gates.iter().enumerate() {
        if !actingcommand_selection_policy::is_rule_id(&gate.gate_id) {
            return Err(refuse(
                &format!("/gates/{index}/gate_id"),
                "not a token: a gate id is its reasons' rule_id".to_owned(),
            ));
        }
    }
    for (index, term) in policy.scoring.iter().enumerate() {
        if !actingcommand_selection_policy::is_rule_id(&term.term_id) {
            return Err(refuse(
                &format!("/scoring/{index}/term_id"),
                "not a token: a term id is its reasons' rule_id".to_owned(),
            ));
        }
    }
    let game = bundle
        .data
        .get("game")
        .and_then(Value::as_str)
        .unwrap_or_default();
    for (index, operation) in super::array_field(&bundle.data, "operations")
        .iter()
        .enumerate()
    {
        let Some(select) = operation.get("select").filter(|value| !value.is_null()) else {
            continue;
        };
        if select
            .pointer("/policy/path")
            .and_then(Value::as_str)
            .is_none_or(|path| bundle.dir.join(path) != requested)
        {
            continue;
        }
        let pointer = format!("/operations/{index}/select");
        let layout_id = select
            .get("layout_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(layout) = super::array_field(&bundle.data, "candidate_layouts")
            .iter()
            .find(|layout| layout.get("id").and_then(Value::as_str) == Some(layout_id))
        else {
            return Err(task.refuse(
                &format!("{pointer}/layout_id"),
                ResourceDeclarationReason::InvalidValue,
                &format!("the task declares no candidate layout '{layout_id}'"),
            ));
        };
        let from = operation
            .get("from")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let page = layout
            .get("page_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if super::normalize_page_rule_id(game, from) != super::normalize_page_rule_id(game, page) {
            return Err(task.refuse(
                &format!("{pointer}/layout_id"),
                ResourceDeclarationReason::InvalidValue,
                &format!(
                    "candidate layout '{layout_id}' belongs to page '{page}'; the step runs from '{from}'"
                ),
            ));
        }
        if policy.applies_to.candidate_layout_id != layout_id {
            return Err(refuse(
                "/applies_to/candidate_layout_id",
                format!(
                    "the policy applies to candidate layout '{}'; the select step {pointer} evaluates '{layout_id}'",
                    policy.applies_to.candidate_layout_id
                ),
            ));
        }
        // Workflow #404 FS-2b: an `anchor_milli` feature is an integer field like a measure, on
        // the one layout kind that carries it.
        let repeated_anchor = layout.get("kind").and_then(Value::as_str) == Some("repeated_anchor");
        for (field_index, field) in policy.fields.iter().enumerate() {
            let feature = super::array_field(layout, "features")
                .iter()
                .find(|feature| {
                    feature.get("name").and_then(Value::as_str) == Some(field.name.as_str())
                })
                .and_then(|feature| feature.get("value").and_then(Value::as_str));
            match (feature, &field.value_type) {
                (Some("passed"), ValueType::Boolean)
                | (Some("measure_milli" | "ocr_integer"), ValueType::Integer) => {}
                (Some("anchor_milli"), ValueType::Integer) if repeated_anchor => {}
                (Some("identity"), ValueType::EnumString { allowed }) => {
                    let declaration = super::array_field(layout, "features")
                        .iter()
                        .find(|feature| feature["name"].as_str() == Some(field.name.as_str()))
                        .and_then(|feature| feature.get("identity"))
                        .cloned()
                        .ok_or_else(|| {
                            refuse(
                                &format!("/fields/{field_index}"),
                                "identity declaration missing".to_owned(),
                            )
                        })?;
                    let identity: actingcommand_recognition_pack::CandidateIdentityDeclaration =
                        serde_json::from_value(declaration).map_err(|error| {
                            refuse(&format!("/fields/{field_index}"), error.to_string())
                        })?;
                    let mut allowed = allowed.clone();
                    allowed.sort();
                    if allowed != identity.domain() {
                        return Err(refuse(
                            &format!("/fields/{field_index}/value_type"),
                            "identity enum differs from its closed domain".to_owned(),
                        ));
                    }
                }
                (None, _) => {
                    return Err(refuse(
                        &format!("/fields/{field_index}/name"),
                        format!(
                            "'{}' is not a feature of candidate layout '{layout_id}'",
                            field.name
                        ),
                    ));
                }
                (Some(value), _) => {
                    return Err(refuse(
                        &format!("/fields/{field_index}/value_type"),
                        format!(
                            "feature '{}' of candidate layout '{layout_id}' is {value}: a passed feature is boolean, and a measure_milli, ocr_integer or (repeated_anchor only) anchor_milli feature integer",
                            field.name
                        ),
                    ));
                }
            }
        }
        // A record list is read by the candidate's identity, so the layout rejects an unknown
        // identity instead of handing the evaluator an unknown key.
        if let Some(list_index) = policy
            .facts
            .iter()
            .position(|fact| matches!(fact.value_type, ValueType::RecordList { .. }))
            && let Some(handling) = layout
                .get("unknown_identity")
                .and_then(Value::as_str)
                .filter(|handling| *handling != "reject")
        {
            return Err(refuse(
                &format!("/facts/{list_index}/value_type"),
                format!("layout={layout_id} unknown_identity={handling} record_list=declared"),
            ));
        }
        if policy.uses_tables() {
            if let Some(handling) = layout
                .get("unknown_identity")
                .and_then(Value::as_str)
                .filter(|handling| *handling != "reject")
            {
                return Err(refuse(
                    "/tables",
                    format!("layout={layout_id} unknown_identity={handling} tables=declared"),
                ));
            }
            for key_field in policy.table_key_fields() {
                let identity = super::array_field(layout, "features")
                    .iter()
                    .any(|feature| {
                        feature.get("name").and_then(Value::as_str) == Some(key_field)
                            && feature.get("identity").is_some()
                    });
                if !identity {
                    return Err(refuse(
                        "/tables",
                        format!("layout={layout_id} key_field={key_field} identity=undeclared"),
                    ));
                }
            }
        }
        if policy.selection.required_count != 1 {
            return Err(refuse(
                "/selection/required_count",
                "a select step chooses exactly one candidate".to_owned(),
            ));
        }
    }
    Ok(())
}

impl Declaration<'_> {
    /// [`Self::error`] with a detail appended to its message.
    fn refuse(&self, pointer: &str, reason: ResourceDeclarationReason, detail: &str) -> CliError {
        let mut error = self.error(pointer, reason);
        error.message = format!("{}; {detail}", error.message);
        error
    }

    fn scheduling(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &["designated_operation", "designated_effects", "mappings"],
        )?;
        if let Some(operation) = object
            .get("designated_operation")
            .filter(|value| !value.is_null())
        {
            self.string(operation, &child(pointer, "designated_operation"))?;
        }
        // Workflow #390 OUT-2: a designated effect set is a task schema `0.9` declaration.
        if let Some(effects) = object.get("designated_effects") {
            let effects_pointer = child(pointer, "designated_effects");
            if self.schema_before(TaskSchema::V0_9) {
                return Err(
                    self.error(&effects_pointer, ResourceDeclarationReason::UnconsumedField)
                );
            }
            for (index, effect) in self.array(effects, &effects_pointer)?.iter().enumerate() {
                let pointer = child(&effects_pointer, &index.to_string());
                let effect = self.object(effect, &pointer, &["operation_id", "max_repeats"])?;
                self.string(
                    self.required(effect, &pointer, "operation_id")?,
                    &child(&pointer, "operation_id"),
                )?;
                if let Some(repeats) = effect.get("max_repeats") {
                    let repeats_pointer = child(&pointer, "max_repeats");
                    if repeats.is_object() {
                        let fact = self.object(repeats, &repeats_pointer, &["fact_key"])?;
                        self.string(
                            self.required(fact, &repeats_pointer, "fact_key")?,
                            &child(&repeats_pointer, "fact_key"),
                        )?;
                    } else {
                        self.unsigned(repeats, &repeats_pointer)?;
                    }
                }
            }
        }
        let mappings = self.required(object, pointer, "mappings")?;
        for (index, mapping) in self
            .array(mappings, &child(pointer, "mappings"))?
            .iter()
            .enumerate()
        {
            let pointer = child(&child(pointer, "mappings"), &index.to_string());
            let mapping = self.object(
                mapping,
                &pointer,
                &[
                    "outcome_key",
                    "effect",
                    "terminal_pages",
                    "remedy",
                    "busy",
                    MAPPING_UNCERTAIN,
                ],
            )?;
            for field in ["outcome_key", "effect"] {
                self.string(
                    self.required(mapping, &pointer, field)?,
                    &child(&pointer, field),
                )?;
            }
            self.strings(
                self.required(mapping, &pointer, "terminal_pages")?,
                &child(&pointer, "terminal_pages"),
            )?;
            if let Some(remedy) = mapping.get("remedy") {
                self.remedy(remedy, &child(&pointer, "remedy"))?;
            }
            // #411 B37 (A35-S1): a boolean; its rules (only `no_designated_effect`, never with
            // `remedy`) are the declaration's own check below.
            if let Some(busy) = mapping.get("busy") {
                self.boolean(busy, &child(&pointer, "busy"))?;
            }
            // Workflow #482 K1-S2 (package revision 39): a boolean; its rules (never with `busy`
            // or `remedy`, overlapping only a mapping of its own kind) are the declaration's own
            // check below, and Runtime admission ties its key to a select step's
            // `passed_over_key`.
            if let Some(uncertain) = mapping.get(MAPPING_UNCERTAIN) {
                self.boolean(uncertain, &child(&pointer, MAPPING_UNCERTAIN))?;
            }
        }
        let declaration: actingcommand_contract::SchedulingOutcomeDeclaration =
            serde_json::from_value(value.clone())
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        declaration
            .validate()
            .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        Ok(())
    }

    /// Workflow #411 B15 (contracts/remedies.md section 2.1): a mapping's `remedy`, its members
    /// closed and typed, then the rules of the Runtime's own check
    /// ([`actingcommand_contract::RemedyDeclaration::validate`]), refused at the member that
    /// breaks them.
    fn remedy(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let remedy = self.object(value, pointer, &["need", "capabilities", "default"])?;
        self.string(
            self.required(remedy, pointer, "need")?,
            &child(pointer, "need"),
        )?;
        self.strings(
            self.required(remedy, pointer, "capabilities")?,
            &child(pointer, "capabilities"),
        )?;
        if let Some(default) = remedy.get("default") {
            self.strings(default, &child(pointer, "default"))?;
        }
        let declaration: actingcommand_contract::RemedyDeclaration =
            serde_json::from_value(value.clone())
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        declaration.validate().map_err(|error| {
            // The refusal's field is `remedy` or `remedy.<member>`.
            let member = error.field().strip_prefix("remedy").unwrap_or_default();
            self.refuse(
                &format!("{pointer}{}", member.replace('.', "/")),
                ResourceDeclarationReason::InvalidValue,
                error.field(),
            )
        })
    }

    /// Workflow #411 B15 (contracts/remedies.md section 2.2): a control declaration's
    /// `provides`, its members closed and typed, then the rules of the Runtime's own check
    /// ([`actingcommand_contract::validate_provides`]), refused at the member that breaks them.
    fn provides(&self, value: &Value) -> CliOutcome<()> {
        let pointer = "/provides";
        for (index, entry) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let entry = self.object(
                entry,
                &pointer,
                &["capability", "irreversible", "parameters"],
            )?;
            self.string(
                self.required(entry, &pointer, "capability")?,
                &child(&pointer, "capability"),
            )?;
            if let Some(irreversible) = entry.get("irreversible") {
                self.boolean(irreversible, &child(&pointer, "irreversible"))?;
            }
            if let Some(parameters) = entry.get("parameters") {
                let pointer = child(&pointer, "parameters");
                for (index, parameter) in self.array(parameters, &pointer)?.iter().enumerate() {
                    let pointer = child(&pointer, &index.to_string());
                    let parameter =
                        self.object(parameter, &pointer, &["name", "options", "default"])?;
                    for field in ["name", "default"] {
                        self.string(
                            self.required(parameter, &pointer, field)?,
                            &child(&pointer, field),
                        )?;
                    }
                    self.strings(
                        self.required(parameter, &pointer, "options")?,
                        &child(&pointer, "options"),
                    )?;
                }
            }
        }
        let provides: Vec<actingcommand_contract::ProvidedCapability> =
            serde_json::from_value(value.clone())
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        actingcommand_contract::validate_provides(&provides).map_err(|violation| {
            self.refuse(
                &violation.pointer,
                ResourceDeclarationReason::InvalidValue,
                violation.problem.as_str(),
            )
        })
    }

    /// Workflow #463 V1 (contracts/package-variables.md): a control declaration's `variables`,
    /// read by the contract crate's one reader ([`actingcommand_contract::parse_package_variables`])
    /// against the capabilities `provides` declares (already checked; none without it), and
    /// refused at the member that breaks a rule as `invalid_value`, its word
    /// (`variables_invalid`, `variable_name_taken`) in the message; Workflow #455 G-SLx: an
    /// irreversible capability of `provides` refuses nothing since (`variables_on_irreversible`
    /// until 0.12.77).
    fn variables(&self, value: &Value, provides: Option<&Value>) -> CliOutcome<()> {
        let provides: Vec<actingcommand_contract::ProvidedCapability> = match provides {
            None => Vec::new(),
            Some(provides) => serde_json::from_value(provides.clone())
                .map_err(|_| self.error("/provides", ResourceDeclarationReason::InvalidValue))?,
        };
        actingcommand_contract::parse_package_variables(value, &provides)
            .map(|_| ())
            .map_err(|violation| {
                self.refuse(
                    &violation.pointer,
                    ResourceDeclarationReason::InvalidValue,
                    violation.problem.as_str(),
                )
            })
    }

    /// STORE-FG-1 (contracts/resource-declarations.md, "Store update packages"): a control
    /// declaration's `store_update`, its members closed and typed, then the member's own rules
    /// ([`actingcommand_contract::validate_store_update`]), refused at the member that breaks
    /// them. The cross-checks against the task and its pages are kernel admission's.
    fn store_update(&self, value: &Value) -> CliOutcome<()> {
        let pointer = "/store_update";
        let object = self.object(
            value,
            pointer,
            &["store_application_id", "store_operations"],
        )?;
        self.string(
            self.required(object, pointer, "store_application_id")?,
            &child(pointer, "store_application_id"),
        )?;
        let operations_pointer = child(pointer, "store_operations");
        let operations = self.array(
            self.required(object, pointer, "store_operations")?,
            &operations_pointer,
        )?;
        for (index, operation) in operations.iter().enumerate() {
            let pointer = child(&operations_pointer, &index.to_string());
            let operation = self.object(operation, &pointer, &["operation", "proof"])?;
            self.string(
                self.required(operation, &pointer, "operation")?,
                &child(&pointer, "operation"),
            )?;
            self.strings(
                self.required(operation, &pointer, "proof")?,
                &child(&pointer, "proof"),
            )?;
        }
        let declaration: actingcommand_contract::StoreUpdateDeclaration =
            serde_json::from_value(value.clone())
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        actingcommand_contract::validate_store_update(&declaration).map_err(|violation| {
            self.refuse(
                &violation.pointer,
                ResourceDeclarationReason::InvalidValue,
                "store_update_invalid",
            )
        })
    }

    fn stability(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &[
                "region",
                "comparison",
                "consecutive_unchanged_threshold",
                "max_steps",
            ],
        )?;
        self.rect(
            self.required(object, pointer, "region")?,
            &child(pointer, "region"),
        )?;
        for field in ["consecutive_unchanged_threshold", "max_steps"] {
            self.unsigned(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        let comparison = self.object(
            self.required(object, pointer, "comparison")?,
            &child(pointer, "comparison"),
            &["mode", "parameters"],
        )?;
        self.string(
            self.required(comparison, &child(pointer, "comparison"), "mode")?,
            &child(&child(pointer, "comparison"), "mode"),
        )?;
        if comparison["mode"].as_str() != Some("exact_pixels_v1") {
            return Err(self.error(
                &child(&child(pointer, "comparison"), "mode"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        self.object(
            self.required(comparison, &child(pointer, "comparison"), "parameters")?,
            &child(&child(pointer, "comparison"), "parameters"),
            &[],
        )?;
        Ok(())
    }

    fn post_ocr(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        // Workflow #428 OCR-SCALE-1: task schema 0.9 takes the schema 0.8 form, and only it.
        let fields_mode = !self.schema_before(TaskSchema::V0_8);
        let fields: &[&str] = if fields_mode {
            &["mode", "page_ids", "fields", "limits", "outcome_key"]
        } else {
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
            ]
        };
        let object = self.object(value, pointer, fields)?;
        self.string(
            self.required(object, pointer, "outcome_key")?,
            &child(pointer, "outcome_key"),
        )?;
        let limits_pointer = child(pointer, "limits");
        let limit_fields = [
            "max_frames",
            "max_items",
            "max_string_bytes",
            "max_total_bytes",
            "max_truth_entries",
        ];
        let limits = self.object(
            self.required(object, pointer, "limits")?,
            &limits_pointer,
            &limit_fields,
        )?;
        for field in limit_fields {
            self.unsigned(
                self.required(limits, &limits_pointer, field)?,
                &child(&limits_pointer, field),
            )?;
        }
        // These are the existing OCR declaration limits, before requesting JSON bytes.
        for (field, maximum) in [
            ("max_frames", 256),
            ("max_items", 4096),
            ("max_string_bytes", 4096),
            ("max_total_bytes", 4 * 1024 * 1024),
            ("max_truth_entries", 4096),
        ] {
            if limits[field]
                .as_u64()
                .is_none_or(|limit| limit == 0 || limit > maximum)
            {
                return Err(self.error(
                    &child(&limits_pointer, field),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        if fields_mode {
            self.string(
                self.required(object, pointer, "mode")?,
                &child(pointer, "mode"),
            )?;
            self.strings(
                self.required(object, pointer, "page_ids")?,
                &child(pointer, "page_ids"),
            )?;
            let fields_pointer = child(pointer, "fields");
            let fields = self.required(object, pointer, "fields")?;
            for (index, field) in self.array(fields, &fields_pointer)?.iter().enumerate() {
                self.ocr_field(field, &child(&fields_pointer, &index.to_string()))?;
            }
            let fields: actingcommand_contract::OcrFieldsDeclaration =
                serde_json::from_value(value.clone())
                    .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
            fields
                .validate()
                .map_err(|_| self.error(pointer, ResourceDeclarationReason::InvalidValue))?;
        } else {
            for (field, expected) in [
                ("normalization", "trim_lowercase_v1"),
                ("comparison", "exact_set_v1"),
            ] {
                self.string(
                    self.required(object, pointer, field)?,
                    &child(pointer, field),
                )?;
                if object[field].as_str() != Some(expected) {
                    return Err(self.error(
                        &child(pointer, field),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
            }
            for field in ["page_id", "target_id"] {
                if let Some(value) = object.get(field) {
                    self.string(value, &child(pointer, field))?;
                }
            }
            for field in ["page_ids", "target_ids"] {
                if let Some(value) = object.get(field) {
                    self.strings(value, &child(pointer, field))?;
                }
            }
            self.json_reference(
                self.required(object, pointer, "truth_set")?,
                &child(pointer, "truth_set"),
            )?;
            super::post_admission_ocr_page_ids(object).map_err(|_| {
                self.error(
                    &child(pointer, "page_ids"),
                    ResourceDeclarationReason::InvalidValue,
                )
            })?;
            super::post_admission_ocr_target_ids(object).map_err(|_| {
                self.error(
                    &child(pointer, "target_ids"),
                    ResourceDeclarationReason::InvalidValue,
                )
            })?;
        }
        Ok(())
    }

    /// Operation `resource_readings` (`contracts/resource-readings.md`). Structure is checked
    /// field by field; the value rules are the shared `ResourceReadingDeclaration::validate`,
    /// whose reason names the field reported here. Page and target cross-references belong
    /// to the parser's package validation.
    fn resource_readings(
        &self,
        value: &Value,
        pointer: &str,
        task: &Map<String, Value>,
    ) -> CliOutcome<()> {
        let readings = self.array(value, pointer)?;
        if readings.is_empty() || readings.len() > actingcommand_contract::MAX_RESOURCE_READINGS {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        if task.get("scheduling_outcome").is_none_or(Value::is_null) {
            return Err(self.error(
                "/scheduling_outcome",
                ResourceDeclarationReason::MissingField,
            ));
        }
        let fields = [
            "id",
            "fact_key",
            "page_id",
            "target_id",
            "trim",
            "value",
            "minimum_confidence_milli",
            "valid_for_ms",
        ];
        // Workflow #390 READ-1: the optional second reading key of a `current_capacity` mark.
        // Workflow #411 B1: the optional agreement of a mark. Workflow #506 S5: the checks that
        // stand for its number.
        let members = [
            "id",
            "fact_key",
            "capacity_fact_key",
            "page_id",
            "target_id",
            "trim",
            "value",
            "minimum_confidence_milli",
            "valid_for_ms",
            "agreement",
            "when_seen",
        ];
        let mut ids = BTreeSet::new();
        let mut fact_keys = BTreeSet::new();
        for (index, reading) in readings.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(reading, &pointer, &members)?;
            for field in fields {
                self.required(object, &pointer, field)?;
            }
            for field in ["id", "fact_key", "page_id", "target_id", "trim"] {
                self.string(&object[field], &child(&pointer, field))?;
            }
            if let Some(capacity_fact_key) = object.get("capacity_fact_key") {
                self.string(capacity_fact_key, &child(&pointer, "capacity_fact_key"))?;
            }
            if serde_json::from_value::<actingcommand_contract::OcrFieldTrim>(
                object["trim"].clone(),
            )
            .is_err()
            {
                return Err(self.error(
                    &child(&pointer, "trim"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            let value_pointer = child(&pointer, "value");
            // SCH-M CF-2: `base` is a member of a completion time (`timestamp_ms`) only.
            let value_type = self.object(
                &object["value"],
                &value_pointer,
                &["type", "min", "max", "format", "dictionary", "base"],
            )?;
            let kind = self.required(value_type, &value_pointer, "type")?;
            self.string(kind, &child(&value_pointer, "type"))?;
            let timestamp = match kind.as_str() {
                Some("unsigned_integer") => false,
                Some("timestamp_ms") => true,
                _ => {
                    return Err(self.error(
                        &child(&value_pointer, "type"),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
            };
            let foreign: &[&str] = if timestamp {
                &["min", "max", "dictionary"]
            } else {
                &["base"]
            };
            if let Some(member) = foreign
                .iter()
                .find(|member| value_type.contains_key(**member))
            {
                return Err(self.error(
                    &child(&value_pointer, member),
                    ResourceDeclarationReason::UnknownField,
                ));
            }
            if timestamp {
                self.timestamp_reading_value(value_type, &value_pointer)?;
            } else {
                for field in ["min", "max"] {
                    self.unsigned(
                        self.required(value_type, &value_pointer, field)?,
                        &child(&value_pointer, field),
                    )?;
                }
            }
            if let Some(format) = value_type.get("format").filter(|_| !timestamp) {
                let format_pointer = child(&value_pointer, "format");
                self.string(format, &format_pointer)?;
                if serde_json::from_value::<actingcommand_contract::OcrUnsignedIntegerFormat>(
                    format.clone(),
                )
                .is_err()
                {
                    return Err(
                        self.error(&format_pointer, ResourceDeclarationReason::InvalidValue)
                    );
                }
            }
            // Workflow #411 B1: a dictionary and an agreement, refused at the member their rules
            // name (`integer_dictionary_refusal`, `integer_agreement_refusal`); a mark writes a
            // fact, so its agreement's `k` is its `frames`.
            if let Some(dictionary) = value_type.get("dictionary")
                && let Some((member, reason)) =
                    actingcommand_contract::integer_dictionary_refusal(dictionary)
            {
                return Err(self.error(
                    &format!("{}{member}", child(&value_pointer, "dictionary")),
                    reason,
                ));
            }
            if let Some(agreement) = object.get("agreement")
                && let Some((member, reason)) =
                    actingcommand_contract::integer_agreement_refusal(agreement, true)
            {
                return Err(
                    self.error(&format!("{}{member}", child(&pointer, "agreement")), reason)
                );
            }
            // Workflow #506 S5: the shape of the checks that stand for the mark's number, refused
            // at the member it names (`when_seen_shape_refusal`); their bounds and values below.
            if let Some(seen) = object.get("when_seen")
                && let Some((member, reason)) =
                    actingcommand_contract::when_seen_shape_refusal(seen, "target_id")
            {
                return Err(
                    self.error(&format!("{}{member}", child(&pointer, "when_seen")), reason)
                );
            }
            for field in ["minimum_confidence_milli", "valid_for_ms"] {
                self.unsigned(&object[field], &child(&pointer, field))?;
            }
            if object["minimum_confidence_milli"]
                .as_u64()
                .is_none_or(|value| u16::try_from(value).is_err())
            {
                return Err(self.error(
                    &child(&pointer, "minimum_confidence_milli"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            let declaration: actingcommand_contract::ResourceReadingDeclaration =
                serde_json::from_value(reading.clone())
                    .map_err(|_| self.error(&pointer, ResourceDeclarationReason::InvalidValue))?;
            if let Err(reason) = declaration.validate() {
                // Workflow #506 S5: a word or a check that stands for the mark's number, refused
                // by the mark's own rules (`ResourceReadingDeclaration::refused_member`, which
                // `validate` runs last, after the range: fix round 1), at the member they name. A
                // mark that declares neither has none; every rule before it names its field below.
                if let Some(member) = declaration.refused_member()
                    && reason == SharedCode::ResourceDeclarationInvalid.code()
                {
                    return Err(self.error(
                        &format!("{pointer}{member}"),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
                let refused = TaskflowCode::ALL
                    .iter()
                    .copied()
                    .find(|code| code.code() == reason);
                let path: &[&str] = match refused {
                    Some(TaskflowCode::ResourceReadingIdInvalid) => &["id"],
                    Some(TaskflowCode::ResourceReadingFactKeyInvalid) => &["fact_key"],
                    Some(TaskflowCode::ResourceReadingCapacityFactKeyInvalid) => {
                        &["capacity_fact_key"]
                    }
                    Some(TaskflowCode::ResourceReadingPageIdInvalid) => &["page_id"],
                    Some(TaskflowCode::ResourceReadingTargetIdInvalid) => &["target_id"],
                    Some(TaskflowCode::ResourceReadingValueMaxInvalid) => &["value", "max"],
                    Some(TaskflowCode::ResourceReadingValueMinInvalid) => &["value", "min"],
                    Some(TaskflowCode::ResourceReadingMinimumConfidenceInvalid) => {
                        &["minimum_confidence_milli"]
                    }
                    Some(TaskflowCode::ResourceReadingValidForInvalid) => &["valid_for_ms"],
                    _ => &[],
                };
                let pointer = path
                    .iter()
                    .fold(pointer.clone(), |pointer, field| child(&pointer, field));
                return Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue));
            }
            if !ids.insert(declaration.id) {
                return Err(self.error(
                    &child(&pointer, "id"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            if !fact_keys.insert(declaration.fact_key) {
                return Err(self.error(
                    &child(&pointer, "fact_key"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
            // Workflow #390 READ-1: the capacity key is a reading key of the task like any other.
            if let Some(capacity_fact_key) = declaration.capacity_fact_key
                && !fact_keys.insert(capacity_fact_key)
            {
                return Err(self.error(
                    &child(&pointer, "capacity_fact_key"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        Ok(())
    }

    /// SCH-M CF-2: the `value` of a completion-time mark (`timestamp_ms`): `format` is required
    /// and must be `clock_hms`, and `base` is required and must be `observation`; each is
    /// refused at its member.
    fn timestamp_reading_value(
        &self,
        value_type: &Map<String, Value>,
        value_pointer: &str,
    ) -> CliOutcome<()> {
        let format_pointer = child(value_pointer, "format");
        let format = self.required(value_type, value_pointer, "format")?;
        self.string(format, &format_pointer)?;
        if serde_json::from_value::<actingcommand_contract::OcrUnsignedIntegerFormat>(
            format.clone(),
        )
        .ok()
            != Some(actingcommand_contract::OcrUnsignedIntegerFormat::ClockHms)
        {
            return Err(self.error(&format_pointer, ResourceDeclarationReason::InvalidValue));
        }
        let base_pointer = child(value_pointer, "base");
        let base = self.required(value_type, value_pointer, "base")?;
        self.string(base, &base_pointer)?;
        if serde_json::from_value::<actingcommand_contract::ResourceReadingTimeBase>(base.clone())
            .is_err()
        {
            return Err(self.error(&base_pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// Workflow #384 D2-S3: operation `resource_adjustments` (`contracts/resource-readings.md`,
    /// "Adjustments"). Structure is checked field by field; the rules are the shared
    /// `validate_resource_adjustments`, whose reason names the field reported here. An amount
    /// is one target and a direction, never a value: any other member is unknown. The amount
    /// target's cross-reference belongs to the parser's package validation.
    fn resource_adjustments(
        &self,
        value: &Value,
        pointer: &str,
        task: &Map<String, Value>,
    ) -> CliOutcome<()> {
        let adjustments = self.array(value, pointer)?;
        if adjustments.is_empty()
            || adjustments.len() > actingcommand_contract::MAX_RESOURCE_ADJUSTMENTS
        {
            return Err(self.error(pointer, ResourceDeclarationReason::InvalidValue));
        }
        if task.get("scheduling_outcome").is_none_or(Value::is_null) {
            return Err(self.error(
                "/scheduling_outcome",
                ResourceDeclarationReason::MissingField,
            ));
        }
        let mut declarations = Vec::with_capacity(adjustments.len());
        for (index, adjustment) in adjustments.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            let object = self.object(
                adjustment,
                &pointer,
                &["id", "fact_key", "operation_id", "amount"],
            )?;
            for field in ["id", "fact_key", "operation_id"] {
                self.string(
                    self.required(object, &pointer, field)?,
                    &child(&pointer, field),
                )?;
            }
            if let Some(amount) = object.get("amount").filter(|amount| !amount.is_null()) {
                let amount_pointer = child(&pointer, "amount");
                let amount = self.object(amount, &amount_pointer, &["target_id", "direction"])?;
                for field in ["target_id", "direction"] {
                    self.string(
                        self.required(amount, &amount_pointer, field)?,
                        &child(&amount_pointer, field),
                    )?;
                }
                if serde_json::from_value::<actingcommand_contract::ResourceAdjustmentDirection>(
                    amount["direction"].clone(),
                )
                .is_err()
                {
                    return Err(self.error(
                        &child(&amount_pointer, "direction"),
                        ResourceDeclarationReason::InvalidValue,
                    ));
                }
            }
            let declaration: actingcommand_contract::ResourceAdjustmentDeclaration =
                serde_json::from_value(adjustment.clone())
                    .map_err(|_| self.error(&pointer, ResourceDeclarationReason::InvalidValue))?;
            declarations.push(declaration);
        }
        // A reading mark list that does not parse is refused by its own check.
        let readings = match task
            .get("resource_readings")
            .filter(|readings| !readings.is_null())
        {
            None => None,
            Some(readings) => match serde_json::from_value::<
                Vec<actingcommand_contract::ResourceReadingDeclaration>,
            >(readings.clone())
            {
                Ok(readings) => Some(readings),
                Err(_) => return Ok(()),
            },
        };
        let operation_ids = task
            .get("operations")
            .and_then(Value::as_array)
            .map(|operations| {
                operations
                    .iter()
                    .filter_map(|operation| operation.get("id").and_then(Value::as_str))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // The shared rules, entry by entry, so that a refusal names the entry it refuses.
        for (index, _) in declarations.iter().enumerate() {
            let Err(reason) = actingcommand_contract::validate_resource_adjustments(
                &declarations[..=index],
                readings.as_deref(),
                &operation_ids,
            ) else {
                continue;
            };
            let refused = TaskflowCode::ALL
                .iter()
                .copied()
                .find(|code| code.code() == reason);
            let path: &[&str] = match refused {
                Some(
                    TaskflowCode::ResourceAdjustmentIdInvalid
                    | TaskflowCode::ResourceAdjustmentIdDuplicate,
                ) => &["id"],
                Some(
                    TaskflowCode::ResourceAdjustmentFactKeyInvalid
                    | TaskflowCode::ResourceAdjustmentFactKeyDuplicate
                    | TaskflowCode::ResourceAdjustmentMarkMissing,
                ) => &["fact_key"],
                Some(TaskflowCode::ResourceAdjustmentOperationIdInvalid) => &["operation_id"],
                Some(TaskflowCode::ResourceAdjustmentTargetIdInvalid) => &["amount", "target_id"],
                _ => &[],
            };
            let pointer = path
                .iter()
                .fold(child(pointer, &index.to_string()), |pointer, field| {
                    child(&pointer, field)
                });
            return Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue));
        }
        Ok(())
    }

    /// A task-local JSON document reference: `{"path"}`. Workflow #336 PKG-S2 (option 丙, D5):
    /// a `sha256` the reference may still carry is optional and ignored, whatever its value.
    fn json_reference(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(value, pointer, &["path", "sha256"])?;
        self.string(
            self.required(object, pointer, "path")?,
            &child(pointer, "path"),
        )?;
        if !object["path"]
            .as_str()
            .is_some_and(super::safe_task_local_resource_path)
        {
            return Err(self.error(
                &child(pointer, "path"),
                ResourceDeclarationReason::InvalidValue,
            ));
        }
        Ok(())
    }

    fn ocr_field(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &[
                "id",
                "group",
                "target_id",
                "required",
                "privacy",
                "trim",
                "value",
                "text_extraction",
            ],
        )?;
        for field in ["id", "group", "target_id", "privacy", "trim"] {
            self.string(
                self.required(object, pointer, field)?,
                &child(pointer, field),
            )?;
        }
        self.boolean(
            self.required(object, pointer, "required")?,
            &child(pointer, "required"),
        )?;
        let field_type = self.required(object, pointer, "value")?;
        let value_pointer = child(pointer, "value");
        match field_type.get("type").and_then(Value::as_str) {
            Some("unsigned_integer") => {
                let object = self.object(
                    field_type,
                    &value_pointer,
                    &["type", "min", "max", "format"],
                )?;
                for field in ["min", "max"] {
                    self.unsigned(
                        self.required(object, &value_pointer, field)?,
                        &child(&value_pointer, field),
                    )?;
                }
                if let Some(format) = object.get("format") {
                    self.string(format, &child(&value_pointer, "format"))?;
                }
            }
            Some("dictionary_entry") => {
                let object = self.object(field_type, &value_pointer, &["type", "dictionary"])?;
                self.json_reference(
                    self.required(object, &value_pointer, "dictionary")?,
                    &child(&value_pointer, "dictionary"),
                )?;
            }
            _ => {
                return Err(self.error(
                    &child(&value_pointer, "type"),
                    ResourceDeclarationReason::InvalidValue,
                ));
            }
        }
        if let Some(extraction) = object
            .get("text_extraction")
            .filter(|value| !value.is_null())
        {
            let pointer = child(pointer, "text_extraction");
            let object = self.object(extraction, &pointer, &["mode", "suffix"])?;
            self.string(
                self.required(object, &pointer, "mode")?,
                &child(&pointer, "mode"),
            )?;
            let suffix = self.required(object, &pointer, "suffix")?;
            for (index, segment) in self
                .array(suffix, &child(&pointer, "suffix"))?
                .iter()
                .enumerate()
            {
                let pointer = child(&child(&pointer, "suffix"), &index.to_string());
                match segment.get("type").and_then(Value::as_str) {
                    Some("ascii_digits") => {
                        let object = self.object(segment, &pointer, &["type", "count"])?;
                        self.unsigned(
                            self.required(object, &pointer, "count")?,
                            &child(&pointer, "count"),
                        )?;
                    }
                    Some("literal") => {
                        let object = self.object(segment, &pointer, &["type", "value"])?;
                        self.string(
                            self.required(object, &pointer, "value")?,
                            &child(&pointer, "value"),
                        )?;
                    }
                    _ => {
                        return Err(self.error(
                            &child(&pointer, "type"),
                            ResourceDeclarationReason::InvalidValue,
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn bundle(&self, value: &Value, canonical: bool) -> CliOutcome<()> {
        let object = self.object(
            value,
            "",
            &[
                "schema_version",
                "task_id",
                "game",
                "server_scope",
                "locale",
                "goal",
                "provenance",
                "coordinate_space",
                "defaults",
                "entry_page",
                "target_page",
                "error_pages",
                "phases",
                "timeout_ms",
                "max_steps",
                "scheduling_outcome",
                "post_admission_ocr",
                "resource_readings",
                "resource_adjustments",
                // Workflow #522 BOOK-B2 (package revision 54).
                "resource_bookings",
                // Workflow #450 FL-1b (package revision 11).
                "field_lists",
                "stability_termination",
                "recovery",
                "max_task_retries",
                "on_exhausted",
                "operations",
                "anchors",
                "verify_templates",
                "color_probes",
                "ocr_targets",
                "checks",
                "candidate_layouts",
                "target_consensus",
                "page_rules",
                // Workflow #506 S1 (package revision 33).
                "loop",
                // LINEAR-AGAIN (package revision 45).
                "again",
            ],
        )?;
        for field in ["schema_version", "task_id", "game"] {
            self.string(self.required(object, "", field)?, &child("", field))?;
        }
        if TaskSchema::of(self.schema).is_none() {
            return Err(self.error("/schema_version", ResourceDeclarationReason::InvalidValue));
        }
        match self.schema {
            Some("0.7" | "0.8") => {
                self.required(object, "", "post_admission_ocr")?;
            }
            // Workflow #428 OCR-SCALE-1: optional here; `post_ocr` holds it to the fields form.
            Some("0.9") => {}
            _ if object.contains_key("post_admission_ocr") => {
                return Err(self.error(
                    "/post_admission_ocr",
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
            _ => {}
        }
        for field in ["timeout_ms", "max_steps"] {
            if object.contains_key(field) && self.schema_before(TaskSchema::V0_7) {
                return Err(self.error(
                    &child("", field),
                    ResourceDeclarationReason::UnconsumedField,
                ));
            }
        }
        if object.contains_key("phases") && self.schema_before(TaskSchema::V0_9) {
            return Err(self.error("/phases", ResourceDeclarationReason::UnconsumedField));
        }
        if object.contains_key("ocr_targets") && self.schema_before(TaskSchema::V0_6) {
            return Err(self.error("/ocr_targets", ResourceDeclarationReason::UnconsumedField));
        }
        if object.contains_key("checks") && !self.schema_0_6_or_later() {
            return Err(self.error("/checks", ResourceDeclarationReason::UnconsumedField));
        }
        if object.contains_key("candidate_layouts") && !self.schema_0_6_or_later() {
            return Err(self.error(
                "/candidate_layouts",
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        if object.contains_key("target_consensus") && !self.schema_0_6_or_later() {
            return Err(self.error(
                "/target_consensus",
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        if object.contains_key("resource_readings") && self.schema_before(TaskSchema::V0_8) {
            return Err(self.error(
                "/resource_readings",
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        // Workflow #384 D2-S3: adjustments come with the reading marks' task schemas.
        if object.contains_key("resource_adjustments") && self.schema_before(TaskSchema::V0_8) {
            return Err(self.error(
                "/resource_adjustments",
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        // Workflow #450 FL-1b: field lists come with the fields' task schemas.
        if object.contains_key("field_lists") && self.schema_before(TaskSchema::V0_8) {
            return Err(self.error("/field_lists", ResourceDeclarationReason::UnconsumedField));
        }
        // Workflow #522 BOOK-B2: bookings come with task schema 0.9.
        if object.contains_key("resource_bookings") && self.schema_before(TaskSchema::V0_9) {
            return Err(self.error(
                "/resource_bookings",
                ResourceDeclarationReason::UnconsumedField,
            ));
        }
        if !canonical || object.contains_key("server_scope") {
            self.strings(self.required(object, "", "server_scope")?, "/server_scope")?;
        }
        let space = self.required(object, "", "coordinate_space")?;
        let space = self.object(space, "/coordinate_space", &["width", "height"])?;
        let mut frame = [0_u64; 2];
        for (bound, field) in frame.iter_mut().zip(["width", "height"]) {
            let pointer = child("/coordinate_space", field);
            *bound = self
                .required(space, "/coordinate_space", field)?
                .as_u64()
                .ok_or_else(|| self.error(&pointer, ResourceDeclarationReason::InvalidType))?;
        }
        for (field, value) in object {
            let pointer = child("", field);
            match field.as_str() {
                "locale" | "goal" if !value.is_null() => self.string(value, &pointer)?,
                // Workflow #373 NAV-3b: one entry page or an entry page set.
                "entry_page" if !value.is_null() => self.page(value, &pointer)?,
                "on_exhausted" if !value.is_null() => self.string(value, &pointer)?,
                "max_task_retries" if !value.is_null() => self.unsigned(value, &pointer)?,
                "provenance" if !value.is_null() && !value.is_object() => {
                    return Err(self.error(&pointer, ResourceDeclarationReason::InvalidType));
                }
                "target_page" if !value.is_null() => self.page(value, &pointer)?,
                "error_pages" => self.strings(value, &pointer)?,
                "timeout_ms" | "max_steps" => self.unsigned(value, &pointer)?,
                "defaults" => self.defaults(value, &pointer)?,
                "phases" => self.phases(value, &pointer)?,
                "scheduling_outcome" if !value.is_null() => self.scheduling(value, &pointer)?,
                "post_admission_ocr" => self.post_ocr(value, &pointer)?,
                "resource_readings" => self.resource_readings(value, &pointer, object)?,
                "resource_adjustments" => self.resource_adjustments(value, &pointer, object)?,
                "resource_bookings" => self.resource_bookings(value, &pointer)?,
                "field_lists" => self.field_lists(value, &pointer)?,
                "stability_termination" => self.stability(value, &pointer)?,
                "recovery" if !value.is_null() => self.recovery(value, &pointer)?,
                "operations" => {
                    let operations = self.array(value, &pointer)?;
                    for (index, operation) in operations.iter().enumerate() {
                        let pointer = child(&pointer, &index.to_string());
                        self.operation(operation, &pointer, canonical)?;
                        self.path_drag_in_frame(operation, &pointer, frame)?;
                    }
                    // Workflow #477 LR-1 fix round 1: a press step after a step that enters its
                    // page.
                    self.presses_entered(operations, &pointer)?;
                }
                "anchors" | "verify_templates" | "color_probes" | "ocr_targets" => {
                    for (index, target) in self.array(value, &pointer)?.iter().enumerate() {
                        self.target(
                            target,
                            &child(&pointer, &index.to_string()),
                            field,
                            canonical,
                            frame,
                        )?;
                    }
                }
                "checks" => self.checks(value, &pointer)?,
                "candidate_layouts" => self.candidate_layouts(value, &pointer, frame)?,
                "target_consensus" => {
                    let values: std::collections::BTreeMap<
                        String,
                        actingcommand_recognition_pack::TargetConsensus,
                    > = serde_json::from_value(value.clone()).map_err(|_| {
                        self.error(&pointer, ResourceDeclarationReason::InvalidType)
                    })?;
                    for declaration in values.values() {
                        declaration.validate().map_err(|_| {
                            self.error(&pointer, ResourceDeclarationReason::InvalidValue)
                        })?;
                    }
                }
                "page_rules" => {
                    let rules = value.as_object().ok_or_else(|| {
                        self.error(&pointer, ResourceDeclarationReason::InvalidType)
                    })?;
                    for (page, rule) in rules {
                        self.page_rule(rule, &child(&pointer, page))?;
                    }
                }
                "loop" if !value.is_null() => self.task_loop(value, &pointer)?,
                "again" if !value.is_null() => self.task_again(value, &pointer)?,
                _ => {}
            }
        }
        self.array(self.required(object, "", "operations")?, "/operations")?;
        // Workflow #428 S168-4: the task-level rules of its list readings and their references.
        self.list_readings(object)?;
        // Workflow #450 FL-1b: the rule of its field lists, once each entry's structure passed.
        self.field_list_rules(object)?;
        // Workflow #522 BOOK-B2: the rule of its bookings, once each entry's structure passed.
        self.resource_booking_rules(object)?;
        Ok(())
    }

    fn defaults(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &[
                "template_threshold",
                "color_max_distance",
                "match_metric",
                "max_attempts",
                "retry_interval_ms",
                "timeout_ms",
                "pre_delay_ms",
                "post_delay_ms",
                "pre_wait_freezes_ms",
                "post_wait_freezes_ms",
            ],
        )?;
        for (field, value) in object {
            let pointer = child(pointer, field);
            match field.as_str() {
                "template_threshold" | "color_max_distance" => self.number(value, &pointer)?,
                "match_metric" => {
                    self.string(value, &pointer)?;
                    if !matches!(value.as_str(), Some("ccorr_normed" | "ccoeff_normed")) {
                        return Err(self.error(&pointer, ResourceDeclarationReason::InvalidValue));
                    }
                }
                _ if value.is_null() => {}
                _ => self.unsigned(value, &pointer)?,
            }
        }
        Ok(())
    }

    fn phases(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        for (index, phase) in self.array(value, pointer)?.iter().enumerate() {
            let pointer = child(pointer, &index.to_string());
            // #411 B5/B14: a stage may also list its end pages and its entry pages.
            let phase = self.object(
                phase,
                &pointer,
                &[
                    "id",
                    "operations",
                    "target_pages",
                    "end_pages",
                    "entry_pages",
                ],
            )?;
            self.string(
                self.required(phase, &pointer, "id")?,
                &child(&pointer, "id"),
            )?;
            for field in ["operations", "target_pages"] {
                self.strings(
                    self.required(phase, &pointer, field)?,
                    &child(&pointer, field),
                )?;
            }
            for field in ["end_pages", "entry_pages"] {
                if let Some(pages) = phase.get(field) {
                    self.strings(pages, &child(&pointer, field))?;
                }
            }
        }
        Ok(())
    }

    fn recovery(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        if value.is_string() {
            return Ok(());
        }
        let object = self.object(value, pointer, &["kind", "task_id"])?;
        self.string(
            self.required(object, pointer, "kind")?,
            &child(pointer, "kind"),
        )?;
        if let Some(task) = object.get("task_id").filter(|value| !value.is_null()) {
            self.string(task, &child(pointer, "task_id"))?;
        }
        Ok(())
    }

    fn page_rule(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &["required", "optional", "forbidden", "any_of"],
        )?;
        for (field, value) in object {
            let pointer = child(pointer, field);
            if field == "any_of" {
                for (index, group) in self.array(value, &pointer)?.iter().enumerate() {
                    self.strings(group, &child(&pointer, &index.to_string()))?;
                }
            } else {
                self.strings(value, &pointer)?;
            }
        }
        Ok(())
    }

    fn control_point(&self, value: &Value, pointer: &str) -> CliOutcome<()> {
        let object = self.object(
            value,
            pointer,
            &["name", "point", "x", "y", "click", "note", "purpose"],
        )?;
        self.string(
            self.required(object, pointer, "name")?,
            &child(pointer, "name"),
        )?;
        if !object.contains_key("click") && !object.contains_key("point") {
            for field in ["x", "y"] {
                self.required(object, pointer, field)?;
            }
        }
        for (field, value) in object {
            let pointer = child(pointer, field);
            match field.as_str() {
                "name" | "note" | "purpose" => self.string(value, &pointer)?,
                "x" | "y" => {
                    self.navigation_coordinate(value, &pointer)?;
                }
                "point" => self.point(value, &pointer)?,
                "click" => self.navigation_click(value, &pointer)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn truth_set(&self, value: &Value, nullable_aliases: bool) -> CliOutcome<()> {
        let object = self.object(value, "", &["schema_version", "items", "aliases"])?;
        self.string(
            self.required(object, "", "schema_version")?,
            "/schema_version",
        )?;
        match self.schema {
            Some("actingcommand.ocr-truth-set.v1") => {
                if object
                    .get("aliases")
                    .is_some_and(|aliases| !nullable_aliases || !aliases.is_null())
                {
                    return Err(self.error("/aliases", ResourceDeclarationReason::UnconsumedField));
                }
            }
            Some("actingcommand.ocr-truth-set.v2") => {}
            _ => return Err(self.error("/schema_version", ResourceDeclarationReason::InvalidValue)),
        }
        self.strings(self.required(object, "", "items")?, "/items")?;
        if let Some(aliases) = object
            .get("aliases")
            .filter(|value| !nullable_aliases || !value.is_null())
        {
            for (index, alias) in self.array(aliases, "/aliases")?.iter().enumerate() {
                let pointer = format!("/aliases/{index}");
                let alias = self.object(alias, &pointer, &["observed", "canonical"])?;
                for field in ["observed", "canonical"] {
                    self.string(
                        self.required(alias, &pointer, field)?,
                        &child(&pointer, field),
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A select step's document that gates and scores on a record list through `keyed_fact`.
    fn keyed_policy_bytes() -> Vec<u8> {
        let list = serde_json::json!({
            "source": "keyed_fact", "fact_key": "session.example.list.targets",
            "key_field": "member", "value_column": "rank",
            "absent": {"type": "integer", "value": 0}
        });
        serde_json::to_vec(&serde_json::json!({
            "schema_version": "actingcommand.selection-policy.v1",
            "policy_id": "policy-list",
            "applies_to": {"candidate_layout_id": "layout-list", "outcome_keys": {
                "selected": "list-selected", "empty": "list-empty",
                "insufficient": "list-insufficient", "ambiguous": "list-ambiguous",
                "unknown": "list-unknown"}},
            "fields": [{"name": "member", "value_type": {
                "type": "enum_string", "allowed": ["member-a", "member-b"]}}],
            "facts": [{"fact_key": "session.example.list.targets",
                       "value_type": {"type": "record_list", "key_column": "id",
                                      "columns": {"rank": {"type": "integer"}}},
                       "max_age_ms": 3_600_000, "minimum_confidence_milli": 1_000}],
            "gates": [{"gate_id": "gate-listed",
                       "predicate": {"kind": "integer_at_least", "value": list.clone(),
                                     "threshold": 1},
                       "on_unknown": {"kind": "abort_evaluation"}}],
            "scoring": [{"term_id": "term-rank", "value": list,
                         "transform": {"kind": "identity"}, "weight_milli": 1_000,
                         "on_unknown": {"kind": "abort_evaluation"}}],
            "selection": {"mode": "none_allowed", "required_count": 1},
            "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("policy bytes")
    }

    /// Workflow #336 PKG-S1: a select step's pin is still required and format-checked, but never
    /// compared with the document, so a fixed well-formed pin stands in for it.
    const POLICY_PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A task whose one select step names the document, on a layout with `unknown_identity`.
    fn task_bundle(unknown_identity: &str) -> Bundle {
        Bundle {
            task_id: "list-task".to_owned(),
            dir: PathBuf::from("tasks/list-task"),
            data: serde_json::json!({
                "game": "game-a",
                "operations": [{"id": "choose", "from": "list", "select": {
                    "layout_id": "layout-list",
                    "policy": {"path": "policies/list.json",
                               "sha256": POLICY_PIN}}}],
                "candidate_layouts": [{"id": "layout-list", "page_id": "list",
                    "unknown_identity": unknown_identity,
                    "features": [{"name": "member", "value": "identity", "identity": {
                        "entries": [{"id": "member-a", "aliases": ["a"]},
                                    {"id": "member-b", "aliases": ["b"]}],
                        "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                        "minimum_margin": 1, "minimum_confidence_milli": 800}}}]}]
            }),
        }
    }

    #[test]
    fn a_record_list_document_needs_a_layout_that_rejects_unknown_identities() {
        let bytes = keyed_policy_bytes();
        let task = Declaration {
            file: Path::new("tasks/list-task/task.json"),
            schema: Some("0.9"),
        };
        let requested = PathBuf::from("tasks/list-task").join("policies/list.json");
        select_policy(
            &task,
            &task_bundle("reject"),
            &requested,
            &requested,
            &bytes,
        )
        .expect("a rejecting layout admits the document");

        let error = select_policy(
            &task,
            &task_bundle("readable_attributes"),
            &requested,
            &requested,
            &bytes,
        )
        .expect_err("readable attributes would hand the evaluator an unknown key");
        assert_eq!(error.code, "resource_declaration_invalid");
        let issue = error.details.expect("declaration issue");
        assert_eq!(issue["field_path"], "/facts/0/value_type");
        assert_eq!(issue["reason"], "invalid_value");
        assert!(
            error
                .message
                .contains("unknown_identity=readable_attributes"),
            "{}",
            error.message
        );
    }

    /// A document that reads a shared table through its one field `key_field`.
    fn table_policy_bytes(key_field: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "schema_version": "actingcommand.selection-policy.v1",
            "policy_id": "policy-table",
            "applies_to": {"candidate_layout_id": "layout-list", "outcome_keys": {
                "selected": "list-selected", "empty": "list-empty",
                "insufficient": "list-insufficient", "ambiguous": "list-ambiguous",
                "unknown": "list-unknown"}},
            "fields": [{"name": key_field, "value_type": {
                "type": "enum_string", "allowed": ["member-a", "member-b"]}}],
            "facts": [],
            "tables": [{"table_id": "unit_scores", "path": "tables/unit_scores.json",
                        "row_key": ["unit"], "columns": {"score_milli": {"type": "integer"}}}],
            "gates": [],
            "scoring": [{"term_id": "term-score",
                         "value": {"source": "table", "table_id": "unit_scores",
                                   "key_field": key_field, "pins": [],
                                   "value_column": "score_milli"},
                         "transform": {"kind": "identity"}, "weight_milli": 1_000,
                         "on_unknown": {"kind": "drop_candidate"}}],
            "selection": {"mode": "exactly_one", "required_count": 1},
            "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("policy bytes")
    }

    /// Workflow #357 DB-2 (K3; register §1.65 TB6): a document that declares a table needs a
    /// layout that rejects unknown identities, and its key field is the layout's identity field.
    /// The table itself is not read here.
    #[test]
    fn db2_a_table_document_needs_a_rejecting_layout_and_its_identity_field_as_the_key() {
        let task = Declaration {
            file: Path::new("tasks/list-task/task.json"),
            schema: Some("0.9"),
        };
        let requested = PathBuf::from("tasks/list-task").join("policies/list.json");
        let bytes = table_policy_bytes("member");
        select_policy(
            &task,
            &task_bundle("reject"),
            &requested,
            &requested,
            &bytes,
        )
        .expect("a rejecting layout with the key as its identity admits the document");

        let error = select_policy(
            &task,
            &task_bundle("readable_attributes"),
            &requested,
            &requested,
            &bytes,
        )
        .expect_err("readable attributes would hand the table an unknown key");
        assert_eq!(error.code, "resource_declaration_invalid");
        assert!(
            error
                .message
                .contains("unknown_identity=readable_attributes tables=declared"),
            "{}",
            error.message
        );

        let mut other_key = task_bundle("reject");
        other_key.data["candidate_layouts"][0]["features"]
            .as_array_mut()
            .expect("features")
            .push(serde_json::json!({"name": "tier", "value": "passed"}));
        let error = select_policy(
            &task,
            &other_key,
            &requested,
            &requested,
            &table_policy_bytes("tier"),
        )
        .expect_err("a key field that is not the layout's identity field");
        assert_eq!(error.code, "resource_declaration_invalid");
    }

    /// Workflow #404 FS-2b (register §1.285): a document that reads the layout's `anchor_milli`
    /// feature as an integer, in a gate, a scoring term and the tie-break (the match score
    /// descending, then the candidate ID), is admitted for a `repeated_anchor` layout, and the
    /// same document is refused for a `fixed_slots` layout, which cannot carry the feature, with
    /// the refusal of a field typed unlike its feature.
    #[test]
    fn a_select_policy_reading_anchor_milli_is_admitted_on_repeated_anchor() {
        let task = Declaration {
            file: Path::new("tasks/marker-task/task.json"),
            schema: Some("0.9"),
        };
        let requested = PathBuf::from("tasks/marker-task").join("policies/markers.json");
        let field = serde_json::json!({"source": "field", "field": "match"});
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": "actingcommand.selection-policy.v1",
            "policy_id": "policy-markers",
            "applies_to": {"candidate_layout_id": "layout/markers", "outcome_keys": {
                "selected": "marker-selected", "empty": "marker-empty",
                "insufficient": "marker-insufficient", "ambiguous": "marker-ambiguous",
                "unknown": "marker-unknown"}},
            "fields": [{"name": "match", "value_type": {"type": "integer"}}],
            "facts": [],
            "gates": [{"gate_id": "gate-match",
                       "predicate": {"kind": "integer_at_least", "value": field.clone(),
                                     "threshold": 900},
                       "on_unknown": {"kind": "drop_candidate"}}],
            "scoring": [{"term_id": "term-match", "value": field.clone(),
                         "transform": {"kind": "identity"}, "weight_milli": 1_000,
                         "on_unknown": {"kind": "drop_candidate"}}],
            "selection": {"mode": "exactly_one", "required_count": 1},
            "tie_break": [{"kind": "value", "value": field, "direction": "highest_first"},
                          {"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("policy bytes");
        let bundle = |layout: Value| Bundle {
            task_id: "marker-task".to_owned(),
            dir: PathBuf::from("tasks/marker-task"),
            data: serde_json::json!({
                "game": "game-a",
                "operations": [{"id": "choose", "from": "room", "select": {
                    "layout_id": "layout/markers",
                    "policy": {"path": "policies/markers.json"}}}],
                "candidate_layouts": [layout]
            }),
        };
        let features = serde_json::json!([{"name": "match", "value": "anchor_milli"}]);
        let anchored = bundle(serde_json::json!({
            "id": "layout/markers", "page_id": "room", "kind": "repeated_anchor",
            "anchor": "ui/marker", "max_instances": 8, "order": "top_to_bottom",
            "instance_rect": {"x": 0, "y": 0, "width": 8, "height": 6},
            "click": {"x": 2, "y": 1, "width": 4, "height": 4},
            "features": features.clone()
        }));
        select_policy(&task, &anchored, &requested, &requested, &bytes)
            .expect("a repeated_anchor layout admits a document that reads anchor_milli");

        let slots = bundle(serde_json::json!({
            "id": "layout/markers", "page_id": "room", "kind": "fixed_slots",
            "features": features,
            "slots": [{"rect": {"x": 0, "y": 0, "width": 8, "height": 6},
                       "click": {"x": 2, "y": 1, "width": 4, "height": 4},
                       "targets": {}}]
        }));
        let error = select_policy(&task, &slots, &requested, &requested, &bytes)
            .expect_err("a fixed_slots layout cannot carry anchor_milli");
        assert_eq!(error.code, "resource_declaration_invalid");
        let issue = error.details.expect("declaration issue");
        assert_eq!(
            issue["declaration_file"],
            "tasks/marker-task/policies/markers.json"
        );
        assert_eq!(issue["field_path"], "/fields/0/value_type");
        assert_eq!(issue["reason"], "invalid_value");
    }

    /// Coordinator ruling 5 on Workflow #378 A2-P: a gate or term id becomes a selection
    /// reason's `rule_id`, a token. A document whose id is not one is refused at admission with
    /// the declaration refusal pointing at the id, so no run ever records it (the outcome value
    /// check would panic in a debug build).
    #[test]
    fn a_gate_or_term_id_that_is_not_a_token_is_refused_at_admission() {
        let task = Declaration {
            file: Path::new("tasks/list-task/task.json"),
            schema: Some("0.9"),
        };
        let requested = PathBuf::from("tasks/list-task").join("policies/list.json");
        for pointer in ["/gates/0/gate_id", "/scoring/0/term_id"] {
            let mut document: Value =
                serde_json::from_slice(&keyed_policy_bytes()).expect("policy document");
            *document.pointer_mut(pointer).expect("rule id") = Value::from("Rule Listed");
            let bytes = serde_json::to_vec(&document).expect("policy bytes");
            let error = select_policy(
                &task,
                &task_bundle("reject"),
                &requested,
                &requested,
                &bytes,
            )
            .expect_err("an id that is not a token is refused at admission");
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(
                issue["declaration_file"],
                "tasks/list-task/policies/list.json"
            );
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], "invalid_value");
        }
    }

    /// Workflow #390 EXEC-2: task schema `0.9` declares an operation's `observation_window`
    /// (`window_end` with `window_ms`, `stable` with `window_ms` and `frames`) and its
    /// `input_recheck` (`fresh_frame`, `stable_frames` with `frames`); an older task schema
    /// refuses both as unconsumed, and a member the variant does not have, a missing member, an
    /// unknown variant or a member that is no unsigned integer is refused at its pointer.
    #[test]
    fn exec2_the_observation_window_and_the_input_recheck_declare_their_variants() {
        let operation = |member: &str, value: Value| {
            let mut operation = serde_json::json!({
                "id": "open", "from": "home", "to": "terminal",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true
            });
            operation[member] = value;
            operation
        };
        let task = |schema| Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some(schema),
        };
        for (member, value) in [
            (
                "observation_window",
                serde_json::json!({"until": "window_end", "window_ms": 60_000}),
            ),
            (
                "observation_window",
                serde_json::json!({"until": "stable", "window_ms": 1_000, "frames": 3}),
            ),
            ("input_recheck", serde_json::json!({"kind": "fresh_frame"})),
            (
                "input_recheck",
                serde_json::json!({"kind": "stable_frames", "frames": 3}),
            ),
        ] {
            task("0.9")
                .operation(&operation(member, value), "/operations/0", true)
                .expect("task schema 0.9 declares it");
        }
        for (schema, member, value, pointer, refusal) in [
            (
                "0.8",
                "observation_window",
                serde_json::json!({"until": "window_end", "window_ms": 1_000}),
                "/operations/0/observation_window",
                "unconsumed_field",
            ),
            (
                "0.8",
                "input_recheck",
                serde_json::json!({"kind": "fresh_frame"}),
                "/operations/0/input_recheck",
                "unconsumed_field",
            ),
            (
                "0.9",
                "observation_window",
                serde_json::json!({"until": "window_end", "window_ms": 1_000, "frames": 3}),
                "/operations/0/observation_window/frames",
                "unknown_field",
            ),
            (
                "0.9",
                "observation_window",
                serde_json::json!({"until": "stable", "window_ms": 1_000}),
                "/operations/0/observation_window/frames",
                "missing_field",
            ),
            (
                "0.9",
                "observation_window",
                serde_json::json!({"until": "later", "window_ms": 1_000}),
                "/operations/0/observation_window/until",
                "invalid_value",
            ),
            (
                "0.9",
                "input_recheck",
                serde_json::json!({"kind": "fresh_frame", "frames": 2}),
                "/operations/0/input_recheck/frames",
                "unknown_field",
            ),
            (
                "0.9",
                "input_recheck",
                serde_json::json!({"kind": "stable_frames", "frames": "3"}),
                "/operations/0/input_recheck/frames",
                "invalid_type",
            ),
        ] {
            let error = task(schema)
                .operation(&operation(member, value), "/operations/0", true)
                .expect_err("the declaration is refused");
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], refusal);
        }
    }

    /// Workflow #390 EXEC-1: task schema `0.9` declares an operation's `when` (`present` or
    /// `absent`, naming a target) and its `on_guard_refused` (`next_candidate`); an older task
    /// schema refuses both as unconsumed, and a `when` with no member, two members, another
    /// member or a target that is no string, or another `on_guard_refused`, is refused at its
    /// pointer.
    #[test]
    fn exec1_when_and_on_guard_refused_declare_a_candidate_operation() {
        let operation = |member: &str, value: Value| {
            let mut operation = serde_json::json!({
                "id": "claim", "from": "home", "to": "terminal",
                "click": {"kind": "point", "x": 1, "y": 0},
                "guard": {"page_id": "home", "target_id": "flag/ready",
                          "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                          "color_probe": "flag/ready"}
            });
            operation[member] = value;
            operation
        };
        let task = |schema| Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some(schema),
        };
        for (member, value) in [
            ("when", serde_json::json!({"present": "flag/ready"})),
            ("when", serde_json::json!({"absent": "flag/ready"})),
            ("on_guard_refused", serde_json::json!("next_candidate")),
        ] {
            task("0.9")
                .operation(&operation(member, value), "/operations/0", true)
                .expect("task schema 0.9 declares it");
        }
        for (schema, member, value, pointer, refusal) in [
            (
                "0.8",
                "when",
                serde_json::json!({"present": "flag/ready"}),
                "/operations/0/when",
                "unconsumed_field",
            ),
            (
                "0.8",
                "on_guard_refused",
                serde_json::json!("next_candidate"),
                "/operations/0/on_guard_refused",
                "unconsumed_field",
            ),
            (
                "0.9",
                "when",
                serde_json::json!({}),
                "/operations/0/when",
                "missing_field",
            ),
            (
                "0.9",
                "when",
                serde_json::json!({"present": "flag/ready", "absent": "flag/ready"}),
                "/operations/0/when",
                "invalid_value",
            ),
            (
                "0.9",
                "when",
                serde_json::json!({"passes": "flag/ready"}),
                "/operations/0/when/passes",
                "unknown_field",
            ),
            (
                "0.9",
                "when",
                serde_json::json!({"absent": 1}),
                "/operations/0/when/absent",
                "invalid_type",
            ),
            (
                "0.9",
                "on_guard_refused",
                serde_json::json!("fail"),
                "/operations/0/on_guard_refused",
                "invalid_value",
            ),
        ] {
            let error = task(schema)
                .operation(&operation(member, value), "/operations/0", true)
                .expect_err("the declaration is refused");
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], refusal);
        }
    }

    // Workflow #390 LAB-2 (FCM T-03): a navigation edge names its one destination (`to_page`) or
    // every page its operation may reach (`to_pages`, at least one page), never both and never
    // neither.
    #[test]
    fn lab2_a_navigation_edge_names_one_destination_or_every_page_it_may_reach() {
        let validate = |edge: Value| {
            validate_navigation_declarations(
                Path::new("navigation.json"),
                &serde_json::json!({"schema_version": "1.0", "navigation": [edge]}),
            )
        };
        let edge = |destination: Option<(&str, Value)>| {
            let mut edge = serde_json::json!({
                "id": "open", "from_page": "neutral/home",
                "click": {"kind": "rect", "x": 1, "y": 1, "width": 2, "height": 2},
                "source": ""
            });
            if let Some((name, value)) = destination {
                edge[name] = value;
            }
            edge
        };
        validate(edge(Some((
            "to_pages",
            serde_json::json!(["neutral/first", "neutral/second"]),
        ))))
        .expect("an edge with every page it may reach");
        validate(edge(Some(("to_page", serde_json::json!("neutral/first")))))
            .expect("an edge with one destination");
        let mut both = edge(Some(("to_page", serde_json::json!("neutral/first"))));
        both["to_pages"] = serde_json::json!(["neutral/second"]);
        for (edge, pointer, refusal) in [
            (both, "/navigation/0/to_pages", "unknown_field"),
            (
                edge(Some(("to_pages", serde_json::json!([])))),
                "/navigation/0/to_pages",
                "invalid_value",
            ),
            (
                edge(Some(("to_pages", serde_json::json!(["neutral/first", 7])))),
                "/navigation/0/to_pages/1",
                "invalid_type",
            ),
            (edge(None), "/navigation/0/to_page", "missing_field"),
        ] {
            let error = validate(edge).expect_err("the edge is refused");
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], refusal);
        }
    }

    // Workflow #308 SEL-L4b: a select step over a scan (frozen selector model S0 §2.1, every
    // member but `early_stop` required) that may end the run empty (`on_empty`, S0 §1.4) and
    // whose `expect_after` reads back the identity it chose (`expect_identity`, S0 §1.3).
    fn l4b_scan_select_step() -> Value {
        serde_json::json!({
            "id": "choose", "from": "neutral/list", "to": "neutral/detail",
            "select": {
                "layout_id": "layout/cards",
                "policy": {"path": "policies/cards.json"},
                "scan": {
                    "identity_feature": "member", "axis": "vertical",
                    "advance": {"kind": "drag",
                                "from": {"x": 560, "y": 600, "width": 160, "height": 30},
                                "to": {"x": 560, "y": 400, "width": 160, "height": 30},
                                "duration_ms": 1000,
                                "min_content_step_px": 170, "max_content_step_px": 240},
                    "reposition": {"kind": "drag",
                                   "from": {"x": 560, "y": 640, "width": 160, "height": 30},
                                   "to": {"x": 560, "y": 260, "width": 160, "height": 30},
                                   "duration_ms": 600, "max_content_step_px": 460},
                    "settle": {"interval_ms": 200, "timeout_ms": 3000},
                    "track": {"area": {"x": 0, "y": 140, "width": 1280, "height": 560},
                              "edge_margin_px": 12,
                              "signature": {"rect": {"x": 0, "y": 0, "width": 160, "height": 160},
                                            "columns": 8, "rows": 8},
                              "signature_max_distance_milli": 3000,
                              "position_tolerance_px": 6, "min_overlap_instances": 3,
                              "spacing": {"max_axis_gap_px": 300, "columns": 6,
                                          "max_trailing_gap_px": 320, "max_cross_lead_px": 40,
                                          "max_cross_gap_px": 210}},
                    "start": {"check": "check/list_start", "rewind": true},
                    "end": {"check": "check/list_end"},
                    "bounds": {"max_viewports": 80, "max_reposition_viewports": 40,
                               "max_ms": 240_000}
                },
                "on_empty": {"outcome_key": "nobody_listed"}
            },
            "guard": {"page_id": "neutral/list", "target_id": "check/list_ready",
                      "expected_rect": {"x": 0, "y": 0, "width": 1280, "height": 120}},
            "expect_after": {"page_id": "neutral/detail", "timeout_ms": 3000, "interval_ms": 200,
                             "expect_identity": {"target_id": "ocr/detail_name",
                                                 "choice_of": "choose"}}
        })
    }

    // Workflow #308 SEL-L4b: the declaration gate admits a select step's `scan` with every
    // required member, with or without the optional `early_stop`, its `on_empty` with an
    // `outcome_key`, and an `expect_after.expect_identity` with `target_id` and `choice_of`.
    #[test]
    fn l4b_the_gate_admits_a_scan_an_on_empty_and_an_expected_identity() {
        let task = Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some("0.9"),
        };
        let mut early_stop = l4b_scan_select_step();
        early_stop["select"]["scan"]["early_stop"] = serde_json::json!("upper_bound");
        for step in [l4b_scan_select_step(), early_stop] {
            task.operation(&step, "/operations/0", true)
                .expect("the declaration gate admits the scan select step");
        }
    }

    // Workflow #308 SEL-L4b: the declaration gate refuses a `scan` without one of its required
    // members (`missing_field` at that member), a `scan` member it does not have and an
    // `on_empty` member it does not have (`unknown_field`), and an `expect_identity` whose
    // `choice_of` is no string (`invalid_type`).
    #[test]
    fn l4b_the_gate_refuses_a_scan_an_on_empty_and_an_expected_identity_at_their_pointers() {
        let task = Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some("0.9"),
        };
        let mut cases = Vec::new();
        for member in [
            "identity_feature",
            "axis",
            "advance",
            "reposition",
            "settle",
            "track",
            "start",
            "end",
            "bounds",
        ] {
            let mut step = l4b_scan_select_step();
            step["select"]["scan"]
                .as_object_mut()
                .expect("scan")
                .remove(member);
            cases.push((
                step,
                format!("/operations/0/select/scan/{member}"),
                "missing_field",
            ));
        }
        let mut misplaced = l4b_scan_select_step();
        misplaced["select"]["scan"]["rewind"] = Value::Bool(true);
        cases.push((
            misplaced,
            "/operations/0/select/scan/rewind".to_owned(),
            "unknown_field",
        ));
        let mut misnamed = l4b_scan_select_step();
        misnamed["select"]["on_empty"] = serde_json::json!({"key": "nobody_listed"});
        cases.push((
            misnamed,
            "/operations/0/select/on_empty/key".to_owned(),
            "unknown_field",
        ));
        let mut numbered = l4b_scan_select_step();
        numbered["expect_after"]["expect_identity"]["choice_of"] = serde_json::json!(0);
        cases.push((
            numbered,
            "/operations/0/expect_after/expect_identity/choice_of".to_owned(),
            "invalid_type",
        ));
        for (step, pointer, refusal) in cases {
            let error = task
                .operation(&step, "/operations/0", true)
                .expect_err(&pointer);
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], refusal);
        }
    }

    // Workflow #308 SEL-L4b-T (L4b-T.3, test L4bT-T8): the declaration gate admits an
    // `expect_identity` read through a pool of template targets, `templates`, an array of
    // `{id, target_id}` strings beside `choice_of`; it refuses an entry with a member it does not
    // have (`unknown_field`) and an entry member that is no string (`invalid_type`), each at that
    // member's pointer. Whether exactly one path is declared is Runtime admission's check.
    #[test]
    fn l4bt_the_gate_admits_a_template_pool_and_refuses_a_bad_entry_at_its_pointer() {
        let task = Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some("0.9"),
        };
        let pooled = || {
            let mut step = l4b_scan_select_step();
            step["expect_after"]["expect_identity"] = serde_json::json!({
                "choice_of": "choose",
                "templates": [{"id": "member.a", "target_id": "title/member_a"},
                              {"id": "member.b", "target_id": "title/member_b"}]
            });
            step
        };
        task.operation(&pooled(), "/operations/0", true)
            .expect("the declaration gate admits the template pool");

        let mut extra = pooled();
        extra["expect_after"]["expect_identity"]["templates"][1]["variant"] =
            serde_json::json!("second");
        let mut numbered = pooled();
        numbered["expect_after"]["expect_identity"]["templates"][0]["target_id"] =
            serde_json::json!(7);
        for (step, pointer, refusal) in [
            (
                extra,
                "/operations/0/expect_after/expect_identity/templates/1/variant",
                "unknown_field",
            ),
            (
                numbered,
                "/operations/0/expect_after/expect_identity/templates/0/target_id",
                "invalid_type",
            ),
        ] {
            let error = task
                .operation(&step, "/operations/0", true)
                .expect_err(pointer);
            assert_eq!(error.code, "resource_declaration_invalid");
            let issue = error.details.expect("declaration issue");
            assert_eq!(issue["field_path"], pointer);
            assert_eq!(issue["reason"], refusal);
        }
    }

    /// Workflow #411 B15 R1 (contracts/remedies.md sections 2.1, 2.2 and 2.4; exec key 95): the
    /// declaration gate accepts a mapping's `remedy` and a control declaration's `provides` with
    /// parameters, and refuses what the Runtime refuses, as `resource_declaration_invalid` at the
    /// member's JSON pointer: a member they do not have, a member of the wrong type, a broken rule,
    /// and a package that provides a capability one of its own remedies names.
    #[test]
    fn b15p_source_parser_accepts_and_refuses_the_remedy_members() {
        let control = |provides: Value| {
            serde_json::json!({
                "schema_version": "Lab-1y.control.v2", "package_id": "neutral.test.provider",
                "execution_mode": "navigable_route", "game": "neutral", "server": "test",
                "resolution": {"width": 16, "height": 9}, "entry_task_id": "task",
                "provides": provides
            })
        };
        let provides = serde_json::json!([
            {"capability": "cap_x"},
            {"capability": "cap_y", "irreversible": true, "parameters": [
                {"name": "param_p", "options": ["opt_1", "opt_2"], "default": "opt_1"}]}
        ]);
        let scheduling = |remedy: Value| {
            serde_json::json!({"mappings": [
                {"outcome_key": "done", "effect": "no_designated_effect",
                 "terminal_pages": ["result"]},
                {"outcome_key": "blocked_k", "effect": "no_designated_effect",
                 "terminal_pages": ["page_b"], "remedy": remedy}
            ]})
        };
        let remedy = serde_json::json!(
            {"need": "need_a", "capabilities": ["cap_z", "cap_w"], "default": ["cap_z"]}
        );
        let task = Declaration {
            file: Path::new("resources/operations/task/task.json"),
            schema: Some("0.9"),
        };
        let issue = |error: CliError| {
            assert_eq!(
                error.code, "resource_declaration_invalid",
                "{}",
                error.message
            );
            let issue = error.details.expect("declaration issue");
            (
                issue["declaration_file"].clone(),
                issue["field_path"].clone(),
                issue["reason"].clone(),
            )
        };

        validate_control_declarations(Path::new("control.json"), &control(provides.clone()))
            .expect("the gate accepts provides with parameters");
        task.scheduling(&scheduling(remedy.clone()), "/scheduling_outcome")
            .expect("the gate accepts a remedy on a mapping");
        validate_own_remedies(
            Path::new("control.json"),
            &control(provides.clone()),
            &serde_json::json!({"scheduling_outcome": scheduling(remedy.clone())}),
        )
        .expect("a remedy other packages serve");

        let mut unknown = provides.clone();
        unknown[0]["scope"] = serde_json::json!("opt_1");
        let mut marker = provides.clone();
        marker[0]["irreversible"] = serde_json::json!("yes");
        let mut twice = provides.clone();
        twice[1]["capability"] = serde_json::json!("cap_x");
        let mut unscoped = provides.clone();
        unscoped[1]
            .as_object_mut()
            .expect("an entry")
            .remove("parameters");
        let mut stray = provides.clone();
        stray[1]["parameters"][0]["default"] = serde_json::json!("opt_3");
        let mut defaultless = provides.clone();
        defaultless[1]["parameters"][0]
            .as_object_mut()
            .expect("a parameter")
            .remove("default");
        for (case, provides, pointer, reason) in [
            (
                "an unknown member",
                unknown,
                "/provides/0/scope",
                "unknown_field",
            ),
            (
                "a marker that is no boolean",
                marker,
                "/provides/0/irreversible",
                "invalid_type",
            ),
            (
                "a capability provided twice",
                twice,
                "/provides/1/capability",
                "invalid_value",
            ),
            (
                "an irreversible capability without parameters",
                unscoped,
                "/provides/1/parameters",
                "invalid_value",
            ),
            (
                "a default that is no option",
                stray,
                "/provides/1/parameters/0/default",
                "invalid_value",
            ),
            (
                "a parameter without its default",
                defaultless,
                "/provides/1/parameters/0/default",
                "missing_field",
            ),
        ] {
            let error =
                validate_control_declarations(Path::new("control.json"), &control(provides))
                    .expect_err(case);
            assert_eq!(
                issue(error),
                (
                    Value::from("control.json"),
                    Value::from(pointer),
                    Value::from(reason)
                ),
                "{case}"
            );
        }

        let mut with_member = remedy.clone();
        with_member["order"] = serde_json::json!(["cap_z"]);
        let mut need = remedy.clone();
        need["need"] = serde_json::json!("Need_a");
        let mut reserved = remedy.clone();
        reserved["capabilities"] = serde_json::json!(["none"]);
        let mut default = remedy.clone();
        default["default"] = serde_json::json!(["cap_v"]);
        let at = |member: &str| format!("/scheduling_outcome/mappings/1/remedy{member}");
        for (case, remedy, pointer, reason) in [
            (
                "an unknown member",
                with_member,
                at("/order"),
                "unknown_field",
            ),
            (
                "a remedy that is no object",
                Value::Null,
                at(""),
                "invalid_type",
            ),
            (
                "a need that is no token",
                need,
                at("/need"),
                "invalid_value",
            ),
            (
                "the capability none",
                reserved,
                at("/capabilities"),
                "invalid_value",
            ),
            (
                "a default the capabilities do not list",
                default,
                at("/default"),
                "invalid_value",
            ),
        ] {
            let error = task
                .scheduling(&scheduling(remedy), "/scheduling_outcome")
                .expect_err(case);
            assert_eq!(
                issue(error),
                (
                    Value::from("resources/operations/task/task.json"),
                    Value::from(pointer),
                    Value::from(reason)
                ),
                "{case}"
            );
        }

        let mut own = remedy.clone();
        own["capabilities"] = serde_json::json!(["cap_z", "cap_y"]);
        let error = validate_own_remedies(
            Path::new("control.json"),
            &control(provides),
            &serde_json::json!({"scheduling_outcome": scheduling(own)}),
        )
        .expect_err("a package's remedy names a capability it provides");
        assert_eq!(
            issue(error),
            (
                Value::from("control.json"),
                Value::from("/provides/1/capability"),
                Value::from("invalid_value")
            )
        );
    }

    // Workflow #463 V1 (contracts/package-variables.md): the source parser's control gate takes
    // `variables` beside `provides`, read by the contract crate's one reader, with and without a
    // reversible `provides`, and (Workflow #455 G-SLx, register §1.501, where V1 refused it
    // `variables_on_irreversible`) beside a `provides` that marks its capability irreversible; it
    // refuses a rule broken at the member's pointer in `control.json` as `invalid_value`, the
    // rule's word ending its message: a member a variable does not have and a default off its step
    // (`variables_invalid`), and a name a parameter of `provides` has (`variable_name_taken`),
    // whether that capability is irreversible or not. Names are made up.
    #[test]
    fn v1_source_parser_takes_variables_and_refuses_each_at_its_pointer() {
        let control = |provides: Option<Value>, variables: Value| {
            let mut control = serde_json::json!({
                "schema_version": "Lab-1y.control.v2", "package_id": "neutral.test.variables",
                "execution_mode": "navigable_route", "game": "neutral", "server": "test",
                "resolution": {"width": 16, "height": 9}, "entry_task_id": "task",
                "variables": variables
            });
            if let Some(provides) = provides {
                control["provides"] = provides;
            }
            control
        };
        let provides = |irreversible: bool| {
            serde_json::json!([{"capability": "cap_x", "irreversible": irreversible,
                "parameters": [{"name": "param_p", "options": ["opt_1", "opt_2"],
                                "default": "opt_1"}]}])
        };
        let variables = serde_json::json!([
            {"name": "floor", "type": "integer", "title": {"en": "Keep at least"},
             "min": 0, "max": 200, "step": 10, "default": 0},
            {"name": "pick", "type": "choice", "title": {"en": "Item"},
             "options": [{"value": "item_a", "title": {"en": "Item A"}},
                         {"value": "item_b", "title": {"en": "Item B"}}],
             "default": "item_a", "default_origin": "model"}
        ]);
        for accepted in [
            control(None, variables.clone()),
            control(Some(provides(false)), variables.clone()),
            control(Some(provides(true)), variables.clone()),
        ] {
            validate_control_declarations(Path::new("control.json"), &accepted)
                .unwrap_or_else(|error| panic!("{accepted}: {}", error.message));
        }

        let mut unknown = variables.clone();
        unknown[1]["governs"] = serde_json::json!({"packages": ["neutral.collect"]});
        let mut off_step = variables.clone();
        off_step[0]["default"] = serde_json::json!(5);
        let mut parameter = variables.clone();
        parameter[1]["name"] = serde_json::json!("param_p");
        for (case, declaration, pointer, word) in [
            (
                "a member a variable does not have",
                control(None, unknown),
                "/variables/1/governs",
                "variables_invalid",
            ),
            (
                "a default off its step",
                control(None, off_step),
                "/variables/0/default",
                "variables_invalid",
            ),
            (
                "a name a parameter has",
                control(Some(provides(false)), parameter.clone()),
                "/variables/1/name",
                "variable_name_taken",
            ),
            (
                "a name a parameter of an irreversible capability has",
                control(Some(provides(true)), parameter),
                "/variables/1/name",
                "variable_name_taken",
            ),
        ] {
            let error = validate_control_declarations(Path::new("control.json"), &declaration)
                .expect_err(case);
            assert_eq!(error.code, "resource_declaration_invalid", "{case}");
            assert!(
                error.message.ends_with(&format!("; {word}")),
                "{case}: {}",
                error.message
            );
            let issue = error.details.expect("declaration issue");
            assert_eq!(
                (
                    issue["declaration_file"].clone(),
                    issue["field_path"].clone(),
                    issue["reason"].clone()
                ),
                (
                    Value::from("control.json"),
                    Value::from(pointer),
                    Value::from("invalid_value")
                ),
                "{case}"
            );
        }
    }

    // STORE-FG-1 T14 (design-store-fg §5 row T14, §3): the source parser's control gate takes
    // `store_update` with its store application id and its store operations, each with its proof;
    // it refuses a member it does not have (`unknown_field`), a missing member (`missing_field`),
    // a member of the wrong type (`invalid_type`) and a member that breaks the member's own rules
    // (`invalid_value`), each at that member's pointer in `control.json`. The cross-checks against
    // the task are Runtime admission's. Ids are made up.
    #[test]
    fn store_fg1_t14_the_gate_takes_store_update_and_refuses_each_wrong_shape_at_its_pointer() {
        let control = |store_update: Value| {
            serde_json::json!({
                "schema_version": "Lab-1y.control.v2", "package_id": "neutral.store.update",
                "execution_mode": "navigable_route", "game": "neutral", "server": "test",
                "resolution": {"width": 16, "height": 9}, "entry_task_id": "task",
                "store_update": store_update
            })
        };
        let valid = serde_json::json!({
            "store_application_id": "test.store.alpha",
            "store_operations": [
                {"operation": "tap_update", "proof": ["listing_title", "listing_publisher"]},
                {"operation": "tap_open", "proof": ["listing_title"]}
            ]
        });
        let issue = |error: CliError| {
            assert_eq!(
                error.code, "resource_declaration_invalid",
                "{}",
                error.message
            );
            let issue = error.details.expect("declaration issue");
            (
                issue["declaration_file"].clone(),
                issue["field_path"].clone(),
                issue["reason"].clone(),
            )
        };

        validate_control_declarations(Path::new("control.json"), &control(valid.clone()))
            .expect("the gate takes store_update");

        let changed = |change: &dyn Fn(&mut Value)| {
            let mut store_update = valid.clone();
            change(&mut store_update);
            store_update
        };
        let nine = (0..9)
            .map(|index| {
                serde_json::json!({"operation": format!("tap_{index}"), "proof": ["listing_title"]})
            })
            .collect::<Vec<_>>();
        let cases: [(&str, Value, &str, &str); 17] = [
            (
                "no object",
                serde_json::json!(["test.store.alpha"]),
                "/store_update",
                "invalid_type",
            ),
            (
                "a member store_update does not have",
                changed(&|value| value["store_label"] = serde_json::json!("alpha")),
                "/store_update/store_label",
                "unknown_field",
            ),
            (
                "no store application id",
                changed(&|value| {
                    value
                        .as_object_mut()
                        .expect("an object")
                        .remove("store_application_id");
                }),
                "/store_update/store_application_id",
                "missing_field",
            ),
            (
                "a store application id that is no string",
                changed(&|value| value["store_application_id"] = serde_json::json!(7)),
                "/store_update/store_application_id",
                "invalid_type",
            ),
            (
                "a store application id that is no package name",
                changed(&|value| {
                    value["store_application_id"] = serde_json::json!("test.store-alpha");
                }),
                "/store_update/store_application_id",
                "invalid_value",
            ),
            (
                "no store operations",
                changed(&|value| {
                    value
                        .as_object_mut()
                        .expect("an object")
                        .remove("store_operations");
                }),
                "/store_update/store_operations",
                "missing_field",
            ),
            (
                "store operations that are no list",
                changed(&|value| value["store_operations"] = serde_json::json!({})),
                "/store_update/store_operations",
                "invalid_type",
            ),
            (
                "an empty list of store operations",
                changed(&|value| value["store_operations"] = serde_json::json!([])),
                "/store_update/store_operations",
                "invalid_value",
            ),
            (
                "nine store operations",
                changed(&|value| value["store_operations"] = Value::Array(nine.clone())),
                "/store_update/store_operations",
                "invalid_value",
            ),
            (
                "a member a store operation does not have",
                changed(&|value| {
                    value["store_operations"][0]["click"] = serde_json::json!("point");
                }),
                "/store_update/store_operations/0/click",
                "unknown_field",
            ),
            (
                "a store operation without its operation",
                changed(&|value| {
                    value["store_operations"][1]
                        .as_object_mut()
                        .expect("an operation")
                        .remove("operation");
                }),
                "/store_update/store_operations/1/operation",
                "missing_field",
            ),
            (
                "an operation named twice",
                changed(&|value| {
                    value["store_operations"][1]["operation"] = serde_json::json!("tap_update");
                }),
                "/store_update/store_operations/1/operation",
                "invalid_value",
            ),
            (
                "a store operation without proof",
                changed(&|value| {
                    value["store_operations"][0]
                        .as_object_mut()
                        .expect("an operation")
                        .remove("proof");
                }),
                "/store_update/store_operations/0/proof",
                "missing_field",
            ),
            (
                "a proof target that is no string",
                changed(&|value| value["store_operations"][0]["proof"][1] = serde_json::json!(2)),
                "/store_update/store_operations/0/proof/1",
                "invalid_type",
            ),
            (
                "an empty proof",
                changed(&|value| value["store_operations"][0]["proof"] = serde_json::json!([])),
                "/store_update/store_operations/0/proof",
                "invalid_value",
            ),
            (
                "five proof targets",
                changed(&|value| {
                    value["store_operations"][0]["proof"] =
                        serde_json::json!(["t_1", "t_2", "t_3", "t_4", "t_5"]);
                }),
                "/store_update/store_operations/0/proof",
                "invalid_value",
            ),
            (
                "a proof target named twice",
                changed(&|value| {
                    value["store_operations"][0]["proof"][1] = serde_json::json!("listing_title");
                }),
                "/store_update/store_operations/0/proof/1",
                "invalid_value",
            ),
        ];
        for (case, store_update, pointer, reason) in cases {
            let error =
                validate_control_declarations(Path::new("control.json"), &control(store_update))
                    .expect_err(case);
            assert_eq!(
                issue(error),
                (
                    Value::from("control.json"),
                    Value::from(pointer),
                    Value::from(reason)
                ),
                "{case}"
            );
        }
    }

    /// Workflow #428 CFL-2 (design CF v2 §5.12 and test 11; the rows of the original design's
    /// §4.8 table): the source gate refuses a `preprocess` of `task.json` as
    /// `resource_declaration_invalid` at the pointer a resource author sees, with the row's
    /// reason. A chain under a task schema below `0.9` is `UnconsumedField` (through the whole
    /// gate at `0.6`, and at the target at `0.8`, whose task would also need
    /// `post_admission_ocr`). On a color probe or a check it is `UnknownField` (NN targets are no
    /// `task.json` family). Each malformed shape, step, member and value is refused below
    /// `/ocr_targets/<i>/preprocess`, and below `/candidate_layouts/<i>/shared_ocr/preprocess`,
    /// where `otsu` is `InvalidValue` at its `value` and a fixed threshold passes. A chained OCR
    /// target over the whole frame (`full_frame`, or a `rect` or `template_relative` region the
    /// size of `coordinate_space`) is `InvalidValue` at its `preprocess` without `locate`, and
    /// passes with it; a smaller region passes without.
    #[test]
    fn cfl2_the_source_gate_refuses_each_preprocess_row_at_its_pointer() {
        use serde_json::json;
        const MODEL_SHA256: &str =
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let white = || {
            json!({"steps": [
                {"kind": "keep_colors", "colors": [[255, 255, 255]], "tolerance": 40},
                {"kind": "invert"}
            ]})
        };
        let rect = |x: u32, y: u32, width: u32, height: u32| {
            let rect = json!({"x": x, "y": y, "width": width, "height": height});
            json!({"mode": "rect", "rect": rect})
        };
        let roi = || rect(40, 8, 16, 8);
        let ocr = |region: Value, preprocess: Value| {
            json!({
                "id": "count/one", "region": region, "languages": ["en"], "timeout_ms": 1000,
                "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
                "minimum_confidence": 0.9, "model_ref": "neutral-ocr-model",
                "model_sha256": MODEL_SHA256, "preprocess": preprocess
            })
        };
        // A `fixed_slots` layout whose one slot's target lies in its shared read.
        let layout = |preprocess: Value| {
            json!({
                "id": "layout/cells", "page_id": "cells", "kind": "fixed_slots",
                "features": [{"name": "count", "value": "ocr_integer",
                              "integer": {"min": 0, "max": 999, "minimum_confidence_milli": 800}}],
                "slots": [{"rect": {"x": 32, "y": 0, "width": 16, "height": 12},
                           "click": {"x": 32, "y": 0, "width": 16, "height": 12},
                           "targets": {"count": "count/one"}}],
                "shared_ocr": {
                    "region": rect(32, 0, 32, 24), "languages": ["en"], "timeout_ms": 5000,
                    "model_ref": "neutral-ocr-model", "model_sha256": MODEL_SHA256,
                    "blocks": "detect", "line_merge": {"gap_factor": 0}, "preprocess": preprocess
                }
            })
        };
        // The source gate on a 64x24 task of `schema` that declares `member`.
        let gate = |schema: &str, member: &str, value: Value| {
            let mut data = json!({
                "schema_version": schema, "task_id": "task", "game": "neutral",
                "server_scope": ["test"], "coordinate_space": {"width": 64, "height": 24},
                "operations": []
            });
            data[member] = value;
            declaration_file_requests(&[Bundle {
                task_id: "task".to_owned(),
                dir: PathBuf::from("resources/operations/task"),
                data,
            }])
            .map(|_| ())
        };
        let refused = |outcome: CliOutcome<()>| {
            let error = outcome.expect_err("the gate refuses it");
            assert_eq!(
                error.code, "resource_declaration_invalid",
                "{}",
                error.message
            );
            let issue = error.details.expect("declaration issue");
            (issue["field_path"].clone(), issue["reason"].clone())
        };
        let at = |pointer: &str, reason: &str| (Value::from(pointer), Value::from(reason));

        // Task schema below 0.9.
        assert_eq!(
            refused(gate("0.6", "ocr_targets", json!([ocr(roi(), white())]))),
            at("/ocr_targets/0/preprocess", "unconsumed_field")
        );
        let task_0_8 = Declaration {
            file: Path::new("resources/operations/task/task.json"),
            schema: Some("0.8"),
        };
        assert_eq!(
            refused(task_0_8.target(
                &ocr(roi(), white()),
                "/ocr_targets/0",
                "ocr_targets",
                false,
                [64, 24]
            )),
            at("/ocr_targets/0/preprocess", "unconsumed_field")
        );

        // A color probe and a check have no such member.
        let probe = json!([{
            "id": "mark/colour", "region": rect(0, 0, 1, 1), "expected": [255, 255, 255],
            "preprocess": white()
        }]);
        assert_eq!(
            refused(gate("0.9", "color_probes", probe)),
            at("/color_probes/0/preprocess", "unknown_field")
        );
        let check =
            json!([{"id": "check/both", "all_of": ["mark/a", "mark/b"], "preprocess": white()}]);
        assert_eq!(
            refused(gate("0.9", "checks", check)),
            at("/checks/0/preprocess", "unknown_field")
        );

        // Each malformed shape, step, member and value, at its own pointer.
        let keep = |member: &str, value: Value| {
            let mut step =
                json!({"kind": "keep_colors", "colors": [[255, 255, 255]], "tolerance": 40});
            step[member] = value;
            json!({"steps": [step]})
        };
        let gray_then = |steps: Value| {
            let mut chain = vec![json!({"kind": "gray"})];
            chain.extend(steps.as_array().expect("steps").iter().cloned());
            json!({"steps": chain})
        };
        let range = |space: &str, lower: [u32; 3], upper: [u32; 3]| {
            let step =
                json!({"kind": "keep_range", "space": space, "lower": lower, "upper": upper});
            json!({"steps": [step]})
        };
        for (preprocess, pointer, reason) in [
            (json!([]), "", "invalid_type"),
            (
                json!({"steps": [{"kind": "gray"}], "fallback": []}),
                "/fallback",
                "unknown_field",
            ),
            (json!({}), "/steps", "missing_field"),
            (json!({"steps": {"kind": "gray"}}), "/steps", "invalid_type"),
            (json!({"steps": []}), "/steps", "invalid_value"),
            (
                gray_then(json!([{"kind": "contrast", "low": 1, "high": 2},
                                 {"kind": "threshold", "value": 9}, {"kind": "invert"},
                                 {"kind": "invert"}])),
                "/steps",
                "invalid_value",
            ),
            (json!({"steps": ["gray"]}), "/steps/0", "invalid_type"),
            (json!({"steps": [{}]}), "/steps/0/kind", "missing_field"),
            (
                json!({"steps": [{"kind": 1}]}),
                "/steps/0/kind",
                "invalid_type",
            ),
            (
                json!({"steps": [{"kind": "blur"}]}),
                "/steps/0/kind",
                "invalid_value",
            ),
            (
                json!({"steps": [{"kind": "invert"}]}),
                "/steps/0/kind",
                "invalid_value",
            ),
            (
                gray_then(json!([{"kind": "threshold", "value": 9},
                                 {"kind": "contrast", "low": 1, "high": 2}])),
                "/steps/2/kind",
                "invalid_value",
            ),
            (
                gray_then(json!([{"kind": "gray"}])),
                "/steps/1/kind",
                "invalid_value",
            ),
            (
                json!({"steps": [{"kind": "keep_colors", "colors": [[1, 2, 3]]}]}),
                "/steps/0/tolerance",
                "missing_field",
            ),
            (
                keep("tolerance", json!("40")),
                "/steps/0/tolerance",
                "invalid_type",
            ),
            (
                json!({"steps": [{"kind": "gray", "low": 1}]}),
                "/steps/0/low",
                "unknown_field",
            ),
            (
                keep("colors", json!([[255, -1, 0]])),
                "/steps/0/colors/0/1",
                "invalid_value",
            ),
            (
                keep("colors", json!([[255, 255]])),
                "/steps/0/colors/0",
                "invalid_value",
            ),
            (
                keep("colors", json!([])),
                "/steps/0/colors",
                "invalid_value",
            ),
            (
                keep("colors", json!([[1, 2, 3], [1, 2, 3]])),
                "/steps/0/colors",
                "invalid_value",
            ),
            (
                keep("tolerance", json!(256)),
                "/steps/0/tolerance",
                "invalid_value",
            ),
            (
                range("lab", [0, 0, 0], [1, 1, 1]),
                "/steps/0/space",
                "invalid_value",
            ),
            (
                range("hsv", [180, 0, 0], [10, 255, 255]),
                "/steps/0/lower",
                "invalid_value",
            ),
            (
                range("rgb", [10, 0, 0], [5, 255, 255]),
                "/steps/0/upper",
                "invalid_value",
            ),
            (
                gray_then(json!([{"kind": "contrast", "low": 9, "high": 9}])),
                "/steps/1/high",
                "invalid_value",
            ),
            (
                gray_then(json!([{"kind": "threshold", "value": 0}])),
                "/steps/1/value",
                "invalid_value",
            ),
            (
                gray_then(json!([{"kind": "threshold", "value": "auto"}])),
                "/steps/1/value",
                "invalid_value",
            ),
        ] {
            assert_eq!(
                refused(gate(
                    "0.9",
                    "ocr_targets",
                    json!([ocr(roi(), preprocess.clone())])
                )),
                at(&format!("/ocr_targets/0/preprocess{pointer}"), reason),
                "{preprocess}"
            );
        }

        // A shared read's chain: refused at its own pointer, `otsu` too; a fixed threshold passes.
        for (preprocess, pointer) in [
            (json!({"steps": []}), "/steps"),
            (
                gray_then(json!([{"kind": "threshold", "value": "otsu"}])),
                "/steps/1/value",
            ),
        ] {
            assert_eq!(
                refused(gate(
                    "0.9",
                    "candidate_layouts",
                    json!([layout(preprocess)])
                )),
                at(
                    &format!("/candidate_layouts/0/shared_ocr/preprocess{pointer}"),
                    "invalid_value"
                )
            );
        }
        let fixed = gray_then(json!([{"kind": "threshold", "value": 128}]));
        gate("0.9", "candidate_layouts", json!([layout(fixed)]))
            .unwrap_or_else(|error| panic!("a fixed threshold: {}", error.message));

        // The whole frame: refused without `locate`, read with it; a smaller region needs none.
        let relative = json!({
            "mode": "template_relative", "anchor_target_id": "mark/anchor",
            "offset": {"x": 0, "y": 0}, "width": 64, "height": 24
        });
        for region in [json!({"mode": "full_frame"}), rect(0, 0, 64, 24), relative] {
            assert_eq!(
                refused(gate(
                    "0.9",
                    "ocr_targets",
                    json!([ocr(region.clone(), white())])
                )),
                at("/ocr_targets/0/preprocess", "invalid_value"),
                "{region}"
            );
            let mut located = ocr(region.clone(), white());
            located["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                                       "line_merge": {"gap_factor": 0}});
            gate("0.9", "ocr_targets", json!([located]))
                .unwrap_or_else(|error| panic!("{region} with locate: {}", error.message));
        }
        for region in [roi(), rect(0, 0, 64, 12)] {
            gate("0.9", "ocr_targets", json!([ocr(region.clone(), white())]))
                .unwrap_or_else(|error| panic!("{region}: {}", error.message));
        }
    }

    /// Workflow #428 S168-4: the declaration of a task schema `0.9` task's file.
    fn list_task_file(schema: &'static str) -> Declaration<'static> {
        Declaration {
            file: Path::new("tasks/task/task.json"),
            schema: Some(schema),
        }
    }

    /// Workflow #428 S168-4: a `read_list` step on the list page, reading the layout's `member`
    /// as its key and `open` as a column into `inventory.list.example_kind_a`.
    fn list_step() -> Value {
        serde_json::json!({
            "id": "read_members", "from": "list", "to": "list",
            "guard": {"page_id": "list", "target_id": "guard/list",
                      "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                      "color_probe": "guard/list"},
            "read_list": {
                "layout_id": "layout/cards", "key_feature": "member", "key_column": "id",
                "columns": [{"column": "open", "feature": "open"}],
                "fact_key": "inventory.list.example_kind_a", "valid_for_ms": 86_400_000,
                "scan": {"identity_feature": "member", "axis": "vertical", "advance": {},
                         "reposition": {}, "settle": {}, "track": {}, "start": {}, "end": {},
                         "bounds": {}}}
        })
    }

    /// Workflow #428 S168-4: a task whose list page shows the cards of `layout/cards` (a
    /// `member` identity, an `open` mark and a `level` measure), read by `list_step`, then left by
    /// a tap to the detail page.
    fn list_task() -> Value {
        serde_json::json!({
            "schema_version": "0.9", "task_id": "task", "game": "neutral",
            "scheduling_outcome": {"mappings": [{"outcome_key": "listed",
                                                 "effect": "no_designated_effect",
                                                 "terminal_pages": ["detail"]}]},
            "candidate_layouts": [{
                "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
                "unknown_identity": "reject",
                "features": [
                    {"name": "member", "value": "identity", "target": "card/name",
                     "offset": {"x": 0, "y": 50}},
                    {"name": "open", "value": "passed", "target": "card/open",
                     "offset": {"x": 80, "y": 0}},
                    {"name": "level", "value": "measure_milli", "target": "card/level",
                     "offset": {"x": 60, "y": 0}}
                ]
            }],
            "operations": [list_step(), {"id": "leave", "from": "list", "to": "detail",
                                         "click": {"kind": "point", "x": 1, "y": 0},
                                         "unguarded_trusted_coordinate": true}]
        })
    }

    /// The pointer and the reason of a declaration refusal.
    fn refusal_at(result: CliOutcome<()>) -> (String, String) {
        let error = result.expect_err("the declaration is refused");
        assert_eq!(error.code, "resource_declaration_invalid");
        let issue = error.details.expect("declaration issue");
        (
            issue["field_path"].as_str().unwrap_or_default().to_owned(),
            issue["reason"].as_str().unwrap_or_default().to_owned(),
        )
    }

    /// Workflow #428 S168-4 test 5, the declaration gate's half (admission's half is the
    /// execution-kernel test of the same name; `contracts/resource-readings.md`, "List readings",
    /// "Declaration" and "Members of a `read_list` step"): a `read_list` step with `when`,
    /// `retryable: false` and `purpose` is declared; each rule of the declaration tables is
    /// refused at its pointer: the step's structure by the operation's own check (an older task
    /// schema, another effect, every refused member, a retry, no guard, a member of `read_list`
    /// or its scan), and the rules of the whole task with its references by the task's check (a
    /// 17th step, no scheduling outcome, a step that leaves its page, the layout, the key feature,
    /// a column's feature, a key another list or a mark writes).
    #[test]
    fn list_reading_declaration_refusals() {
        let mut declared = list_step();
        declared["when"] = serde_json::json!({"present": "guard/list"});
        declared["retryable"] = serde_json::json!(false);
        declared["purpose"] = serde_json::json!("read the members");
        list_task_file("0.9")
            .operation(&declared, "/operations/0", true)
            .expect("task schema 0.9 declares a read_list step");
        let step = |patch: &dyn Fn(&mut Value)| {
            let mut step = list_step();
            patch(&mut step);
            step
        };
        let operation_cases = [
            (
                "0.8",
                list_step(),
                "/operations/0/read_list",
                "unconsumed_field",
            ),
            (
                "0.9",
                step(&|step| {
                    step["click"] = serde_json::json!({"kind": "point", "x": 1, "y": 0});
                }),
                "/operations/0/read_list",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| step["threshold"] = serde_json::json!(0.9)),
                "/operations/0/threshold",
                "unconsumed_field",
            ),
            (
                "0.9",
                step(&|step| step["destructive"] = serde_json::json!(true)),
                "/operations/0/destructive",
                "unconsumed_field",
            ),
            (
                "0.9",
                step(&|step| step["retryable"] = serde_json::json!(true)),
                "/operations/0/retryable",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| {
                    step.as_object_mut().expect("step").remove("guard");
                }),
                "/operations/0/guard",
                "missing_field",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]
                        .as_object_mut()
                        .expect("read_list")
                        .remove("scan");
                }),
                "/operations/0/read_list/scan",
                "missing_field",
            ),
            (
                "0.9",
                step(&|step| step["read_list"]["policy"] = serde_json::json!({})),
                "/operations/0/read_list/policy",
                "unknown_field",
            ),
            (
                "0.9",
                step(&|step| step["read_list"]["key_column"] = serde_json::json!("Id")),
                "/operations/0/read_list/key_column",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]["columns"][0]["column"] = serde_json::json!("id");
                }),
                "/operations/0/read_list/columns/0/column",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]["columns"] = serde_json::json!(
                        (0..64)
                            .map(|index| serde_json::json!({"column": format!("c{index}"),
                                                            "feature": "open"}))
                            .collect::<Vec<_>>()
                    );
                }),
                "/operations/0/read_list/columns",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]["fact_key"] = serde_json::json!("inventory.example_members");
                }),
                "/operations/0/read_list/fact_key",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| step["read_list"]["valid_for_ms"] = serde_json::json!(0)),
                "/operations/0/read_list/valid_for_ms",
                "invalid_value",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]["scan"]["early_stop"] = serde_json::json!("upper_bound");
                }),
                "/operations/0/read_list/scan/early_stop",
                "unknown_field",
            ),
            (
                "0.9",
                step(&|step| {
                    step["read_list"]["scan"]
                        .as_object_mut()
                        .expect("scan")
                        .remove("bounds");
                }),
                "/operations/0/read_list/scan/bounds",
                "missing_field",
            ),
        ];
        for (schema, operation, pointer, reason) in operation_cases {
            assert_eq!(
                refusal_at(list_task_file(schema).operation(&operation, "/operations/0", true)),
                (pointer.to_owned(), reason.to_owned()),
                "{operation}"
            );
        }
        // Every member the step refuses, at its own pointer.
        for (member, value) in [
            ("max_attempts", serde_json::json!(2)),
            ("retry_interval_ms", serde_json::json!(100)),
            ("on_error", serde_json::json!("return_home")),
            ("unguarded_trusted_coordinate", serde_json::json!(false)),
            ("verify_template", serde_json::json!("templates/mark.png")),
            ("expect_after", serde_json::json!({"page_id": "list"})),
            ("post_delay_ms", serde_json::json!(100)),
            ("input_recheck", serde_json::json!({"kind": "fresh_frame"})),
            (
                "observation_window",
                serde_json::json!({"until": "window_end", "window_ms": 1000}),
            ),
            ("on_guard_refused", serde_json::json!("next_candidate")),
            ("max_runs", serde_json::json!(1)),
            ("on_max_runs", serde_json::json!("next_candidate")),
            (
                "transition",
                serde_json::json!({"kind": "window", "min_ms": 1, "max_ms": 2}),
            ),
            ("optional", serde_json::json!({"settle_ms": 10})),
        ] {
            let mut operation = list_step();
            operation[member] = value;
            assert_eq!(
                refusal_at(list_task_file("0.9").operation(&operation, "/operations/0", true)),
                (
                    format!("/operations/0/{member}"),
                    "unknown_field".to_owned()
                ),
                "{member}"
            );
        }

        let task_file = list_task_file("0.9");
        let check = |task: &Value| task_file.list_readings(task.as_object().expect("task"));
        check(&list_task()).expect("the task's list reading is declared");
        let task = |patch: &dyn Fn(&mut Value)| {
            let mut task = list_task();
            patch(&mut task);
            task
        };
        let mut seventeen = list_task();
        seventeen["operations"] = serde_json::json!(
            (1..=17)
                .map(|index| {
                    let mut step = list_step();
                    step["id"] = serde_json::json!(format!("read_{index:02}"));
                    step["read_list"]["fact_key"] =
                        serde_json::json!(format!("inventory.list.example_{index:02}"));
                    step
                })
                .collect::<Vec<_>>()
        );
        let mark = |member: &str| {
            let mut mark = serde_json::json!({"id": "k1", "fact_key": "inventory.example_count"});
            mark[member] = serde_json::json!("inventory.list.example_kind_a");
            mark
        };
        let task_cases = [
            (seventeen, "/operations", "invalid_value"),
            (
                task(&|task| {
                    task.as_object_mut()
                        .expect("task")
                        .remove("scheduling_outcome");
                }),
                "/scheduling_outcome",
                "missing_field",
            ),
            (
                task(&|task| task["operations"][0]["to"] = serde_json::json!("detail")),
                "/operations/0/to",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]
                        .as_object_mut()
                        .expect("step")
                        .remove("to");
                }),
                "/operations/0/to",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["layout_id"] =
                        serde_json::json!("layout/other");
                }),
                "/operations/0/read_list/layout_id",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["candidate_layouts"][0]["kind"] = serde_json::json!("fixed_slots");
                }),
                "/operations/0/read_list/layout_id",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["candidate_layouts"][0]["unknown_identity"] =
                        serde_json::json!("readable_attributes");
                }),
                "/operations/0/read_list/layout_id",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["from"] = serde_json::json!("detail");
                    task["operations"][0]["to"] = serde_json::json!("detail");
                }),
                "/operations/0/read_list/layout_id",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["key_feature"] = serde_json::json!("open");
                }),
                "/operations/0/read_list/key_feature",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["scan"]["identity_feature"] =
                        serde_json::json!("open");
                }),
                "/operations/0/read_list/key_feature",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["columns"][0]["feature"] =
                        serde_json::json!("level");
                }),
                "/operations/0/read_list/columns/0/feature",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["columns"][0]["feature"] =
                        serde_json::json!("member");
                }),
                "/operations/0/read_list/columns/0/feature",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["operations"][0]["read_list"]["columns"] = serde_json::json!([
                        {"column": "open", "feature": "open"},
                        {"column": "open_again", "feature": "open"}
                    ]);
                }),
                "/operations/0/read_list/columns/1/feature",
                "invalid_value",
            ),
            (
                task(&|task| {
                    let mut again = list_step();
                    again["id"] = serde_json::json!("read_again");
                    task["operations"]
                        .as_array_mut()
                        .expect("operations")
                        .insert(1, again);
                }),
                "/operations/1/read_list/fact_key",
                "invalid_value",
            ),
            (
                task(&|task| task["resource_readings"] = serde_json::json!([mark("fact_key")])),
                "/operations/0/read_list/fact_key",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["resource_readings"] = serde_json::json!([mark("capacity_fact_key")]);
                }),
                "/operations/0/read_list/fact_key",
                "invalid_value",
            ),
        ];
        for (task, pointer, reason) in task_cases {
            assert_eq!(
                refusal_at(check(&task)),
                (pointer.to_owned(), reason.to_owned()),
                "{task}"
            );
        }
    }

    /// Workflow #482 K1-L (`contracts/resource-readings.md`, "How many were passed over"), the
    /// declaration gate's rule of the whole task: the key a list reading's count of positions passed
    /// over is written under is one more key the task writes, so a key a mark writes (its
    /// `fact_key` or its `capacity_fact_key`) and a key another list's count is written under are
    /// refused `InvalidValue` at the second one's `passed_over_fact_key`; a key of its own is
    /// declared. The step's structure (the key beside `others: pass_over`, outside
    /// `inventory.list.`, of a mark's key rule; `on_unresolved` the word `fail`) is the operation's
    /// own check, exercised through admission by the execution-kernel test `gate_482_k1l`.
    #[test]
    fn k1l_the_gate_refuses_a_count_key_the_task_writes_twice() {
        const COUNT_KEY: &str = "inventory.example_kind_a_passed_over";
        let counted = |id: &str, list_key: &str| {
            let mut step = list_step();
            step["id"] = serde_json::json!(id);
            step["read_list"]["fact_key"] = serde_json::json!(list_key);
            step["read_list"]["others"] = serde_json::json!("pass_over");
            step["read_list"]["passed_over_fact_key"] = serde_json::json!(COUNT_KEY);
            step
        };
        let file = list_task_file("0.9");
        file.operation(
            &counted("read_members", "inventory.list.example_kind_a"),
            "/operations/0",
            true,
        )
        .expect("the step declares the count's key beside others");
        let check = |task: &Value| file.list_readings(task.as_object().expect("task"));
        let mut own = list_task();
        own["operations"][0] = counted("read_members", "inventory.list.example_kind_a");
        check(&own).expect("a count key of its own is declared");

        let mark = |member: &str| {
            let mut mark = serde_json::json!({"id": "k1", "fact_key": "inventory.example_count"});
            mark[member] = serde_json::json!(COUNT_KEY);
            mark
        };
        let mut twice = own.clone();
        twice["operations"]
            .as_array_mut()
            .expect("operations")
            .insert(1, counted("read_again", "inventory.list.example_kind_b"));
        let mut marked = own.clone();
        marked["resource_readings"] = serde_json::json!([mark("fact_key")]);
        let mut capacity = own;
        capacity["resource_readings"] = serde_json::json!([mark("capacity_fact_key")]);
        for (task, pointer) in [
            (twice, "/operations/1/read_list/passed_over_fact_key"),
            (marked, "/operations/0/read_list/passed_over_fact_key"),
            (capacity, "/operations/0/read_list/passed_over_fact_key"),
        ] {
            assert_eq!(
                refusal_at(check(&task)),
                (pointer.to_owned(), "invalid_value".to_owned()),
                "{task}"
            );
        }
    }

    /// Workflow #428 S168-4 test 10, the declaration gate's half (admission's half is the
    /// execution-kernel test of the same name; `contracts/resource-readings.md`, "Capacity and
    /// reserved keys"): a mark whose `fact_key`, or a `current_capacity` mark whose
    /// `capacity_fact_key`, lies under `inventory.list.` is refused `InvalidValue` at that member
    /// (`resource_reading_fact_key_invalid`, `resource_reading_capacity_fact_key_invalid`); a mark
    /// under `inventory.` outside the prefix is declared.
    #[test]
    fn list_reading_mark_key_reserved() {
        let task = serde_json::json!({
            "scheduling_outcome": {"mappings": [{"outcome_key": "read",
                                                 "effect": "no_designated_effect",
                                                 "terminal_pages": ["list"]}]}
        });
        let task = task.as_object().expect("task");
        let mark = |fact_key: &str, capacity: Option<&str>| {
            let mut mark = serde_json::json!({
                "id": "k1", "fact_key": fact_key, "page_id": "list", "target_id": "card/count",
                "trim": "whitespace_v1",
                "value": {"type": "unsigned_integer", "min": 0, "max": 999,
                          "format": "current_capacity"},
                "minimum_confidence_milli": 900, "valid_for_ms": 60_000
            });
            if let Some(capacity) = capacity {
                mark["capacity_fact_key"] = serde_json::json!(capacity);
            }
            serde_json::json!([mark])
        };
        let gate = list_task_file("0.9");
        assert_eq!(
            refusal_at(gate.resource_readings(
                &mark("inventory.list.example_kind_a", None),
                "/resource_readings",
                task
            )),
            (
                "/resource_readings/0/fact_key".to_owned(),
                "invalid_value".to_owned()
            )
        );
        assert_eq!(
            refusal_at(gate.resource_readings(
                &mark(
                    "inventory.example_count",
                    Some("inventory.list.example_kind_b")
                ),
                "/resource_readings",
                task
            )),
            (
                "/resource_readings/0/capacity_fact_key".to_owned(),
                "invalid_value".to_owned()
            )
        );
        gate.resource_readings(
            &mark(
                "inventory.example_count",
                Some("inventory.example_capacity"),
            ),
            "/resource_readings",
            task,
        )
        .expect("a mark under inventory. outside the prefix is declared");
    }

    /// Workflow #450 FL-1b: the field list `list_a` of the group `row`, keyed by `name`, its
    /// column `count` the field `amount`, starting where `mark/previous` does not show and
    /// ending on `last`.
    fn field_list() -> Value {
        serde_json::json!({
            "id": "list_a", "group": "row", "key_field": "name", "key_column": "id",
            "columns": [{"column": "count", "field": "amount"}],
            "minimum_confidence_milli": 900, "fact_key": "inventory.list.example_kind_a",
            "valid_for_ms": 86_400_000, "start": {"forbidden": ["mark/previous"]},
            "end": {"page_ids": ["last"]}
        })
    }

    /// Workflow #450 FL-1b: a task schema `0.8` source task whose fields (`name`, `amount` and
    /// the personal `code`, of the group `row`) are read on `item` and `last`, the fields'
    /// outcome ending on `last`, whose tap `next` leads there, and which declares
    /// [`field_list`].
    fn field_list_task() -> Value {
        let field = |id: &str, privacy: &str, value: Value| {
            serde_json::json!({"id": id, "group": "row", "target_id": format!("text/{id}"),
                               "required": false, "privacy": privacy, "trim": "whitespace_v1",
                               "value": value})
        };
        serde_json::json!({
            "schema_version": "0.8", "task_id": "task", "game": "neutral",
            "server_scope": ["test"], "coordinate_space": {"width": 8, "height": 1},
            "target_page": "last",
            "post_admission_ocr": {
                "mode": "fields_v1", "page_ids": ["item", "last"],
                "fields": [
                    field("name", "public", serde_json::json!({
                        "type": "dictionary_entry", "dictionary": {"path": "names.json"}})),
                    field("amount", "public", serde_json::json!({
                        "type": "unsigned_integer", "min": 0,
                        "max": 9_007_199_254_740_991_u64})),
                    field("code", "personal", serde_json::json!({
                        "type": "unsigned_integer", "min": 0, "max": 99}))
                ],
                "limits": {"max_frames": 256, "max_items": 64, "max_string_bytes": 64,
                           "max_total_bytes": 4096, "max_truth_entries": 8},
                "outcome_key": "fields_recorded"
            },
            "scheduling_outcome": {"mappings": [{"outcome_key": "fields_recorded",
                                                 "effect": "no_designated_effect",
                                                 "terminal_pages": ["last"]}]},
            "operations": [{"id": "next", "from": "item", "to": "last",
                            "click": {"kind": "point", "x": 1, "y": 0},
                            "unguarded_trusted_coordinate": true}],
            "field_lists": [field_list()]
        })
    }

    /// The declaration gate of a source tree's `task.json` (`resource validate` and every parse).
    fn field_list_gate(task: &Value) -> CliOutcome<()> {
        declaration_file_requests(&[Bundle {
            task_id: "task".to_owned(),
            dir: PathBuf::from("resources/operations/task"),
            data: task.clone(),
        }])
        .map(|_| ())
    }

    /// Workflow #450 FL-1b, the declaration gate's half (admission's half is the execution-kernel
    /// test of the same name; `contracts/resource-readings.md`, "Lists from fields",
    /// "Declaration"): the task declares its field list, on the source path and on the sealed
    /// one, and a task without the member passes as before. Each row of the declaration table is
    /// refused at its pointer: the member before task schema `0.8` (`UnconsumedField`), its
    /// structure (an unknown, missing or mistyped member, a floor beyond 16 bits), the rules of
    /// the task (the count, no fields, no outcome) and each entry's rule (`InvalidValue` at the
    /// member). The parser's cross-reference refuses a condition's target that is no template or
    /// colour target of the derived pack, naming its pointer.
    #[test]
    fn field_list_gate_and_admission_refusals() {
        field_list_gate(&field_list_task()).expect("the field list is declared");
        Declaration {
            file: Path::new("resources/operations/task/task.json"),
            schema: Some("0.8"),
        }
        .bundle(&field_list_task(), true)
        .expect("the sealed task declares it");
        let mut without = field_list_task();
        without.as_object_mut().expect("task").remove("field_lists");
        field_list_gate(&without).expect("a task without the member passes as before");

        let task = |patch: &dyn Fn(&mut Value)| {
            let mut task = field_list_task();
            patch(&mut task);
            task
        };
        let list = |patch: &dyn Fn(&mut Value)| {
            let mut task = field_list_task();
            patch(&mut task["field_lists"][0]);
            task
        };
        let cases = [
            // Task schemas before 0.8.
            (
                task(&|task| task["schema_version"] = serde_json::json!("0.7")),
                "/field_lists",
                "unconsumed_field",
            ),
            (
                task(&|task| {
                    task["schema_version"] = serde_json::json!("0.6");
                    task.as_object_mut()
                        .expect("task")
                        .remove("post_admission_ocr");
                }),
                "/field_lists",
                "unconsumed_field",
            ),
            // The structure.
            (
                task(&|task| task["field_lists"] = serde_json::json!({})),
                "/field_lists",
                "invalid_type",
            ),
            (
                list(&|list| list["policy"] = serde_json::json!({})),
                "/field_lists/0/policy",
                "unknown_field",
            ),
            (
                list(&|list| {
                    list.as_object_mut().expect("list").remove("end");
                }),
                "/field_lists/0/end",
                "missing_field",
            ),
            (
                list(&|list| list["id"] = serde_json::json!(5)),
                "/field_lists/0/id",
                "invalid_type",
            ),
            (
                list(&|list| list["columns"] = serde_json::json!({})),
                "/field_lists/0/columns",
                "invalid_type",
            ),
            (
                list(&|list| list["columns"][0] = serde_json::json!({"column": "count"})),
                "/field_lists/0/columns/0/field",
                "missing_field",
            ),
            (
                list(&|list| list["minimum_confidence_milli"] = serde_json::json!("high")),
                "/field_lists/0/minimum_confidence_milli",
                "invalid_type",
            ),
            (
                list(&|list| list["minimum_confidence_milli"] = serde_json::json!(70_000)),
                "/field_lists/0/minimum_confidence_milli",
                "invalid_value",
            ),
            (
                list(&|list| list["valid_for_ms"] = serde_json::json!(-1)),
                "/field_lists/0/valid_for_ms",
                "invalid_type",
            ),
            (
                list(&|list| list["start"] = serde_json::json!({"pages": ["item"]})),
                "/field_lists/0/start/pages",
                "unknown_field",
            ),
            (
                list(&|list| list["start"] = serde_json::json!({"forbidden": "mark/previous"})),
                "/field_lists/0/start/forbidden",
                "invalid_type",
            ),
            (
                list(&|list| list["end"] = serde_json::json!({"page_ids": [5]})),
                "/field_lists/0/end/page_ids/0",
                "invalid_type",
            ),
            // The rules of the task.
            (
                task(&|task| task["field_lists"] = serde_json::json!([])),
                "/field_lists",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["field_lists"] = serde_json::json!([field_list(), field_list()]);
                }),
                "/field_lists",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task["schema_version"] = serde_json::json!("0.9");
                    task.as_object_mut()
                        .expect("task")
                        .remove("post_admission_ocr");
                }),
                "/post_admission_ocr",
                "missing_field",
            ),
            (
                task(&|task| {
                    task.as_object_mut()
                        .expect("task")
                        .remove("scheduling_outcome");
                }),
                "/scheduling_outcome",
                "missing_field",
            ),
            // Each entry's rule.
            (
                list(&|list| list["id"] = serde_json::json!("next")),
                "/field_lists/0/id",
                "invalid_value",
            ),
            (
                list(&|list| list["group"] = serde_json::json!("missing")),
                "/field_lists/0/group",
                "invalid_value",
            ),
            (
                list(&|list| list["key_field"] = serde_json::json!("amount")),
                "/field_lists/0/key_field",
                "invalid_value",
            ),
            (
                list(&|list| list["key_column"] = serde_json::json!("Id")),
                "/field_lists/0/key_column",
                "invalid_value",
            ),
            (
                list(&|list| list["columns"][0]["field"] = serde_json::json!("code")),
                "/field_lists/0/columns/0/field",
                "invalid_value",
            ),
            (
                list(&|list| list["minimum_confidence_milli"] = serde_json::json!(0)),
                "/field_lists/0/minimum_confidence_milli",
                "invalid_value",
            ),
            (
                list(&|list| list["fact_key"] = serde_json::json!("inventory.example_list")),
                "/field_lists/0/fact_key",
                "invalid_value",
            ),
            (
                list(&|list| list["valid_for_ms"] = serde_json::json!(0)),
                "/field_lists/0/valid_for_ms",
                "invalid_value",
            ),
            (
                list(&|list| list["start"] = serde_json::json!({})),
                "/field_lists/0/start",
                "invalid_value",
            ),
            (
                list(&|list| list["end"] = serde_json::json!({"page_ids": ["item"]})),
                "/field_lists/0/end/page_ids/0",
                "invalid_value",
            ),
        ];
        for (task, pointer, reason) in cases {
            assert_eq!(
                refusal_at(field_list_gate(&task)),
                (pointer.to_owned(), reason.to_owned()),
                "{task}"
            );
        }

        // The cross-reference: a condition's targets are template or colour targets of the pack.
        let pack = serde_json::json!({"targets": [
            {"id": "mark/previous", "type": "color"},
            {"id": "mark/final", "type": "template"},
            {"id": "text/name", "type": "ocr"}
        ]});
        let bundles = |task: Value| {
            vec![Bundle {
                task_id: "task".to_owned(),
                dir: PathBuf::from("resources/operations/task"),
                data: task,
            }]
        };
        let mut both = field_list_task();
        both["field_lists"][0]["end"] = serde_json::json!(
            {"page_ids": ["last"], "required": ["mark/final"], "forbidden": ["mark/previous"]});
        super::super::validate_field_list_targets(&pack, &bundles(both))
            .expect("template and colour targets");
        for (condition, value, pointer) in [
            (
                "start",
                serde_json::json!({"required": ["text/name"]}),
                "/field_lists/0/start/required/0",
            ),
            (
                "end",
                serde_json::json!({"page_ids": ["last"], "forbidden": ["mark/absent"]}),
                "/field_lists/0/end/forbidden/0",
            ),
        ] {
            let mut task = field_list_task();
            task["field_lists"][0][condition] = value;
            let error = super::super::validate_field_list_targets(&pack, &bundles(task))
                .expect_err("the target is refused");
            assert_eq!(error.code, "package_invalid", "{}", error.message);
            assert!(error.message.contains(pointer), "{}", error.message);
        }
    }

    /// READ-LOUD (`contracts/resource-readings.md`, "A list that must be read whole"; `package`
    /// revision 46; the coordinator's test T5), the declaration gate's half for a field list: an
    /// entry's `on_unresolved` takes the words `fail` and `warn`, and a `null` as an absent member,
    /// on the source path and on the sealed one; any other word is `InvalidValue` and another type
    /// `InvalidType`, at `/field_lists/0/on_unresolved`. A `read_list` step's member of the same
    /// name is the execution-kernel test `gate_482_k1l::k1l_on_unresolved_takes_fail_or_warn`.
    #[test]
    fn read_loud_a_field_list_takes_on_unresolved_fail_or_warn_and_no_other_word() {
        let with = |value: &Value| {
            let mut task = field_list_task();
            task["field_lists"][0]["on_unresolved"] = value.clone();
            task
        };
        for value in [
            serde_json::json!("fail"),
            serde_json::json!("warn"),
            Value::Null,
        ] {
            field_list_gate(&with(&value))
                .unwrap_or_else(|error| panic!("{value}: refused: {error:?}"));
            Declaration {
                file: Path::new("resources/operations/task/task.json"),
                schema: Some("0.8"),
            }
            .bundle(&with(&value), true)
            .unwrap_or_else(|error| panic!("{value}: the sealed task is refused: {error:?}"));
        }
        for (value, reason) in [
            (serde_json::json!("skip"), "invalid_value"),
            (serde_json::json!("Warn"), "invalid_value"),
            (serde_json::json!(7), "invalid_type"),
        ] {
            assert_eq!(
                refusal_at(field_list_gate(&with(&value))),
                ("/field_lists/0/on_unresolved".to_owned(), reason.to_owned()),
                "{value}"
            );
        }
    }

    /// Workflow #522 BOOK-B2: a schema 0.9 task whose `confirm` click leads from `shop` to `end`
    /// (outcome `done`), whose `wait_here` waits, whose mark `count_mark` reads
    /// `resource.neutral_a` on `end` and whose adjustment `adjusted` of `confirm` changes
    /// `resource.neutral_c`; it books 30 of `resource.neutral_a` per confirmation of `confirm`.
    fn booking_task() -> Value {
        serde_json::json!({
            "schema_version": "0.9", "task_id": "task", "game": "neutral",
            "server_scope": ["test"], "coordinate_space": {"width": 8, "height": 1},
            "target_page": "end",
            "scheduling_outcome": {"mappings": [
                {"outcome_key": "done", "effect": "no_designated_effect",
                 "terminal_pages": ["end"]},
                {"outcome_key": "waiting", "effect": "no_designated_effect",
                 "terminal_pages": ["queue"], "busy": true}
            ]},
            "operations": [
                {"id": "confirm", "from": "shop", "to": "end",
                 "click": {"kind": "point", "x": 1, "y": 0},
                 "unguarded_trusted_coordinate": true},
                {"id": "wait_here", "from": "queue", "to": "end", "wait": {"max_ms": 1000}}
            ],
            "resource_readings": [{
                "id": "count_mark", "fact_key": "resource.neutral_a", "page_id": "end",
                "target_id": "count/page", "trim": "whitespace_v1",
                "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
                "minimum_confidence_milli": 900, "valid_for_ms": 60000
            }],
            "resource_adjustments": [{"id": "adjusted", "fact_key": "resource.neutral_c",
                                      "operation_id": "confirm",
                                      "amount": {"target_id": "count/gain",
                                                 "direction": "gain"}}],
            "resource_bookings": [{
                "id": "spent", "fact_key": "resource.neutral_a", "direction": "consume",
                "amount": 30, "per": {"operation_id": "confirm"}, "on_outcomes": ["done"],
                "max_runs": 8
            }]
        })
    }

    /// Workflow #522 BOOK-B2, the declaration gate's half (admission's half is the execution-kernel
    /// test `book_b2_k1_admission_refuses_what_the_gate_refuses`; `contracts/resource-readings.md`,
    /// "Bookings", "Declaration"): the task declares its booking and a task without the member
    /// passes as before. Each row of the declaration table is refused at its pointer with its
    /// reason: the member in a task of schema `0.8` the gate otherwise takes whole
    /// (`UnconsumedField`), its structure (an unknown,
    /// missing or mistyped member, an amount of another form, a `per` of another form), the rules
    /// of the task (the count, no outcome) and each entry's rule (`InvalidValue` at the member),
    /// and the bookings together (a key counted twice alike, a booking on an adjusting operation).
    #[test]
    fn book_b2_gate_refuses_each_row_of_the_declaration_table() {
        field_list_gate(&booking_task()).expect("the booking is declared");
        let mut without = booking_task();
        without
            .as_object_mut()
            .expect("task")
            .remove("resource_bookings");
        field_list_gate(&without).expect("a task without the member passes as before");

        let task = |patch: &dyn Fn(&mut Value)| {
            let mut task = booking_task();
            patch(&mut task);
            task
        };
        let booking = |patch: &dyn Fn(&mut Value)| {
            let mut task = booking_task();
            patch(&mut task["resource_bookings"][0]);
            task
        };
        // A task of schema 0.8 that the gate takes whole (the field list's, with its required
        // `post_admission_ocr`) is refused for its bookings alone, at the member.
        let mut older = field_list_task();
        field_list_gate(&older).expect("a task of schema 0.8 the gate takes");
        older["resource_bookings"] = serde_json::json!([{
            "id": "spent", "fact_key": "resource.neutral_a", "direction": "consume",
            "amount": 30, "per": {"operation_id": "next"}, "on_outcomes": ["fields_recorded"],
            "max_runs": 8
        }]);
        let cases = [
            (older, "/resource_bookings", "unconsumed_field"),
            (
                task(&|task| task["resource_bookings"] = serde_json::json!({})),
                "/resource_bookings",
                "invalid_type",
            ),
            (
                booking(&|entry| entry["rate"] = serde_json::json!(2)),
                "/resource_bookings/0/rate",
                "unknown_field",
            ),
            (
                booking(&|entry| {
                    entry.as_object_mut().expect("entry").remove("max_runs");
                }),
                "/resource_bookings/0/max_runs",
                "missing_field",
            ),
            (
                booking(&|entry| entry["fact_key"] = serde_json::json!(7)),
                "/resource_bookings/0/fact_key",
                "invalid_type",
            ),
            (
                booking(&|entry| entry["direction"] = serde_json::json!("spend")),
                "/resource_bookings/0/direction",
                "invalid_value",
            ),
            (
                booking(&|entry| {
                    entry["amount"] = serde_json::json!({"target_id": "count/page"});
                }),
                "/resource_bookings/0/amount/target_id",
                "unknown_field",
            ),
            (
                booking(&|entry| entry["amount"] = serde_json::json!("30")),
                "/resource_bookings/0/amount",
                "invalid_type",
            ),
            (
                booking(&|entry| entry["amount"] = serde_json::json!(-30)),
                "/resource_bookings/0/amount",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["per"] = serde_json::json!("each")),
                "/resource_bookings/0/per",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["per"] = serde_json::json!({"step": "confirm"})),
                "/resource_bookings/0/per/step",
                "unknown_field",
            ),
            (
                booking(&|entry| entry["per"] = serde_json::json!(1)),
                "/resource_bookings/0/per",
                "invalid_type",
            ),
            (
                booking(&|entry| entry["on_outcomes"] = serde_json::json!("done")),
                "/resource_bookings/0/on_outcomes",
                "invalid_type",
            ),
            (
                booking(&|entry| entry["max_runs"] = serde_json::json!(5_000_000_000_u64)),
                "/resource_bookings/0/max_runs",
                "invalid_value",
            ),
            // The rules of the task.
            (
                task(&|task| task["resource_bookings"] = serde_json::json!([])),
                "/resource_bookings",
                "invalid_value",
            ),
            (
                task(&|task| {
                    task.as_object_mut()
                        .expect("task")
                        .remove("scheduling_outcome");
                }),
                "/scheduling_outcome",
                "missing_field",
            ),
            // Each entry's rule.
            (
                booking(&|entry| entry["id"] = serde_json::json!("count_mark")),
                "/resource_bookings/0/id",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["fact_key"] = serde_json::json!("session.neutral")),
                "/resource_bookings/0/fact_key",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["amount"] = serde_json::json!(0)),
                "/resource_bookings/0/amount",
                "invalid_value",
            ),
            (
                booking(&|entry| {
                    entry["per"] = serde_json::json!({"operation_id": "wait_here"});
                }),
                "/resource_bookings/0/per/operation_id",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["on_outcomes"] = serde_json::json!(["waiting"])),
                "/resource_bookings/0/on_outcomes/0",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["max_runs"] = serde_json::json!(0)),
                "/resource_bookings/0/max_runs",
                "invalid_value",
            ),
            // The bookings together.
            (
                task(&|task| {
                    let mut again = task["resource_bookings"][0].clone();
                    again["id"] = serde_json::json!("again");
                    task["resource_bookings"]
                        .as_array_mut()
                        .expect("bookings")
                        .push(again);
                }),
                "/resource_bookings/1/fact_key",
                "invalid_value",
            ),
            (
                booking(&|entry| entry["fact_key"] = serde_json::json!("resource.neutral_c")),
                "/resource_bookings/0/per/operation_id",
                "invalid_value",
            ),
        ];
        for (task, pointer, reason) in cases {
            assert_eq!(
                refusal_at(field_list_gate(&task)),
                (pointer.to_owned(), reason.to_owned()),
                "{task}"
            );
        }
    }
}
