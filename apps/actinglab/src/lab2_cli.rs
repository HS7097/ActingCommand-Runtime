// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::{
    CorrelationId, EffectDisposition, EventQuery, EventType, InputAction, InputFrameReference,
    NeedsDetection, ObservationFramePlan, ProjectionProfile, RuntimeDebugEvent,
    RuntimeDebugOperation, RuntimeEventQueryPageRequest, RuntimeReceipt, RuntimeResult,
};
use actingcommand_lab::{
    AttachFrameRequest, DriveDraw, OpaqueJson, record_attach_frame_judged, record_frame_preflight,
};
use actingcommand_ledger::{
    EvidenceStore, IdIssuer, IdKind, ProjectionRequest, ProjectionVerbosity, error_projection,
    forbidden_target_suspicion, guard_reject_suspicion, low_margin_suspicion, project_record,
    stale_frame_suspicion,
};
use actingcommand_runtime_client::RuntimeDebugSession;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use super::*;
use crate::flag_args::reads::{FlagReads, ReadPart};

// #517 BRIEF: `observe --capture --brief`, the page, its taps in device pixels and the text read,
// in one short line.
mod brief;
// Workflow #410 item 1: the frame's coordinate system, its preview and the after-action
// attachment.
mod frame;
// Workflow #392: the rule a `--capture` client form judges each frame set by.
mod live_rule;
mod observation;
mod operation;
// Workflow #434 LAB-2b: `gate_434_lab2b::do_check_failure_exits_one` reads `do`'s answer to a
// failed client check after the receipt.
#[cfg(test)]
pub(crate) use operation::lab_operation_call_error;

/// Workflow #410 item 1: the members an observe or do answer adds about its frame; Min never
/// drops them.
const FRAME_MEMBERS: [&str; 3] = ["frame_coordinates", "preview", "after_attachment"];

struct Lab2Ids {
    issuer: IdIssuer,
    req_id: String,
}

impl Lab2Ids {
    fn new() -> Self {
        let issuer = IdIssuer::new();
        let req_id = issuer.issue(IdKind::Req).value;
        Self { issuer, req_id }
    }

    fn issue(&self, kind: IdKind) -> String {
        self.issuer.issue(kind).value
    }
}

/// #411 Lab L5c: visible beside `lab2_cli` for the gate test of the client capture forms'
/// frame set ([`capture_runtime_frame_set`]).
pub(super) struct Lab2Scene {
    scene: Scene,
    /// #411 Lab B-2: the earlier frames of an offline `--scene` set, oldest first; `scene` is its
    /// current frame. Empty for one frame. #411 Lab L5c: also the earlier Runtime captures of a
    /// `--capture` client form's frame set.
    samples: Vec<Scene>,
    backend: String,
    source: Value,
    frame_age_ms: u64,
    png: Option<Vec<u8>>,
    /// #411 Lab L3: the Runtime frame the scene was captured as, which an input planned on it
    /// names (`input_with_frame`); none for a scene file.
    input_frame: Option<InputFrameReference>,
    /// Workflow #392 DA-5ab: the device size (width, height) the Runtime frames were reduced
    /// from to the package's base ([`on_package_base`]); `None` when the frames are the device's
    /// own (a display of the base's size). The train of DA-5: also the size a stored scene was
    /// reduced from ([`in_package_base`]), by the same function.
    reduced_from: Option<(u32, u32)>,
}

impl Lab2Scene {
    /// #411 Lab B-2: the frame set, oldest first, the last the current frame.
    fn frames(&self) -> Vec<&Scene> {
        self.samples
            .iter()
            .chain(std::iter::once(&self.scene))
            .collect()
    }
}

/// Workflow #392 DA-5cd (`contracts/display-adapter.md` section 12): `loaded`'s frames, read from
/// scene files, on the package's base. The train of DA-5 (R1): each judged, reduced and answered as
/// a frame of its size the live observation captures is, by the same function
/// (`actingcommand_lab::scene_in_base`, the kernel's `lab_scene_on_base`): a frame of the base's
/// size as it is; one the live observation brings to the base reduced to it, the frame's PNG then
/// the reduced frame's, and the size the current frame was reduced from kept (`reduced_from`); any
/// other refused `lab_scene_size_unsupported` before anything is evaluated. Only the offline frames
/// are taken so: a Runtime capture is reduced once, on DA-5ab's path ([`on_package_base`]).
fn in_package_base(loaded: Lab2Scene, evaluator: &RecognitionEvaluator) -> CliOutcome<Lab2Scene> {
    let base = actingcommand_lab::package_base(evaluator);
    let device = (loaded.scene.width(), loaded.scene.height());
    let (scene, coordinates) = actingcommand_lab::scene_in_base(base, loaded.scene)?;
    let (samples, _) = actingcommand_lab::frames_in_base(base, loaded.samples)?;
    let (png, reduced_from) = match coordinates {
        Some(_) => (Some(actingcommand_lab::scene_png(&scene)?), Some(device)),
        None => (loaded.png, None),
    };
    Ok(Lab2Scene {
        scene,
        samples,
        png,
        reduced_from,
        ..loaded
    })
}

/// Workflow #392 DA-5, the train (R2): an answer about `scene` that states no `frame_coordinates`
/// of its own states them when its frames were reduced to the package's base, in the base form
/// ([`scene_coordinates`]); on a frame of the base's size it is as it was.
fn attach_reduced_coordinates(payload: &mut Value, scene: &Lab2Scene) {
    if scene.reduced_from.is_some() {
        payload["frame_coordinates"] = scene_coordinates(scene);
    }
}

struct WaitIds<'a> {
    req_id: &'a str,
    wf_id: &'a str,
}

#[derive(Clone, Copy)]
struct WaitTiming {
    timeout: Duration,
    poll: Duration,
}

struct Lab2ClickRect {
    kind: &'static str,
    rect: PackRect,
    derivation: Value,
}

#[derive(Clone, Copy)]
struct Lab2CommandContract {
    name: &'static str,
    summary: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    output_fields: &'static [&'static str],
    requires_lease: bool,
}

pub(crate) fn run_observe(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    // Workflow #434 LAB-5B4: a switch takes no value from the next word but `true` or `false`.
    let flags = FlagArgs::parse_switches(args, &LAB2_SWITCHES);
    // Workflow #434 LAB-5B3 (point 4): in test builds, every read of a flag the verb accepts is held
    // to the form the register gives it.
    #[cfg(test)]
    flags.reading_forms("observe");
    // Workflow #428 LAB-OCR-DL: the switch only on a saved scene, refused before anything else.
    let ocr_deadline_max = super::offline_ocr::ocr_deadline_max(&flags, saved_scene(&flags))?;
    let path = if flags.bool("--capture") {
        &OBSERVE_CAPTURE
    } else {
        &OBSERVE_SCENE
    };
    refuse_unread_flags(&flags, path, &OBSERVE_PATHS)?;
    // Workflow #434 LAB-5B4: it reads no positional; one is refused, not ignored.
    flags.refuse_unread_positionals("observe", &OBSERVE_POSITIONALS)?;
    // #517 BRIEF: the short line is not given with what shapes or adds to the answer it replaces.
    brief::refuse_conflicts(global, &flags)?;
    if flags.optional_path("--with-frame").is_some() {
        crate::dry_run_gate::refuse(global, "observe --with-frame", Some("observe"), Value::Null)?;
    }
    // Workflow #410 item 1: the preview is a file written, as the frame of --with-frame is.
    if flags.bool("--preview") {
        crate::dry_run_gate::refuse(global, "observe --preview", Some("observe"), Value::Null)?;
    }
    if flags.bool("--capture") {
        return run_runtime_observe(global, &flags);
    }
    // #479 TPL-OFFLINE: the template allowance of the instance whose saved frame this is, refused
    // outside its range before anything is loaded or read.
    let template_allowance = super::readonly_cli::template_allowance_option(&flags)?;
    // Workflow #392 V5b: and its template variants, refused off the instance key's rule there.
    let template_variants = super::offline_variants::template_variants_option(&flags)?;
    // Since 0.12.199: whether a template short of its bar is compared a second time.
    let smoothed_retry = super::offline_rule::smoothed_retry(&flags, saved_scene(&flags))?;
    let ids = Lab2Ids::new();
    let instance = lab2_instance(global, &flags);
    let resources =
        super::contained_resources::load_with_ocr_deadline(&flags, "observe", ocr_deadline_max)?;
    // Workflow #392 V5b: the package read as it is prepared for an instance of those variants, for
    // the page detection and every target alike.
    let resources =
        super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
    let (evaluator, _) = super::contained_resources::recognition_pipeline(&resources)?;
    let evaluator = judged_under(evaluator, template_allowance, smoothed_retry);
    super::offline_ocr::require_pages(&resources)?;
    let view = super::contained_resources::observation_resources(&resources)?;
    // #411 Lab B-2: one to five frames, oldest first, the last the current frame; target
    // consensus reads the last frames it requires.
    let loaded_scene = load_lab2_scene(global, &flags, &evaluator)?;
    let frames = loaded_scene.frames();
    let (outcome, recovery_hint) =
        observation::detect(resources, &frames, template_allowance, smoothed_retry).map_err(
            |refusal| super::offline_rule::refusal_stating_smoothed_retry(refusal, smoothed_retry),
        )?;
    if outcome.matched {
        refuse_layouts_beyond_the_frames(&evaluator, &outcome.page, frames.len())?;
    }
    // #411 A69 (P60): the frame file is written only once the answer stands (`write_frame`).
    let frame_png = requested_frame(&flags, &loaded_scene)?;
    let (targets, explicit) = observe_targets(&evaluator, &frames, &flags, &outcome)?;
    // Workflow #308 SEL-L6a (FCM T-03): the page's operations with several destinations follow
    // its navigation edges, with every page they may reach; #411 A13 B part: each with the input
    // an edge has for its click.
    let actions = view
        .navigation
        .iter()
        .filter(|row| outcome.matched && row.from_page == outcome.page)
        .filter_map(|row| {
            row.to_page
                .as_deref()
                .map(|to_page| navigation_action_json(row, to_page))
        })
        .chain(
            view.multi_destination
                .iter()
                .filter(|operation| outcome.matched && operation.from_page == outcome.page)
                .map(|operation| page_set_action_json(&view.navigation, operation)),
        )
        .collect::<Vec<_>>();
    let (observation, ocr_not_evaluated) = observation::build(
        &view,
        &evaluator,
        &frames,
        &outcome,
        super::offline_ocr::lab_ocr(),
        &explicit,
    )?;
    let payload = json!({
        "req_id": ids.req_id,
        "state": if outcome.matched { "observed" } else { "unknown" },
        "instance": instance,
        "page": if outcome.matched { outcome.page.clone() } else { "unknown".to_string() },
        "matched": outcome.matched,
        // #411 A70 (P61): the projection's, never true for a page not recognised.
        "standby": observation.standby,
        "frame_age_ms": loaded_scene.frame_age_ms,
        "backend": loaded_scene.backend,
        "frame_source": loaded_scene.source,
        "targets": targets,
        "actions": actions,
        "arbitration": isolated_offline_projection(),
    });
    // Since 0.12.199: how the observation compared.
    let payload = super::offline_rule::stating_smoothed_retry(Ok(payload), smoothed_retry)?;
    // Workflow #428 LAB-OCR-DL: the deadline the switch raised the OCR inference to, when given.
    // #479 TPL-OFFLINE: and the template allowance the observation judged under, when given.
    // Workflow #392 V5b: and the template variants it read the package for, when given.
    let mut payload = super::offline_variants::answer_with_variants(
        super::readonly_cli::with_template_allowance(
            super::offline_ocr::with_ocr_deadline(payload, ocr_deadline_max)?,
            template_allowance,
        )?,
        template_variants.as_deref(),
    )?;
    // Workflow #396 LAB-3: actions whose OCR target was not evaluated without an OCR model are
    // named with the unavailable OCR state; observe does not fail for them.
    if !ocr_not_evaluated.is_empty() {
        let mut ocr = super::offline_ocr::status();
        ocr["not_evaluated"] = json!(ocr_not_evaluated);
        payload["ocr"] = ocr;
    }
    if let Some(coverage) = offline_recognition_coverage(&evaluator, frames.len()) {
        payload["recognition_coverage"] = coverage;
    }
    if outcome.matched {
        let mut sets = Vec::new();
        let mut evidence = Vec::new();
        // #411 B47: the layouts whose features need a provider the Tools do not hold.
        let mut not_projected = Vec::new();
        // Since 0.12.206: of each projected layout that declares `instance_suppress_iou_milli`, how
        // many anchor matches that left out, which its candidates cannot show.
        let mut suppression = Vec::new();
        // #411 Lab B-2: the most frames a projected layout used.
        let mut used_frames = 0;
        for layout in evaluator
            .pack()
            .candidate_layouts
            .iter()
            .filter(|layout| layout.page_id == outcome.page)
        {
            // #411 Lab B-2 (R2): each layout over the last frames it requires, oldest first, the
            // current frame last, as the kernel's select hands it its series.
            let required = layout.required_frames();
            let series = &frames[frames.len().saturating_sub(required)..];
            let (projected, judged) = match evaluator
                .scene_context(&loaded_scene.scene)
                .project_candidates_judged_with_samples(
                    &layout.id,
                    series,
                    &mut |_, _, _, _| Ok(()),
                ) {
                Ok((projected, _, judged)) => (projected, judged),
                // #411 B47: a feature that needs an OCR or NN provider the Tools do not hold
                // leaves its layout not projected, named with why; the page is still answered,
                // as an action's OCR target is not evaluated without failing (LAB-3).
                Err(error)
                    if error.code()
                        == actingcommand_recognition_pack::CANDIDATE_FEATURE_PROVIDER_MISSING =>
                {
                    not_projected.push(json!({
                        "layout_id": layout.id,
                        "item": error.item(),
                        "code": error.code().as_str(),
                        "detail": error.detail(),
                    }));
                    continue;
                }
                Err(error) => {
                    return Err(CliError::package_invalid(format!(
                        "{}: layout={} {}",
                        error.code(),
                        layout.id,
                        error.detail()
                    )));
                }
            };
            used_frames = used_frames.max(series.len());
            let (public, _) = projected
                .split(&layout.candidate_privacy(&view.metadata, projected.candidates().len()))
                .map_err(|error| CliError::package_invalid(error.to_string()))?;
            sets.push(public);
            evidence.push(projected);
            if let Some(suppressed) = judged.suppressed_instances() {
                suppression.push(json!({
                    "layout_id": layout.id,
                    "suppressed_instances": suppressed,
                }));
            }
        }
        actingcommand_contract::validate_candidate_sets_budget(&sets)
            .map_err(|error| CliError::package_invalid(error.to_string()))?;
        if !sets.is_empty() {
            payload["candidate_sets"] = json!(sets);
            payload["candidate_evidence"] = json!(evidence);
            payload["candidate_coverage"] = json!({"provided_frames":used_frames,"aggregation":"production_owner","task_preparation":"not_requested"});
        }
        // Since 0.12.206: each layout's count, in declaration order, 0 among them; no member
        // where no projected layout declares the suppression.
        if !suppression.is_empty() {
            payload["candidate_suppression"] = json!(suppression);
        }
        // #411 B47: each layout not projected, in declaration order, with the OCR state.
        if !not_projected.is_empty() {
            payload["candidate_not_projected"] = json!(not_projected);
            if payload.get("ocr").is_none() {
                payload["ocr"] = super::offline_ocr::status();
            }
        }
    }
    if !outcome.matched {
        payload["candidates"] = json!(lab2_page_candidates(&outcome));
    }
    if let Some(hint) = recovery_hint {
        payload["recovery_hint"] = json!(hint);
    }
    if let Some(suspicion) = lab2_observation_suspicion(&outcome, loaded_scene.frame_age_ms) {
        payload["suspicion"] = suspicion;
    }
    if let Some((path, _)) = &frame_png {
        payload["frame_path"] = json!(path.display().to_string());
    }
    // Workflow #410 item 1: the scene's coordinate system, and its preview when asked. Workflow
    // #392 DA-5, the train (R2): a scene reduced to the package's base states the base form.
    payload["frame_coordinates"] = scene_coordinates(&loaded_scene);
    if flags.bool("--preview") {
        payload["preview"] = frame::scene_preview(&loaded_scene.scene, loaded_scene.png.as_deref());
    }
    let projected = observation::project(payload, observation, &flags, global.verbose)?;
    // #411 A69 (P60): an answer that cannot be given (`observe_identity_limit_exceeded`) writes
    // no frame file.
    if let Some((path, png)) = frame_png {
        write_frame(&path, png)?;
    }
    Ok(projected)
}

/// #411 Lab B-2 (R4): an offline answer's `recognition_coverage` over `provided` frames when the
/// package declares target consensus.
fn offline_recognition_coverage(
    evaluator: &RecognitionEvaluator,
    provided: usize,
) -> Option<Value> {
    (!evaluator.pack().target_consensus.is_empty()).then(|| {
        json!({
            "provided_frames": provided,
            "required_frames": evaluator.target_sample_frames(),
            "aggregation": "production_owner"
        })
    })
}

/// #411 Lab B-2 (R3): offline `observe` of a page with a candidate layout that requires more
/// frames than the `given` ones answers nothing: `validation_failed` naming `--scene` as
/// `out_of_range` with the layout's frames (`range_min`), `range_max` 5 and `layout_id`, after the
/// page is detected and before any target or layout of it is evaluated.
fn refuse_layouts_beyond_the_frames(
    evaluator: &RecognitionEvaluator,
    page: &str,
    given: usize,
) -> CliOutcome<()> {
    let Some(layout) = evaluator
        .pack()
        .candidate_layouts
        .iter()
        .find(|layout| layout.page_id == page && layout.required_frames() > given)
    else {
        return Ok(());
    };
    Err(super::readonly_cli::scene_refusal(
        "out_of_range",
        format!(
            "layout {} of page {page} requires {} frames; --scene gave {given}",
            layout.id,
            layout.required_frames()
        ),
        json!({
            "range_min": layout.required_frames(),
            "range_max": super::readonly_cli::MAX_SCENE_FRAMES,
            "layout_id": layout.id,
        }),
    ))
}

/// An edge of offline `observe`'s `actions`, with the members of `navigation_edge_json`;
/// #411 Lab L2: a segmented drag has no input the Lab gives (`input` null), as its projection
/// element has none.
fn navigation_action_json(row: &NavigationRow, to_page: &str) -> Value {
    json!({
        "id": row.id,
        "from_page": row.from_page,
        "to_page": to_page,
        "input": navigation_input_json(&row.click),
        "source": row.source
    })
}

/// The `input` of an `actions` entry for a navigation row's click: the input the click names
/// (`semantic_input_json`), resolved on no frame; #411 Lab L2: `null` for a segmented drag.
fn navigation_input_json(click: &NavigationClick) -> Value {
    match click {
        NavigationClick::Input(input) => semantic_input_json(input),
        // Workflow #406 T4: nor does a path drag.
        NavigationClick::SegmentedDrag(_) | NavigationClick::PathDrag(_) => Value::Null,
    }
}

/// Workflow #308 SEL-L6a (FCM T-03): an operation of offline `observe`'s `actions` whose `to` is
/// a page set, with every page it may reach and its click as its task file declares it. #411 A13
/// B part: next to that click, `input` as an edge's is built ([`navigation_input_json`]), from the
/// operation's row in the generated navigation (its `id` and `from_page`, a page set), which holds
/// the click in the navigation form; `null` when the navigation holds no such row, as for a
/// segmented or path drag.
fn page_set_action_json(
    navigation: &[NavigationRow],
    operation: &super::contained_resources::MultiDestinationOperation,
) -> Value {
    let input = navigation
        .iter()
        .find(|row| {
            row.to_page.is_none() && row.id == operation.id && row.from_page == operation.from_page
        })
        .map_or(Value::Null, |row| navigation_input_json(&row.click));
    json!({
        "id": operation.id,
        "task_id": operation.task_id,
        "from_page": operation.from_page,
        "to_pages": operation.to_pages,
        "click": operation.click,
        "input": input
    })
}

fn run_runtime_observe(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<Value> {
    reject_mixed_online_and_offline_scene(flags, "observe")?;
    let instance = lab2_instance(global, flags);
    // `observe --capture --record`: the recording must accept a device frame before anything
    // is captured.
    let record_lock = if flags.bool("--record") {
        let lock = crate::commands::record_flag_begin(
            global,
            flags,
            &instance,
            "observe --capture --record",
        )?;
        record_frame_preflight(&lock)?;
        Some(lock)
    } else {
        None
    };
    let reader = super::contained_resources::PackageInput::open(flags)?;
    // #411 Lab L5: the frames the package's target consensus makes the Runtime take; #411 Lab
    // L5b: with its pages' candidate layout series. Workflow #392 DA-2b-C1b: and the package's
    // base, which tells a projection of a translation's scale frame from one of the base.
    let (frames, package_base) =
        match super::contained_resources::online_series_plan(&instance, reader.path()) {
            Ok(admitted) => admitted,
            Err(error) => {
                return super::contained_resources::finish_package_use(Err(error), reader.close());
            }
        };
    // Workflow #392 DA-5ab fix round 1: the observation speaks its package's base. The train of
    // DA-5 (R4): before anything is captured, the one judgement `record stop` makes of the
    // recording; a recording whose frames are not the base size is refused
    // (`record_size_not_base`), as the recorded press refuses it.
    if let Some(lock) = record_lock.as_ref()
        && let Err(error) = actingcommand_lab::record_size_check(lock)
    {
        return super::contained_resources::finish_package_use(Err(error), reader.close());
    }
    let session = begin_runtime_debug_session()?;
    start_runtime_debug_operation(&session, RuntimeDebugOperation::Observe)?;
    let result = (|| -> CliOutcome<Value> {
        let path = reader.path();
        let request = actingcommand_contract::ContainedObservationRequest::new(
            path.to_str()
                .ok_or_else(|| CliError::package_invalid("package path is not UTF-8"))?,
            target_list(flags),
        )
        .map_err(|error| CliError::package_invalid(error.to_string()))?;
        let verified = match session.observe_contained_page(&instance, request, frames) {
            Ok(value) => value,
            Err(error) => {
                // #411 A21: the answer names the Runtime's outcome and the failed request.
                let failed = |message: String| {
                    observation::runtime_observe_failure(
                        message,
                        &error.outcome(),
                        error.received_receipt(),
                        session.correlation_id(),
                    )
                };
                // A ledger/artifact fatal is already terminal; do not append recursively.
                // LAB-OBS-1 (register §1.228): the terminal names the Runtime's code.
                if !error.is_fatal() {
                    session
                        .record_event(RuntimeDebugEvent::rejected(
                            RuntimeDebugOperation::Observe,
                            EffectDisposition::NotPerformed,
                            error.outcome().code().clone(),
                        ))
                        .map_err(|ledger| {
                            failed(format!(
                                "{error}; Runtime terminal ledger append failed: {ledger}"
                            ))
                        })?;
                }
                return Err(failed(error.to_string()));
            }
        };
        let observed = verified.observation();
        // Workflow #392 DA-5ab fix round 1 (`contracts/display-adapter.md` section 11): a recorded
        // observation on a display of another size than the base would put the device's frame
        // into the recording beside an answer in the base. The train of DA-5 (R4): the Runtime's
        // frame is judged as a frame that enters the recording is, before the frame file or the
        // recording is written (`record_display_not_base` for a recording without a frame,
        // `record_size_not_base`, `record_frame_size_mismatch` when the display changed during
        // the recording); the observation's terminal is then `rejected`, as a failed `do` closes
        // its own (`finish_runtime_debug_result`).
        // The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a
        // scaled display, item 6): and a frame of a display that is not the base size whose
        // projection the Runtime made on a translation's scale frame is refused here too, before
        // anything is stored or written ([`recorded_projection_check`]).
        if let Some(lock) = record_lock.as_ref()
            && let Err(refused) = actingcommand_lab::record_frame_check(
                lock,
                (observed.frame.width(), observed.frame.height()),
                "the Runtime observation's frame",
            )
            .and_then(|()| {
                recorded_projection_check(
                    package_base,
                    (observed.frame.width(), observed.frame.height()),
                    (
                        observed.projection.frame.width,
                        observed.projection.frame.height,
                    ),
                )
            })
        {
            session
                .record_event(RuntimeDebugEvent::rejected(
                    RuntimeDebugOperation::Observe,
                    EffectDisposition::NotPerformed,
                    actingcommand_contract::outcome::Outcome::relayed(&refused.code)
                        .code()
                        .clone(),
                ))
                .map_err(|ledger| {
                    CliError::device(format!(
                        "{}; Runtime terminal ledger append failed: {ledger}",
                        refused.message
                    ))
                })?;
            return Err(refused);
        }
        let mut payload = json!({
            "req_id": verified.receipt().request_id(),
            "state": observed.status,
            "instance": instance,
            "page": observed.projection.page,
            "matched": observed.projection.matched,
            "standby": observed.projection.standby,
            "frame_source": observed.frame.artifact(),
            "facts": observed.facts,
            "projection_source": {
                "kind": "runtime_global_ledger", "correlation_id": session.correlation_id(),
                "artifact": observed.artifact, "projection_sequence": observed.projection_sequence,
                "projection_event_id": observed.projection_event_id,
                "content_sha256": observed.projection.content_sha256,
                "package_label": observed.package_label,
            },
            "terminal": verified.receipt().terminal(),
            "arbitration": runtime_scheduler_projection(false),
        });
        // #411 A69 (P60): the frame file is written only once the answer stands, below.
        let frame_file = flags.optional_path("--with-frame");
        if let Some(path) = &frame_file {
            payload["frame_path"] = json!(path.display().to_string());
        }
        // Workflow #410 item 1: the captured frame's coordinate system, and its preview when
        // asked. Workflow #392 DA-5ab: on a display of another size than the package's base (its
        // projection's frame), the base space the frame was reduced to, and the reduced frame for
        // the frame file and the preview. Workflow #392 DA-2b-C1b: on a translation, whose
        // projection's frame is the scale frame, that frame's space and the frame resampled to it.
        let space = frame::ProjectionSpace::new(
            package_base,
            (
                observed.projection.frame.width,
                observed.projection.frame.height,
            ),
        );
        payload["frame_coordinates"] =
            space.coordinates((observed.frame.width(), observed.frame.height()));
        let handed_out = if frame_file.is_some() || flags.bool("--preview") {
            Some(
                frame::handed_out_png(&observed.frame, verified.png(), Some(space))
                    .map_err(CliError::device)?,
            )
        } else {
            None
        };
        if let (true, Some(png)) = (flags.bool("--preview"), &handed_out) {
            payload["preview"] = frame::preview(png);
        }
        // LAB-OBS-1 (register §1.228): the observation stands whatever page it matched, so its
        // terminal is `completed`, as do, ensure and wait close an answer that stands
        // (`finish_runtime_debug_result`); `no_match`, `conflict` and `partial` are the answer's
        // `state` and the observation's own record, not a failed command.
        session
            .record_event(RuntimeDebugEvent::completed(
                RuntimeDebugOperation::Observe,
                EffectDisposition::NotPerformed,
            ))
            .map_err(|error| CliError::device(error.to_string()))?;
        // #517 BRIEF: the short line in place of the answer; the Lab pin of every frame the
        // observation took released first, each pin kept a warning of the line.
        if flags.bool(brief::BRIEF_FLAG) {
            let state_root = runtime_state_root();
            let warnings = brief::release_frame_pins(
                brief::frame_pins(
                    &session,
                    verified.receipt().request_id(),
                    observed.frame.artifact().frame_id().copied(),
                ),
                |target| match &state_root {
                    Ok(root) => runtime_capture_backend::release_lab_pin_on(root, Ok(target)),
                    Err(error) => Err(format!("no Runtime to release it: {}", error.message)),
                },
            );
            return brief::answer(brief::BriefSource {
                instance: &instance,
                projection: &observed.projection,
                device: (observed.frame.width(), observed.frame.height()),
                sequence: observed.projection_sequence,
                warnings,
            });
        }
        // The owner's direction of 12-20: the recording's first frame of a display that is a pure
        // scale of its base asks the Runtime its display layout rule first; such a frame is stored
        // reduced to the base, the bytes `--with-frame` writes.
        let recorded = match &record_lock {
            Some(lock) => Some(record_attach_frame_judged(
                lock,
                AttachFrameRequest {
                    png: verified.png().to_vec(),
                    source: "runtime_observation".to_string(),
                    runtime_artifact: Some(OpaqueJson::from_serializable(
                        &observed.frame.artifact(),
                    )?),
                    // Workflow #411 Lab L4: the backend that captured the Runtime frame, named
                    // as `capture --record` names it.
                    capture_backend: Some(
                        runtime_capture_backend::device_backend_name(
                            observed.frame.capture_backend(),
                        )
                        .as_str()
                        .to_string(),
                    ),
                    freshness: None,
                },
                &mut |question: &actingcommand_lab::DisplayQuestion| {
                    crate::commands::judge_recorded_display(
                        question,
                        observed.frame.artifact().frame_id().copied(),
                    )
                },
            )?),
            None => None,
        };
        let mut projected =
            observation::project(payload, observed.projection.clone(), flags, global.verbose)?;
        if let Some(recorded) = recorded {
            projected["record"] = serde_json::to_value(recorded).map_err(|error| {
                CliError::usage(format!("failed to encode the record: {error}"))
            })?;
        }
        // #411 A69 (P60): an answer that cannot be given writes no frame file.
        if let (Some(path), Some(png)) = (&frame_file, &handed_out) {
            write_frame(path, png)?;
        }
        Ok(projected)
    })();
    super::contained_resources::finish_package_use(result, reader.close())
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
/// display, item 6; `contracts/lab-recording.md`, "A recording's size"): `observe --capture
/// --record` on a device frame of `device` size that is not the base size, whose projection the
/// Runtime made on a frame of `projection` size other than the package's base `base` (a
/// translation's scale frame, `ProjectionSpace`), is refused `display_map_unresolved`
/// (`translation_unsupported`) at `display_map_build` with the frame's and the base's sizes,
/// before anything is stored or written: a recording holds frames of the base, which a run does
/// not read there. On a device frame of the base size nothing is judged here, as before.
pub(super) fn recorded_projection_check(
    base: (u32, u32),
    device: (u32, u32),
    projection: (u32, u32),
) -> CliOutcome<()> {
    if actingcommand_lab::is_base_size(device.0, device.1) || projection == base {
        return Ok(());
    }
    let refused = actingcommand_lab::client_translation_refused(base, device);
    Err(CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the Runtime projected the frame of {}x{} on a scale frame of {}x{}, a translation \
             onto the package's base of {}x{} under the display layout rule in effect, which a \
             recording does not take: a run reads such a frame on its scale frame, not on the \
             base a recording holds (its display_problem is in details); nothing was recorded or \
             written",
            device.0, device.1, projection.0, projection.1, base.0, base.1
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone())))
}

/// `do --capture --dry-run`, the client form of `do` on Runtime captures: it plans on the frame set
/// and sends nothing. Workflow #392 DA-5, the train's fix round 1 (review A, (e)): `do --capture`
/// without `--dry-run` is always the Lab operation (`run_do` turns to it before this form), so this
/// form never presses; its branch that sent its own tap (`device.action`, `device.base_action`)
/// was never reached and is gone, with the flag that chose it.
fn run_runtime_do(
    flags: &FlagArgs,
    target: &str,
    instance: &str,
    allow_destructive: bool,
    draw: Option<DriveDraw>,
) -> CliOutcome<Value> {
    reject_mixed_online_and_offline_scene(flags, "do")?;
    let resources = super::contained_resources::load(flags, "do")?;
    let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
    guard_evaluable_target(&evaluator, target, "do")?;
    let session = begin_runtime_debug_session()?;
    start_runtime_debug_operation(&session, RuntimeDebugOperation::Do)?;
    // #479 TPL-LIVE: the instance's template allowance the plan was judged under, above 0.
    let mut live_allowance = None;
    let result = (|| -> CliOutcome<Value> {
        // #479 TPL-LIVE: the Runtime's frames are judged under the instance's template allowance
        // in effect, as its runs judge them; one that cannot be read refuses the plan. Workflow
        // #392 DA-2b-C1b: and under its own display layout rule. Workflow #392: with its template
        // variants, and by the rule the Runtime answers when it declares `runtime-client` 22.
        let (evaluator, allowance, rule) =
            under_instance_settings(evaluator, &resources, instance)?;
        live_allowance = allowance;
        // #411 Lab L5c: the frame set the package's target consensus needs, decided on as the
        // offline frames are; the click and the coordinates are the current frame's.
        let loaded_scene = load_runtime_lab2_frames(&session, instance, &evaluator, &rule)?;
        let frames = loaded_scene.frames();
        let before = detect_current_page_over(&evaluator, &detector, &frames)?;
        let evaluation = evaluate_target_over(&evaluator, &frames, target)?;
        if !evaluation.passed {
            return Err(CliError::safety_blocked(
                "target_not_visible",
                format!(
                    "target '{target}' did not pass guard recognition: {}",
                    evaluation.message
                ),
                &["guard_target"],
            )
            .with_details(json!({
                "error": "resource_drift",
                "state": before.page,
                "hint": "observe-current-page-and-refresh-resource-or-target",
                "suspicion": guard_reject_suspicion(target, &evaluation.message),
                "needs_detection": NeedsDetection::unresolved_environment(
                    "do",
                    "resource_drift",
                    target,
                )
            })));
        }
        let click = evaluator
            .get_click_target(target)
            .map_err(|err| CliError::usage(err.to_string()))?;
        let actual_click = derive_lab2_click_rect(&evaluator, target, click, &evaluation)?;
        if !allow_destructive {
            let graph = super::contained_resources::navigation_graph(&resources)?;
            reject_lab2_destructive_click_overlap(
                target,
                &before.page,
                actual_click.rect,
                &graph,
                &evaluator,
                &frames,
            )?;
        }
        // Workflow #406 T4: with a seed, the point is drawn in the box.
        let (point, sampling) = do_press_point(draw.as_ref(), actual_click.rect, target)?;
        let mut payload = json!({
            "req_id": session.correlation_id(),
            "reco_id": Value::Null,
            "action_id": Value::Null,
            "state": "planned",
            "instance": instance,
            "executed": false,
            "target": target,
            "page": before.page,
            "frame_age_ms": loaded_scene.frame_age_ms,
            "backend": loaded_scene.backend,
            "actual_click": {
                "kind": actual_click.kind,
                "declared_rect": rect_json(click),
                "rect": rect_json(actual_click.rect),
                "point": point_json(point),
                "coordinate_derivation": actual_click.derivation
            },
            "guard_result": {
                "reco_id": Value::Null,
                "target": target,
                "passed": true,
                "evaluation": target_eval_json(&evaluation)
            },
            "observation": page_detection_json(&before),
            "device": {"executed": false, "mode": "dry_run"},
            "arbitration": runtime_scheduler_projection(false),
            // Workflow #410 item 1: the coordinate system of the frame the click was planned on
            // (Workflow #392 DA-5ab: the package's base on a display of another size).
            "frame_coordinates": scene_coordinates(&loaded_scene),
        });
        // #411 Lab L5c: as offline `do` reports its frames (B-2 R4), only for a package that
        // declares target consensus.
        if let Some(coverage) = offline_recognition_coverage(&evaluator, frames.len()) {
            payload["recognition_coverage"] = coverage;
        }
        attach_draw(&mut payload, draw.as_ref(), sampling);
        attach_env_resolved(&mut payload, &Vec::<env_detection::ResolvedEnvValue>::new());
        Ok(payload)
    })();
    // #479 TPL-LIVE: the answer names the allowance above 0 it was judged under.
    let result = result
        .and_then(|payload| super::readonly_cli::with_template_allowance(payload, live_allowance));
    finish_runtime_debug_result(&session, RuntimeDebugOperation::Do, flags, result)
}

/// Workflow #406 T4 (plan Q20; `contracts/resource-declarations.md`, "The Lab's draw"): the point
/// `do` presses in its target's box `rect` and how it was drawn: with `draw`, the command's first
/// press, labelled with its target; without a seed, the box's centre, undrawn.
fn do_press_point(
    draw: Option<&DriveDraw>,
    rect: PackRect,
    target: &str,
) -> CliOutcome<(
    crate::commands::navigation_recovery::SemanticPoint,
    Option<actingcommand_contract::InputSamplingEvidence>,
)> {
    let centre = rect_center(rect)?;
    let Some(draw) = draw else {
        return Ok((centre, None));
    };
    let tap = SemanticInput::Tap {
        rect,
        point: centre,
    };
    match drawn_semantic_input(&tap, draw, 0, target)? {
        (SemanticInput::Tap { point, .. }, sampling) => Ok((point, Some(sampling))),
        _ => Err(CliError::device("a drawn tap is no longer a tap")),
    }
}

/// Workflow #406 T4: a drawn click's seed and sampling evidence in `actual_click`, the members
/// an answer without a seed does not have.
fn attach_draw(
    payload: &mut Value,
    draw: Option<&DriveDraw>,
    sampling: Option<actingcommand_contract::InputSamplingEvidence>,
) {
    if let (Some(draw), Some(sampling)) = (draw, sampling) {
        payload["actual_click"]["seed"] = json!(draw.seed);
        payload["actual_click"]["sampling"] = json!(sampling);
    }
}

fn run_runtime_ensure(
    flags: &FlagArgs,
    to: &str,
    instance: &str,
    dry_run: bool,
    allow_destructive: bool,
    draw: Option<DriveDraw>,
) -> CliOutcome<Value> {
    reject_mixed_online_and_offline_scene(flags, "ensure")?;
    let resources = super::contained_resources::load(flags, "ensure")?;
    let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
    let graph = super::contained_resources::navigation_graph(&resources)?;
    let session = begin_runtime_debug_session()?;
    start_runtime_debug_operation(&session, RuntimeDebugOperation::Ensure)?;
    // #479 TPL-LIVE: the instance's template allowance the route was judged under, above 0.
    let mut live_allowance = None;
    let result = (|| -> CliOutcome<Value> {
        // #479 TPL-LIVE: the Runtime's frames (the start, each guard and each arrival) are judged
        // under the instance's template allowance in effect, as its runs judge them; one that
        // cannot be read refuses the route before anything is captured or pressed. Workflow #392
        // DA-2b-C1b: and under its own display layout rule, the start and every later frame set.
        // Workflow #392: with its template variants, and by the rule the Runtime answers when it
        // declares `runtime-client` 22.
        let (evaluator, allowance, rule) =
            under_instance_settings(evaluator, &resources, instance)?;
        live_allowance = allowance;
        let target_page = canonical_navigation_page(&graph, to);
        // #411 Lab L5c: the frame set the package's target consensus needs.
        let scene = load_runtime_lab2_frames(&session, instance, &evaluator, &rule)?;
        let start = detect_current_page_over(&evaluator, &detector, &scene.frames())?;
        if start.matched && start.page == target_page {
            let mut payload = json!({
                "req_id": session.correlation_id(),
                "state": "already_at_target",
                "instance": instance,
                "executed": false,
                "page": start.page,
                "to": target_page,
                "route": [],
                "frame_age_ms": scene.frame_age_ms,
                "backend": scene.backend,
                "arbitration": runtime_scheduler_projection(false),
            });
            attach_reduced_coordinates(&mut payload, &scene);
            return Ok(payload);
        }
        if !start.matched {
            return Err(CliError::safety_blocked(
                "current_page_unknown",
                "ensure requires a matched current page before navigation",
                &["current_page"],
            )
            .with_details(json!({
                "error": "resource_drift",
                "state": start.page,
                "hint": "observe-current-page-or-route-home-before-ensure"
            })));
        }
        let route =
            find_navigation_route(&graph.edges, &start.page, &target_page).ok_or_else(|| {
                CliError::usage(format!(
                    "no navigation route from '{}' to '{}'",
                    start.page, target_page
                ))
            })?;
        for edge in &route {
            if !allow_destructive {
                reject_dangerous_semantic_id("navigation edge", &edge.id)?;
                reject_destructive_overlap(edge, &graph.destructive_clicks)?;
            }
        }
        let route_json = route.iter().map(navigation_edge_json).collect::<Vec<_>>();
        if dry_run {
            let mut payload = json!({
                "req_id": session.correlation_id(),
                "state": "planned",
                "instance": instance,
                "executed": false,
                "page": start.page,
                "to": target_page,
                "route": route_json,
                "frame_age_ms": scene.frame_age_ms,
                "backend": scene.backend,
                "arbitration": runtime_scheduler_projection(false),
            });
            attach_reduced_coordinates(&mut payload, &scene);
            return Ok(payload);
        }

        let step_timeout = parse_optional_duration_ms(flags, "--step-timeout-ms", 5_000)?;
        let poll = parse_optional_duration_ms(flags, "--poll-ms", 500)?;
        let execution = RuntimeNavigationContext {
            session: &session,
            instance,
            evaluator: &evaluator,
            detector: &detector,
            destructive_clicks: &graph.destructive_clicks,
            allow_destructive,
            step_timeout,
            poll,
            draw,
            rule: &rule,
        };
        let (steps, arrived) =
            execute_runtime_navigation_route(&execution, start.page.clone(), route)?;
        Ok(json!({
            "req_id": session.correlation_id(),
            "state": "arrived",
            "instance": instance,
            "executed": true,
            "from": start.page,
            "page": arrived,
            "to": target_page,
            "route": route_json,
            "steps": steps,
            "arbitration": runtime_scheduler_projection(true),
        }))
    })();
    // #479 TPL-LIVE: the answer names the allowance above 0 it was judged under.
    let result = result
        .and_then(|payload| super::readonly_cli::with_template_allowance(payload, live_allowance));
    finish_runtime_debug_result(&session, RuntimeDebugOperation::Ensure, flags, result)
}

fn run_runtime_wait(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<Value> {
    reject_mixed_online_and_offline_scene(flags, "wait")?;
    let instance = lab2_instance(global, flags);
    let resources = super::contained_resources::load(flags, "wait")?;
    let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
    let session = begin_runtime_debug_session()?;
    start_runtime_debug_operation(&session, RuntimeDebugOperation::Wait)?;
    // #479 TPL-LIVE: the instance's template allowance the wait was judged under, above 0.
    let mut live_allowance = None;
    let result = (|| -> CliOutcome<Value> {
        // #479 TPL-LIVE: every poll's frames are judged under the instance's template allowance
        // in effect, as its runs judge them; one that cannot be read refuses the wait. Workflow
        // #392 DA-2b-C1b: and under its own display layout rule. Workflow #392: with its template
        // variants, and by the rule the Runtime answers when it declares `runtime-client` 22.
        let (evaluator, allowance, rule) =
            under_instance_settings(evaluator, &resources, &instance)?;
        live_allowance = allowance;
        let timeout = parse_optional_duration_ms(flags, "--timeout-ms", 5_000)?;
        let poll = parse_optional_duration_ms(flags, "--poll-ms", 200)?;
        if let Some(page) = wait_page_target(flags) {
            let graph = super::contained_resources::navigation_graph(&resources)?;
            let page = canonical_navigation_page(&graph, &page);
            runtime_wait_for_page(
                &session,
                &instance,
                &evaluator,
                &detector,
                &page,
                WaitTiming { timeout, poll },
                &rule,
            )
        } else if let Some(target) = flags.optional("--stable").filter(|value| value != "true") {
            runtime_wait_for_stable_target(
                &session, &instance, &evaluator, &target, timeout, poll, &rule,
            )
        } else {
            Err(CliError::usage(
                "wait requires --page <page> or --stable <target>",
            ))
        }
    })();
    let result = result
        .map(|mut payload| {
            payload["instance"] = json!(instance);
            payload["arbitration"] = runtime_scheduler_projection(false);
            payload
        })
        // #479 TPL-LIVE: the answer names the allowance above 0 it was judged under.
        .and_then(|payload| super::readonly_cli::with_template_allowance(payload, live_allowance));
    finish_runtime_debug_result(&session, RuntimeDebugOperation::Wait, flags, result)
}

struct RuntimeNavigationContext<'a> {
    session: &'a RuntimeDebugSession,
    instance: &'a str,
    evaluator: &'a RecognitionEvaluator,
    detector: &'a PageDetector,
    destructive_clicks: &'a [DestructiveClick],
    allow_destructive: bool,
    step_timeout: Duration,
    poll: Duration,
    /// Workflow #406 T4: how each pressed box's point is drawn; `None` presses its centre.
    draw: Option<DriveDraw>,
    /// Workflow #392 DA-2b-C1b: the instance's own display layout rule every frame set of the route
    /// is judged under ([`on_package_base`]). Workflow #392: or the Runtime's answer for it.
    rule: &'a live_rule::FrameRule,
}

fn execute_runtime_navigation_route(
    ctx: &RuntimeNavigationContext<'_>,
    start_page: String,
    route: Vec<NavigationEdge>,
) -> CliOutcome<(Vec<Value>, String)> {
    let mut executed = Vec::new();
    let mut current_page = start_page;
    for (press, edge) in (0_u32..).zip(route) {
        if current_page != edge.from_page {
            return Err(CliError::safety_blocked(
                "navigation_page_drift",
                format!(
                    "navigation expected current page '{}' but last page was '{}'",
                    edge.from_page, current_page
                ),
                &["page_guard"],
            ));
        }
        // #411 Lab L5c: the guard is decided on the frame set the package's target consensus
        // needs; the input names its current frame.
        let guard_scene =
            load_runtime_lab2_frames(ctx.session, ctx.instance, ctx.evaluator, ctx.rule)?;
        let guard_frames = guard_scene.frames();
        let guard_page = detect_current_page_over(ctx.evaluator, ctx.detector, &guard_frames)?;
        if !guard_page.matched || guard_page.page != edge.from_page {
            return Err(CliError::safety_blocked(
                "navigation_page_drift",
                format!(
                    "navigation edge '{}' expected '{}' but Runtime observed '{}'",
                    edge.id, edge.from_page, guard_page.page
                ),
                &["page_guard"],
            ));
        }
        let (input, recognition) =
            resolve_runtime_navigation_edge_input(ctx.evaluator, &guard_frames, &edge)?;
        // Workflow #406 T4 (plan Q20): with a seed, the point of each box the route presses is
        // drawn, the edge's place in the route and its id naming the press.
        let (input, sampling) = match &ctx.draw {
            Some(draw) => {
                let (drawn, sampling) = drawn_semantic_input(&input, draw, press, &edge.id)?;
                (drawn, Some(sampling))
            }
            None => (input, None),
        };
        if !ctx.allow_destructive {
            // Workflow #373 NAV-5 (wave-17 ruling 21): a destructive page operation whose click
            // follows a target covers the box its target matches on the guard frame.
            let frame_regions = destructive_frame_regions_over(
                ctx.evaluator,
                &guard_frames,
                &edge.from_page,
                ctx.destructive_clicks,
            )?;
            reject_destructive_overlap_on_frame(
                &edge,
                &input,
                ctx.destructive_clicks,
                &frame_regions,
            )?;
        }
        // Workflow #392 DA-5ab: the route's input is in the package's base; on a display of
        // another size it leaves under the guard frame's map, or nothing is sent.
        let runtime_action = sent_on_scene(
            &guard_scene,
            runtime_input_action(&input)?,
            &semantic_boxes(&input),
        )?;
        // #411 Lab L3: the input names the frame its guard was decided on, which a Nemu-input
        // instance requires (as online `do` passes its before frame).
        let action_id = execute_runtime_debug_input(
            ctx.session,
            ctx.instance,
            runtime_action,
            guard_scene.input_frame,
        )?;
        let arrived = poll_for_runtime_page(
            ctx.session,
            ctx.instance,
            ctx.evaluator,
            ctx.detector,
            &edge.to_page,
            WaitTiming {
                timeout: ctx.step_timeout,
                poll: ctx.poll,
            },
            ctx.rule,
        )?;
        if !arrived.matched {
            return Err(CliError::safety_blocked(
                "navigation_arrival_failed",
                format!(
                    "navigation edge '{}' did not arrive at '{}'; last page '{}'",
                    edge.id, edge.to_page, arrived.page
                ),
                &["arrival_page"],
            )
            .with_details(json!({
                "error": "navigation_arrival_failed",
                "state": arrived.page,
                "hint": "inspect-runtime-captures-and-navigation-resource"
            })));
        }
        current_page = arrived.page.clone();
        let mut step = json!({
            "edge": navigation_edge_json(&edge),
            "resolved_input": semantic_input_json(&input),
            "recognition": recognition,
            "action_id": action_id,
            "device": {
                "executed": true,
                "backend": "runtime_proxy",
                "authority": "runtime_execution_kernel"
            },
            "arrived": page_detection_json(&arrived)
        });
        if let Some(sampling) = sampling {
            step["sampling"] = json!(sampling);
        }
        executed.push(step);
    }
    Ok((executed, current_page))
}

/// #411 Lab L5c: an edge that follows a target evaluates it over the guard's frame set `frames`
/// (oldest first, the last the current frame), its box the current frame's.
fn resolve_runtime_navigation_edge_input(
    evaluator: &RecognitionEvaluator,
    frames: &[&Scene],
    edge: &NavigationEdge,
) -> CliOutcome<(SemanticInput, Value)> {
    let (target_id, offset) = match &edge.input {
        SemanticInput::TargetCenter { target_id } => (target_id, None),
        SemanticInput::TargetOffset { target_id, offset } => (target_id, Some(*offset)),
        _ => return Ok((edge.input.clone(), Value::Null)),
    };
    let evaluation = evaluate_target_over(evaluator, frames, target_id)?;
    if !evaluation.passed {
        return Err(CliError::safety_blocked(
            "navigation_target_not_visible",
            format!(
                "navigation edge '{}' target '{}' did not pass recognition: {}",
                edge.id, target_id, evaluation.message
            ),
            &["visible_target", "navigation"],
        ));
    }
    let rect = match offset {
        Some(offset) => target_offset_rect(&evaluation, offset)?,
        None => target_evaluation_rect(&evaluation)?,
    };
    Ok((
        SemanticInput::Tap {
            rect,
            point: rect_center(rect)?,
        },
        json!({
            "target_id": target_id,
            "evaluation": target_eval_json(&evaluation)
        }),
    ))
}

/// #411 Lab L3: a route presses its edge as the kernel presses a pack's click: a long press (the
/// reader's drag that does not move, [`SemanticInput::long_press`]) is a long tap at its point over
/// its duration, every other drag one swipe.
fn runtime_input_action(input: &SemanticInput) -> CliOutcome<InputAction> {
    if let Some((point, duration_ms)) = input.long_press() {
        return Ok(InputAction::LongTap {
            x: point.x,
            y: point.y,
            duration_ms,
        });
    }
    match input {
        SemanticInput::Tap { point, .. } => Ok(InputAction::Tap {
            x: point.x,
            y: point.y,
        }),
        SemanticInput::Drag {
            from,
            to,
            duration_ms,
            ..
        } => Ok(InputAction::Swipe {
            x1: from.x,
            y1: from.y,
            x2: to.x,
            y2: to.y,
            duration_ms: *duration_ms,
        }),
        SemanticInput::TargetCenter { .. } | SemanticInput::TargetOffset { .. } => Err(
            CliError::device("Runtime navigation target was not resolved before input"),
        ),
    }
}

fn poll_for_runtime_page(
    session: &RuntimeDebugSession,
    instance: &str,
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    page_id: &str,
    WaitTiming { timeout, poll }: WaitTiming,
    rule: &live_rule::FrameRule,
) -> CliOutcome<PageDetectionOutcome> {
    let started = Instant::now();
    loop {
        if !poll.is_zero() {
            thread::sleep(poll.min(timeout.saturating_sub(started.elapsed())));
        }
        // #411 Lab L5c: each poll takes one frame set.
        let scene = load_runtime_lab2_frames(session, instance, evaluator, rule)?;
        let outcome = detect_current_page_over(evaluator, detector, &scene.frames())?;
        if outcome.matched && outcome.page == page_id {
            return Ok(outcome);
        }
        if started.elapsed() >= timeout {
            return Ok(outcome);
        }
    }
}

fn runtime_wait_for_page(
    session: &RuntimeDebugSession,
    instance: &str,
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    page: &str,
    WaitTiming { timeout, poll }: WaitTiming,
    rule: &live_rule::FrameRule,
) -> CliOutcome<Value> {
    let started = Instant::now();
    loop {
        // #411 Lab L5c: each poll takes one frame set.
        let scene = load_runtime_lab2_frames(session, instance, evaluator, rule)?;
        let outcome = detect_current_page_over(evaluator, detector, &scene.frames())?;
        if outcome.matched && outcome.page == page {
            let mut payload = json!({
                "req_id": session.correlation_id(),
                "wf_id": session.correlation_id(),
                "state": "arrived",
                "page": outcome.page,
                "matched": true,
                "elapsed_ms": started.elapsed().as_millis() as u64,
                "frame_age_ms": scene.frame_age_ms,
                "backend": scene.backend
            });
            attach_reduced_coordinates(&mut payload, &scene);
            return Ok(payload);
        }
        if started.elapsed() >= timeout {
            return Err(CliError::safety_blocked(
                "wait_timeout",
                format!("wait timed out before page '{page}' became current"),
                &["page_wait"],
            )
            .with_details(json!({
                "error": "transient",
                "state": outcome.page,
                "hint": "retry-or-observe-current-page"
            })));
        }
        thread::sleep(poll.min(timeout.saturating_sub(started.elapsed())));
    }
}

fn runtime_wait_for_stable_target(
    session: &RuntimeDebugSession,
    instance: &str,
    evaluator: &RecognitionEvaluator,
    target: &str,
    timeout: Duration,
    poll: Duration,
    rule: &live_rule::FrameRule,
) -> CliOutcome<Value> {
    guard_stable_target(evaluator, target)?;
    let started = Instant::now();
    // #411 Lab L5c: the baseline and each poll take one frame set.
    let first = load_runtime_lab2_frames(session, instance, evaluator, rule)?;
    let mut previous = evaluate_target_over(evaluator, &first.frames(), target)?;
    if !previous.passed {
        return Err(CliError::safety_blocked(
            "stable_target_not_visible",
            format!("stable target '{target}' did not pass baseline guard"),
            &["stable_target"],
        )
        .with_details(json!({
            "error": "resource_drift",
            "state": "unstable",
            "hint": "observe-current-page-and-refresh-stable-target",
            "suspicion": guard_reject_suspicion(target, &previous.message)
        })));
    }
    loop {
        let next_scene = load_runtime_lab2_frames(session, instance, evaluator, rule)?;
        let current = evaluate_target_over(evaluator, &next_scene.frames(), target)?;
        if actingcommand_lab::target_evaluations_stable_for_wait(&previous, &current) {
            let mut payload = json!({
                "req_id": session.correlation_id(),
                "wf_id": session.correlation_id(),
                "state": "stable",
                "target": target,
                "elapsed_ms": started.elapsed().as_millis() as u64,
                "frame_age_ms": next_scene.frame_age_ms,
                "backend": next_scene.backend,
                "evaluation": target_eval_json(&current)
            });
            attach_reduced_coordinates(&mut payload, &next_scene);
            return Ok(payload);
        }
        if started.elapsed() >= timeout {
            return Err(CliError::safety_blocked(
                "wait_timeout",
                format!("wait timed out before target '{target}' became stable"),
                &["stable_target"],
            )
            .with_details(json!({
                "error": "transient",
                "state": "unstable",
                "hint": "retry-or-inspect-runtime-capture"
            })));
        }
        previous = current;
        thread::sleep(poll.min(timeout.saturating_sub(started.elapsed())));
    }
}

fn begin_runtime_debug_session() -> CliOutcome<RuntimeDebugSession> {
    RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .and_then(|client| client.begin_debug_session())
        .map_err(|error| CliError::device(error.to_string()))
}

/// #411 Lab L5c: the frames a `--capture` client form (`do --capture --dry-run`, `ensure
/// --capture` and `wait --capture`, each of their observations and wait polls) decides on, as
/// the offline frame set of #411 Lab B-2: the frames the package's target consensus needs
/// (`target_sample_frames()`, as the kernel's `observation_frame_plan` takes them; one frame
/// without target consensus), raw Runtime captures `target_sample_interval_ms()` apart
/// (unscaled, coordinator decision Q2), oldest first, the last the current frame. Workflow #392
/// DA-2b-C1b: judged under `rule`, the instance's own display layout rule ([`on_package_base`]);
/// Workflow #392: or by the Runtime's answer for the frame.
fn load_runtime_lab2_frames(
    session: &RuntimeDebugSession,
    instance: &str,
    evaluator: &RecognitionEvaluator,
    rule: &live_rule::FrameRule,
) -> CliOutcome<Lab2Scene> {
    let plan = ObservationFramePlan::new(
        evaluator.target_sample_frames(),
        evaluator.target_sample_interval_ms(),
    )
    .ok_or_else(|| CliError::package_invalid("target consensus frame count out of range"))?;
    let captured = capture_runtime_frame_set(session, instance, plan, &mut thread::sleep)?;
    on_package_base(captured, evaluator, rule)
}

/// Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): a `--capture` client form's
/// frame set on its package's base, as the Runtime brings a Lab operation's frames there: each
/// frame by the frame gate's own map and resample (`lab_scene_on_base`). On a display of the
/// base's size the set is as it was; otherwise every frame is reduced and the device size is kept
/// (`reduced_from`) for the form's input ([`sent_on_scene`]). A display the map cannot take is
/// refused with the run's code for it and its values in `details`, before anything is decided.
/// Workflow #392 DA-2b-C1b ("On a translation"): with `rule`, the instance's own display layout
/// rule in effect, the frame is first judged under it (`actingcommand_lab::client_frame_under_rule`):
/// under the identity and a pure scale the set is taken as above; a translation, a rule on the safe
/// area or a frame the rule's map refuses is refused before anything is decided or sent
/// ([`refused_under_rule`]). Workflow #392 (the coordinator's rulings of 12-05, item 5, and of
/// 12-06): of a Runtime that declares `runtime-client` 22 or later the frame is judged by the
/// Runtime's own answer for it instead (`live_rule::FrameRule::judge`), the same way.
fn on_package_base(
    mut loaded: Lab2Scene,
    evaluator: &RecognitionEvaluator,
    rule: &live_rule::FrameRule,
) -> CliOutcome<Lab2Scene> {
    let Some(space) = evaluator.pack().coordinate_space else {
        return Ok(loaded);
    };
    let base = (space.width, space.height);
    let device = (loaded.scene.width(), loaded.scene.height());
    rule.judge(
        base,
        device,
        loaded.input_frame.as_ref().map(|frame| frame.frame_id),
    )?;
    if device == base {
        return Ok(loaded);
    }
    let reduce = |scene: &Scene| -> CliOutcome<Scene> {
        match actingcommand_lab::lab_scene_on_base(base, scene) {
            Ok(Some(reduced)) => Ok(reduced.scene),
            Ok(None) => Ok(scene.clone()),
            Err(error) => Err(CliError::new(
                ErrorKind::DeviceInstance,
                error.code().as_str(),
                format!(
                    "the Runtime's frame of {}x{} does not map onto the package's base of {}x{}",
                    device.0, device.1, base.0, base.1
                ),
                &["device"],
            )
            .with_details(Value::Object(error.outcome().values().clone()))),
        }
    };
    loaded.scene = reduce(&loaded.scene)?;
    loaded.samples = loaded
        .samples
        .iter()
        .map(reduce)
        .collect::<CliOutcome<Vec<_>>>()?;
    loaded.reduced_from = Some(device);
    Ok(loaded)
}

/// Workflow #392 DA-2b-C1b (`contracts/display-adapter.md` section 11, "On a translation"): the
/// refusal of a `--capture` client form whose Runtime frame of `device` size the instance's own
/// display layout rule does not let it evaluate on the package's base `base` itself: the outcome's
/// code (`display_map_unresolved`) with its values in `details` (`display_problem`
/// `translation_unsupported` on a translation, `safe_area_unavailable` for a rule on the safe area,
/// else the gate's own word, the stage and both sizes); the text names the forms the Runtime
/// evaluates under the rule. Nothing was decided or sent.
fn refused_under_rule(
    refused: &actingcommand_contract::outcome::Outcome,
    base: (u32, u32),
    device: (u32, u32),
) -> CliError {
    CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the instance's display layout rule does not let this form evaluate the Runtime's frame \
             of {}x{} on the package's base of {}x{} on the Lab's side (its display_problem is in \
             details); nothing was decided or sent. observe --capture and do --capture with an \
             element id are evaluated in the Runtime, under the rule",
            device.0, device.1, base.0, base.1
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone()))
}

/// Workflow #392 DA-5ab: `frame_coordinates` of a `--capture` client form's frame set: its
/// package's base, reduced from the device's size on a display of another size.
fn scene_coordinates(scene: &Lab2Scene) -> Value {
    let base = (scene.scene.width(), scene.scene.height());
    frame::observed_coordinates(base, scene.reduced_from.unwrap_or(base))
}

/// Workflow #392 DA-5ab: the input a `--capture` client form sends for `action`, made in its
/// package's base on `scene`'s frame set and drawn in `boxes` (base pixels): `action` itself on a
/// display of the base's size; otherwise under the frame's map through the run's own exit
/// (`DisplayMap::send_input`), or refused with the run's code for it and its values in `details`,
/// and nothing is sent.
fn sent_on_scene(
    scene: &Lab2Scene,
    action: InputAction,
    boxes: &[actingcommand_lab::DisplayRect],
) -> CliOutcome<InputAction> {
    let Some(device) = scene.reduced_from else {
        return Ok(action);
    };
    let base = (scene.scene.width(), scene.scene.height());
    let refused = |outcome: actingcommand_contract::outcome::Outcome| {
        CliError::new(
            ErrorKind::DeviceInstance,
            outcome.code().as_str().to_owned(),
            format!(
                "the input does not leave for the device of {}x{} under the map of the \
                 package's base of {}x{}; nothing was sent",
                device.0, device.1, base.0, base.1
            ),
            &["device"],
        )
        .with_details(Value::Object(outcome.values().clone()))
    };
    let map = actingcommand_lab::lab_display_map(base, device)
        .map_err(|error| refused(error.outcome()))?;
    map.send_input(
        &action,
        boxes,
        scene.input_frame.as_ref().and_then(|frame| {
            actingcommand_contract::CaptureExtent::new(frame.width, frame.height)
        }),
    )
    .map_err(|error| match error {
        actingcommand_lab::InputSendError::Unresolved(refusal) => refused(refusal.outcome()),
        actingcommand_lab::InputSendError::Stale(stale) => refused(stale.outcome()),
        actingcommand_lab::InputSendError::OutOfBounds => CliError::device(format!(
            "a point of the input lies outside the device frame of {}x{}; nothing was sent",
            device.0, device.1
        )),
    })
}

/// Workflow #392 DA-5ab: the boxes (base pixels) a semantic input was drawn in: a tap's one, a
/// drag's press and end.
fn semantic_boxes(input: &SemanticInput) -> Vec<actingcommand_lab::DisplayRect> {
    match input {
        SemanticInput::Tap { rect, .. } => vec![pack_box(*rect)],
        SemanticInput::Drag {
            from_rect, to_rect, ..
        } => vec![pack_box(*from_rect), pack_box(*to_rect)],
        SemanticInput::TargetCenter { .. } | SemanticInput::TargetOffset { .. } => Vec::new(),
    }
}

/// A package rectangle as the display adapter's box.
fn pack_box(rect: PackRect) -> actingcommand_lab::DisplayRect {
    actingcommand_lab::DisplayRect::new(
        i64::from(rect.x),
        i64::from(rect.y),
        i64::from(rect.width),
        i64::from(rect.height),
    )
}

/// #411 Lab L5c: `plan`'s frames, each a read-only Runtime capture of its own, `pause` waiting
/// the plan's interval between two captures; one frame is the single capture of before, unchanged.
/// The client holds no lease across the captures, so it checks, as the Runtime checks a keyless
/// observation transaction (#411 Lab L5a), that no input reached the instance between the first
/// capture and the last ([`refuse_interrupted_frames`]); frames of different sizes are refused as
/// offline `--scene` frames are ([`refuse_frames_of_other_sizes`]). Nothing is decided on a
/// refused set. The gate test presses the instance in `pause`.
pub(super) fn capture_runtime_frame_set(
    session: &RuntimeDebugSession,
    instance: &str,
    plan: ObservationFramePlan,
    pause: &mut dyn FnMut(Duration),
) -> CliOutcome<Lab2Scene> {
    let (mut current, first) = load_runtime_lab2_scene(session, instance)?;
    if plan.frames() == 1 {
        return Ok(current);
    }
    let mut samples = Vec::with_capacity(plan.frames() - 1);
    let mut last = None;
    for _ in 1..plan.frames() {
        pause(Duration::from_millis(plan.interval_ms()));
        let (next, receipt) = load_runtime_lab2_scene(session, instance)?;
        samples.push(std::mem::replace(&mut current, next).scene);
        last = Some(receipt);
    }
    let last = last.ok_or_else(|| CliError::device("Runtime frame set has no last capture"))?;
    refuse_interrupted_frames(session, &first, &last)?;
    refuse_frames_of_other_sizes(&samples, &current.scene)?;
    current.samples = samples;
    Ok(current)
}

/// #411 Lab L5c: the check of #411 Lab L5a (`check_observation_sample_inputs`) through the
/// client's event query: one query finds the first capture's `capture.requested` event (its
/// sequence and instance), a second one, limited to one event, an `input.intent` on that instance
/// from it to the last capture's terminal event. One found: the frames straddle an input and are
/// not one screen, and the form fails with `observation_samples_interrupted` (`device_error`,
/// exit 4, `details.error`), as a keyless `observe --capture` fails.
fn refuse_interrupted_frames(
    session: &RuntimeDebugSession,
    first: &RuntimeReceipt,
    last: &RuntimeReceipt,
) -> CliOutcome<()> {
    let page = RuntimeEventQueryPageRequest::new(1, None)
        .map_err(|error| CliError::device(error.to_string()))?;
    let requested = session
        .query_event_page(
            EventQuery {
                request_id: Some(first.request_id()),
                event_type: Some(EventType::CaptureRequested),
                ..EventQuery::default()
            },
            ProjectionProfile::Lab,
            page.clone(),
        )
        .map_err(|error| CliError::device(format!("Runtime input check failed: {error}")))?;
    let Some(requested) = requested.events().first() else {
        return Err(CliError::device(
            "Runtime ledger holds no capture request of the frame set's first capture",
        ));
    };
    let (Some(instance_id), Some(terminal)) = (requested.links.instance_id(), last.terminal())
    else {
        return Err(CliError::device(
            "Runtime capture records name no instance or no terminal event",
        ));
    };
    let inputs = session
        .query_event_page(
            EventQuery {
                event_type: Some(EventType::InputIntent),
                instance_id: Some(*instance_id),
                from_sequence: Some(requested.sequence),
                to_sequence: Some(terminal.sequence),
                ..EventQuery::default()
            },
            ProjectionProfile::Lab,
            page,
        )
        .map_err(|error| CliError::device(format!("Runtime input check failed: {error}")))?;
    if inputs.events().is_empty() {
        return Ok(());
    }
    Err(CliError::device(
        "an input reached the instance between the first and the last capture; the frames are not one screen",
    )
    .with_details(json!({
        "error": "observation_samples_interrupted",
        "state": "failed",
        "hint": "pause-instance-scheduling-or-wait-until-idle-then-retry"
    })))
}

/// #411 Lab L5c: a frame set shows one screen: the first earlier frame whose size differs from
/// the current frame's is refused with `validation_failed` (exit 2) as an offline `--scene` frame
/// is (#411 Lab B-2 R3), `argument_problem` `unusable` with its `index` (0 the oldest), naming
/// `--capture`, which took it.
fn refuse_frames_of_other_sizes(samples: &[Scene], current: &Scene) -> CliOutcome<()> {
    let Some(index) = samples
        .iter()
        .position(|scene| scene.width() != current.width() || scene.height() != current.height())
    else {
        return Ok(());
    };
    let scene = &samples[index];
    Err(CliError::usage(format!(
        "Runtime capture {index} is {}x{} and the current frame {}x{}; the frames of a set show one screen",
        scene.width(),
        scene.height(),
        current.width(),
        current.height()
    ))
    .with_details(json!({
        "argument": "--capture",
        "argument_problem": "unusable",
        "index": index
    })))
}

/// One read-only Runtime capture and the receipt of its request (#411 Lab L5c: the frame set's
/// input check reads its request and terminal event).
fn load_runtime_lab2_scene(
    session: &RuntimeDebugSession,
    instance: &str,
) -> CliOutcome<(Lab2Scene, RuntimeReceipt)> {
    let receipt = session
        .observe_readonly(instance)
        .map_err(|error| CliError::device(error.to_string()))?;
    let observation = match receipt.result() {
        Some(RuntimeResult::ReadonlyObservationCompleted { observation }) => observation,
        _ => {
            return Err(CliError::device(
                "Runtime returned an invalid debug observation",
            ));
        }
    };
    let frame =
        runtime_capture_backend::frame_from_observation(&runtime_state_root()?, observation)
            .map_err(|error| CliError::device(error.to_string()))?;
    let frame_age_ms = system_time_age_ms(frame.captured_at);
    let backend = frame.backend_name.as_str().to_string();
    let png = frame.original_png.clone();
    let scene = scene_from_frame(&frame)?;
    // #411 Lab L3: the frame reference the Runtime committed for this observation, as the host
    // names an online `do`'s before frame (#463 S1-1 fix round 2: the one function the device
    // commands' `--record` builds theirs with).
    let input_frame = runtime_capture_backend::input_frame_reference(observation);
    let loaded = Lab2Scene {
        scene,
        samples: Vec::new(),
        backend,
        source: json!({
            "kind": "runtime_observation",
            "artifact": observation.artifact(),
            "authority": "runtime_artifact_store"
        }),
        frame_age_ms,
        png,
        input_frame,
        reduced_from: None,
    };
    Ok((loaded, receipt))
}

/// #411 Lab L3: `frame` is the Runtime frame the input was planned on (the capture its guard
/// used); the Runtime resolves it before it presses, and a Nemu-input instance requires it.
fn execute_runtime_debug_input(
    session: &RuntimeDebugSession,
    instance: &str,
    action: InputAction,
    frame: Option<InputFrameReference>,
) -> CliOutcome<actingcommand_contract::ActionId> {
    let token = session
        .acquire_lease(instance)
        .map_err(|error| CliError::device(error.to_string()))?;
    let input = session.input_with_frame(&token, action, frame);
    let release = session.release_lease(&token);
    match (input, release) {
        (Ok(receipt), Ok(())) => match receipt.result() {
            Some(actingcommand_contract::RuntimeResult::InputCommitted { action_id }) => {
                Ok(*action_id)
            }
            _ => Err(CliError::device(
                "Runtime input receipt has no committed action",
            )),
        },
        (Err(primary), Ok(())) => Err(CliError::device(primary.to_string())),
        (Ok(_), Err(release)) => Err(CliError::device(format!(
            "Runtime input committed but lease release failed: {release}"
        ))),
        (Err(primary), Err(release)) => Err(CliError::device(format!(
            "Runtime input failed: {primary}; lease cleanup also failed: {release}"
        ))),
    }
}

fn finish_runtime_debug_result(
    session: &RuntimeDebugSession,
    operation: RuntimeDebugOperation,
    flags: &FlagArgs,
    result: CliOutcome<Value>,
) -> CliOutcome<Value> {
    let terminal = match &result {
        Ok(payload) => RuntimeDebugEvent::completed(
            operation,
            if payload.get("executed").and_then(Value::as_bool) == Some(true) {
                EffectDisposition::Performed
            } else {
                EffectDisposition::NotPerformed
            },
        ),
        // LAB-OBS-1 (register §1.228): the terminal names the code the command failed with.
        Err(error) => RuntimeDebugEvent::rejected(
            operation,
            match operation {
                RuntimeDebugOperation::Do | RuntimeDebugOperation::Ensure => {
                    EffectDisposition::Indeterminate
                }
                _ => EffectDisposition::NotPerformed,
            },
            actingcommand_contract::outcome::Outcome::relayed(&error.code)
                .code()
                .clone(),
        ),
    };
    if let Err(ledger_error) = session.record_event(terminal) {
        return Err(match result {
            Ok(_) => CliError::device(format!(
                "Runtime terminal ledger append failed: {ledger_error}"
            )),
            Err(error) => CliError::device(format!(
                "{}; Runtime terminal ledger append also failed: {ledger_error}",
                error.message
            )),
        });
    }
    let events = session
        .query_events(ProjectionProfile::Lab)
        .map_err(|error| CliError::device(format!("Runtime debug projection failed: {error}")))?;
    let ledger = json!({
        "authority": "runtime_global_ledger",
        "correlation_id": session.correlation_id(),
        "event_count": events.len(),
        "events": events
    });
    match result {
        Ok(mut payload) => {
            payload["ledger"] = ledger.clone();
            payload["projection_source"] = json!({
                "kind": "runtime_global_ledger",
                "correlation_id": session.correlation_id(),
                "profile": "lab"
            });
            project_lab2_payload(&payload, flags)
        }
        Err(error) => {
            let mut details = error.details.clone().unwrap_or_else(|| {
                json!({
                    "error": error.code,
                    "state": "failed",
                    "hint": "inspect-runtime-ledger"
                })
            });
            details["ledger"] = ledger;
            details["projection_source"] = json!({
                "kind": "runtime_global_ledger",
                "correlation_id": session.correlation_id(),
                "profile": "lab"
            });
            Err(error.with_details(details))
        }
    }
}

fn start_runtime_debug_operation(
    session: &RuntimeDebugSession,
    operation: RuntimeDebugOperation,
) -> CliOutcome<()> {
    session
        .record_event(RuntimeDebugEvent::requested(operation))
        .map(|_| ())
        .map_err(|error| CliError::device(format!("Runtime debug request append failed: {error}")))
}

fn runtime_scheduler_projection(write_requested: bool) -> Value {
    json!({
        "authority": "runtime_scheduler",
        "decision": if write_requested { "lease_acquired_and_released" } else { "readonly" },
        "local_arbitrator": false
    })
}

fn isolated_offline_projection() -> Value {
    json!({
        "authority": "isolated_offline",
        "decision": "not_applicable",
        "persistent_state": false
    })
}

fn isolated_offline_error_details(
    req_id: &str,
    error: &str,
    state: impl Into<String>,
    hint: &str,
    suspicion: Option<Value>,
) -> CliOutcome<Value> {
    let mut details = json!({
        "req_id": req_id,
        "error": error,
        "state": state.into(),
        "hint": hint,
        "authority": "isolated_offline"
    });
    if let Some(suspicion) = suspicion {
        details["suspicion"] = suspicion;
    }
    Ok(details)
}

// #411 Lab L1 (G7; coordinator decision 11 of 2026-10-19): every path of `observe`, `do`,
// `ensure` and `wait` names the flags it reads, and a flag the chosen path does not read is
// refused before anything is loaded, captured or pressed, never accepted and ignored
// (contained-lab-operation.md, actinglab-capabilities.md). Global options (`--instance`,
// `--dry-run`, `--verbose`, ...) are taken before the verb sees its flags.

/// One path of a Lab2 verb: its name in the refusal and the flags it reads besides
/// `LAB2_EVERY_PATH_READS`. A flag a path reads only to refuse it with its own message (`--scene`
/// with `--capture`, `--preview` or `--after-page` without an online action) counts as read.
struct Lab2Path {
    name: &'static str,
    reads: &'static [&'static str],
    /// #411 Lab B-2: the options the path takes more than once (`--scene`, 1 to 5 frames, on
    /// the offline paths); every other option is taken once (R7).
    repeats: &'static [&'static str],
}

/// The flags every path of the four verbs reads: the instance and the answer's projection.
const LAB2_EVERY_PATH_READS: [&str; 4] = ["--instance", "--fields", "--pretty", "--verbose"];

/// Workflow #434 LAB-5B2: the flags of `observe`, `do`, `ensure` and `wait` that take no value
/// (read with `FlagArgs::bool`); a verb's paths read some of them. Workflow #434 LAB-5B4: nor do
/// they take one from the next word, but `true` or `false` (`FlagArgs::parse_switches`); the
/// register reads them (`cli_module::own_flags`). Workflow #428 LAB-OCR-DL: the switch that raises
/// the OCR inference deadline, which only the `--scene` paths read; since 0.12.199 the one of the
/// second comparison (`offline_rule::smoothed_retry`), the same. #517 BRIEF: the short line of
/// `observe --capture`, which only that path reads.
pub(crate) const LAB2_SWITCHES: [&str; 11] = [
    "--capture",
    "--dry-run",
    "--allow-destructive",
    "--destructive",
    "--record",
    "--preview",
    "--pretty",
    "--verbose",
    super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
    super::offline_rule::SMOOTHED_RETRY_FLAG,
    brief::BRIEF_FLAG,
];

/// Workflow #434 LAB-5B4: the positionals each of the four verbs reads (as
/// `flag_args::reads::FlagReads::positionals` names them): `observe` none, `do` its target, `ensure`
/// and `wait` their page; one more is refused (`FlagArgs::refuse_unread_positionals`).
pub(crate) const OBSERVE_POSITIONALS: [&str; 0] = [];
pub(crate) const DO_POSITIONALS: [&str; 1] = ["<target>"];
pub(crate) const ENSURE_POSITIONALS: [&str; 1] = ["<page>"];
pub(crate) const WAIT_POSITIONALS: [&str; 1] = ["<page>"];

/// What is wrong with a refused flag, spelled as the `argument_problem` values of MCP's
/// `arguments_invalid`.
#[derive(Clone, Copy)]
enum UnreadFlag {
    /// No path of the verb reads it.
    Unknown,
    /// Another path of the verb reads it, not the chosen one.
    Conflicting,
}

impl UnreadFlag {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Conflicting => "conflicting",
        }
    }
}

/// Workflow #428 LAB-OCR-DL: each `--scene` path of the four verbs reads the switch that raises the
/// OCR inference deadline of its evaluation; no `--capture` path does. #479 TPL-OFFLINE: so with
/// the template allowance of the instance whose saved frame it reads; a `--capture` path refuses
/// it (`conflicting`). Workflow #392 V5b: and so with that instance's template variants. Since
/// 0.12.199: and so with the switch of the second comparison; a `--capture` path takes the Runtime's
/// own (`session_backend::instance_live_settings`).
const OBSERVE_SCENE: Lab2Path = Lab2Path {
    name: "observe --scene",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--targets",
        "--with-frame",
        "--preview",
        "--test-capture-delay-ms",
        super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
        super::readonly_cli::TEMPLATE_ALLOWANCE_FLAG,
        super::offline_variants::TEMPLATE_VARIANTS_FLAG,
        super::offline_rule::SMOOTHED_RETRY_FLAG,
    ],
    repeats: &["--scene"],
};
/// #517 BRIEF: with `--brief`, the short line (`brief`).
const OBSERVE_CAPTURE: Lab2Path = Lab2Path {
    name: "observe --capture",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--targets",
        "--with-frame",
        "--preview",
        "--record",
        brief::BRIEF_FLAG,
    ],
    repeats: &[],
};
const OBSERVE_PATHS: [&Lab2Path; 2] = [&OBSERVE_SCENE, &OBSERVE_CAPTURE];

const DO_SCENE: Lab2Path = Lab2Path {
    name: "do --scene",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--dry-run",
        "--target",
        "--allow-destructive",
        "--destructive",
        "--test-capture-delay-ms",
        "--preview",
        "--after-page",
        "--after-timeout-ms",
        "--seed",
        super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
        super::readonly_cli::TEMPLATE_ALLOWANCE_FLAG,
        super::offline_variants::TEMPLATE_VARIANTS_FLAG,
        super::offline_rule::SMOOTHED_RETRY_FLAG,
    ],
    repeats: &["--scene"],
};
const DO_CAPTURE_DRY_RUN: Lab2Path = Lab2Path {
    name: "do --capture --dry-run",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--dry-run",
        "--target",
        "--allow-destructive",
        "--destructive",
        "--preview",
        "--after-page",
        "--after-timeout-ms",
        "--seed",
    ],
    repeats: &[],
};
/// Online `do --capture`: the element or coordinates, the hints, the arrival condition, the
/// recording and the preview (contained-lab-operation.md); the destructive guard flags are read
/// only by offline and dry-run planning. #463 L1: with `--record`, the one-call form's mark request
/// and next frame (`lab-recording.md`, "One call per step").
const DO_CAPTURE: Lab2Path = Lab2Path {
    name: "do --capture",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--tap",
        "--swipe",
        "--projection-sequence",
        "--projection-hash",
        "--after-page",
        "--after-timeout-ms",
        "--record",
        "--tap-rect",
        "--preview",
        "--seed",
        "--mark-request",
        "--mark-request-json",
        "--next-frame-after-ms",
        "--next-frame-out",
    ],
    repeats: &[],
};
/// LR-10 (#412 Lab B-3 S2, design §1.2): online `do --operation`, an operation the package
/// declares, run as the Runtime runs it: its package, `--seed` for attempt 1's draw and the
/// preview. An element, `--tap`, `--swipe`, the arrival condition, the recording, the hints,
/// `--dry-run` and `--scene` belong to other paths and are refused as `conflicting`.
const DO_OPERATION: Lab2Path = Lab2Path {
    name: "do --operation",
    reads: &[
        "--operation",
        "--capture",
        "--package",
        "--zip",
        "--seed",
        "--preview",
    ],
    repeats: &[],
};
const DO_PATHS: [&Lab2Path; 4] = [&DO_SCENE, &DO_CAPTURE_DRY_RUN, &DO_CAPTURE, &DO_OPERATION];

const ENSURE_SCENE: Lab2Path = Lab2Path {
    name: "ensure --scene",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--dry-run",
        "--to",
        "--page",
        "--allow-destructive",
        "--test-capture-delay-ms",
        super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
        super::readonly_cli::TEMPLATE_ALLOWANCE_FLAG,
        super::offline_variants::TEMPLATE_VARIANTS_FLAG,
        super::offline_rule::SMOOTHED_RETRY_FLAG,
    ],
    repeats: &["--scene"],
};
const ENSURE_CAPTURE_DRY_RUN: Lab2Path = Lab2Path {
    name: "ensure --capture --dry-run",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--dry-run",
        "--to",
        "--page",
        "--allow-destructive",
    ],
    repeats: &[],
};
const ENSURE_CAPTURE: Lab2Path = Lab2Path {
    name: "ensure --capture",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--to",
        "--page",
        "--allow-destructive",
        "--step-timeout-ms",
        "--poll-ms",
        "--seed",
    ],
    repeats: &[],
};
const ENSURE_PATHS: [&Lab2Path; 3] = [&ENSURE_SCENE, &ENSURE_CAPTURE_DRY_RUN, &ENSURE_CAPTURE];

const WAIT_SCENE: Lab2Path = Lab2Path {
    name: "wait --scene",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--page",
        "--stable",
        "--timeout-ms",
        "--poll-ms",
        "--test-capture-delay-ms",
        super::offline_ocr::OCR_DEADLINE_MAX_FLAG,
        super::readonly_cli::TEMPLATE_ALLOWANCE_FLAG,
        super::offline_variants::TEMPLATE_VARIANTS_FLAG,
        super::offline_rule::SMOOTHED_RETRY_FLAG,
    ],
    repeats: &["--scene"],
};
const WAIT_CAPTURE: Lab2Path = Lab2Path {
    name: "wait --capture",
    reads: &[
        "--capture",
        "--scene",
        "--package",
        "--zip",
        "--page",
        "--stable",
        "--timeout-ms",
        "--poll-ms",
    ],
    repeats: &[],
};
const WAIT_PATHS: [&Lab2Path; 2] = [&WAIT_SCENE, &WAIT_CAPTURE];

impl Lab2Path {
    fn reads_flag(&self, flag: &str) -> bool {
        LAB2_EVERY_PATH_READS.contains(&flag) || self.reads.contains(&flag)
    }
}

/// Workflow #434 LAB-5B2: every flag some path of the verb `verb` (`observe`, `do`, `ensure` or
/// `wait`) reads, the flags every path reads first, each once: the union of the lists
/// `refuse_unread_flags` checks, which the verb's row is held equal to
/// (`cli_module::own_flags`). `None` for another word.
#[cfg(test)]
pub(crate) fn verb_reads(verb: &str) -> Option<Vec<&'static str>> {
    let paths: &[&Lab2Path] = match verb {
        "observe" => &OBSERVE_PATHS,
        "do" => &DO_PATHS,
        "ensure" => &ENSURE_PATHS,
        "wait" => &WAIT_PATHS,
        _ => return None,
    };
    let mut flags = LAB2_EVERY_PATH_READS.to_vec();
    for path in paths {
        for &flag in path.reads {
            if !flags.contains(&flag) {
                flags.push(flag);
            }
        }
    }
    Some(flags)
}

/// The path `do` takes: an operation the package declares with `--operation` (#412 Lab B-3
/// S2), online with `--capture` (planned with `--dry-run`), else offline.
fn do_path(flags: &FlagArgs, dry_run: bool) -> &'static Lab2Path {
    if flags.flags.contains_key(OPERATION_FLAG) {
        return &DO_OPERATION;
    }
    match (flags.bool("--capture"), dry_run) {
        (true, false) => &DO_CAPTURE,
        (true, true) => &DO_CAPTURE_DRY_RUN,
        (false, _) => &DO_SCENE,
    }
}

/// The path `ensure` takes, as `do`'s.
fn ensure_path(flags: &FlagArgs, dry_run: bool) -> &'static Lab2Path {
    match (flags.bool("--capture"), dry_run) {
        (true, false) => &ENSURE_CAPTURE,
        (true, true) => &ENSURE_CAPTURE_DRY_RUN,
        (false, _) => &ENSURE_SCENE,
    }
}

/// #411 Lab L1: refuses every flag `path` does not read with `validation_failed` (exit 2). The
/// details name the first refused flag (in name order) as `argument` with its `argument_problem`,
/// and every refused flag in `arguments`: `unknown` when no path of the verb (`verb`) reads it,
/// `conflicting` when another one does.
fn refuse_unread_flags(flags: &FlagArgs, path: &Lab2Path, verb: &[&Lab2Path]) -> CliOutcome<()> {
    let refused = flags
        .flags
        .keys()
        .filter(|flag| !path.reads_flag(flag))
        .map(|flag| {
            let problem = if verb.iter().any(|other| other.reads_flag(flag)) {
                UnreadFlag::Conflicting
            } else {
                UnreadFlag::Unknown
            };
            (flag.as_str(), problem)
        })
        .collect::<Vec<_>>();
    let Some((first, problem)) = refused.first().copied() else {
        // #411 Lab B-2 R7: `path.repeats` (`--scene` offline) is taken up to its own bound.
        return refuse_repeated_options(flags, path.name, path.repeats);
    };
    let names = refused
        .iter()
        .map(|(flag, _)| *flag)
        .collect::<Vec<_>>()
        .join(", ");
    Err(CliError::usage(format!(
        "{} does not read {names}; an option its path does not read is refused, never ignored",
        path.name
    ))
    .with_details(json!({
        "argument": first,
        "argument_problem": problem.as_str(),
        "arguments": refused
            .iter()
            .map(|(flag, problem)| json!({"argument": flag, "argument_problem": problem.as_str()}))
            .collect::<Vec<_>>(),
    })))
}

/// #411 Lab B-2 R7 (coordinator decision Q9 of 2026-10-19): an option `command` takes once that
/// is given more than once is refused with `validation_failed` (exit 2) before anything is loaded,
/// captured or pressed, instead of the last one winning: the details name the first such option
/// (in name order) as `argument` with `argument_problem` `repeated`, and every one in `arguments`.
/// The options in `repeats` are taken more than once, each up to its own bound. Used by every path
/// of `observe`, `do`, `ensure` and `wait`, and by `recognize`, `is-visible`, `detect-page`,
/// `current-page`, `tap-target` and `navigate`.
pub(super) fn refuse_repeated_options(
    flags: &FlagArgs,
    command: &str,
    repeats: &[&str],
) -> CliOutcome<()> {
    let repeated = flags
        .flags
        .iter()
        .filter(|(flag, values)| values.len() > 1 && !repeats.contains(&flag.as_str()))
        .map(|(flag, _)| flag.as_str())
        .collect::<Vec<_>>();
    let Some(first) = repeated.first().copied() else {
        return Ok(());
    };
    Err(CliError::usage(format!(
        "{command} takes {} once; a repeated option is refused, never last-wins",
        repeated.join(", ")
    ))
    .with_details(json!({
        "argument": first,
        "argument_problem": "repeated",
        "arguments": repeated
            .iter()
            .map(|flag| json!({"argument": flag, "argument_problem": "repeated"}))
            .collect::<Vec<_>>(),
    })))
}

/// Workflow #428 LAB-OCR-DL: whether the frame of a line of the four verbs is a saved scene:
/// `--scene` names one and `--capture` is not given.
fn saved_scene(flags: &FlagArgs) -> bool {
    !flags.bool("--capture") && flags.optional_path("--scene").is_some()
}

/// #479 TPL-OFFLINE: `evaluator` judging every template comparison of the saved frames under the
/// template allowance `--template-allowance-milli` gave, by the evaluator's own
/// `with_template_allowance`, the one a run of an instance of that allowance judges by; the
/// evaluator as it is without the option. Since 0.12.199: and comparing a template short of its bar a
/// second time only when `smoothed_retry` (`--smoothed-retry`), once otherwise, as the Runtime
/// ships.
fn judged_under(
    evaluator: RecognitionEvaluator,
    template_allowance: Option<actingcommand_recognition_pack::TemplateAllowance>,
    smoothed_retry: bool,
) -> RecognitionEvaluator {
    let evaluator = evaluator.with_smoothed_retry(smoothed_retry);
    match template_allowance {
        Some(allowance) => evaluator.with_template_allowance(allowance),
        None => evaluator,
    }
}

/// #479 TPL-LIVE (`contracts/runtime-config.md`, "Template allowance", "Live"): `evaluator`
/// judging every template comparison of the Runtime's frames of `instance` under the instance's
/// template allowance in effect, read from the Runtime
/// (`session_backend::instance_template_allowance`), by the evaluator's own
/// `with_template_allowance`, the one the instance's runs judge by; and that allowance when it is
/// above 0, which the answer then names. With none the evaluator judges as before. An allowance
/// that cannot be read refuses the form before anything is captured. Workflow #392 DA-2b-C1b: and,
/// from the same reads (`session_backend::instance_live_settings`), the instance's own display
/// layout rule in effect, which every frame set of the form is judged under ([`on_package_base`]);
/// one that cannot be read refuses the form the same way. Workflow #392
/// (`contracts/runtime-config.md`, "Template variants", "Live"; the coordinator's rulings of 12-05,
/// item 5, and of 12-06): from the same reads the instance's template variants in effect, which
/// the evaluator reads its templates for by its own `with_template_variants` (none: as before, byte
/// for byte), refused the same way; and of a Runtime that declares `runtime-client` 22 or later, in
/// place of the instance's rule, the Runtime's own answer for each frame set, asked for the game
/// `resources`' control names (`live_rule::FrameRule`).
fn under_instance_settings(
    evaluator: RecognitionEvaluator,
    resources: &actingcommand_lab::ExternallyVerifiedBundle,
    instance: &str,
) -> CliOutcome<(
    RecognitionEvaluator,
    Option<actingcommand_recognition_pack::TemplateAllowance>,
    live_rule::FrameRule,
)> {
    let settings = super::session_backend::instance_live_settings(instance)?;
    // Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled
    // frame", "Live"): and, from the same reads, the Runtime's switch of the second comparison on a
    // resampled frame, which the evaluator takes by its own `with_smoothed_retry`.
    Ok((
        evaluator
            .with_template_allowance(settings.allowance)
            .with_template_variants(&settings.variants)
            .with_smoothed_retry(settings.smoothed_retry),
        (settings.allowance.milli() > 0).then_some(settings.allowance),
        live_rule::FrameRule::new(settings.rule, instance, resources),
    ))
}

fn reject_mixed_online_and_offline_scene(flags: &FlagArgs, command: &str) -> CliOutcome<()> {
    if flags.optional_path("--scene").is_some() {
        return Err(CliError::usage(format!(
            "{command} cannot combine --capture with offline --scene"
        )));
    }
    Ok(())
}

/// #412 Lab B-3 S2: the option naming the declared operation `do` runs.
const OPERATION_FLAG: &str = "--operation";

/// #412 Lab B-3 S2 (design §1.2): `do --operation` names the operation itself and runs online
/// only. With an element id, with the global `--dry-run`, or without `--capture` it is refused
/// with `validation_failed` (exit 2) before any Runtime connection, its details naming the
/// argument with `argument_problem` `conflicting`, as an option its path does not read is.
fn refuse_operation_conflicts(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<()> {
    if !flags.flags.contains_key(OPERATION_FLAG) {
        return Ok(());
    }
    let (argument, message) = if !flags.positionals.is_empty() {
        (
            "<element-id>",
            "do --operation names the operation it runs; it takes no element id",
        )
    } else if global.dry_run {
        (
            "--dry-run",
            "do --operation runs the operation on the instance; it has no dry run",
        )
    } else if !flags.bool("--capture") {
        (
            OPERATION_FLAG,
            "do --operation runs on the instance through the Runtime and requires --capture",
        )
    } else {
        return Ok(());
    };
    Err(CliError::usage(message).with_details(json!({
        "argument": argument,
        "argument_problem": UnreadFlag::Conflicting.as_str(),
        "arguments": [{"argument": argument, "argument_problem": UnreadFlag::Conflicting.as_str()}],
    })))
}

pub(crate) fn run_do(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    // Workflow #434 LAB-5B4: a switch takes no value from the next word but `true` or `false`.
    let flags = FlagArgs::parse_switches(args, &LAB2_SWITCHES);
    #[cfg(test)]
    flags.reading_forms("do");
    let dry_run = global.dry_run || flags.bool("--dry-run");
    // Workflow #428 LAB-OCR-DL: the switch only on a saved scene, refused before anything else.
    let ocr_deadline_max = super::offline_ocr::ocr_deadline_max(&flags, saved_scene(&flags))?;
    // #411 Lab L1: online `do --capture` does not read the destructive guard flags.
    refuse_unread_flags(&flags, do_path(&flags, dry_run), &DO_PATHS)?;
    refuse_operation_conflicts(global, &flags)?;
    // Workflow #434 LAB-5B4: it reads one positional, its target; a second is refused.
    flags.refuse_unread_positionals("do", &DO_POSITIONALS)?;
    // Workflow #410 item 1: do's preview is of the frame after the action it performed.
    if flags.bool("--preview") && (dry_run || !flags.bool("--capture")) {
        return Err(CliError::usage(
            "do --preview previews the frame after a performed action: it requires --capture without --dry-run",
        ));
    }
    if flags.bool("--capture") && !dry_run {
        return operation::run_contained_lab_do(global, &flags);
    }
    if flags.optional("--after-page").is_some() || flags.optional("--after-timeout-ms").is_some() {
        return Err(CliError::usage(
            "arrival conditions require online do --capture",
        ));
    }
    let ids = Lab2Ids::new();
    let target = target_argument(&flags, "do")?;
    let instance = lab2_instance(global, &flags);
    let allow_destructive = flags.bool("--allow-destructive");
    if flags.bool("--destructive") && !allow_destructive {
        let details = isolated_offline_error_details(
            &ids.req_id,
            "blocked",
            "blocked",
            "rerun-with---allow-destructive-if-this-action-is-intended",
            None,
        )?;
        return Err(CliError::safety_blocked(
            "destructive_action_requires_allow_destructive",
            "do --destructive requires --allow-destructive",
            &["allow_destructive"],
        )
        .with_details(details));
    }
    if !allow_destructive {
        reject_dangerous_semantic_id("target", &target)?;
    }
    if !dry_run && !flags.bool("--capture") {
        return Err(CliError::usage(
            "do real execution requires --capture; use --dry-run with --scene for offline planning",
        ));
    }
    // Workflow #406 T4 (plan Q20): with `--seed`, the point `do` plans in its target's box is
    // drawn; without it, the box's centre.
    let draw = super::lab_draw::press_draw(super::lab_draw::seed_flag(&flags)?)?;
    // `--capture` here is `--capture --dry-run`: without `--dry-run` it turned to the Lab operation
    // above.
    if flags.bool("--capture") {
        return run_runtime_do(&flags, &target, &instance, allow_destructive, draw);
    }
    // #479 TPL-OFFLINE: the template allowance of the instance whose saved frame this is, refused
    // outside its range before anything is loaded or read.
    let template_allowance = super::readonly_cli::template_allowance_option(&flags)?;
    // Workflow #392 V5b: and its template variants, refused off the instance key's rule there.
    let template_variants = super::offline_variants::template_variants_option(&flags)?;
    // Since 0.12.199: whether a template short of its bar is compared a second time.
    let smoothed_retry = super::offline_rule::smoothed_retry(&flags, saved_scene(&flags))?;
    let result = (|| -> CliOutcome<Value> {
        let resources =
            super::contained_resources::load_with_ocr_deadline(&flags, "do", ocr_deadline_max)?;
        // Workflow #392 V5b: the package read as it is prepared for an instance of those variants.
        let resources =
            super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
        let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
        let evaluator = judged_under(evaluator, template_allowance, smoothed_retry);
        let env_resolved = Vec::<env_detection::ResolvedEnvValue>::new();
        guard_evaluable_target(&evaluator, &target, "do")?;
        let loaded_scene = load_lab2_scene(global, &flags, &evaluator)?;
        // #411 Lab B-2: the page, the guard and the target are decided over the frame set; the
        // click, the destructive check and the coordinates are the current frame's.
        let frames = loaded_scene.frames();
        let before = detect_current_page_over(&evaluator, &detector, &frames)?;
        // #411 Lab L7 (G12): a target an operation's guard names is guarded as the kernel guards
        // that operation before its input, the frame's page first and then the target.
        let guards =
            super::contained_resources::operation_guards(resources.loaded_bundle(), &target)?;
        refuse_off_guard_page(&ids.req_id, &target, &before, &guards)?;
        let reco_id = ids.issue(IdKind::Reco);
        let evaluation = evaluate_target_over(&evaluator, &frames, &target)?;
        if !evaluation.passed {
            let details = isolated_offline_error_details(
                &ids.req_id,
                "resource_drift",
                before.page,
                "observe-current-page-and-refresh-resource-or-target",
                Some(guard_reject_suspicion(&target, &evaluation.message)),
            )?;
            return Err(CliError::safety_blocked(
                "target_not_visible",
                format!(
                    "target '{target}' did not pass guard recognition: {}",
                    evaluation.message
                ),
                &["guard_target"],
            )
            .with_details(details));
        }
        let click = evaluator
            .get_click_target(&target)
            .map_err(|err| CliError::usage(err.to_string()))?;
        let actual_click = derive_lab2_click_rect(&evaluator, &target, click, &evaluation)?;
        if !allow_destructive {
            let graph = super::contained_resources::navigation_graph(&resources)?;
            if let Err(error) = reject_lab2_destructive_click_overlap(
                &target,
                &before.page,
                actual_click.rect,
                &graph,
                &evaluator,
                &frames,
            ) {
                let details = isolated_offline_error_details(
                    &ids.req_id,
                    "resource_drift",
                    "blocked",
                    "rerun-with---allow-destructive-if-this-action-is-intended",
                    Some(forbidden_target_suspicion(vec![target.clone()])),
                )?;
                return Err(error.with_details(details));
            }
        }
        let (point, sampling) = do_press_point(draw.as_ref(), actual_click.rect, &target)?;
        let action_id = ids.issue(IdKind::Action);
        let device = json!({"executed": false, "mode": "isolated_offline"});
        let after = before;
        let mut payload = json!({
            "req_id": ids.req_id,
            "reco_id": reco_id,
            "action_id": action_id,
            "state": if dry_run { "planned" } else { "sent" },
            "instance": instance,
            "executed": !dry_run,
            "target": target,
            "page": after.page,
            "frame_age_ms": loaded_scene.frame_age_ms,
            "backend": loaded_scene.backend,
            "actual_click": {
                "kind": actual_click.kind,
                "declared_rect": rect_json(click),
                "rect": rect_json(actual_click.rect),
                "point": point_json(point),
                "coordinate_derivation": actual_click.derivation
            },
            "guard_result": {
                "reco_id": reco_id,
                "target": target,
                "passed": true,
                "evaluation": target_eval_json(&evaluation)
            },
            "observation": page_detection_json(&after),
            "device": device,
            "arbitration": isolated_offline_projection(),
            // Workflow #410 item 1: the scene's coordinate system, which the planned click uses
            // (Workflow #392 DA-5, the train: the base form on a scene reduced to the base).
            "frame_coordinates": scene_coordinates(&loaded_scene),
        });
        if let Some(coverage) = offline_recognition_coverage(&evaluator, frames.len()) {
            payload["recognition_coverage"] = coverage;
        }
        attach_draw(&mut payload, draw.as_ref(), sampling);
        attach_env_resolved(&mut payload, &env_resolved);
        // Workflow #428 LAB-OCR-DL: the deadline the switch raised the OCR inference to. #479
        // TPL-OFFLINE: and the template allowance the plan judged under, when given. Workflow
        // #392 V5b: and the template variants it read the package for, when given.
        super::offline_variants::answer_with_variants(
            super::readonly_cli::with_template_allowance(
                super::offline_ocr::with_ocr_deadline(payload, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )
    })();
    // Since 0.12.199: the answer says how the reading compared, a refusal it decided too.
    super::offline_rule::stating_smoothed_retry(result, smoothed_retry)
        .and_then(|payload| project_lab2_payload(&payload, &flags))
}

pub(crate) fn run_ensure(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    // Workflow #434 LAB-5B4: a switch takes no value from the next word but `true` or `false`.
    let flags = FlagArgs::parse_switches(args, &LAB2_SWITCHES);
    #[cfg(test)]
    flags.reading_forms("ensure");
    let dry_run = global.dry_run || flags.bool("--dry-run");
    // Workflow #428 LAB-OCR-DL: the switch only on a saved scene, refused before anything else.
    let ocr_deadline_max = super::offline_ocr::ocr_deadline_max(&flags, saved_scene(&flags))?;
    refuse_unread_flags(&flags, ensure_path(&flags, dry_run), &ENSURE_PATHS)?;
    // Workflow #434 LAB-5B4: it reads one positional, its page; a second is refused.
    flags.refuse_unread_positionals("ensure", &ENSURE_POSITIONALS)?;
    let ids = Lab2Ids::new();
    let to = ensure_target_page(&flags)?;
    let allow_destructive = flags.bool("--allow-destructive");
    if !dry_run && !flags.bool("--capture") {
        return Err(CliError::usage(
            "ensure real execution requires --capture; use --dry-run with --scene for route planning",
        ));
    }
    let instance = lab2_instance(global, &flags);
    if flags.bool("--capture") {
        // Workflow #406 T4: `ensure --capture` reads `--seed` (its path is the only one that does).
        let draw = super::lab_draw::press_draw(super::lab_draw::seed_flag(&flags)?)?;
        return run_runtime_ensure(&flags, &to, &instance, dry_run, allow_destructive, draw);
    }
    // #479 TPL-OFFLINE: the template allowance of the instance whose saved frame this is, refused
    // outside its range before anything is loaded or read.
    let template_allowance = super::readonly_cli::template_allowance_option(&flags)?;
    // Workflow #392 V5b: and its template variants, refused off the instance key's rule there.
    let template_variants = super::offline_variants::template_variants_option(&flags)?;
    // Since 0.12.199: whether a template short of its bar is compared a second time.
    let smoothed_retry = super::offline_rule::smoothed_retry(&flags, saved_scene(&flags))?;
    let result = (|| -> CliOutcome<Value> {
        let resources =
            super::contained_resources::load_with_ocr_deadline(&flags, "ensure", ocr_deadline_max)?;
        // Workflow #392 V5b: the package read as it is prepared for an instance of those variants.
        let resources =
            super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
        let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
        let evaluator = judged_under(evaluator, template_allowance, smoothed_retry);
        let env_resolved = Vec::<env_detection::ResolvedEnvValue>::new();
        let graph = super::contained_resources::navigation_graph(&resources)?;
        let scene = load_lab2_scene(global, &flags, &evaluator)?;
        let start = detect_current_page_over(&evaluator, &detector, &scene.frames())?;
        let target_page = canonical_navigation_page(&graph, &to);
        if start.matched && start.page == target_page {
            let mut payload = json!({
                "req_id": ids.req_id,
                "state": "already_at_target",
                "instance": instance,
                "executed": false,
                "page": start.page,
                "to": target_page,
                "route": [],
                "frame_age_ms": scene.frame_age_ms,
                "backend": scene.backend,
                "arbitration": isolated_offline_projection(),
            });
            attach_reduced_coordinates(&mut payload, &scene);
            attach_env_resolved(&mut payload, &env_resolved);
            // Workflow #428 LAB-OCR-DL: the deadline the switch raised the OCR inference to. #479
            // TPL-OFFLINE: and the template allowance the plan judged under, when given. Workflow
            // #392 V5b: and the template variants it read the package for, when given.
            return super::offline_variants::answer_with_variants(
                super::readonly_cli::with_template_allowance(
                    super::offline_ocr::with_ocr_deadline(payload, ocr_deadline_max)?,
                    template_allowance,
                )?,
                template_variants.as_deref(),
            );
        }
        if !start.matched {
            let details = isolated_offline_error_details(
                &ids.req_id,
                "resource_drift",
                start.page,
                "observe-current-page-or-route-home-before-ensure",
                None,
            )?;
            return Err(CliError::safety_blocked(
                "current_page_unknown",
                "ensure requires a matched current page before navigation",
                &["current_page"],
            )
            .with_details(details));
        }
        let route =
            find_navigation_route(&graph.edges, &start.page, &target_page).ok_or_else(|| {
                CliError::usage(format!(
                    "no navigation route from '{}' to '{}'",
                    start.page, target_page
                ))
            })?;
        for edge in &route {
            if !allow_destructive {
                reject_dangerous_semantic_id("navigation edge", &edge.id)?;
                reject_destructive_overlap(edge, &graph.destructive_clicks)?;
            }
        }
        let route_json = route.iter().map(navigation_edge_json).collect::<Vec<_>>();
        let mut payload = json!({
            "req_id": ids.req_id,
            "state": "planned",
            "instance": instance,
            "executed": false,
            "page": start.page,
            "to": target_page,
            "route": route_json,
            "frame_age_ms": scene.frame_age_ms,
            "backend": scene.backend,
            "arbitration": isolated_offline_projection(),
        });
        attach_reduced_coordinates(&mut payload, &scene);
        attach_env_resolved(&mut payload, &env_resolved);
        super::offline_variants::answer_with_variants(
            super::readonly_cli::with_template_allowance(
                super::offline_ocr::with_ocr_deadline(payload, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )
    })();
    // Since 0.12.199: the answer says how the reading compared, a refusal it decided too.
    super::offline_rule::stating_smoothed_retry(result, smoothed_retry)
        .and_then(|payload| project_lab2_payload(&payload, &flags))
}

pub(crate) fn run_wait(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    // Workflow #434 LAB-5B4: a switch takes no value from the next word but `true` or `false`.
    let flags = FlagArgs::parse_switches(args, &LAB2_SWITCHES);
    #[cfg(test)]
    flags.reading_forms("wait");
    // Workflow #428 LAB-OCR-DL: the switch only on a saved scene, refused before anything else.
    let ocr_deadline_max = super::offline_ocr::ocr_deadline_max(&flags, saved_scene(&flags))?;
    let path = if flags.bool("--capture") {
        &WAIT_CAPTURE
    } else {
        &WAIT_SCENE
    };
    refuse_unread_flags(&flags, path, &WAIT_PATHS)?;
    // Workflow #434 LAB-5B4: it reads one positional, its page; a second is refused.
    flags.refuse_unread_positionals("wait", &WAIT_POSITIONALS)?;
    if flags.bool("--capture") {
        return run_runtime_wait(global, &flags);
    }
    // #479 TPL-OFFLINE: the template allowance of the instance whose saved frame this is, refused
    // outside its range before anything is loaded or read.
    let template_allowance = super::readonly_cli::template_allowance_option(&flags)?;
    // Workflow #392 V5b: and its template variants, refused off the instance key's rule there.
    let template_variants = super::offline_variants::template_variants_option(&flags)?;
    // Since 0.12.199: whether a template short of its bar is compared a second time.
    let smoothed_retry = super::offline_rule::smoothed_retry(&flags, saved_scene(&flags))?;
    let ids = Lab2Ids::new();
    let wf_id = ids.issue(IdKind::Wf);
    let instance = lab2_instance(global, &flags);
    let result = (|| -> CliOutcome<Value> {
        let resources =
            super::contained_resources::load_with_ocr_deadline(&flags, "wait", ocr_deadline_max)?;
        // Workflow #392 V5b: the package read as it is prepared for an instance of those variants.
        let resources =
            super::offline_variants::package_for_variants(resources, template_variants.as_deref())?;
        let (evaluator, detector) = super::contained_resources::recognition_pipeline(&resources)?;
        let evaluator = judged_under(evaluator, template_allowance, smoothed_retry);
        let env_resolved = Vec::<env_detection::ResolvedEnvValue>::new();
        let timeout = parse_optional_duration_ms(&flags, "--timeout-ms", 5_000)?;
        let poll = parse_optional_duration_ms(&flags, "--poll-ms", 200)?;
        let wait_ids = WaitIds {
            req_id: &ids.req_id,
            wf_id: &wf_id,
        };
        let timing = WaitTiming { timeout, poll };
        let payload = if let Some(page) = wait_page_target(&flags) {
            wait_for_page(
                global, &flags, &evaluator, &detector, wait_ids, &page, timing,
            )?
        } else if let Some(target) = flags.optional("--stable").filter(|value| value != "true") {
            wait_for_stable_target(global, &flags, &evaluator, wait_ids, &target, timing)?
        } else {
            return Err(CliError::usage(
                "wait requires --page <page> or --stable <target>",
            ));
        };
        let mut payload = payload;
        payload["instance"] = json!(instance);
        payload["arbitration"] = isolated_offline_projection();
        attach_env_resolved(&mut payload, &env_resolved);
        // Workflow #428 LAB-OCR-DL: the deadline the switch raised the OCR inference to. #479
        // TPL-OFFLINE: and the template allowance the wait judged under, when given. Workflow
        // #392 V5b: and the template variants it read the package for, when given.
        super::offline_variants::answer_with_variants(
            super::readonly_cli::with_template_allowance(
                super::offline_ocr::with_ocr_deadline(payload, ocr_deadline_max)?,
                template_allowance,
            )?,
            template_variants.as_deref(),
        )
    })();
    // Since 0.12.199: the answer says how the reading compared, a refusal it decided too.
    super::offline_rule::stating_smoothed_retry(result, smoothed_retry)
        .and_then(|payload| project_lab2_payload(&payload, &flags))
}

/// Workflow #434 LAB-5B4: the flags `lab receipt` reads: the correlation, as `--req` or its first
/// positional; its command line is parsed by it (`FlagArgs::parse_reading`).
pub(crate) const RECEIPT_READS: FlagReads = FlagReads {
    row: "lab receipt",
    parts: &[&ReadPart {
        options: &["--req"],
        switches: &[],
        refused: &[],
    }],
    positionals: &["<req_id>"],
};

/// Workflow #434 LAB-5B4: the flags `lab evidence` reads: the evidence id, as `--id` or its first
/// positional (the run root is actinglab's global `--run-root`); its command line is parsed by it.
pub(crate) const EVIDENCE_READS: FlagReads = FlagReads {
    row: "lab evidence",
    parts: &[&ReadPart {
        options: &["--id"],
        switches: &[],
        refused: &[],
    }],
    positionals: &["<evidence_id>"],
};

pub(crate) fn run_receipt(_global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &RECEIPT_READS)?;
    let req_id = flags
        .optional("--req")
        .filter(|value| value != "true")
        .or_else(|| flags.positionals.first().cloned())
        .ok_or_else(|| CliError::usage("lab receipt requires --req <req_id>"))?;
    let correlation = serde_json::from_value::<CorrelationId>(json!(req_id)).map_err(|_| {
        CliError::usage("lab receipt --req must be a Runtime correlation identifier")
    })?;
    let client = RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .map_err(|error| CliError::device(error.to_string()))?;
    let events = client
        .query_events(
            EventQuery {
                correlation_id: Some(correlation),
                ..EventQuery::default()
            },
            ProjectionProfile::Lab,
        )
        .map_err(|error| CliError::device(error.to_string()))?;
    if events.is_empty() {
        return Err(CliError::usage(format!(
            "no Runtime ledger events found for correlation '{req_id}'"
        )));
    }
    Ok(json!({
        "req_id": req_id,
        "correlation_id": correlation,
        "authority": "runtime_global_ledger",
        "event_count": events.len(),
        "events": events
    }))
}

pub(crate) fn run_evidence(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, &EVIDENCE_READS)?;
    let evidence_id = flags
        .optional("--id")
        .filter(|value| value != "true")
        .or_else(|| flags.positionals.first().cloned())
        .ok_or_else(|| CliError::usage("lab evidence requires --id <evidence_id>"))?;
    let config = read_user_config()?;
    let run_root = effective_run_root(global, &config)
        .ok_or_else(|| CliError::usage("lab evidence requires --run-root or config run_root"))?;
    let refs = EvidenceStore::new(&run_root, true)
        .list_by_id(&evidence_id)
        .map_err(|err| CliError::device(err.to_string()))?;
    Ok(json!({
        "evidence_id": evidence_id,
        "count": refs.len(),
        "evidence": refs
    }))
}

pub(crate) fn run_arbitrator(_global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    FlagArgs::parse(args)?;
    Err(CliError::not_implemented(
        "legacy_lab2_arbitrator_retired",
        "Lab2 local arbitration was retired; Runtime scheduler is the only lease authority",
    ))
}

/// The Lab-2 commands' capabilities, with the exit codes of the command line `capabilities`
/// answers: `via` when it carries `--via` (Workflow #434 LAB-2b fix 1).
pub(crate) fn capability_summary(config: &UserConfig, via: bool) -> Value {
    let commands = lab2_command_contracts()
        .into_iter()
        .map(command_contract_summary)
        .collect::<Vec<_>>();
    json!({
        "schema_version": "actingcommand.lab2.capabilities.v0.1",
        "verbs": commands,
        "click_kinds": ["target_rect_center"],
        "schema_versions": crate::commands::capabilities::schema_capabilities(),
        "engine_capabilities": recognition_engine_capabilities(),
        "instances": lab2_config_instances(config),
        "recovery_transparency": {
            "authority": "runtime_global_ledger",
            "state_file": Value::Null,
            "event_type": "recovery.state.changed"
        },
        "error_codes": lab2_error_code_table(),
        "exit_codes": exit_code_table(via),
        "escape_toolbox": escape_toolbox_groups()
    })
}

pub(crate) fn command_schema(command: &str) -> Option<Value> {
    let normalized = command.trim();
    lab2_command_contracts()
        .into_iter()
        .find(|contract| contract.name == normalized)
        .map(command_contract_schema)
}

fn project_lab2_payload(payload: &Value, flags: &FlagArgs) -> CliOutcome<Value> {
    let request = lab2_projection_request(
        flags,
        payload
            .get("req_id")
            .and_then(Value::as_str)
            .map(str::to_string),
    );
    project_record(payload, &request).map_err(|err| CliError::device(err.to_string()))
}

fn lab2_projection_request(flags: &FlagArgs, evidence_id: Option<String>) -> ProjectionRequest {
    ProjectionRequest {
        verbosity: if flags.bool("--pretty") {
            ProjectionVerbosity::Debug
        } else if flags.bool("--verbose") {
            ProjectionVerbosity::Normal
        } else {
            ProjectionVerbosity::Min
        },
        // Workflow #428 LAB-OCR-DL: Min never drops the raised deadline's member either. #479
        // TPL-OFFLINE: nor the template allowance's. Workflow #392 V5b: nor the template variants'.
        // Since 0.12.199: nor the one that says how an offline reading compared.
        fields: fields_from_flags(flags)
            .into_iter()
            .chain(FRAME_MEMBERS.map(str::to_string))
            .chain([
                super::offline_ocr::OCR_DEADLINE_MEMBER.to_string(),
                super::readonly_cli::TEMPLATE_ALLOWANCE_MEMBER.to_string(),
                super::offline_variants::TEMPLATE_VARIANTS_MEMBER.to_string(),
                super::offline_rule::SMOOTHED_RETRY_MEMBER.to_string(),
            ])
            .collect(),
        evidence_id,
    }
}

fn lab2_error_payload_for_flags(
    flags: &FlagArgs,
    req_id: &str,
    error: &str,
    state: impl Into<String>,
    hint: &str,
    suspicion: Option<Value>,
) -> CliOutcome<Value> {
    let mut payload = error_projection(req_id, error, state, hint);
    if let Some(suspicion) = suspicion {
        payload["suspicion"] = suspicion;
    }
    project_record(
        &payload,
        &lab2_projection_request(flags, Some(req_id.to_string())),
    )
    .map_err(|err| CliError::device(err.to_string()))
}

fn lab2_error_details_for_flags(
    flags: &FlagArgs,
    req_id: &str,
    error: &str,
    state: &str,
    hint: &str,
) -> CliOutcome<Value> {
    lab2_error_payload_for_flags(flags, req_id, error, state, hint, None)
}

fn lab2_command_contracts() -> Vec<Lab2CommandContract> {
    vec![
        Lab2CommandContract {
            name: "observe",
            summary: "detect a page and project bounded offline elements or Runtime-backed navigation actions",
            required: &[
                "--scene <png> (repeatable: 1 to 5 frames of one screen, oldest first, the last the current frame) or --capture",
            ],
            optional: &[
                "--targets <id,id>",
                "--with-frame <path>",
                "--fields <field,field>",
                "--verbose",
                "--pretty",
                "--record (with --capture: store the frame in the active recording)",
                "--preview (write a JPEG preview of the frame, long edge at most 1024)",
                "--brief (with --capture: the page, its taps in device pixels and the text read, in one line of at most 2048 bytes)",
                "--smoothed-retry (with --scene: a template short of its bar on a frame brought to the package's base is compared a second time, both sides smoothed; without it once, as the Runtime ships; --capture compares as the Runtime's configuration says)",
                "--test-capture-delay-ms <ms> (test-only scene delay)",
            ],
            output_fields: &[
                "req_id",
                "state",
                "page",
                "targets",
                "actions",
                "observation",
                "frame_age_ms",
                "backend",
                "record",
                "frame_coordinates",
                "smoothed_retry",
                "preview",
            ],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "do",
            summary: "execute one current Runtime element or explicit Tap/Swipe with lease-bound evidence; plan offline semantic targets",
            required: &[
                "<target> with --scene <png> (repeatable: 1 to 5 frames of one screen, oldest first, the last the current frame), or <element-id>/--tap/--swipe/--operation with --capture",
            ],
            optional: &[
                "--tap <x,y>",
                "--swipe <x1,y1,x2,y2,duration-ms>",
                "--operation <operation-id> (with --capture: run an operation of the package's entry task as the Runtime runs it, its guard, recheck, point, gesture, waits and retries; reads --seed for attempt 1's point and --preview; refuses an element, --tap, --swipe, --after-*, --record, --tap-rect, --projection-*, --dry-run and --scene)",
                "--projection-sequence <sequence>",
                "--projection-hash <sha256>",
                "--after-page <full-page-id>",
                "--after-timeout-ms <100..10000; default 5000>",
                "--dry-run",
                "--allow-destructive (with --scene or --dry-run; refused by online do --capture)",
                "--destructive (with --scene or --dry-run; refused by online do --capture)",
                "--fields <field,field>",
                "--record (with --capture: click the open recording step and record it)",
                "--tap-rect <x,y,w,h> (only with --record: declare the step click rectangle)",
                "--preview (with --capture, not --dry-run: also preview the after frame of a known page)",
                "--seed <u64> (with --scene, --dry-run, or --capture --record: draw the point pressed in the box from this seed; without it the box's centre)",
                "--smoothed-retry (with --scene: a template short of its bar on a frame brought to the package's base is compared a second time, both sides smoothed; without it once, as the Runtime ships; --capture compares as the Runtime's configuration says)",
                "--test-capture-delay-ms <ms> (test-only scene delay)",
            ],
            output_fields: &[
                "req_id",
                "reco_id",
                "action_id",
                "actual_click",
                "effect",
                "before",
                "after",
                "operation_record",
                "after_condition",
                "arrival",
                "guard_result",
                "observation",
                "ledger",
                "record",
                "frame_coordinates",
                "smoothed_retry",
                "after_attachment",
                "operation",
                "end",
                "attempts",
            ],
            requires_lease: true,
        },
        Lab2CommandContract {
            name: "ensure",
            summary: "route from the current page to a requested page through guarded actions",
            required: &[
                "<page> or --page <page> or --to <page>",
                "--scene <png> (repeatable: 1 to 5 frames of one screen, oldest first, the last the current frame) or --capture",
            ],
            optional: &[
                "--dry-run",
                "--allow-destructive",
                "--step-timeout-ms <ms> (with --capture, not --dry-run)",
                "--poll-ms <ms> (with --capture, not --dry-run)",
                "--seed <u64> (with --capture, not --dry-run: draw the point of each box the route presses from this seed; without it each box's centre)",
                "--smoothed-retry (with --scene: a template short of its bar on a frame brought to the package's base is compared a second time, both sides smoothed; without it once, as the Runtime ships; --capture compares as the Runtime's configuration says)",
                "--test-capture-delay-ms <ms> (test-only scene delay)",
            ],
            output_fields: &[
                "req_id",
                "state",
                "page",
                "to",
                "route",
                "steps",
                "frame_coordinates",
                "smoothed_retry",
                "ledger",
            ],
            requires_lease: true,
        },
        Lab2CommandContract {
            name: "wait",
            summary: "wait for a page or target stability using the shared ROI stability comparator",
            required: &[
                "--page <page> or --stable <target>",
                "--scene <png> (repeatable: 1 to 5 frames of one screen, oldest first, the last the current frame) or --capture",
            ],
            optional: &[
                "--timeout-ms <ms>",
                "--poll-ms <ms>",
                "--fields <field,field>",
                "--smoothed-retry (with --scene: a template short of its bar on a frame brought to the package's base is compared a second time, both sides smoothed; without it once, as the Runtime ships; --capture compares as the Runtime's configuration says)",
                "--test-capture-delay-ms <ms> (test-only scene delay)",
            ],
            output_fields: &[
                "req_id",
                "wf_id",
                "state",
                "page",
                "target",
                "elapsed_ms",
                "frame_coordinates",
                "smoothed_retry",
                "ledger",
            ],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "lab receipt",
            summary: "query Runtime GlobalLedger events by correlation identifier",
            required: &["--req <runtime-correlation-id>"],
            optional: &[],
            output_fields: &[
                "req_id",
                "correlation_id",
                "authority",
                "event_count",
                "events",
            ],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "lab unpin",
            summary: "release one exact Lab pin through Runtime; does not delete material",
            required: &[
                "--artifact-id <artifact-id>",
                "--pin-sequence <sequence>",
                "--pin-event-id <event-id>",
            ],
            optional: &[],
            output_fields: &["authority", "effect", "receipt"],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "lab evidence",
            summary: "list debug evidence refs tied to an evidence id",
            required: &["--id <evidence_id>", "--run-root <path> or config run_root"],
            optional: &[],
            output_fields: &["evidence_id", "count", "evidence"],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "record start",
            summary: "start a recording session and its Lab recording, holding the instance: its scheduling paused through the Runtime with the recording's own reason (#463 S1-7)",
            required: &["--task-id <id>"],
            optional: &[
                "--locale <locale>",
                "--metric <ccoeff_normed|ccorr_normed>",
                "--template-threshold <0..1>",
                "--record-id <id>",
                "--display-frame-id <artifact.frame_id from frames for a scaled phone display>",
                "--force",
                "--holder <id>",
                "--lease-id <id>",
                "--destination local|public",
                "--state-dir <dir>",
            ],
            output_fields: &[
                "status",
                "record",
                "path",
                "lab_recording",
                "record_flag_state_dir",
                "record_flag_reachable",
                "hold",
            ],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "record mark",
            summary: "add marks, a click, samples or a transition to a recording step, or remedy the last step; every mark is self-tested on the step frames",
            required: &["flags, --request <file> or --request-json <json>"],
            optional: &[
                "--step <n>",
                "--frame <png>",
                "--sample <png>",
                "--page <name>",
                "--template <id>=x,y,w,h[@x,y,w,h]",
                "--scales <f>,...",
                "--color <id>=x,y,w,h",
                "--reuse <id>",
                "--remove <id>",
                "--forbid <id>",
                "--anchor <id>",
                "--no-anchor",
                "--click x,y,w,h",
                "--click-from <id>",
                "--click-follow <id>",
                "--drag-to x,y,w,h",
                "--long-press x,y,w,h",
                "--duration-ms <1..60000>",
                "--brake-corner x,y,w,h",
                "--click-guard <id>",
                "--click-retry <2..5>",
                "--replace-click",
                "--transition none|page|window",
                "--transition-timeout-ms <ms>",
                "--min-ms <ms>",
                "--max-ms <ms>",
                "--replace-transition",
                "--drop-step <n>",
                "--reopen-step <n>",
                "--close-step",
                "--to-transition <n>",
                "--application <launch|restart|stop|force-stop>",
                "--optional",
                "--settle-ms <0..60000>",
                "--not-optional",
                "--ending",
                "--outcome-key <key>",
                "--remove-ending <key>",
                "--optional-after <k>",
                "--insert-before <k>",
                "--maximum",
                "--presses <1..1000>",
                "--loop-first <a> --loop-last <b> --rounds-at-most <1..1000> --round-ms <ms>",
                "--continue <id>",
                "--loop-reads <id>,...",
                "--remove-loop",
                "--again-first <a> --again-last <b> --again-at-most <2..10> --again-settle-ms \
                 <0..60000>",
                "--again-frame <png>",
                "--remove-again",
                "--remove-inserted <n>",
                "--box <recognize|press>=x1,y1:x2,y2",
                "--fold-scan <b> --fold-first <a>",
                "--unfold-scan <b>",
                "--key back",
                "--no-key",
                "--name-contains <text>",
                "--dry-run",
                "--state-dir <dir>",
            ],
            output_fields: &[
                "status",
                "record_id",
                "step",
                "step_opened",
                "frame",
                "samples",
                "marks",
                "reused",
                "removed",
                "click",
                "application",
                "transition",
                "step_state",
            ],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "record stop",
            summary: "stop the recording session and generate its linear-steps package, then resume the recording's own scheduling pause (#463 S1-7)",
            required: &[],
            optional: &[
                "--lab-dir <dir>",
                "--package-id <id>",
                "--requires <package_id>",
                "--game <game>",
                "--server <server>",
                "--locale <locale>",
                "--timeout-ms <ms>",
                "--arrival-timeout-ms <ms>",
                "--application-arrival-timeout-ms <ms>",
                "--template-margin-bound <d>",
                "--destination local|public",
                "--dry-run",
                "--state-dir <dir>",
            ],
            output_fields: &["status", "dry_run", "record", "path", "lab", "hold"],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "record status",
            summary: "show the recording session, its Lab recording steps and what it holds",
            required: &[],
            optional: &["--state-dir <dir>"],
            output_fields: &["status", "instance", "record", "path", "lab", "hold"],
            requires_lease: false,
        },
        Lab2CommandContract {
            name: "lab arbitrator",
            summary: "retired compatibility command; Runtime scheduler is the only lease authority",
            required: &[],
            optional: &[],
            output_fields: &["error"],
            requires_lease: false,
        },
    ]
}

fn command_contract_summary(contract: Lab2CommandContract) -> Value {
    let capability = command_contract_capability(contract.name);
    json!({
        "status": capability["status"],
        "available": capability["available"],
        "reason_code": capability["reason_code"],
        "needs": capability["needs"],
        "command": contract.name,
        "summary": contract.summary,
        "requires_lease": contract.requires_lease,
        "required": contract.required,
        "optional": contract.optional,
        "output_fields": contract.output_fields
    })
}

fn command_contract_schema(contract: Lab2CommandContract) -> Value {
    let capability = command_contract_capability(contract.name);
    json!({
        "status": capability["status"],
        "available": capability["available"],
        "reason_code": capability["reason_code"],
        "needs": capability["needs"],
        "schema_version": "actingcommand.lab2.command_shape.v0.1",
        "command": contract.name,
        "summary": contract.summary,
        "stdout": {
            "format": "single_line_json",
            "ansi": false,
            "image_bytes": false
        },
        "requires_lease": contract.requires_lease,
        "parameters": {
            "required": contract.required,
            "optional": contract.optional
        },
        "output": {
            "shape": "json_object",
            "fields": contract.output_fields
        }
    })
}

fn command_contract_capability(name: &str) -> Value {
    use crate::commands::capabilities::command_cap;
    match name {
        "lab evidence" => command_cap(name, ["offline", "read_only"], "available"),
        "lab arbitrator" => command_cap(name, ["offline"], "retired"),
        _ => crate::command_capabilities()
            .into_iter()
            .find(|capability| capability["command"] == name)
            .unwrap_or_else(|| command_cap(name, ["unknown"], "unverified")),
    }
}

fn recognition_engine_capabilities() -> Value {
    let metrics = [
        MatchMetric::CrossCorrelationNormalized,
        MatchMetric::CorrelationCoefficientNormalized,
    ]
    .into_iter()
    .map(match_metric_name)
    .collect::<Vec<_>>();
    json!({
        "template_matching": {
            "status": "available",
            "available": true,
            "reason_code": "offline_handler_ready",
            "supported_metrics": metrics,
            "families": [
                {"id": "ncc", "implemented_by": "ccorr_normed score normalization"},
                {"id": "ccoeff", "implemented_by": "ccoeff_normed"}
            ],
            "unsupported": [
                {"id": "masked_template_match", "status": "unavailable", "available": false, "reason_code": "recognition_semantics_not_implemented", "reason": "not implemented in current recognition engine"},
                {"id": "count_match", "status": "unavailable", "available": false, "reason_code": "recognition_semantics_not_implemented", "reason": "resource-level count semantics are not implemented in Lab-2 CLI"}
            ]
        },
        "color": {"rgb_mean_distance": true, "status": "available", "available": true, "reason_code": "offline_handler_ready"},
        "ocr": ocr_capability(),
        "nn": {"declared_support": true, "status": "unverified", "available": false, "reason_code": "runtime_provider_configuration_and_assets_unverified"}
    })
}

/// Workflow #396 LAB-3: OCR with the Runtime's provider on the CPU when actinglab loaded an
/// OCR model, otherwise unavailable under `lab_ocr_unavailable` with its cause.
fn ocr_capability() -> Value {
    let mut capability = json!({
        "default_screen_state": false,
        "explicit_command_required": true,
        "declared_support": true,
    });
    let status = super::offline_ocr::status();
    let available = status["available"] == true;
    capability["status"] = json!(if available {
        "available"
    } else {
        "unavailable"
    });
    capability["reason_code"] = json!(if available {
        "offline_handler_ready"
    } else {
        actingcommand_lab::LabCode::LabOcrUnavailable.as_str()
    });
    if let (Some(capability), Some(status)) = (capability.as_object_mut(), status.as_object()) {
        for (key, value) in status {
            capability.insert(key.clone(), value.clone());
        }
    }
    capability
}

fn lab2_config_instances(config: &UserConfig) -> Vec<Value> {
    config
        .instances
        .iter()
        .map(|(id, instance)| {
            json!({
                "id": id,
                "game": instance.game,
                "server": instance.server,
                "serial_configured": instance.serial.is_some(),
                "package_configured": instance.package.is_some(),
                "capture_backend": instance.capture_backend,
                "touch_backend": instance.touch_backend,
                "status": "unverified",
                "available": false,
                "reason_code": "client_configuration_is_not_runtime_availability"
            })
        })
        .collect()
}

fn lab2_error_code_table() -> Value {
    json!([
        {"code": "transient", "meaning": "retryable issue; retry may be appropriate if bounded and logged"},
        {"code": "recovering", "meaning": "runtime recovery is active; write actions should wait or fail visibly"},
        {"code": "resource_drift", "meaning": "resource or page expectation drift; stop and inspect rather than retry blindly"},
        {"code": "lease_held", "meaning": "another holder owns the write lease"},
        {"code": "queue_full", "meaning": "single-slot degraded queue is full"},
        {"code": "fatal", "meaning": "non-recoverable fault; fail loud"},
        {"code": "target_not_visible", "meaning": "guard target did not pass recognition"},
        {"code": "current_page_unknown", "meaning": "current page was not matched before routing"}
    ])
}

fn escape_toolbox_groups() -> Value {
    json!([
        {
            "group": "evidence",
            "commands": ["capture --with-frame", "detect-page --all", "locate --template", "read-text --region", "session journal"]
        },
        {
            "group": "recovery",
            "commands": ["session recover", "session self-heal-plan", "session capture-policy", "session instance app restart"]
        },
        {
            "group": "runtime_control",
            "commands": ["status", "session request status"]
        }
    ])
}

/// The offline frame set the `--scene` options name. #411 Lab B-2: one to five frames, oldest
/// first, the last the current frame (`frame_source` names it); counts and sizes are refused
/// before anything is evaluated, with the package's frame rule (`require_scene_frames`).
fn load_lab2_scene(
    _global: &GlobalOptions,
    flags: &FlagArgs,
    evaluator: &RecognitionEvaluator,
) -> CliOutcome<Lab2Scene> {
    let paths = super::readonly_cli::scene_paths(flags)?;
    if let Some(scene_path) = paths.last().cloned() {
        super::readonly_cli::require_scene_frames(evaluator, paths.len())?;
        let test_delay = flags
            .optional("--test-capture-delay-ms")
            .filter(|value| value != "true")
            .map(|value| {
                value
                    .parse::<u64>()
                    .map(Duration::from_millis)
                    .map_err(|err| {
                        CliError::usage(format!("invalid --test-capture-delay-ms '{value}': {err}"))
                    })
            })
            .transpose()?;
        if let Some(delay) = test_delay {
            thread::sleep(delay);
        }
        let mut frames = super::readonly_cli::read_scene_frames(&paths)?;
        let Some((png, scene)) = frames.pop() else {
            return Err(CliError::usage(
                "offline Lab-2 CLI verbs require --scene <png>",
            ));
        };
        // Workflow #392 DA-5cd: a pure scale of the package's coordinate space is reduced to it;
        // the train of DA-5: as the live observation reduces a frame of its size.
        return in_package_base(
            Lab2Scene {
                scene,
                samples: frames.into_iter().map(|(_, scene)| scene).collect(),
                backend: if test_delay.is_some() {
                    "test_stub_capture".to_string()
                } else {
                    "scene_file".to_string()
                },
                source: json!({
                    "kind": if test_delay.is_some() { "test_stub_capture" } else { "scene" },
                    "path": scene_path.display().to_string(),
                    "delay_ms": test_delay.map(|delay| delay.as_millis() as u64)
                }),
                frame_age_ms: 0,
                png: Some(png),
                input_frame: None,
                reduced_from: None,
            },
            evaluator,
        );
    }
    Err(CliError::usage(
        "offline Lab-2 CLI verbs require --scene <png>; use --capture for Runtime-backed mode",
    ))
}

/// The `--with-frame` path and the PNG to write there, refused before anything is evaluated when
/// the frame has no PNG. #411 A69 (P60): nothing is written here; [`write_frame`] writes it once
/// the answer stands.
fn requested_frame<'a>(
    flags: &FlagArgs,
    scene: &'a Lab2Scene,
) -> CliOutcome<Option<(PathBuf, &'a [u8])>> {
    let Some(path) = flags.optional_path("--with-frame") else {
        return Ok(None);
    };
    let png = scene.png.as_deref().ok_or_else(|| {
        CliError::device(
            "--with-frame requires a PNG-backed frame; selected capture backend returned raw pixels",
        )
    })?;
    Ok(Some((path, png)))
}

/// `observe --with-frame`: `png` written as `path`, its directory created first. #411 A69 (P60):
/// called only after the answer was projected, so an answer that fails
/// (`observe_identity_limit_exceeded`) leaves no frame file.
fn write_frame(path: &std::path::Path, png: &[u8]) -> CliOutcome<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|err| {
            CliError::device(format!("failed to create {}: {err}", parent.display()))
        })?;
    }
    fs::write(path, png)
        .map_err(|err| CliError::device(format!("failed to write {}: {err}", path.display())))
}

/// `observe`'s `targets`, and the evaluations of the targets `--targets` names, by target id.
type ObservedTargets = (Vec<Value>, Vec<(String, TargetEvaluation)>);

/// #411 A62 (P57): where a `target_center` click on this evaluation lands, `{x, y}`: the centre of
/// the matched template box as the kernel presses it (`x + width / 2`, `y + height / 2`, integer
/// division), the box of the current frame; `null` when the target did not pass or matched no
/// template box, where such a click is not made.
fn target_center_point(evaluation: &TargetEvaluation) -> Value {
    match evaluation
        .template
        .filter(|template| evaluation.passed && template.width > 0 && template.height > 0)
    {
        Some(template) => json!({
            "x": template.x + template.width / 2,
            "y": template.y + template.height / 2,
        }),
        None => Value::Null,
    }
}

/// `observe`'s `targets`, and the evaluations of the targets `--targets` names (#411 Lab L6: the
/// projection takes their values, as the online observation takes its explicit targets'). #411
/// Lab B-2: evaluated over the frame set `frames`, oldest first, the last the current frame.
fn observe_targets(
    evaluator: &RecognitionEvaluator,
    frames: &[&Scene],
    flags: &FlagArgs,
    outcome: &PageDetectionOutcome,
) -> CliOutcome<ObservedTargets> {
    let requested = target_list(flags);
    if !requested.is_empty() {
        let mut targets = Vec::new();
        let mut evaluations = Vec::new();
        for target in requested {
            guard_evaluable_target(evaluator, &target, "observe --targets")?;
            let evaluation = evaluate_target_over(evaluator, frames, &target)?;
            targets.push(json!({
                "id": target,
                "passed": evaluation.passed,
                "score": target_score(&evaluation),
                "evaluation": target_eval_json(&evaluation),
                "target_center": target_center_point(&evaluation)
            }));
            evaluations.push((target, evaluation));
        }
        return Ok((targets, evaluations));
    }
    let mut targets = Vec::new();
    if let Some(page) = outcome
        .evaluations
        .iter()
        .find(|evaluation| evaluation.page_id == outcome.page)
    {
        for target in &page.target_results {
            targets.push(json!({
                "id": target.target_id,
                "passed": target.passed,
                "score": Value::Null,
                "message": target.message
            }));
        }
    }
    Ok((targets, Vec::new()))
}

fn lab2_page_candidates(outcome: &PageDetectionOutcome) -> Vec<Value> {
    let mut candidates = outcome
        .evaluations
        .iter()
        .map(|evaluation| {
            let passed = evaluation.required_passed
                + evaluation.any_of_passed
                + evaluation.optional_passed
                + evaluation.forbidden_passed;
            let total = evaluation.required_total
                + evaluation.any_of_total
                + evaluation.optional_total
                + evaluation.forbidden_total;
            json!({
                "id": evaluation.page_id,
                "matched": evaluation.matched,
                "passed": evaluation.matched,
                "score": if total == 0 { 0.0 } else { passed as f64 / total as f64 },
                "required_passed": evaluation.required_passed,
                "required_total": evaluation.required_total,
                "forbidden_passed": evaluation.forbidden_passed,
                "message": evaluation.message
            })
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| {
        right
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&left.get("score").and_then(Value::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.truncate(4);
    candidates
}

fn lab2_observation_suspicion(outcome: &PageDetectionOutcome, frame_age_ms: u64) -> Option<Value> {
    let candidates = lab2_page_candidates(outcome);
    if !outcome.matched {
        return Some(low_margin_suspicion(candidates));
    }
    if candidates.len() >= 2 {
        let top = candidates[0]
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let runner_up = candidates[1]
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if (top - runner_up).abs() < 0.05 {
            return Some(low_margin_suspicion(candidates));
        }
    }
    if frame_age_ms > 1_000 {
        return Some(stale_frame_suspicion(frame_age_ms));
    }
    None
}

fn wait_for_page(
    global: &GlobalOptions,
    flags: &FlagArgs,
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    ids: WaitIds<'_>,
    page: &str,
    timing: WaitTiming,
) -> CliOutcome<Value> {
    let started = Instant::now();
    loop {
        let scene = load_lab2_scene(global, flags, evaluator)?;
        let outcome = detect_current_page_over(evaluator, detector, &scene.frames())?;
        if outcome.matched && outcome.page == page {
            let mut payload = json!({
                "req_id": ids.req_id,
                "wf_id": ids.wf_id,
                "state": "arrived",
                "page": outcome.page,
                "matched": true,
                "elapsed_ms": started.elapsed().as_millis() as u64,
                "frame_age_ms": scene.frame_age_ms,
                "backend": scene.backend
            });
            attach_reduced_coordinates(&mut payload, &scene);
            return Ok(payload);
        }
        if started.elapsed() >= timing.timeout {
            let details = lab2_error_payload_for_flags(
                flags,
                ids.req_id,
                "transient",
                outcome.page,
                "retry-or-observe-current-page",
                None,
            )?;
            return Err(CliError::safety_blocked(
                "wait_timeout",
                format!("wait timed out before page '{page}' became current"),
                &["page_wait"],
            )
            .with_details(details));
        }
        thread::sleep(timing.poll);
    }
}

fn wait_for_stable_target(
    global: &GlobalOptions,
    flags: &FlagArgs,
    evaluator: &RecognitionEvaluator,
    ids: WaitIds<'_>,
    target: &str,
    timing: WaitTiming,
) -> CliOutcome<Value> {
    guard_stable_target(evaluator, target)?;
    let started = Instant::now();
    let first = load_lab2_scene(global, flags, evaluator)?;
    let mut previous = evaluate_target_over(evaluator, &first.frames(), target)?;
    if !previous.passed {
        let details = lab2_error_payload_for_flags(
            flags,
            ids.req_id,
            "resource_drift",
            "unstable",
            "observe-current-page-and-refresh-stable-target",
            Some(guard_reject_suspicion(target, &previous.message)),
        )?;
        return Err(CliError::safety_blocked(
            "stable_target_not_visible",
            format!("stable target '{target}' did not pass baseline guard"),
            &["stable_target"],
        )
        .with_details(details));
    }
    loop {
        let next_scene = load_lab2_scene(global, flags, evaluator)?;
        let current = evaluate_target_over(evaluator, &next_scene.frames(), target)?;
        if actingcommand_lab::target_evaluations_stable_for_wait(&previous, &current) {
            let mut payload = json!({
                "req_id": ids.req_id,
                "wf_id": ids.wf_id,
                "state": "stable",
                "target": target,
                "elapsed_ms": started.elapsed().as_millis() as u64,
                "frame_age_ms": next_scene.frame_age_ms,
                "backend": next_scene.backend,
                "evaluation": target_eval_json(&current)
            });
            attach_reduced_coordinates(&mut payload, &next_scene);
            return Ok(payload);
        }
        if started.elapsed() >= timing.timeout {
            let details = lab2_error_details_for_flags(
                flags,
                ids.req_id,
                "transient",
                "unstable",
                "retry-or-switch-backend",
            )?;
            return Err(CliError::safety_blocked(
                "wait_timeout",
                format!("wait timed out before target '{target}' became stable"),
                &["stable_target"],
            )
            .with_details(details));
        }
        previous = current;
        thread::sleep(timing.poll);
    }
}

/// #411 Lab L7 (G12): offline `do`'s page check for a target that the guards `guards` of click
/// operations of the package name, as the kernel checks an operation's guard before its input
/// (`guard_outcome`): the frame must show the page one of those guards names (`any` names every
/// page; read in the guard task's game), or the plan is refused with the kernel's
/// `contained_task_guard_refused` (exit 3) before the target is evaluated. A frame no page matches
/// is no guard's page: the kernel guards an operation only on a recognised page. A bare target
/// (`guards` empty) is evaluated as before.
fn refuse_off_guard_page(
    req_id: &str,
    target: &str,
    page: &PageDetectionOutcome,
    guards: &[super::contained_resources::OperationGuardPage],
) -> CliOutcome<()> {
    if guards.is_empty()
        || guards.iter().any(|guard| {
            page.matched
                && actingcommand_lab::page_anchor_matches(&guard.game, &page.page, &guard.page_id)
        })
    {
        return Ok(());
    }
    let operations = guards
        .iter()
        .map(|guard| {
            format!(
                "{}/{} on '{}'",
                guard.task_id, guard.operation_id, guard.page_id
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let details = isolated_offline_error_details(
        req_id,
        "resource_drift",
        page.page.clone(),
        "observe-current-page-and-refresh-resource-or-target",
        None,
    )?;
    Err(CliError::safety_blocked(
        "contained_task_guard_refused",
        format!(
            "target '{target}' guards {operations}; the frame shows '{}'",
            page.page
        ),
        &["page_guard"],
    )
    .with_details(details))
}

fn derive_lab2_click_rect(
    evaluator: &RecognitionEvaluator,
    target: &str,
    declared: PackRect,
    evaluation: &TargetEvaluation,
) -> CliOutcome<Lab2ClickRect> {
    let Some(anchor) = evaluator
        .get_template_anchor_rect(target)
        .map_err(|err| CliError::usage(err.to_string()))?
    else {
        return Ok(Lab2ClickRect {
            kind: "target_rect_center",
            rect: declared,
            derivation: json!({"mode": "declared_rect"}),
        });
    };
    let Some(template) = evaluation.template else {
        return Ok(Lab2ClickRect {
            kind: "target_rect_center",
            rect: declared,
            derivation: json!({"mode": "declared_rect", "reason": "non_template_evaluation"}),
        });
    };
    let matched = PackRect {
        x: template.x,
        y: template.y,
        width: template.width,
        height: template.height,
    };
    let rect = derive_absolute_coordinate_rect_from_match("lab2_do", declared, anchor, matched)?;
    Ok(Lab2ClickRect {
        kind: "target_rect_center_live_match",
        rect,
        derivation: json!({
            "mode": "matched_template_delta",
            "expected_rect": rect_json(anchor),
            "matched_rect": rect_json(matched)
        }),
    })
}

/// #411 Lab B-2: `frames` is the frame set, oldest first; a region that follows a target is the
/// box the target matches on the current (last) frame.
fn reject_lab2_destructive_click_overlap(
    target: &str,
    page: &str,
    click: PackRect,
    graph: &NavigationGraph,
    evaluator: &RecognitionEvaluator,
    frames: &[&Scene],
) -> CliOutcome<()> {
    // Workflow #373 NAV-5 (wave-17 ruling 21): a destructive page operation whose click follows
    // a target covers the box its target matches on the guard frame.
    let frame_regions =
        destructive_frame_regions_over(evaluator, frames, page, &graph.destructive_clicks)?;
    if graph.destructive_clicks.iter().any(|destructive| {
        destructive
            .page
            .as_deref()
            .is_none_or(|expected| expected == page)
            && destructive
                .fixed_boxes()
                .iter()
                .any(|rect| rects_intersect(click, *rect))
    }) || frame_regions
        .iter()
        .any(|rect| rects_intersect(click, *rect))
    {
        return Err(CliError::safety_blocked(
            "semantic_action_requires_destructive_opt_in",
            format!(
                "target '{target}' click rect overlaps a destructive_actions region and requires --allow-destructive"
            ),
            &["destructive_actions", "allow_destructive"],
        ));
    }
    Ok(())
}

fn target_list(flags: &FlagArgs) -> Vec<String> {
    flags
        .optional("--targets")
        .filter(|value| value != "true")
        .into_iter()
        .flat_map(|value| split_csv(&value))
        .collect()
}

fn fields_from_flags(flags: &FlagArgs) -> BTreeSet<String> {
    flags
        .optional("--fields")
        .filter(|value| value != "true")
        .into_iter()
        .flat_map(|value| split_csv(&value))
        .collect()
}

fn wait_page_target(flags: &FlagArgs) -> Option<String> {
    flags
        .optional("--page")
        .filter(|value| value != "true")
        .or_else(|| flags.positionals.first().cloned())
}

fn ensure_target_page(flags: &FlagArgs) -> CliOutcome<String> {
    flags
        .optional("--to")
        .filter(|value| value != "true")
        .or_else(|| flags.optional("--page").filter(|value| value != "true"))
        .or_else(|| flags.positionals.first().cloned())
        .ok_or_else(|| CliError::usage("ensure requires <page>, --page <page>, or --to <page>"))
}

fn guard_evaluable_target(
    evaluator: &RecognitionEvaluator,
    target: &str,
    command: &str,
) -> CliOutcome<()> {
    if evaluator
        .target_kind(target)
        .map_err(|err| CliError::usage(err.to_string()))?
        == TargetKind::ClickOnly
    {
        return Err(CliError::usage(format!(
            "{command} requires a visually evaluatable target; '{target}' is click-only"
        )));
    }
    // Workflow #396 LAB-3: an OCR target without an OCR model is refused, never skipped.
    super::offline_ocr::require_target(evaluator, target)
}

/// `wait --stable` compares a target's measured place between frames; a composite check has
/// no region of its own to compare.
fn guard_stable_target(evaluator: &RecognitionEvaluator, target: &str) -> CliOutcome<()> {
    guard_evaluable_target(evaluator, target, "wait --stable")?;
    if evaluator
        .target_kind(target)
        .map_err(|err| CliError::usage(err.to_string()))?
        == TargetKind::Composite
    {
        return Err(CliError::usage(format!(
            "wait --stable requires a target with a region; '{target}' is a composite check"
        )));
    }
    Ok(())
}

fn target_score(evaluation: &TargetEvaluation) -> Value {
    if let Some(template) = evaluation.template {
        json!(template.score)
    } else if let Some(color) = evaluation.color {
        json!(1.0_f32 - color.distance)
    } else if let Some(share) = &evaluation.color_share {
        json!(f64::from(share.share_milli) / 1000.0)
    } else {
        Value::Null
    }
}

fn lab2_instance(global: &GlobalOptions, flags: &FlagArgs) -> String {
    flags
        .optional("--instance")
        .filter(|value| value != "true")
        .or_else(|| global.instance.clone())
        .unwrap_or_else(|| "default".to_string())
}

fn system_time_age_ms(timestamp: SystemTime) -> u64 {
    timestamp
        .elapsed()
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
