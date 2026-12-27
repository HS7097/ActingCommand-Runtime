// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_contract::codes::{RuntimeContractCode, SharedCode};
use actingcommand_contract::{
    ContainedLabOperationRequest, ContainedTaskRequest, LabArrivalCondition, LabOperationEnd,
    LabOperationFailure, LabOperationSelection, LabOperationStage, LabProjectionHint,
};
use actingcommand_lab::{
    AttachFrameRequest, ClickEffect, ClickGesture, ClickPlan, CommitClickRequest, OpaqueJson,
    PlanClickRequest, PlannedStep, PlannedSwipe, RecordPoint, RecordStepOutcome, RecordStepPorts,
    RecordStepRequest, RecordingLock, parse_mark_request, record_plan_step,
};
use actingcommand_runtime_client::RuntimeClientError;

pub(super) fn run_contained_lab_do(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<Value> {
    reject_mixed_online_and_offline_scene(flags, "do")?;
    // LR-10 (#412 Lab B-3 S2): `do --operation` runs an operation the package declares.
    if flags.flags.contains_key("--operation") {
        return run_declared_operation(global, flags);
    }
    // Workflow #406 T4: online `do --capture` reads `--seed` only for the click it records, whose
    // point the Lab plans. The Runtime presses an element at its projection's point and explicit
    // coordinates exactly, so `--seed` with either is refused, never ignored.
    let seed = super::super::lab_draw::seed_flag(flags)?;
    if seed.is_some()
        && (!flags.bool("--record")
            || !flags.values("--tap").is_empty()
            || !flags.values("--swipe").is_empty())
    {
        return Err(super::super::lab_draw::seed_refusal(
            "conflicting",
            "do --capture reads --seed only with --record, for the point it plans in the open \
             step's click rectangle; the Runtime presses an element at its projection's point, \
             and --tap and --swipe press their coordinates",
        ));
    }
    // `do --capture --record`: the lock is held across the device click; the point comes from
    // the open step's rectangle, planned before anything is pressed. #463 L1: with a mark request,
    // the request is applied to the open step and self-tested first, by `record mark`'s code, and
    // nothing is written until the input is sent.
    let recording = if flags.bool("--record") {
        Some(begin_record_step(
            global,
            flags,
            super::super::lab_draw::press_draw(seed)?,
        )?)
    } else {
        None
    };
    let selection = match &recording {
        Some(begun) => recorded_click_selection(begun.planned.plan())?,
        None => selection(flags)?,
    };
    // The lock lives to the end of the command; the planned step is performed once, below, with
    // the next frame's device configuration resolved before it.
    let (record_lock, planned_step) = recording
        .map(|begun| (begun.lock, (begun.planned, begun.next_frame_device)))
        .unzip();
    let after = flags
        .optional("--after-page")
        .map(|page_id| {
            let timeout_ms = flags
                .optional("--after-timeout-ms")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| CliError::usage("--after-timeout-ms requires an integer"))
                })
                .transpose()?
                .unwrap_or(5_000);
            Ok::<_, CliError>(LabArrivalCondition {
                page_id,
                timeout_ms,
            })
        })
        .transpose()?;
    if after.is_none() && flags.optional("--after-timeout-ms").is_some() {
        return Err(CliError::usage("--after-timeout-ms requires --after-page"));
    }
    let projection_hint = LabProjectionHint {
        sequence: flags
            .optional("--projection-sequence")
            .map(|value| {
                value.parse::<u64>().map_err(|_| {
                    CliError::usage("--projection-sequence requires a positive integer")
                })
            })
            .transpose()?,
        content_sha256: flags.optional("--projection-hash"),
    };
    let instance = lab2_instance(global, flags);
    let reader = super::super::contained_resources::PackageInput::open(flags)?;
    // Realtime S5 fix round (the coordinator's rulings of 12-20 on S5, item 10): where the press
    // is sent, its place and what one status read before it showed (`realtime::press_seen`).
    let mut judging: Option<(crate::realtime::PressPlace, crate::realtime::Seen)> = None;
    // Item 14: whether its press went out, or may have, as the Lab operation's record says.
    let mut sent = false;
    let result = (|| {
        let path = reader.path();
        let request = ContainedLabOperationRequest {
            package_path: path
                .to_str()
                .ok_or_else(|| CliError::package_invalid("package path is not UTF-8"))?
                .to_string(),
            selection,
            projection_hint,
            after,
        };
        request
            .validate()
            .map_err(|error| CliError::usage(error.code().as_str()))?;
        // #411 Lab L5: the frames the package's target consensus makes each of the operation's
        // observations take. Workflow #392 DA-2b-C1b: and the package's base, which tells a
        // projection of a translation's scale frame from one of the base.
        let (frames, package_base) =
            super::super::contained_resources::online_frame_plan(&instance, path)?;
        // Workflow #392 DA-5ab: the recorded press is planned in the recording's coordinates and
        // the Lab operation takes its package's base. The train of DA-5 (R4): nothing is sent
        // before the recording is known to take it: the recording's own judgement, then the
        // frame captured before the press, judged as a frame that enters the recording is.
        if let Some(lock) = record_lock.as_ref() {
            recorded_press_check(lock, &instance)?;
        }
        let session = begin_runtime_debug_session()?;
        // `do --capture --record` (#463 L1): the planned step writes its marks, then sends the
        // input through the port below and records the Runtime's answer as before, and takes the
        // next frame when asked for.
        if let (Some(lock), Some((planned, next_frame_device))) =
            (record_lock.as_ref(), planned_step)
        {
            // #463 S1-7 fix round 2 (`contracts/lab-recording.md`, "A recording holds its
            // instance"): whether the instance is held, one status read before the press on a
            // connection of its own, by the function the point presses use; its word goes into
            // `record.warnings`.
            let hold_warning = crate::commands::hold_warning_read(lock.instance());
            let mut runtime = RuntimeStep {
                global,
                flags,
                instance: &instance,
                session: &session,
                request: Some(request),
                frames: Some(frames),
                package_base,
                next_frame_device,
                answer: None,
                next_frame: None,
            };
            let performed = planned.perform(lock, &mut runtime);
            return recorded_answer(performed, runtime.answer, runtime.next_frame, hold_warning);
        }
        // Realtime S5 fix round (item 10): the press of `do --capture` is a press as a tap's is:
        // one status read before it, where the Runtime judges realtime takeovers (item 12).
        judging = Some(realtime_judging(&instance)?);
        let ran = session.run_contained_lab_operation(&instance, request, frames);
        sent = operation_sent(&ran);
        let verified = ran.map_err(lab_operation_call_error)?;
        let answered = operation_answer(global, flags, &instance, &verified, package_base)?;
        if let Some(failure) = &verified.operation().record.failure {
            return Err(operation_failure_error(
                failure,
                with_target_types(answered.projected, verified.receipt().outcome()),
            ));
        }
        Ok(answered.projected)
    })();
    // #411 A19: `arrival` stays the last member when a `--record` answer gains its `record`.
    let result = result.map(arrival_last);
    // The logical publication's generation stays referenced throughout the RPC and validation.
    let finished = super::super::contained_resources::finish_package_use(result, reader.close());
    // Realtime S5 fix round (items 2 and 10): once the press answered, under a takeover, the
    // Runtime's judgement after it; a `do` that sent no press, or `--record`'s, as before. #411
    // A19: `arrival` stays the last member when a realtime answer gains `realtime` and `look`.
    // Item 14: a `do` that failed once its press went out, or may have, is judged too.
    crate::realtime::answer_unlooked(finished, judging, sent).map(arrival_last)
}

/// Realtime S5, item 14 of the coordinator's rulings of 12-20 on S5: whether the Lab operation
/// `ran` answered pressed, or may have: as its record's effect says (`not_performed` alone did
/// not), and for a failure as the answer it carries says, else as the failure says
/// (`realtime::lab_operation_may_have_run`).
fn operation_sent(
    ran: &Result<actingcommand_runtime_client::VerifiedLabOperation, RuntimeClientError>,
) -> bool {
    match ran {
        Ok(verified) => verified.operation().record.effect != EffectDisposition::NotPerformed,
        Err(error) => crate::realtime::lab_operation_may_have_run(error),
    }
}

/// Realtime S5 fix round (the coordinator's rulings of 12-20 on S5, items 10 and 12): the place of
/// a `do --capture` press on `instance` and what one status read before it shows
/// (`realtime::press_seen`: none where the install root's Runtime judges no realtime takeover).
fn realtime_judging(
    instance: &str,
) -> CliOutcome<(crate::realtime::PressPlace, crate::realtime::Seen)> {
    let place = crate::realtime::PressPlace {
        instance: instance.to_owned(),
        state_root: runtime_state_root()?,
    };
    let seen = crate::realtime::press_seen(
        &place,
        crate::realtime::program_root().as_deref(),
        crate::realtime::Seen::NotRead,
    );
    Ok((place, seen))
}

/// The answer of an online `do` whose Lab operation the Runtime ran: the payload its record gives,
/// and the answer projected from it with the after attachment, `arrival` last.
struct OperationAnswer {
    payload: Value,
    projected: Value,
}

/// [`OperationAnswer`] of `verified` (#463 L1: one function for the recorded and the plain
/// `do --capture`, as the one body before), an operation on a package of base `package_base`.
fn operation_answer(
    global: &GlobalOptions,
    flags: &FlagArgs,
    instance: &str,
    verified: &actingcommand_runtime_client::VerifiedLabOperation,
    package_base: (u32, u32),
) -> CliOutcome<OperationAnswer> {
    let operation = verified.operation();
    let record = &operation.record;
    let prepared = &record.prepared;
    let frame_summary =
        |frame: &Option<actingcommand_contract::LabOperationFrame>,
         projection: &Option<actingcommand_contract::ContainedPageObservation>| {
            frame.as_ref().map(|frame| json!({
            "frame_id":frame.observation.artifact().frame_id,
            "frame_sha256":frame.observation.artifact().sha256,
            "frame_sequence":frame.verified.sequence,
            "lease_valid_after_capture":frame.lease_valid_after_capture,
            "page":projection.as_ref().map(|projection| &projection.projection.page),
            "status":projection.as_ref().map(|projection| projection.status),
            "projection_sequence":projection.as_ref().map(|projection| projection.projection_sequence),
        }))
        };
    let mut payload = json!({
        "req_id":verified.receipt().request_id(), "correlation_id":verified.receipt().correlation_id(),
        "state":if record.failure.is_none() { "completed" } else { "failed" },
        "instance":instance, "lease_id":prepared.lease_id, "action_id":record.input_action_id,
        "executed":match record.effect {
            EffectDisposition::Performed => Some(true),
            EffectDisposition::NotPerformed => Some(false),
            EffectDisposition::Indeterminate => None,
        }, "effect":record.effect,
        "actual_input":prepared.action, "actual_click":prepared.geometry,
        "before":frame_summary(&prepared.before_frame, &prepared.before_projection),
        "after":frame_summary(&record.after_frame, &record.after_projection),
        "device":{"authority":"runtime_execution_kernel"},
        "ledger":{"authority":"runtime_global_ledger", "prepared_sequence":record.prepared_artifact.verified.sequence,
            "input_sequence":record.input_event.map(|event| event.sequence),
            "terminal_sequence":operation.terminal_artifact.verified.sequence},
        "failure":record.failure, "cleanup_failure":record.cleanup_failure,
    });
    if prepared.after.is_some() {
        payload["after_condition"] = json!(prepared.after);
        payload["arrival"] = json!(record.arrival);
    }
    // Workflow #410 item 1: the coordinate system of the frame the action's coordinates were
    // chosen on (the before frame). Workflow #392 DA-5ab: the package's base, its before
    // projection's frame, on a display of another size. Workflow #392 DA-2b-C1b: on a
    // translation, whose before projection's frame is the scale frame, that frame's space.
    let space = prepared.before_projection.as_ref().map(|observed| {
        super::frame::ProjectionSpace::new(
            package_base,
            (
                observed.projection.frame.width,
                observed.projection.frame.height,
            ),
        )
    });
    if let Some(before) = &prepared.before_frame {
        let device = (before.observation.width(), before.observation.height());
        payload["frame_coordinates"] = match space {
            Some(space) => space.coordinates(device),
            None => super::frame::coordinates(device.0, device.1),
        };
    }
    if global.verbose || flags.bool("--verbose") || flags.bool("--pretty") {
        payload["operation_record"] = json!(operation);
    }
    let evidence_id = payload["req_id"]
        .as_str()
        .ok_or_else(|| CliError::device("verified request ID is not canonical"))?
        .to_string();
    let mut projection_request = lab2_projection_request(flags, Some(evidence_id));
    for field in ["effect", "executed", "failure", "ledger"] {
        projection_request.fields.insert(field.to_string());
    }
    if prepared.after.is_some() {
        projection_request
            .fields
            .insert("after_condition".to_string());
        projection_request.fields.insert("arrival".to_string());
    }
    if global.verbose && projection_request.verbosity == ProjectionVerbosity::Min {
        projection_request.verbosity = ProjectionVerbosity::Normal;
    }
    let mut projected = project_record(&payload, &projection_request)
        .map_err(|error| CliError::device(error.to_string()))?;
    // Workflow #410 item 1: after an action, its result by default: the after page's projection
    // when the page is known, otherwise the after frame's path and preview path. It joins the
    // answer after the Min projection of the operation members, so they keep their budget, and it
    // is in the details of a failure too.
    if let Some(attachment) = super::frame::after_attachment(
        record,
        space,
        flags.bool("--preview"),
        projection_request.verbosity == ProjectionVerbosity::Min,
    )? {
        projected["after_attachment"] = attachment;
    }
    // #411 A19: in every answer and every failure's details, `arrival` is the last member.
    Ok(OperationAnswer {
        payload,
        projected: arrival_last(projected),
    })
}

/// #463 L1: the Runtime's side of `do --capture --record` (`RecordStepPorts`): the one Lab
/// operation the command sends, the answer it projects from the Runtime's answer, and the capture
/// of the next frame, as `capture --record` takes its frame.
struct RuntimeStep<'a> {
    global: &'a GlobalOptions,
    flags: &'a FlagArgs,
    instance: &'a str,
    session: &'a actingcommand_runtime_client::RuntimeDebugSession,
    /// The request and its frames, sent once.
    request: Option<ContainedLabOperationRequest>,
    frames: Option<actingcommand_contract::ObservationFramePlan>,
    /// Workflow #392 DA-2b-C1b: the package's base, which the answer's frame statements read.
    package_base: (u32, u32),
    /// The next frame's device configuration, resolved for the lock's instance before anything
    /// was written or pressed (fix round 1); `None` without `--next-frame-after-ms`.
    next_frame_device: Option<crate::DeviceRuntimeConfig>,
    /// The operation's answer, once the Runtime answered an input performed or of unknown
    /// outcome; the answer the command prints, with its `record`.
    answer: Option<Value>,
    /// The next frame's capture, as `capture --record` answers it but its `record`.
    next_frame: Option<Value>,
}

impl RecordStepPorts for RuntimeStep<'_> {
    /// The input as `do --capture --record` sends it, once: an input performed or of unknown
    /// outcome answers what the recording takes of it (and keeps the operation's answer); one not
    /// performed answers the operation's own error, as before.
    fn press(&mut self, _plan: &ClickPlan) -> CliOutcome<CommitClickRequest> {
        let (Some(request), Some(frames)) = (self.request.take(), self.frames.take()) else {
            return Err(CliError::device(
                "do --capture --record sends its input once; it was sent already",
            ));
        };
        let verified = self
            .session
            .run_contained_lab_operation(self.instance, request, frames)
            .map_err(lab_operation_call_error)?;
        let answered = operation_answer(
            self.global,
            self.flags,
            self.instance,
            &verified,
            self.package_base,
        )?;
        let record = &verified.operation().record;
        if !matches!(record.effect, EffectDisposition::NotPerformed) {
            let commit = commit_request(record, &answered.payload)?;
            self.answer = Some(answered.projected);
            return Ok(commit);
        }
        match &record.failure {
            None => Err(CliError::device(
                "do --capture --record: the Runtime reported the click as not performed without a \
                 failure; nothing was recorded",
            )
            .with_details(answered.projected)),
            Some(failure) => Err(operation_failure_error(
                failure,
                with_target_types(answered.projected, verified.receipt().outcome()),
            )),
        }
    }

    fn wait(&mut self, duration: std::time::Duration) {
        std::thread::sleep(duration);
    }

    /// One frame through the Runtime, as `capture --record` takes it without `--require-fresh`, on
    /// the device configuration `begin_record_step` resolved before the press.
    fn capture(&mut self) -> CliOutcome<AttachFrameRequest> {
        let device_config = self.next_frame_device.as_ref().ok_or_else(|| {
            CliError::device(
                "do --capture --record resolves the next frame's device configuration before the \
                 press, and none was resolved",
            )
        })?;
        let captured = crate::commands::capture_for_command(
            device_config,
            device_config.capture_backend,
            false,
            std::time::Duration::ZERO,
        )?;
        let frame = captured.frame;
        let png = frame
            .png_for_artifact()
            .map_err(|error| CliError::device(error.to_string()))?;
        self.next_frame = Some(json!({
            "width": frame.width,
            "height": frame.height,
            "capture_backend_used": frame.backend_name.as_str(),
            "adb_source": device_config.adb_source.as_str(),
            "adb_warning": device_config.adb_warning,
            "capture_backend_attempts": captured.attempts,
            "freshness": captured.freshness,
        }));
        Ok(AttachFrameRequest {
            png,
            source: "lab_capture".to_string(),
            runtime_artifact: None,
            capture_backend: Some(frame.backend_name.as_str().to_string()),
            freshness: Some(OpaqueJson::from_serializable(&captured.freshness)?),
        })
    }

    /// The owner's direction of 12-20: the Runtime asked, on a connection of its own, how it maps
    /// a first frame of a display that is a pure scale of the recording's base.
    fn judge_display(&mut self, question: &actingcommand_lab::DisplayQuestion) -> CliOutcome<()> {
        crate::commands::judge_recorded_display(question, None)
    }
}

/// #463 L1: the answer of `do --capture --record`: the operation's answer with the recording's
/// `record` (with a mark request, `record.mark`, `record mark`'s output) and, with a next frame,
/// `next_frame`, `capture --record`'s answer with the wait (`after_ms`) and the file (`out`). An
/// error after the input carries the operation's answer in its details (`operation`), as before.
/// #463 S1-7 fix round 2: `hold_warning`, the word of the status read before the press
/// (`instance_not_held`, `instance_hold_unread`), in `record.warnings`, of the answer and of a
/// failure's details that carry `record`.
fn recorded_answer(
    performed: CliOutcome<RecordStepOutcome>,
    answer: Option<Value>,
    next_frame: Option<Value>,
    hold_warning: Option<&'static str>,
) -> CliOutcome<Value> {
    let outcome = match performed {
        Ok(outcome) => outcome,
        Err(mut error) => {
            crate::commands::add_hold_warning_to_failure(&mut error, hold_warning);
            if let Some(answer) = answer {
                let mut details = error.details.take().unwrap_or_else(|| json!({}));
                if let Some(object) = details.as_object_mut() {
                    object.insert("operation".to_string(), answer);
                }
                error = error.with_details(details);
            }
            return Err(error);
        }
    };
    let mut projected = answer.ok_or_else(|| {
        CliError::device("do --capture --record recorded a press the Runtime did not answer")
    })?;
    let mut record = encoded(&outcome.click)?;
    if let Some(mark) = &outcome.mark {
        record["mark"] = encoded(mark)?;
    }
    crate::commands::add_hold_warning(&mut record, hold_warning);
    projected["record"] = record;
    if let Some(next) = &outcome.next_frame {
        let mut frame = next_frame.unwrap_or_else(|| json!({}));
        frame["after_ms"] = json!(next.after_ms);
        frame["out"] = json!(next.out);
        frame["record"] = encoded(&next.record)?;
        projected["next_frame"] = frame;
    }
    Ok(projected)
}

/// A part of the recording's answer as JSON.
fn encoded<T: serde::Serialize>(value: &T) -> CliOutcome<Value> {
    serde_json::to_value(value)
        .map_err(|error| CliError::usage(format!("failed to encode the record: {error}")))
}

/// Workflow #433 LABDO-1: the answer of a Lab operation call (`do --capture`, element,
/// coordinates or `--operation`) that returned an error. When the Runtime answered the request
/// and a check of the runtime client after the receipt failed (the error carries the Runtime's
/// answer), the operation ran as the receipt reports, so it is never a device error:
/// `lab_operation_check_failed`, exit 5 (a Runtime or state failure), with the receipt's
/// `req_id`, `correlation_id` and `receipt_state`, the `effect` and `executed` its record reports
/// (as an answer of `do` states them), the record's `failure` (`null` when it reports none), and
/// the client's own `client_code` and `client_message`. A call the Runtime refused or never
/// answered stays a device error, as before. Workflow #434 LAB-2b: on the command line the CLI
/// module's line exits 1 with it; a `--via` line (MCP's actinglab child) still exits 5.
pub(crate) fn lab_operation_call_error(error: RuntimeClientError) -> CliError {
    let Some(answer) = error.lab_operation_answer() else {
        return CliError::device(error.to_string());
    };
    let client_message = error.to_string();
    let effect = match answer.effect {
        Some(EffectDisposition::Performed) => "performed",
        Some(EffectDisposition::NotPerformed) => "not performed",
        Some(EffectDisposition::Indeterminate) => "indeterminate",
        None => "unknown (the receipt carries no Lab operation record)",
    };
    CliError::new(
        ErrorKind::RuntimeUnavailable,
        crate::codes::ActinglabCode::LabOperationCheckFailed.as_str(),
        format!(
            "the Runtime answered the Lab operation and reports its effect as {effect}; a check of \
             the client after the receipt then failed, so do not send it again as though it had \
             not run: {client_message}"
        ),
        &[],
    )
    .with_details(json!({
        "req_id": answer.request_id,
        "correlation_id": answer.correlation_id,
        "receipt_state": answer.receipt_state,
        "effect": answer.effect,
        "executed": match answer.effect {
            Some(EffectDisposition::Performed) => Some(true),
            Some(EffectDisposition::NotPerformed) => Some(false),
            Some(EffectDisposition::Indeterminate) | None => None,
        },
        "failure": answer.failure,
        "client_code": error.code().as_str(),
        "client_message": client_message,
    }))
}

/// #411 A19: the error a failed online `do` answers, its details the operation's answer. A timed
/// out arrival is "the page did not arrive", as a navigation step whose page did not arrive
/// answers it: `lab_arrival_timeout`, exit 3, blocked by the arrival page
/// (contained-lab-operation.md). An unresolvable element stays `capability_insufficient`, and any
/// other failure a device error.
fn operation_failure_error(failure: &LabOperationFailure, details: Value) -> CliError {
    let error = if failure.stage == LabOperationStage::Arrival
        && failure.code == SharedCode::LabArrivalTimeout.as_str()
    {
        CliError::safety_blocked(
            SharedCode::LabArrivalTimeout.as_str(),
            "the action was performed, but no frame sampled after it matched the requested page \
             before the arrival condition ended",
            &["arrival_page"],
        )
    } else if failure.code == RuntimeContractCode::LabElementUnavailable.as_str() {
        CliError::safety_blocked(
            "capability_insufficient",
            "the selected element is not resolvable in the current Runtime projection",
            &[],
        )
    } else if failure.code == SharedCode::LabTargetTypeMismatch.as_str() {
        // #411 A37: a recognition target id where the element id belongs.
        CliError::new(
            ErrorKind::UsageValidation,
            SharedCode::LabTargetTypeMismatch.as_str(),
            "do --capture takes the element id of an observation; the target is a recognition \
             target id of the package",
            &["target"],
        )
    } else {
        CliError::device(format!(
            "contained Lab operation failed at {:?}: {}",
            failure.stage, failure.code
        ))
    };
    error.with_details(details)
}

/// #411 A37: an online `do` answer with the expected and the received target type of a target of
/// the wrong type, as the receipt's outcome names them (`expected_target_type`,
/// `received_target_type`); `arrival` stays the last member (#411 A19). An outcome that names
/// neither leaves the answer as it is.
fn with_target_types(
    mut answer: Value,
    outcome: &actingcommand_contract::outcome::Outcome,
) -> Value {
    if let Some(object) = answer.as_object_mut() {
        for key in ["expected_target_type", "received_target_type"] {
            if let Some(value) = outcome.value(key) {
                object.insert(key.to_string(), value.clone());
            }
        }
    }
    arrival_last(answer)
}

/// #411 A19: an online `do` answer with its `arrival` as the last member, every other member in
/// its order and every value unchanged, so a reader that cuts the text (MCP's `raw_text`) loses
/// the arrival's samples first. An answer without `arrival` is returned as it is.
fn arrival_last(mut answer: Value) -> Value {
    if let Some(object) = answer.as_object_mut()
        && let Some(arrival) = object.shift_remove("arrival")
    {
        object.insert("arrival".to_string(), arrival);
    }
    answer
}

/// LR-10 (#412 Lab B-3 S2, design §1.2): online `do --operation <id> --capture`. The Runtime runs
/// the operation `<id>` of the package's entry task as the kernel runs it in a run, attempt 1
/// drawing its point from `--seed` when given. The kernel's admission of the package and of the
/// operation runs here first, as the Runtime's does, so an id it does not run this way is
/// refused (exit 2) before any Runtime connection; the package's task timeout bounds the receipt
/// wait (design §2.4). The answer is online `do`'s, with `operation` (as the prepared record
/// states it), `end` and `attempts`; its exit is [`declared_operation_error`]'s.
fn run_declared_operation(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<Value> {
    let operation_id = flags.required("--operation")?;
    let seed = super::super::lab_draw::seed_flag(flags)?;
    let instance = lab2_instance(global, flags);
    let reader = super::super::contained_resources::PackageInput::open(flags)?;
    // Realtime S5 fix round (the coordinator's rulings of 12-20 on S5, item 10): `do --capture
    // --operation` presses as `do --capture` does.
    let mut judging: Option<(crate::realtime::PressPlace, crate::realtime::Seen)> = None;
    // Item 14: whether its press went out, or may have.
    let mut sent = false;
    let result = (|| {
        let path = reader.path();
        let request = ContainedLabOperationRequest {
            package_path: path
                .to_str()
                .ok_or_else(|| CliError::package_invalid("package path is not UTF-8"))?
                .to_string(),
            selection: LabOperationSelection::Operation {
                operation_id: operation_id.clone(),
                seed,
            },
            projection_hint: LabProjectionHint::default(),
            after: None,
        };
        request
            .validate()
            .map_err(|error| CliError::usage(error.code().as_str()))?;
        let (task_timeout, base) = declared_operation_admission(&instance, path, &operation_id)?;
        // #411 Lab L5: the frames the package's target consensus makes an observation take; the
        // after projection's transaction is part of the receipt wait.
        let (frames, _) = super::super::contained_resources::online_frame_plan(&instance, path)?;
        let session = begin_runtime_debug_session()?;
        judging = Some(realtime_judging(&instance)?);
        let ran =
            session.run_contained_lab_declared_operation(&instance, request, frames, task_timeout);
        sent = operation_sent(&ran);
        let verified = ran.map_err(lab_operation_call_error)?;
        let operation = verified.operation();
        let record = &operation.record;
        let prepared = &record.prepared;
        let result = record.operation_result.as_ref();
        let frame_summary = |frame: &Option<actingcommand_contract::LabOperationFrame>,
                             projection: &Option<
            actingcommand_contract::ContainedPageObservation,
        >| {
            frame.as_ref().map(|frame| json!({
                "frame_id":frame.observation.artifact().frame_id,
                "frame_sha256":frame.observation.artifact().sha256,
                "frame_sequence":frame.verified.sequence,
                "lease_valid_after_capture":frame.lease_valid_after_capture,
                "page":projection.as_ref().map(|projection| &projection.projection.page),
                "status":projection.as_ref().map(|projection| projection.status),
                "projection_sequence":projection.as_ref().map(|projection| projection.projection_sequence),
            }))
        };
        let mut payload = json!({
            "req_id":verified.receipt().request_id(), "correlation_id":verified.receipt().correlation_id(),
            "state":if record.failure.is_none() { "completed" } else { "failed" },
            "instance":instance, "lease_id":prepared.lease_id, "action_id":record.input_action_id,
            "executed":match record.effect {
                EffectDisposition::Performed => Some(true),
                EffectDisposition::NotPerformed => Some(false),
                EffectDisposition::Indeterminate => None,
            }, "effect":record.effect,
            "actual_input":prepared.action,
            "operation":prepared.operation,
            "end":result.map(|result| result.end),
            "attempts":result.map(|result| &result.attempts),
            "before":frame_summary(&prepared.before_frame, &None),
            "after":frame_summary(&record.after_frame, &record.after_projection),
            "device":{"authority":"runtime_execution_kernel"},
            "ledger":{"authority":"runtime_global_ledger", "prepared_sequence":record.prepared_artifact.verified.sequence,
                "input_sequence":record.input_event.map(|event| event.sequence),
                "terminal_sequence":operation.terminal_artifact.verified.sequence},
            "failure":record.failure, "cleanup_failure":record.cleanup_failure,
        });
        // Workflow #410 item 1: the coordinate system of the frame attempt 1 pressed on, else of
        // the frame the operation took last. Workflow #392 DA-5ab: the package's base, on a
        // display of another size. Workflow #392 DA-2b-C1b (the coordinator's ruling): the after
        // projection's frame, when the operation has one, says which form (on a translation the
        // scale frame's); without one the form is the base's, as before.
        let space = super::frame::ProjectionSpace::new(
            base,
            record.after_projection.as_ref().map_or(base, |observed| {
                (
                    observed.projection.frame.width,
                    observed.projection.frame.height,
                )
            }),
        );
        if let Some(frame) = prepared
            .before_frame
            .as_ref()
            .or(record.after_frame.as_ref())
        {
            payload["frame_coordinates"] =
                space.coordinates((frame.observation.width(), frame.observation.height()));
        }
        if global.verbose || flags.bool("--verbose") || flags.bool("--pretty") {
            payload["operation_record"] = json!(operation);
        }
        let evidence_id = payload["req_id"]
            .as_str()
            .ok_or_else(|| CliError::device("verified request ID is not canonical"))?
            .to_string();
        let mut projection_request = lab2_projection_request(flags, Some(evidence_id));
        for field in ["effect", "executed", "failure", "ledger", "end"] {
            projection_request.fields.insert(field.to_string());
        }
        if global.verbose && projection_request.verbosity == ProjectionVerbosity::Min {
            projection_request.verbosity = ProjectionVerbosity::Normal;
        }
        let mut projected = project_record(&payload, &projection_request)
            .map_err(|error| CliError::device(error.to_string()))?;
        // Workflow #410 item 1: the after page's projection when it is known, otherwise the
        // after frame's path and preview path; in the details of a failure too.
        if let Some(attachment) = super::frame::after_attachment(
            record,
            Some(space),
            flags.bool("--preview"),
            projection_request.verbosity == ProjectionVerbosity::Min,
        )? {
            projected["after_attachment"] = attachment;
        }
        match declared_operation_error(result.map(|result| result.end), record.failure.as_ref()) {
            Some(error) => Err(error.with_details(projected)),
            None => Ok(projected),
        }
    })();
    // The logical publication's generation stays referenced throughout the RPC and validation.
    let finished = super::super::contained_resources::finish_package_use(result, reader.close());
    // Realtime S5 fix round (items 2 and 10): the judgement after the operation's press; item 14:
    // after one that failed once it pressed, or may have, too.
    crate::realtime::answer_unlooked(finished, judging, sent)
}

/// LR-10 (#412 Lab B-3 S2, design §1.2): the kernel's admission of the package at `path` and of
/// its declared operation `operation_id`, as the Runtime admits them, before any Runtime
/// connection: a package the kernel refuses is `package_invalid`, an operation it does not run
/// this way (`contained_task_declared_operation_unknown`, `_unsupported`) its own code with its
/// values as details; both exit 2. Answers the package's task timeout and (Workflow #392 DA-5ab)
/// its base, the size the Runtime brings the operation's frames to.
fn declared_operation_admission(
    instance: &str,
    path: &std::path::Path,
    operation_id: &str,
) -> CliOutcome<(std::time::Duration, (u32, u32))> {
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_millis(
            ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS,
        ))
        .ok_or_else(|| CliError::package_invalid("package admission deadline overflow"))?;
    let task = actingcommand_lab::PreparedContainedTask::load_path(instance, path, None, deadline)
        .map_err(|error| CliError::package_invalid(error.code().as_str()))?;
    task.declared_operation(operation_id).map_err(|error| {
        CliError::new(
            ErrorKind::UsageValidation,
            error.code().as_str(),
            format!(
                "do --operation {operation_id}: the package's entry task does not declare an \
                 operation of that id that the Lab runs as the Runtime runs it"
            ),
            &["operation"],
        )
        .with_details(Value::Object(error.outcome().values().clone()))
    })?;
    Ok((
        std::time::Duration::from_millis(task.effective_timing().task_timeout.milliseconds),
        task.resolution(),
    ))
}

/// Design §1.2 "Exits": the kernel's codes of a declared operation that stopped because the
/// screen was not the operation's page, its candidate withdrew.
const DECLARED_PAGE_CODES: [&str; 2] = [
    "contained_task_declared_operation_page_mismatch",
    "contained_task_operation_candidates_exhausted",
];
/// Its guard refused, the screen was not stable or not still before the input.
const DECLARED_GUARD_CODES: [&str; 3] = [
    "contained_task_guard_refused",
    "contained_task_input_stability_unconfirmed",
    "contained_task_input_still_unconfirmed",
];
/// The step's page did not arrive, or an error page did.
const DECLARED_ARRIVAL_CODES: [&str; 3] = [
    "contained_task_step_unconfirmed",
    "page_confirmation_failed",
    "contained_task_error_page_reached",
];
/// The package's task timed out; after an input (at `arrival`) the page did not arrive.
const DECLARED_TIMEOUT_CODE: &str = "contained_task_timeout";

/// LR-10 (#412 Lab B-3 S2, design §1.2 "Exits"): how `do --operation` exits. 0 (no error) when the
/// operation ended `confirmed` or `run_completed`; 3, `safety_blocked` with the failure's code,
/// when it stopped on the screen: blocked by `page` (not the operation's page, the candidate
/// withdrew), `guard` (the guard refused, the screen was not stable or not still), or
/// `arrival_page` (the step's page did not arrive, an error page did, the task timed out after
/// an input, or the operation asked for recovery); anything else 4, a device error, as today.
fn declared_operation_error(
    end: Option<LabOperationEnd>,
    failure: Option<&LabOperationFailure>,
) -> Option<CliError> {
    if matches!(
        end,
        Some(LabOperationEnd::Confirmed | LabOperationEnd::RunCompleted)
    ) {
        return None;
    }
    let Some(failure) = failure else {
        return Some(CliError::device(
            "contained Lab operation ended without its failure",
        ));
    };
    let code = failure.code.as_str();
    let blocked_by = if matches!(end, Some(LabOperationEnd::RecoveryRequested))
        || DECLARED_ARRIVAL_CODES.contains(&code)
        || (code == DECLARED_TIMEOUT_CODE && failure.stage == LabOperationStage::Arrival)
    {
        "arrival_page"
    } else if DECLARED_PAGE_CODES.contains(&code) {
        "page"
    } else if DECLARED_GUARD_CODES.contains(&code) {
        "guard"
    } else {
        return Some(CliError::device(format!(
            "contained Lab operation failed at {:?}: {}",
            failure.stage, failure.code
        )));
    };
    Some(CliError::safety_blocked(
        failure.code.clone(),
        format!(
            "do --operation stopped on the screen at {:?}: {}",
            failure.stage, failure.code
        ),
        &[blocked_by],
    ))
}

/// The input `do --capture --record` presses for the open step's planned click, as the kernel
/// presses the click the recording generates for it: a tap at its point; a drag (Workflow #390
/// LAB-2) as one swipe from its point to its end point over its duration; a long press (#411 Lab
/// L3) as a long tap at its point over its duration.
fn recorded_click_selection(plan: &ClickPlan) -> CliOutcome<LabOperationSelection> {
    let action = match (plan.gesture, plan.to_point) {
        (None, _) => InputAction::Tap {
            x: plan.point.x,
            y: plan.point.y,
        },
        (Some(ClickGesture::LongPress { duration_ms }), _) => InputAction::LongTap {
            x: plan.point.x,
            y: plan.point.y,
            duration_ms,
        },
        (Some(ClickGesture::Drag { duration_ms, .. }), Some(to)) => InputAction::Swipe {
            x1: plan.point.x,
            y1: plan.point.y,
            x2: to.x,
            y2: to.y,
            duration_ms,
        },
        (Some(ClickGesture::Drag { .. }), None) => {
            return Err(CliError::usage(
                "do --capture --record: the planned drag of the open step names no end point",
            ));
        }
        // #411 Lab BD: the recording refuses to plan a brake drag (`record_plan_click`), so no
        // plan carries one; a Lab operation has no input for it. Workflow #406 T4: nor a path
        // drag.
        (
            Some(
                gesture @ (ClickGesture::SingleTouchDragWithVerticalBrakeV1 { .. }
                | ClickGesture::SingleTouchPathDragV1 { .. }),
            ),
            _,
        ) => {
            return Err(CliError::safety_blocked(
                actingcommand_lab::LabCode::RecordGestureExecutionUnsupported.as_str(),
                format!(
                    "do --capture --record: a Lab operation does not press the {} of the open step",
                    gesture.kind()
                ),
                &["session_record"],
            )
            .with_details(json!({"step": plan.step, "gesture": gesture})));
        }
    };
    Ok(LabOperationSelection::Coordinates { action })
}

/// Workflow #392 DA-5, the train of DA-5ab and DA-5cd (its rule R4; `contracts/lab-recording.md`,
/// "A recording's size"): what `do --capture --record` checks before its press, so that nothing is
/// sent before the recording is known to take it. First the one judgement `record stop` makes of
/// the recording (`record_size_not_base`); then one frame of the instance through the Runtime, as
/// `tap --record` captures the frame before its press, judged as a frame that enters the
/// recording is (`record_display_not_base` for a recording without a frame,
/// `record_size_not_base`, `record_frame_size_mismatch` when the display changed during the
/// recording). The frame is not stored: the Lab operation takes its own before frame. A display
/// that is not the base size is so refused before anything is pressed or written; a recording is
/// never made of reduced frames. The train's fix round 1 (review B, (l)): the frame's width and
/// height are the ones the Runtime's observation answers, in the reference of the frame it
/// committed for it (`InputFrameReference`, as Workflow #434 LW-1's plain press takes it through
/// `observe_runtime_frame_reference`, one `ObserveReadonly` on a connection of its own); the frame is
/// neither read back nor decoded. A capture that fails, or an observation that names no frame, is
/// `device_error`, and nothing is pressed or written.
fn recorded_press_check(lock: &RecordingLock, instance: &str) -> CliOutcome<()> {
    actingcommand_lab::record_size_check(lock)?;
    let endpoint = crate::runtime_capture_backend::RuntimeCaptureEndpoint::new(
        instance.to_owned(),
        crate::runtime_state_root()?,
    );
    let frame = crate::runtime_capture_backend::observe_runtime_frame_reference(&endpoint)
        .map_err(|error| {
            CliError::device(format!(
                "the frame before the press could not be captured: {error}; nothing was pressed"
            ))
        })?
        .ok_or_else(|| {
            CliError::device(
                "the Runtime's observation before the press carries no frame reference, so its \
                 size is not known; nothing was pressed",
            )
        })?;
    actingcommand_lab::record_frame_check(
        lock,
        (frame.width, frame.height),
        "the frame captured before the press",
    )?;
    // The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
    // display, item 6): on a display that is a pure scale of the recording's base, the Runtime is
    // asked how it maps the frame under the display layout rule in effect before the marks are
    // written or anything is pressed: a translation (whose coordinate selection the Lab operation
    // would refuse only after the marks were written) and every other refusal end the call here.
    // On a display of the base size nothing is asked, as before.
    if actingcommand_lab::is_base_size(frame.width, frame.height) {
        return Ok(());
    }
    if let Some(question) =
        actingcommand_lab::record_display_question(lock, (frame.width, frame.height))?
    {
        crate::commands::judge_recorded_display(&question, Some(frame.frame_id))?;
    }
    Ok(())
}

fn selection(flags: &FlagArgs) -> CliOutcome<LabOperationSelection> {
    let tap = flags.values("--tap");
    let swipe = flags.values("--swipe");
    if flags.positionals.len() + tap.len() + swipe.len() != 1 {
        return Err(CliError::usage(
            "do --capture requires exactly one current <element-id>, --tap <x,y>, or --swipe <x1,y1,x2,y2,duration-ms>",
        ));
    }
    if let Some(id) = flags.positionals.first() {
        return Ok(LabOperationSelection::Element { id: id.clone() });
    }
    let (text, expected) = if let Some(tap) = tap.first() {
        (tap, 2)
    } else {
        (&swipe[0], 5)
    };
    let values = text.split(',').collect::<Vec<_>>();
    if values.len() != expected {
        return Err(CliError::usage(
            "Lab coordinates must be comma-separated integers",
        ));
    }
    let coordinate = |index: usize| {
        values[index]
            .parse::<i32>()
            .map_err(|_| CliError::usage("Lab coordinates must be i32 integers"))
    };
    let action = if expected == 2 {
        InputAction::Tap {
            x: coordinate(0)?,
            y: coordinate(1)?,
        }
    } else {
        InputAction::Swipe {
            x1: coordinate(0)?,
            y1: coordinate(1)?,
            x2: coordinate(2)?,
            y2: coordinate(3)?,
            duration_ms: values[4].parse::<u64>().map_err(|_| {
                CliError::usage("swipe duration must be a positive millisecond integer")
            })?,
        }
    };
    Ok(LabOperationSelection::Coordinates { action })
}

/// Plans the recorded click: the instance check, the recording lock and the point inside
/// the open step's rectangle (`--tap-rect` declares it, `--tap` picks the point; Workflow #406
/// T4: with `--seed`, `draw` draws it). #463 L1: with `--mark-request <file>` or
/// `--mark-request-json <json>` the `record mark` request of the open step is applied and
/// self-tested first, by `record mark`'s code, and with `--next-frame-after-ms <ms>` (and
/// `--next-frame-out <png>`) the next frame is taken after a performed press; nothing is written
/// before the input is sent. Fix round 1: the next frame's device configuration is resolved here,
/// for the instance the lock names, after the lock and before the step is planned; an error there
/// ends the call before anything is written or pressed.
fn begin_record_step(
    global: &GlobalOptions,
    flags: &FlagArgs,
    draw: Option<actingcommand_lab::DriveDraw>,
) -> CliOutcome<RecordStepBegun> {
    let instance = lab2_instance(global, flags);
    let mark = match (
        flags.optional("--mark-request"),
        flags.optional("--mark-request-json"),
    ) {
        (Some(_), Some(_)) => {
            return Err(CliError::usage(
                "do --capture --record takes --mark-request <file> or --mark-request-json <json>, \
                 not both",
            ));
        }
        (Some(path), None) => Some(crate::commands::read_mark_request_file(&path)?),
        (None, Some(text)) => Some(parse_mark_request(&text)?),
        (None, None) => None,
    };
    let next_frame_after_ms = flags
        .optional("--next-frame-after-ms")
        .map(|value| {
            value.parse::<u64>().map_err(|_| {
                CliError::usage(format!(
                    "--next-frame-after-ms takes a whole number of milliseconds, got {value}"
                ))
            })
        })
        .transpose()?;
    let next_frame_out = flags.optional_path("--next-frame-out");
    let tap_rect = match flags.values("--tap-rect").as_slice() {
        [] => None,
        [value] => Some(crate::commands::parse_record_mark_rect(
            value,
            "--tap-rect",
        )?),
        _ => return Err(CliError::usage("--tap-rect may be given once")),
    };
    let tap = match flags.values("--tap").as_slice() {
        [] => None,
        [value] => {
            let parts = value.split(',').map(str::trim).collect::<Vec<_>>();
            let [x, y] = parts.as_slice() else {
                return Err(CliError::usage(format!("--tap must be x,y, got {value}")));
            };
            let coordinate = |text: &str| {
                text.parse::<i32>()
                    .map_err(|_| CliError::usage("Lab coordinates must be i32 integers"))
            };
            Some(RecordPoint {
                x: coordinate(x)?,
                y: coordinate(y)?,
            })
        }
        _ => return Err(CliError::usage("--tap may be given once")),
    };
    // Workflow #390 LAB-2: `--swipe x1,y1,x2,y2,ms` executes the open step's declared drag.
    let swipe = match flags.values("--swipe").as_slice() {
        [] => None,
        [value] => {
            let parts = value.split(',').map(str::trim).collect::<Vec<_>>();
            let [x1, y1, x2, y2, duration] = parts.as_slice() else {
                return Err(CliError::usage(format!(
                    "--swipe must be x1,y1,x2,y2,duration-ms, got {value}"
                )));
            };
            let coordinate = |text: &str| {
                text.parse::<i32>()
                    .map_err(|_| CliError::usage("Lab coordinates must be i32 integers"))
            };
            Some(PlannedSwipe {
                from: RecordPoint {
                    x: coordinate(x1)?,
                    y: coordinate(y1)?,
                },
                to: RecordPoint {
                    x: coordinate(x2)?,
                    y: coordinate(y2)?,
                },
                duration_ms: duration.parse::<u64>().map_err(|_| {
                    CliError::usage("swipe duration must be a positive millisecond integer")
                })?,
            })
        }
        _ => return Err(CliError::usage("--swipe may be given once")),
    };
    if swipe.is_some() && (tap.is_some() || tap_rect.is_some()) {
        return Err(CliError::usage(
            "do --capture --record takes --swipe or --tap/--tap-rect, not both",
        ));
    }
    let lock =
        crate::commands::record_flag_begin(global, flags, &instance, "do --capture --record")?;
    let next_frame_device = next_frame_after_ms
        .map(|_| next_frame_device_config(global, lock.instance()))
        .transpose()?;
    let planned = record_plan_step(
        &lock,
        &RecordStepRequest {
            mark,
            click: PlanClickRequest {
                tap,
                tap_rect,
                swipe,
                draw,
            },
            next_frame_after_ms,
            next_frame_out,
        },
        crate::offline_ocr::lab_ocr(),
    )?;
    Ok(RecordStepBegun {
        lock,
        planned,
        next_frame_device,
    })
}

/// `do --capture --record` planned under its recording lock: the lock, held to the end of the
/// command; the planned step; and (#463 L1 fix round 1) the device configuration of the next
/// frame's capture, when one is asked for.
struct RecordStepBegun {
    lock: RecordingLock,
    planned: PlannedStep,
    next_frame_device: Option<crate::DeviceRuntimeConfig>,
}

/// The device configuration `capture --record` would capture `instance`'s frame with: the user
/// configuration's entry of the instance the recording lock names, with the global options'
/// backend choices (#463 L1 fix round 1).
fn next_frame_device_config(
    global: &GlobalOptions,
    instance: &str,
) -> CliOutcome<crate::DeviceRuntimeConfig> {
    let config = crate::read_user_config()?;
    let named = GlobalOptions {
        instance: Some(instance.to_owned()),
        ..global.clone()
    };
    crate::device_config(&named, &config)
}

/// What the recording takes of the Runtime's answer to the planned click (its effect, its ids,
/// its failure and the frame summaries before and after, marked informational), as `do --capture
/// --record` has recorded it since #336.
fn commit_request(
    record: &actingcommand_contract::LabOperationRecord,
    payload: &Value,
) -> CliOutcome<CommitClickRequest> {
    let opaque = |value: Option<Value>| -> CliOutcome<Option<OpaqueJson>> {
        value
            .filter(|value| !value.is_null())
            .map(|value| OpaqueJson::from_serializable(&value))
            .transpose()
    };
    let informational = |field: &str| -> Option<Value> {
        payload.get(field).cloned().map(|mut value| {
            if let Some(object) = value.as_object_mut() {
                object.insert("informational".to_string(), Value::Bool(true));
            }
            value
        })
    };
    let prepared = &record.prepared;
    // Workflow #336 PKG-S2 (option 丙): the carrier package by its `package_id`.
    let carrier = json!({
        "package_label": prepared.package_label
    });
    Ok(CommitClickRequest {
        effect: if matches!(record.effect, EffectDisposition::Performed) {
            ClickEffect::Performed
        } else {
            ClickEffect::Indeterminate
        },
        has_failure: record.failure.is_some(),
        carrier_package: Some(OpaqueJson::from_serializable(&carrier)?),
        req_id: opaque(payload.get("req_id").cloned())?,
        correlation_id: opaque(payload.get("correlation_id").cloned())?,
        action_id: opaque(payload.get("action_id").cloned())?,
        lease_id: opaque(payload.get("lease_id").cloned())?,
        failure: record
            .failure
            .as_ref()
            .map(OpaqueJson::from_serializable)
            .transpose()?,
        before: opaque(informational("before"))?,
        after: opaque(informational("after"))?,
    })
}

// #411 A19 (exec key 93): a timed-out arrival answers `lab_arrival_timeout` (exit 3); `arrival`
// is the answer's last member.
#[cfg(test)]
#[path = "../tests/gate_0122_a19.rs"]
mod gate_0122_a19;

// #411 E2 T3 (A37): a recognition target id where the element id belongs answers
// `lab_target_type_mismatch` with the expected and the received target type.
#[cfg(test)]
#[path = "../tests/gate_411_e2.rs"]
mod gate_411_e2;

// #411 Lab L3 (exec key 97): `do --capture --record` and `ensure` press a long press as a long
// tap.
#[cfg(test)]
#[path = "../tests/gate_lab_l3.rs"]
mod gate_lab_l3;

// #412 Lab B-3 S2 (apps key 91): how `do --operation` exits.
#[cfg(test)]
#[path = "../tests/gate_412_b3_s2_exit.rs"]
mod gate_412_b3_s2_exit;

// Workflow #433 LABDO-1: a Lab operation the Runtime answered whose client check then failed
// answers `lab_operation_check_failed` with its req_id and effect, exit 5, never `device_error`.
#[cfg(test)]
#[path = "../tests/gate_433_labdo1.rs"]
mod gate_433_labdo1;
