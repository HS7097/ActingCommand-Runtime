// SPDX-License-Identifier: AGPL-3.0-only

//! #517 BRIEF (`contracts/contained-page-observation.md`, "The brief"; `contracts/lab-operations.json`,
//! the row `observe`): `observe --capture --brief`, one short line that says which page the
//! instance shows, what can be tapped there and what text was read there.
//!
//! - **The switch** (`--brief`; MCP `brief: true`) is read with `--capture` only (with `--scene` it
//!   is refused `conflicting` by the path's read list). Given with `--fields`, `--verbose`,
//!   `--pretty`, `--with-frame`, `--preview` or `--record` it is `validation_failed`
//!   (`argument_problem` `conflicting`) before anything is read or captured ([`refuse_conflicts`]).
//!   Without it every answer is as before, byte for byte.
//! - **The line** ([`answer`]): `{instance, page, matched, frame: [device width, device height],
//!   tap: [[name, x, y, w, h], …], gone: [name, …], text: [[field, value], …], omitted: {tap, gone,
//!   text}, truncated, projection: [sequence, the first 16 hex digits of content_sha256],
//!   warnings}`, from the projection the Runtime answered. `tap` is every element recognised whose
//!   input is a tap, in the projection's order, its rectangle in the device's pixels (the pixels
//!   the device commands take) on any display: the projection's frame (the base, or a translation's
//!   scale frame) mapped to the device frame by the display adapter's own map of a frame read back
//!   from its picture (`lab_display_map`), each rectangle rounded outward as the adapter rounds a
//!   projection box (`DisplayMap::device_evidence_box`). `gone` is every entry the projection lists
//!   as missing; `text` every value entry that read a text, `[field, null]` for one redacted. A name
//!   is the entry's label, else its resource id (a missing target's: its target id), never an
//!   element's long id, cut to at most 40 bytes at a character boundary.
//! - **The bound** (the coordinator's ruling of 12-16, point 1): the whole line actinglab prints
//!   for the answer, its `outcome` and `warnings` included, serialised as it is printed
//!   (`cli_module::own_line::success`, the line of the command line and of a `serve` child alike),
//!   is at most `MIN_PROJECTION_HARD_LIMIT_BYTES` (2048) bytes ([`printed_bytes`]: the outcome
//!   takes the bytes it takes, no constant). Over it, entries go from the end of `text`, then of
//!   `gone`, then of `tap`, one at a time until it fits; `omitted` counts each list's, `truncated`
//!   is true. `instance`, `page`, `matched`, `frame`, `projection` and `warnings` are never cut; a
//!   line of those alone over the bound is refused `observe_identity_limit_exceeded`.
//! - **The pins** ([`release_frame_pins`]): every frame the observation took has its Lab pin
//!   released through the Runtime once the observation stands (`ReleaseLabPin`, the pins found in
//!   the observation's records, `QueryEvents`); a pin not released is a warning
//!   `observe_frame_pin_kept` with why, and the line still stands. Nothing else is written, so the
//!   row stays `writes: false`; an observation that fails releases nothing, as without `--brief`;
//!   under the global `--dry-run` the pins are released all the same.

use super::*;
use actingcommand_contract::page_projection::{Geometry, PageProjection};
use actingcommand_contract::{FrameId, RequestId};
use actingcommand_ledger::MIN_PROJECTION_HARD_LIMIT_BYTES;

/// The switch that asks for the brief line.
pub(super) const BRIEF_FLAG: &str = "--brief";
/// The command whose line the brief line is.
const COMMAND: &str = "observe";
/// The most bytes a name of the line takes.
const NAME_MAX_BYTES: usize = 40;
/// The hex digits of the projection's content hash the line carries.
const DIGEST_DIGITS: usize = 16;
/// The most bytes one warning takes.
const WARNING_MAX_BYTES: usize = 160;
/// The warning of a frame whose Lab pin was not released.
const PIN_KEPT: &str = "observe_frame_pin_kept";
/// The warning of a projection the Runtime itself cut, whose lists are then not whole.
const PROJECTION_CUT: &str = "observe_projection_truncated";

/// What the brief line is made of: the instance's alias, the projection the Runtime answered, the
/// device frame's size, the projection's sequence and the warnings of the call.
pub(super) struct BriefSource<'a> {
    pub(super) instance: &'a str,
    pub(super) projection: &'a PageProjection,
    pub(super) device: (u32, u32),
    pub(super) sequence: u64,
    pub(super) warnings: Vec<String>,
}

/// Refuses `--brief` beside a switch or option that shapes or adds to the answer it replaces
/// (see the module header); `Ok` without `--brief`, whatever else is given.
pub(super) fn refuse_conflicts(global: &GlobalOptions, flags: &FlagArgs) -> CliOutcome<()> {
    if !flags.bool(BRIEF_FLAG) {
        return Ok(());
    }
    let given = [
        ("--fields", flags.optional("--fields").is_some()),
        ("--verbose", global.verbose || flags.bool("--verbose")),
        ("--pretty", flags.bool("--pretty")),
        ("--with-frame", flags.optional("--with-frame").is_some()),
        ("--preview", flags.bool("--preview")),
        ("--record", flags.bool("--record")),
    ];
    let conflicting = given
        .iter()
        .filter(|(_, given)| *given)
        .map(|(flag, _)| *flag)
        .collect::<Vec<_>>();
    let Some(first) = conflicting.first().copied() else {
        return Ok(());
    };
    Err(CliError::usage(format!(
        "observe --brief answers its own short line and is not given with {}",
        conflicting.join(", ")
    ))
    .with_details(json!({
        "argument": first,
        "argument_problem": "conflicting",
        "arguments": conflicting
            .iter()
            .map(|flag| json!({"argument": flag, "argument_problem": "conflicting"}))
            .collect::<Vec<_>>(),
    })))
}

/// The brief line of `source` (see the module header), cut to its bound.
pub(super) fn answer(source: BriefSource<'_>) -> CliOutcome<Value> {
    let projection = source.projection;
    let mut tap = taps(projection, source.device)?;
    let mut gone = projection
        .missing
        .iter()
        .map(entry_name)
        .collect::<Vec<_>>();
    let mut text = projection
        .fields
        .iter()
        .filter_map(field_text)
        .collect::<Vec<_>>();
    let mut warnings = source.warnings;
    if projection.output_truncated {
        warnings.push(format!(
            "{PROJECTION_CUT}: {} entries left out by the Runtime's projection",
            projection.omitted_count
        ));
    }
    let digest = projection
        .content_sha256
        .get(..DIGEST_DIGITS)
        .unwrap_or(projection.content_sha256.as_str());
    let (mut omitted_tap, mut omitted_gone, mut omitted_text) = (0usize, 0usize, 0usize);
    loop {
        let truncated = omitted_tap + omitted_gone + omitted_text > 0;
        let line = json!({
            "instance": source.instance,
            "page": projection.page,
            "matched": projection.matched,
            "frame": [source.device.0, source.device.1],
            "tap": tap,
            "gone": gone,
            "text": text,
            "omitted": {"tap": omitted_tap, "gone": omitted_gone, "text": omitted_text},
            "truncated": truncated,
            "projection": [source.sequence, digest],
            "warnings": warnings,
        });
        let bytes = printed_bytes(&line)?;
        if bytes <= MIN_PROJECTION_HARD_LIMIT_BYTES {
            return Ok(line);
        }
        if text.pop().is_some() {
            omitted_text += 1;
        } else if gone.pop().is_some() {
            omitted_gone += 1;
        } else if tap.pop().is_some() {
            omitted_tap += 1;
        } else {
            return Err(identity_over_bound(bytes));
        }
    }
}

/// The bytes of the whole line actinglab prints for the answer `answer`: its members and the
/// `outcome` the line adds, as the command line and a `serve` child build it
/// (`cli_module::own_line::success`) and serialise it (`Value`'s compact text); why not, when the
/// line does not encode.
fn printed_bytes(answer: &Value) -> CliOutcome<usize> {
    crate::cli_module::own_line::success(COMMAND, answer.clone())
        .line
        .map(|line| line.to_string().len())
        .map_err(CliError::device)
}

/// The line's `tap`: each element recognised and actionable whose input is a tap, in the
/// projection's order, `[name, x, y, w, h]` in the device's pixels. An element whose input is a
/// drag is no tap and is not listed.
fn taps(projection: &PageProjection, device: (u32, u32)) -> CliOutcome<Vec<Value>> {
    let mut found = Vec::new();
    for element in &projection.elements {
        if element["recognized"] != true || element["actionable"] != true {
            continue;
        }
        match serde_json::from_value::<Geometry>(element["input"].clone()) {
            Ok(Geometry::Tap { rect, .. }) => found.push((entry_name(element), rect)),
            Ok(Geometry::Drag { .. }) => {}
            Err(error) => {
                return Err(CliError::device(format!(
                    "an actionable element of the projection has no input the Lab reads: {error}"
                )));
            }
        }
    }
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let map = device_map(projection, device)?;
    Ok(found
        .into_iter()
        .map(|(name, rect)| {
            let on_device = map.device_evidence_box(actingcommand_lab::DisplayRect::new(
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.width),
                i64::from(rect.height),
            ));
            json!([
                name,
                on_device.x,
                on_device.y,
                on_device.width,
                on_device.height
            ])
        })
        .collect())
}

/// The map from the projection's frame (the package's base, or a translation's scale frame, which
/// has the device frame's shape) to the device frame of `device` size, as the display adapter
/// builds it for a frame read back from its picture (`lab_display_map`): the identity, or a pure
/// scale by each axis's own factor. A frame it cannot map is refused with the adapter's code and
/// values.
fn device_map(
    projection: &PageProjection,
    device: (u32, u32),
) -> CliOutcome<actingcommand_lab::DisplayMap> {
    let frame = (projection.frame.width, projection.frame.height);
    actingcommand_lab::lab_display_map(frame, device).map_err(|error| {
        CliError::new(
            ErrorKind::DeviceInstance,
            error.code().as_str(),
            format!(
                "the projection's frame of {}x{} does not map onto the device frame of {}x{}, so \
                 its rectangles have no device pixels",
                frame.0, frame.1, device.0, device.1
            ),
            &["device"],
        )
        .with_details(Value::Object(error.outcome().values().clone()))
    })
}

/// The name of a projection entry: its label, else its resource id; a missing target's entry,
/// which names no resource, by its `id`, the target's own (an element's `id`, its long identity, is
/// never taken). Cut to [`NAME_MAX_BYTES`].
fn entry_name(entry: &Value) -> String {
    let named = |member: &str| {
        entry
            .get(member)
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
    };
    let name = match named("label").or_else(|| named("resource_id")) {
        Some(name) => name,
        None if entry.get("resource_id").is_none() => named("id").unwrap_or_default(),
        None => "",
    };
    cut(name, NAME_MAX_BYTES).to_owned()
}

/// A value entry of the projection as `[field, value]`: its field's id, else its target's, and the
/// text it read (its `raw_text`, else the first text an evaluation of it read); `[field, null]`
/// when it is redacted; `None` for an entry that read no text.
fn field_text(entry: &Value) -> Option<Value> {
    let name = entry
        .pointer("/field/field_id")
        .and_then(Value::as_str)
        .or_else(|| entry.get("target_id").and_then(Value::as_str))
        .unwrap_or_default();
    let name = cut(name, NAME_MAX_BYTES);
    if entry["redacted"] == true {
        return Some(json!([name, null]));
    }
    let read = entry.get("raw_text").and_then(Value::as_str).or_else(|| {
        entry
            .pointer("/value/evaluations")?
            .as_array()?
            .iter()
            .find_map(|evaluation| {
                evaluation
                    .pointer("/evaluation/ocr/text")
                    .and_then(Value::as_str)
            })
    })?;
    Some(json!([name, read]))
}

/// `text` cut to at most `most` bytes, at a character boundary.
fn cut(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `observe_identity_limit_exceeded`: the line with every list empty is still over its bound.
fn identity_over_bound(actual_bytes: usize) -> CliError {
    CliError::new(
        ErrorKind::UsageValidation,
        crate::codes::ActinglabCode::ObserveIdentityLimitExceeded.as_str(),
        "the brief line exceeds its byte limit with its lists empty: its identity and warnings \
         alone do not fit",
        &[],
    )
    .with_details(json!({
        "actual_bytes": actual_bytes,
        "limit_bytes": MIN_PROJECTION_HARD_LIMIT_BYTES,
    }))
}

/// The Lab pins of every frame the observation of `request_id` took, from its debug session's
/// records (`QueryEvents` of its correlation), as `runtime_capture_backend::request_lab_pins`
/// finds them, `frame` the observation's own frame; why they are not known when the records
/// cannot be read.
pub(super) fn frame_pins(
    session: &RuntimeDebugSession,
    request_id: RequestId,
    frame: Option<FrameId>,
) -> Vec<crate::runtime_capture_backend::LabPinTarget> {
    match session.query_events(ProjectionProfile::Forensic) {
        Ok(events) => crate::runtime_capture_backend::request_lab_pins(request_id, frame, &events),
        Err(error) => vec![Err(format!(
            "the observation's records could not be read ({error}), so the pins of its frames \
             are not known"
        ))],
    }
}

/// Releases each pin of `targets` known (`release`; one whose pin is not known is not sent) and
/// answers the warnings of the pins kept: `observe_frame_pin_kept: <why>`, once for each reason,
/// with the number of frames when more than one kept it for that reason, each cut to
/// [`WARNING_MAX_BYTES`]; none when every pin was released.
pub(super) fn release_frame_pins<T>(
    targets: Vec<Result<T, String>>,
    mut release: impl FnMut(T) -> Result<(), String>,
) -> Vec<String> {
    let mut kept: Vec<(String, usize)> = Vec::new();
    for target in targets {
        if let Err(why) = target.and_then(&mut release) {
            match kept.iter_mut().find(|seen| seen.0 == why) {
                Some(seen) => seen.1 += 1,
                None => kept.push((why, 1)),
            }
        }
    }
    kept.into_iter()
        .map(|(why, frames)| {
            let warning = if frames == 1 {
                format!("{PIN_KEPT}: {why}")
            } else {
                format!("{PIN_KEPT} ({frames} frames): {why}")
            };
            cut(&warning, WARNING_MAX_BYTES).to_owned()
        })
        .collect()
}

// #517 BRIEF: the line's shape, bound and cuts, its rectangles in device pixels on a base display
// and on a scale frame, the switches it is not given with, and the warnings of pins kept.
#[cfg(test)]
mod gate_517_brief;
