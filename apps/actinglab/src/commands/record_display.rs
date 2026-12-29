// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
//! display, items 3, 4 and 6; `contracts/lab-recording.md`, "A recording's size"): how actinglab
//! asks the Runtime how its own frame gate maps a frame of a display that is a pure scale of a
//! recording's base under the display layout rule in effect (`DisplayRuleView`, the game root's
//! own declaration, else the instance's rule, else none), before a recording is started on such a
//! display, before its first frame of such a display is stored, and before `do --capture --record`
//! presses on one.
//!
//! - Under the identity and a pure scale the recording goes on. An explicit display frame at
//!   the start requires a pure scale and the phone frame's own recorded rotation.
//! - A translation is refused `display_map_unresolved` (`translation_unsupported`) at
//!   `display_map_build` with the frame's and the base's sizes: the frames a run reads there are
//!   the scale frame, not the base the recording would hold.
//! - A refusal of the frame gate is refused with the Runtime's outcome, its code and values
//!   unchanged.
//! - A question that cannot be answered (a Runtime that does not serve the request, which drops the
//!   connection, `runtime_operation_unsupported`; a request it refuses, with its own code; an answer
//!   that does not read, `runtime_result_unexpected`; nothing listening) is refused with its own
//!   code: such a display is never taken as a pure scale unasked.
//!
//! On a display of the base's size nothing is asked.

use crate::{CliError, CliOutcome, ErrorKind, runtime_state_root};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureExtent, CaptureFrameShape, CaptureRotationObservation, CaptureRotationSource,
    DisplayMapKind, DisplayRuleSource, DisplayRuleView, FrameId,
};
use actingcommand_lab::DisplayQuestion;
use actingcommand_runtime_client::{ClientCode, ClientLocation, RuntimeClient, RuntimeClientError};
use serde_json::Value;

/// [`judge_recorded_display_on`] on a connection of its own to the Runtime of this installation.
pub(crate) fn judge_recorded_display(
    question: &DisplayQuestion,
    frame: Option<FrameId>,
) -> CliOutcome<()> {
    let client = RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .map_err(crate::runtime_slice_cli::map_runtime_error)?;
    let frame = frame.filter(|_| crate::runtime_revision::takes_frame_of_display_rule_view());
    judge_recorded_display_on(&client, question, frame).map(|_| ())
}

/// `record start` has no capture of its own. If the caller names a phone frame it must be
/// found on this instance at the size asked. An unknown rotation can still yield a map, so
/// an accepted map alone does not prove the frame was found.
pub(super) fn judge_start_display_on(
    client: &RuntimeClient,
    question: &DisplayQuestion,
    frame: Option<FrameId>,
) -> CliOutcome<()> {
    if frame.is_some() && !crate::runtime_revision::can_check_record_start_frame() {
        let unsupported = Outcome::new(ClientCode::RuntimeOperationUnsupported)
            .operation(ClientLocation::RuntimeDisplayRuleView.location());
        return Err(CliError::new(
            ErrorKind::DeviceInstance,
            unsupported.code().as_str(),
            "--display-frame-id requires an installation declaring runtime-client 45 or later",
            &["instance"],
        )
        .with_details(Value::Object(unsupported.values().clone())));
    }
    let view = judge_recorded_display_on(client, question, frame)?;
    if frame.is_none() {
        return Ok(());
    }
    if view.map_kind != Some(DisplayMapKind::Scale) {
        return Err(CliError::device(
            "--display-frame-id requires a pure scale of the recording's base",
        ));
    }
    let why = match view.frame_rotation {
        Some(CaptureRotationObservation::Observed {
            source: CaptureRotationSource::FrameHeader,
            ..
        }) => return Ok(()),
        Some(CaptureRotationObservation::Observed {
            source: CaptureRotationSource::PictureShape,
            rotation,
        }) => {
            if CaptureExtent::new(question.frame.0, question.frame.1)
                .is_some_and(|size| CaptureFrameShape::of(size).rotation() == rotation)
            {
                return Ok(());
            }
            "the iOS picture's recorded rotation disagrees with its shape"
        }
        Some(CaptureRotationObservation::Observed { .. }) => {
            "the rotation was not recorded by an ACIPB frame header or an iOS picture"
        }
        Some(CaptureRotationObservation::NotProvidedBySource) => {
            "the frame's producer recorded no rotation"
        }
        None => "the Runtime holds no whole frame of that ID and size for this instance",
    };
    Err(CliError::device(format!("--display-frame-id: {why}")))
}

/// The Runtime's own judgement: pass through a refusal or a translation before considering
/// any additional evidence the caller requires. Only callers on revision 45 or later name a frame.
fn judge_recorded_display_on(
    client: &RuntimeClient,
    question: &DisplayQuestion,
    frame: Option<FrameId>,
) -> CliOutcome<DisplayRuleView> {
    let (instance, game, base) = (&question.instance, &question.game, Some(question.base));
    let view = match frame {
        Some(frame) => {
            client.display_rule_view_of_frame(instance, game, question.frame, base, frame)
        }
        None => client.display_rule_view(instance, game, question.frame, base, None),
    }
    .map_err(|error| view_refused(question, error))?;
    match (view.map_kind, view.unresolved.as_ref()) {
        (Some(DisplayMapKind::Identity | DisplayMapKind::Scale), None) => Ok(view),
        (Some(DisplayMapKind::Translate), None) => {
            Err(translation_refused(view.rule_source, question))
        }
        (None, Some(refused)) => Err(unresolved_refused(refused, view.rule_source, question)),
        _ => Err(CliError::device(
            "the Runtime's answer of the display layout rule holds neither one map kind nor one \
             refusal; nothing was recorded or sent",
        )),
    }
}

/// How a refusal's text names where the Runtime's rule came from.
fn source_text(source: DisplayRuleSource) -> &'static str {
    match source {
        DisplayRuleSource::GameRoot => "the game root's display layout",
        DisplayRuleSource::Instance => "the instance's display layout rule",
        DisplayRuleSource::None => "no display layout rule",
    }
}

/// The refusal of a display the Runtime maps onto the recording's base by a translation under the
/// rule from `source`: `display_map_unresolved` (`translation_unsupported`) at `display_map_build`
/// with the frame's and the base's sizes (`actingcommand_lab::client_translation_refused`), its
/// values in `details`.
fn translation_refused(source: DisplayRuleSource, question: &DisplayQuestion) -> CliError {
    let refused = actingcommand_lab::client_translation_refused(question.base, question.frame);
    CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the Runtime maps a frame of {}x{} of {} onto the recording's base of {}x{} by a \
             translation under {} for the game {}: a run reads such a frame on its scale frame, \
             not on the base a recording holds, and a recording on such a display is not made \
             (its display_problem is in details); nothing was recorded or sent. Record on a \
             display of {}x{}, or on one the rule maps by a pure scale",
            question.frame.0,
            question.frame.1,
            question.instance,
            question.base.0,
            question.base.1,
            source_text(source),
            question.game,
            question.base.0,
            question.base.1
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone()))
}

/// The refusal of a display the Runtime's frame gate refuses under the rule from `source`: the
/// answer's outcome `refused` as it is, its code the refusal's and its values the `details`.
fn unresolved_refused(
    refused: &Outcome,
    source: DisplayRuleSource,
    question: &DisplayQuestion,
) -> CliError {
    CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the Runtime's frame gate does not map a frame of {}x{} of {} onto the recording's \
             base of {}x{} under {} for the game {} (its code and values, in details, are the \
             Runtime's answer); nothing was recorded or sent",
            question.frame.0,
            question.frame.1,
            question.instance,
            question.base.0,
            question.base.1,
            source_text(source),
            question.game
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone()))
}

/// A `DisplayRuleView` the Runtime refused or did not answer: a refusal with a receipt, its own
/// code and values in `details`; any other failure (no Runtime listening, a Runtime that does not
/// serve the request, an answer that does not read) mapped as every Runtime-backed Lab command
/// maps it, its own code. The display is never taken as a pure scale unasked.
fn view_refused(question: &DisplayQuestion, error: RuntimeClientError) -> CliError {
    let Some(outcome) = error.receipt_outcome() else {
        let mut mapped = crate::runtime_slice_cli::map_runtime_error(error);
        mapped.message = format!(
            "the Runtime could not be asked how it maps a frame of {}x{} of {} onto the \
             recording's base of {}x{} ({}); a recording on such a display is not made unasked, \
             and nothing was recorded or sent",
            question.frame.0,
            question.frame.1,
            question.instance,
            question.base.0,
            question.base.1,
            mapped.message
        );
        return mapped;
    };
    CliError::new(
        ErrorKind::DeviceInstance,
        outcome.code().as_str(),
        format!(
            "the Runtime refused to say how it maps a frame of {}x{} of {} onto the recording's \
             base ({}); nothing was recorded or sent",
            question.frame.0,
            question.frame.1,
            question.instance,
            outcome.code().as_str()
        ),
        &["instance"],
    )
    .with_details(Value::Object(outcome.values().clone()))
}
