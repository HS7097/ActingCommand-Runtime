// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-5cd (`contracts/display-adapter.md` section 12; `contracts/lab-recording.md`,
//! "A recording's size"): what the Lab does with a scene or a recording that is not its package's
//! size.
//!
//! - **Offline recognition.** A scene of its package's `coordinate_space` (its base) is evaluated
//!   as it is, byte for byte as before. The train of DA-5 (register §1.436 and §1.437, "Train"):
//!   any other scene is judged, reduced and answered exactly as a frame captured from a display of
//!   its size is by the Lab's live observation (DA-5ab), by the same function, the kernel's frame
//!   gate for a Lab frame (`lab_scene_on_base`: the gate's map, built with no producer geometry and
//!   no game declaration, and its one resample): a scene of the base's ratio, not smaller and in
//!   its orientation, is reduced to the base and evaluated there (a 5/4 one too: a read is not
//!   refused for whether a press could land exactly), and the answer names the base and the size
//!   it was reduced from (`frame_coordinates` in its base form, `FrameCoordinates::observed`);
//!   every rectangle and point in it is the base's. A scene the gate refuses is refused
//!   `lab_scene_size_unsupported`, the gate's word for why in `display_problem`.
//! - **Recordings.** A recording is made at the base size (`STANDARD_PACK_BASE_SIZE`): the refusal
//!   `record_display_not_base` (this instance's display is not the base size) of `record start` on
//!   a display the Runtime last observed at another size and (fix round 1) of the first frame of a
//!   recording whose header names the base size, a frame of another size; and `record_size_not_base`
//!   (this recording holds frames that are not the base size) of `record stop`, `record ready`'s
//!   item and a frame added to such a recording. The train's fix round 1: on the paths that press,
//!   the first frame of a recording is judged before it is stored as if the recording already had
//!   its size ([`admit_pressed_first_frame`]), a header with a base size or not.
//! - **A recording on a display that is a pure scale of the base** (the owner's direction of 12-20,
//!   the 16:9 half of DA-5; the coordinator's rulings of 12-20 on recording on a
//!   scaled display; `contracts/lab-recording.md`, "A recording's size"). A device frame of a display
//!   the Lab's map with no rule takes as a pure scale of the base its recording's header names
//!   ([`scaled_display`]) enters the recording reduced to that base by the kernel's frame gate for
//!   a Lab frame, encoded as the frame `observe --with-frame` hands out ([`recorded_png`]), with
//!   `scaled_from` its device size; the first such frame asks the Runtime the display layout rule
//!   in effect first and needs the recording's game ([`record_game_missing`]). On a display of the
//!   base's size nothing changes.
//! - **A rule given** (Workflow #522 S2, `contracts/display-adapter.md` sections 12 and 14). An
//!   offline reading given a display rule ([`OfflineDisplayRule`]: a factor, the anchor area and
//!   the safe area's insets, the rule an instance writes by `factor`) brings any scene by the
//!   kernel's frame gate under that rule ([`scene_under_rule`], `lab_scene_under`: the gate's map
//!   and its one resample, a run's), so a saved frame that is neither the base's size nor a pure
//!   scale of it is read as a run of an instance of that rule reads it. Without a rule nothing
//!   changes.

use crate::FrameCoordinates;
use crate::codes::LabCode;
use crate::recording::model::{LabRecording, RecordSize};
use actingcommand_contract::outcome::{Detail, Outcome, VocabularyToken};
use actingcommand_contract::{
    CaptureExtent, CaptureInsets, DisplayArea, DisplayMapKind, DisplayScaleBy, LabError,
    LabErrorClass, LabResult, STANDARD_PACK_BASE_SIZE, StandardPackDisplayLayout,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_display_adapter::{
    DisplayCode, DisplayLocation, DisplayMap, DisplayMapUnresolved, DisplayObservation,
    DisplayProblem,
};
use actingcommand_execution_kernel::{
    ContainedTaskError, LabBaseScene, lab_display_map, lab_display_map_under, lab_scene_on_base,
    lab_scene_under,
};
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::RecognitionEvaluator;
use actingcommand_runtime_config::InstanceDisplayRule;
use serde::Serialize;
use serde_json::json;

/// Workflow #522 S2 (`contracts/display-adapter.md` sections 12 and 14): a display layout rule the
/// caller gives an offline reading of a saved frame, the rule an instance writes by `factor`
/// (`instance.<id>.display_layout.scale.by` `factor`, section 2.3): the factor in thousandths
/// (1000 to 8000, the instance key's range), the area the nine anchors lie on and, for the safe
/// area, its insets in the saved frame's pixels. A saved frame records no producer geometry, so it
/// shows itself: its display is its own size and has no rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OfflineDisplayRule {
    pub factor_milli: u32,
    pub anchor_area: DisplayArea,
    /// The safe area's insets, device pixels; read only with the anchors on the safe area.
    pub insets: CaptureInsets,
}

impl OfflineDisplayRule {
    /// The declaration the frame gate maps under: the instance's own rule by `factor`, built as a
    /// run of such an instance builds it (`InstanceDisplayRule::layout`), so the factor reaches the
    /// map as it does in a run.
    pub fn layout(&self) -> StandardPackDisplayLayout {
        InstanceDisplayRule {
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: self.anchor_area,
            factor_milli: Some(self.factor_milli),
        }
        .layout("")
    }

    /// The insets the gate gives the frame: the safe area's under anchors on the safe area; none on
    /// the screen, whose map reads none.
    pub fn safe_insets(&self) -> Option<CaptureInsets> {
        (self.anchor_area == DisplayArea::SafeArea).then_some(self.insets)
    }
}

/// Workflow #522 S2: `scene` brought to the scale frame of its package's base `base` by the
/// kernel's frame gate under `rule` (`lab_scene_under`: the gate's map built with the rule and its
/// one resample, the code a run's frame takes), with the `frame_coordinates` of an answer about it:
/// none under the identity (a scene of the base's size by 1000 on the screen), the base form under a
/// pure scale, the scale frame's form under a translation (`FrameCoordinates::projected`). A scene
/// the gate refuses is `lab_scene_size_unsupported` with the gate's word.
pub fn scene_under_rule(
    base: (u32, u32),
    scene: &Scene,
    rule: &OfflineDisplayRule,
) -> LabResult<(LabBaseScene, Option<FrameCoordinates>)> {
    let given = (scene.width(), scene.height());
    let layout = rule.layout();
    let mapped = lab_scene_under(base, scene, Some(&layout), rule.safe_insets())
        .map_err(|refusal| scene_refused_under(&refusal, given, base, rule))?
        .ok_or_else(|| {
            LabError::device(format!(
                "the frame gate answered no map for the {}x{} scene under the factor {}",
                given.0, given.1, rule.factor_milli
            ))
        })?;
    let coordinates = match mapped.map.kind() {
        DisplayMapKind::Identity => None,
        DisplayMapKind::Scale | DisplayMapKind::Translate => {
            let frame = mapped.map.scale_frame_extent();
            Some(FrameCoordinates::projected(
                base,
                (frame.width(), frame.height()),
                given,
            ))
        }
    };
    Ok((mapped, coordinates))
}

/// Workflow #522 S2: [`frames_in_base`] under `rule`, when one is given: every frame of the set
/// brought by [`scene_under_rule`], the `frame_coordinates` of the current frame. Without a rule it
/// is [`frames_in_base`] itself, byte for byte. A rule for a package that declares no base is
/// refused `package_invalid` before any frame is read.
pub fn frames_in_base_under(
    base: Option<(u32, u32)>,
    frames: Vec<Scene>,
    rule: Option<&OfflineDisplayRule>,
) -> LabResult<(Vec<Scene>, Option<FrameCoordinates>)> {
    let Some(rule) = rule else {
        return frames_in_base(base, frames);
    };
    let Some(base) = base else {
        return Err(LabError::package_invalid(
            "the package declares no coordinate_space, the base a display rule (--factor-milli) \
             brings a saved frame to; nothing was evaluated",
        ));
    };
    let mut coordinates = None;
    let mut reduced = Vec::with_capacity(frames.len());
    for scene in frames {
        let (mapped, stated) = scene_under_rule(base, &scene, rule)?;
        coordinates = stated;
        reduced.push(mapped.scene);
    }
    Ok((reduced, coordinates))
}

/// The base (width, height) `evaluator`'s package declares, its `coordinate_space`, which a scene
/// is brought to; `None` when it declares none, and then every scene is evaluated as it is.
pub fn package_base(evaluator: &RecognitionEvaluator) -> Option<(u32, u32)> {
    evaluator
        .pack()
        .coordinate_space
        .map(|space| (space.width, space.height))
}

/// `scene` on the base `base` (see the module header): as it is when it is of the base's size, or
/// `base` is `None`, with no `frame_coordinates`; otherwise brought to the base by the live
/// observation's own function, the kernel's `lab_scene_on_base`, with `frame_coordinates` in its
/// base form; a scene that function refuses is refused `lab_scene_size_unsupported`
/// ([`scene_refused`]).
pub fn scene_in_base(
    base: Option<(u32, u32)>,
    scene: Scene,
) -> LabResult<(Scene, Option<FrameCoordinates>)> {
    let Some(base) = base else {
        return Ok((scene, None));
    };
    let given = (scene.width(), scene.height());
    match lab_scene_on_base(base, &scene) {
        Ok(None) => Ok((scene, None)),
        Ok(Some(reduced)) => Ok((reduced.scene, Some(FrameCoordinates::observed(base, given)))),
        Err(refusal) => Err(scene_refused(&refusal, given, base)),
    }
}

/// [`scene_in_base`] of every frame of a frame set, oldest first, the last the current frame; the
/// `frame_coordinates` of the current frame.
pub fn frames_in_base(
    base: Option<(u32, u32)>,
    frames: Vec<Scene>,
) -> LabResult<(Vec<Scene>, Option<FrameCoordinates>)> {
    let mut coordinates = None;
    let mut reduced = Vec::with_capacity(frames.len());
    for scene in frames {
        let (scene, stated) = scene_in_base(base, scene)?;
        coordinates = stated;
        reduced.push(scene);
    }
    Ok((reduced, coordinates))
}

/// Workflow #392 DA-2b-C1b (`contracts/display-adapter.md` section 11, "On a translation"):
/// whether a client form of the Lab that evaluates a Runtime frame itself (`do --capture
/// --dry-run`, `ensure --capture`, `wait --capture`) may take a frame of `frame` size (width,
/// height) for a package of base `base` under `rule`, the instance's own display layout rule in
/// effect. The frame is judged by the kernel's frame gate under that rule
/// (`lab_display_map_under`), as a frame read back from its picture with no insets: under the
/// identity and a pure scale it may, and the form evaluates it as before. Otherwise the outcome it
/// is refused with, before anything is decided or sent: a translation `display_map_unresolved`
/// (`translation_unsupported`) at `display_map_build`, since the form neither places regions nor
/// sends input as a run does there; a rule that measures on the safe area `display_map_unresolved`
/// (`safe_area_unavailable`) at `display_map_build`, whose insets the form cannot read; any other
/// map the gate refuses, the gate's own refusal. The map reads the rule's `scale` and
/// `anchor_area` alone, so the declaration it is handed names no game.
pub fn client_frame_under_rule(
    base: (u32, u32),
    frame: (u32, u32),
    rule: &InstanceDisplayRule,
) -> Result<(), Outcome> {
    // Workflow #522 S1: a rule by `factor` carries its factor (`InstanceDisplayRule::layout`).
    let layout = rule.layout("");
    let map = lab_display_map_under(base, frame, Some(&layout), None)
        .map_err(|refusal| refusal.outcome())?;
    if map.kind() != DisplayMapKind::Translate {
        return Ok(());
    }
    Err(DisplayMapUnresolved {
        problem: DisplayProblem::TranslationUnsupported,
        stage: DisplayLocation::MapBuild,
        frame: map.frame(),
        base: map.base(),
    }
    .outcome())
}

/// Workflow #392 (the coordinator's rulings of 12-05, item 5, and of 12-06;
/// `contracts/display-adapter.md` section 11, "The rule in effect"): the refusal of a client form
/// of the Lab that evaluates a Runtime frame itself, for a frame of `frame` size (width, height)
/// that the Runtime answers (`DisplayRuleView`) is mapped onto the package's base `base` by a
/// translation: `display_map_unresolved` (`translation_unsupported`) at `display_map_build` with
/// the frame's and the base's sizes, the outcome [`client_frame_under_rule`] gives a translation
/// under the instance's own rule. The form neither places regions nor sends input as a run does
/// there.
pub fn client_translation_refused(base: (u32, u32), frame: (u32, u32)) -> Outcome {
    Outcome::new(DisplayCode::MapUnresolved)
        .display_problem(DisplayProblem::TranslationUnsupported)
        .stage(DisplayLocation::MapBuild)
        .frame_width(frame.0)
        .frame_height(frame.1)
        .base_width(base.0)
        .base_height(base.1)
}

/// The PNG of a reduced scene, the frame an answer about it writes or previews.
pub fn scene_png(scene: &Scene) -> LabResult<Vec<u8>> {
    Frame::from_pixels(
        scene.width(),
        scene.height(),
        scene.rgb8_pixels().to_vec(),
        PixelFormat::Rgb8,
        CaptureBackendName::AdbScreencap,
    )
    .and_then(|frame| frame.encode_png_fast())
    .map_err(|error| LabError::device(format!("failed to encode the reduced scene: {error}")))
}

/// `lab_scene_size_unsupported` of a scene of `given` size (width, height) that the kernel's frame
/// gate for a Lab frame refused for the base `base` (`refusal`, `display_map_unresolved` as the live
/// observation answers it): the gate's own word for why, the `display_problem` its refusal carries
/// (a value of that closed vocabulary, whose key bears the vocabulary's name), with the scene's size
/// and the base's. A refusal that carries no such word (a frame the gate could not read at all) is
/// no size of a scene: it is relayed as the device error it is, with its code in the text.
/// Workflow #522 C: the layout boxes refuse a frame's size without a rule with it too
/// (`crate::layout_boxes`).
pub(crate) fn scene_refused(
    refusal: &ContainedTaskError,
    given: (u32, u32),
    base: (u32, u32),
) -> LabError {
    refused_with_word(
        refusal,
        given,
        base,
        format!(
            "the scene is {}x{} and its package's coordinate_space {}x{}: a scene of that size, \
             or one the Lab's live observation would bring to it (its ratio, not smaller, its \
             orientation), is evaluated; nothing was evaluated",
            given.0, given.1, base.0, base.1
        ),
    )
}

/// Workflow #522 S2: `lab_scene_size_unsupported` of a scene of `given` size that the kernel's
/// frame gate refused under the display rule `rule` for the base `base`, with the gate's word, as
/// [`scene_refused`] refuses one without a rule.
pub(crate) fn scene_refused_under(
    refusal: &ContainedTaskError,
    given: (u32, u32),
    base: (u32, u32),
    rule: &OfflineDisplayRule,
) -> LabError {
    let anchors = match rule.anchor_area {
        DisplayArea::Screen => "the screen",
        DisplayArea::SafeArea => "the safe area",
    };
    refused_with_word(
        refusal,
        given,
        base,
        format!(
            "the scene is {}x{} and its package's coordinate_space {}x{}: the frame gate does not \
             take it under the factor {} with its anchors on {anchors}; nothing was evaluated",
            given.0, given.1, base.0, base.1, rule.factor_milli
        ),
    )
}

/// Since 0.12.188: [`scene_refused_under`] for a scene refused under the game root's own
/// `display-layout.json`, by which the offline trial of an unknown screen maps it.
pub(crate) fn scene_refused_by_root(
    refusal: &ContainedTaskError,
    given: (u32, u32),
    base: (u32, u32),
) -> LabError {
    refused_with_word(
        refusal,
        given,
        base,
        format!(
            "the scene is {}x{} and its package's coordinate_space {}x{}: the frame gate does not \
             take it under the game root's display-layout.json; nothing was evaluated",
            given.0, given.1, base.0, base.1
        ),
    )
}

/// The refusal of a scene the frame gate refused (`refusal`): `lab_scene_size_unsupported` with
/// `message` and the gate's own word, the `display_problem` its refusal carries; a refusal that
/// carries no such word (a frame the gate could not read at all) is relayed as the device error it
/// is, with its code in the text.
fn refused_with_word(
    refusal: &ContainedTaskError,
    given: (u32, u32),
    base: (u32, u32),
    message: String,
) -> LabError {
    let carried = refusal.outcome();
    let problem = carried
        .value(DisplayProblem::VOCABULARY)
        .and_then(serde_json::Value::as_str)
        .and_then(|word| {
            DisplayProblem::ALL
                .iter()
                .copied()
                .find(|problem| problem.as_str() == word)
        });
    let Some(problem) = problem else {
        return LabError::device(format!(
            "the {}x{} scene could not be brought to its package's base {}x{}: {}; nothing was \
             evaluated",
            given.0,
            given.1,
            base.0,
            base.1,
            refusal.code()
        ));
    };
    scene_size_unsupported(problem, given, base, message)
}

/// `lab_scene_size_unsupported` of a scene of `given` size (width, height) for its package's base
/// `base`, for the word `problem` of the vocabulary `display_problem`, `message` saying what was
/// refused: the outcome with the word, the scene's size and the base's, and the details naming the
/// two sizes. Workflow #392 DA-L0: the layout probe refuses a scene its own rule does not take with
/// this refusal too (`crate::layout_probe`).
pub(crate) fn scene_size_unsupported(
    problem: DisplayProblem,
    given: (u32, u32),
    base: (u32, u32),
    message: String,
) -> LabError {
    let outcome = Outcome::new(LabCode::LabSceneSizeUnsupported)
        .display_problem(problem)
        .frame_width(given.0)
        .frame_height(given.1)
        .base_width(base.0)
        .base_height(base.1);
    LabError::new(
        LabErrorClass::UsageValidation,
        LabCode::LabSceneSizeUnsupported.as_str(),
        message,
        &[],
    )
    .with_details(json!({
        "scene": {"width": given.0, "height": given.1},
        "coordinate_space": {"width": base.0, "height": base.1},
        "outcome": outcome.envelope(Detail::Full),
    }))
}

/// Workflow #392 DA-5cd fix round 1: the base size `STANDARD_PACK_BASE_SIZE` as a recording's
/// header names it (`LabRecording::base_size`), the size the installed `record start` writes.
pub const RECORDING_BASE_SIZE: RecordSize = RecordSize {
    width: STANDARD_PACK_BASE_SIZE.width,
    height: STANDARD_PACK_BASE_SIZE.height,
};

/// The base size as the display adapter takes it.
fn base_extent() -> Option<CaptureExtent> {
    CaptureExtent::new(
        STANDARD_PACK_BASE_SIZE.width,
        STANDARD_PACK_BASE_SIZE.height,
    )
}

/// Whether a display of `width` x `height` is the base size.
pub fn is_base_size(width: u32, height: u32) -> bool {
    (width, height)
        == (
            STANDARD_PACK_BASE_SIZE.width,
            STANDARD_PACK_BASE_SIZE.height,
        )
}

/// Whether frames of `width` x `height` show a larger display of the base size's ratio, a pure
/// scale the display adapter maps onto the base size (1920x1080, 3840x2160): what a recording made
/// on a display that is not the base size holds. A size of another ratio or smaller than the base
/// is no such display.
pub(crate) fn larger_display_of_base_ratio(width: u32, height: u32) -> bool {
    let (Some(base), Some(given)) = (base_extent(), CaptureExtent::new(width, height)) else {
        return false;
    };
    if given == base {
        return false;
    }
    let observation = DisplayObservation {
        frame: given,
        display: given,
        rotation: None,
        crop: None,
        insets: None,
    };
    DisplayMap::build(base, observation, None).is_ok_and(|map| map.kind() == DisplayMapKind::Scale)
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
/// display, item 9; `contracts/lab-recording.md`, "A recording's size"): whether a device frame of
/// `given` size shows a display that is a pure scale of the base `base`, as the Lab's map with no
/// rule judges it (`lab_display_map`, the map of the Lab's live observation, of its offline scenes
/// and of an ending's frame: neither turned nor cropped, not smaller than the base, of its ratio
/// exactly or within a pixel; for 1280x720 1920x1080, 2560x1440, 1600x900, 1536x864, 1334x750 and
/// 1366x768 among them). Such a frame is recorded reduced to the base. False for the base's own
/// size, and for every other size (smaller, of another ratio, of the other orientation), which a
/// recording refuses as before.
pub(crate) fn scaled_display(base: RecordSize, given: RecordSize) -> bool {
    given != base
        && lab_display_map((base.width, base.height), (given.width, given.height))
            .is_ok_and(|map| map.kind() == DisplayMapKind::Scale)
}

/// The owner's direction of 12-20 (item 9): whether a display of `width` x `height` may be recorded
/// on: the base size `STANDARD_PACK_BASE_SIZE`, or a pure scale of it ([`scaled_display`]). `record
/// start` judges the display the Runtime last observed by it.
pub fn recordable_display(width: u32, height: u32) -> bool {
    is_base_size(width, height) || scaled_display(RECORDING_BASE_SIZE, RecordSize { width, height })
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20, item 12): the PNG a device
/// frame `scene` of a display that is a pure scale of the base `base` is recorded as: the frame
/// brought to the base by the kernel's frame gate for a Lab frame (`lab_scene_on_base`: its map and
/// its one resample, area average, each axis by its own ratio) and encoded RGB8 by the fast encoder
/// ([`scene_png`]): the steps by which `observe --capture --with-frame` hands out the frame of such a
/// display (actinglab's `handed_out_png`), so that the recording holds the bytes that file holds
/// for the same device frame. `None` for a scene of the base's size. A scene the gate refuses (never
/// one [`scaled_display`] takes) is a device error naming the gate's code; nothing is recorded.
pub(crate) fn recorded_png(base: RecordSize, scene: &Scene) -> LabResult<Option<Vec<u8>>> {
    match lab_scene_on_base((base.width, base.height), scene) {
        Ok(None) => Ok(None),
        Ok(Some(reduced)) => scene_png(&reduced.scene).map(Some),
        Err(refusal) => Err(LabError::device(format!(
            "the {}x{} frame could not be brought to the recording's base {}x{}: {}; nothing was \
             recorded",
            scene.width(),
            scene.height(),
            base.width,
            base.height,
            refusal.code()
        ))),
    }
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20, item 5): `record_game_missing`
/// (a recording on a display that is not the base size names no game) for a display of `display`'s
/// size and the base `base`, `message` saying what was refused: without a game the display layout
/// rule of the game's root cannot be asked, and a recording made on such a display could hold frames
/// a run reads otherwise, silently. Raised by `record start` on a display the Runtime last observed
/// at such a size and by the first frame of such a display; on a display of the base's size no rule
/// is asked and a recording may name no game, as before. Its details name the display and the base,
/// each `{width, height}`, and carry the outcome (values `frame_width`, `frame_height`,
/// `base_width`, `base_height`).
pub fn record_game_missing(
    display: RecordSize,
    base: RecordSize,
    message: impl Into<String>,
) -> LabError {
    let refusal = LabCode::RecordGameMissing;
    LabError::new(
        LabErrorClass::UsageValidation,
        refusal.as_str(),
        message.into(),
        &[],
    )
    .with_details(json!({
        "display": {"width": display.width, "height": display.height},
        "base": {"width": base.width, "height": base.height},
        "outcome": Outcome::new(refusal)
            .frame_width(display.width)
            .frame_height(display.height)
            .base_width(base.width)
            .base_height(base.height)
            .envelope(Detail::Full),
    }))
}

/// `record_display_not_base` (this instance's display is not the base size; nothing was recorded)
/// for a display of `display`'s size and the base size `base`, `message` saying what was refused:
/// raised by `record start` from the display the Runtime last observed, and (fix round 1) by the
/// first frame of a recording whose header names `base`. The owner's direction of 12-20 (the
/// coordinator's rulings of 12-20, item 11): a display that is a pure scale of the base is recorded
/// on, so this is the refusal of a display that is neither the base size nor a pure scale of it.
/// Its details name the display and the base size, each `{width, height}`, and carry the outcome
/// (values `frame_width`, `frame_height`, `base_width`, `base_height`).
pub fn record_display_not_base(
    display: RecordSize,
    base: RecordSize,
    message: impl Into<String>,
) -> LabError {
    not_base(
        LabCode::RecordDisplayNotBase,
        ("display", "display_size"),
        display,
        base,
        message.into(),
    )
}

/// Workflow #392 DA-5cd fix round 1: `record_size_not_base` (this recording holds frames that are
/// not the base size) for a recording whose frames are `frames`' size, judged against the base size
/// `base`, `message` saying what was refused. Its details name the frames' size (`frames`) and the
/// base size (`base`), each `{width, height}`, and carry the outcome, with the values of
/// [`record_display_not_base`].
fn record_size_not_base(frames: RecordSize, base: RecordSize, message: String) -> LabError {
    not_base(
        LabCode::RecordSizeNotBase,
        ("frames", "recording_size"),
        frames,
        base,
        message,
    )
}

/// The refusal `refusal` of a size `given` that is not the base size `base`: `member` names the
/// details' member of `given`, `blocked_by` what it is blocked by.
fn not_base(
    refusal: LabCode,
    (member, blocked_by): (&str, &str),
    given: RecordSize,
    base: RecordSize,
    message: String,
) -> LabError {
    LabError::safety_blocked(refusal.as_str(), message, &[blocked_by]).with_details(json!({
        member: {"width": given.width, "height": given.height},
        "base": {"width": base.width, "height": base.height},
        "outcome": Outcome::new(refusal)
            .frame_width(given.width)
            .frame_height(given.height)
            .base_width(base.width)
            .base_height(base.height)
            .envelope(Detail::Full),
    }))
}

/// Workflow #392 DA-5cd fix round 1 (`contracts/lab-recording.md`, "A recording's size"): the
/// refusal `record_size_not_base` of a recording whose frames are not the base size: with a base
/// size in its header (`LabRecording::base_size`, written by `record start`), frames of any other
/// size; without one (a recording started before fix round 1, and the tests' fixtures), frames that
/// show a larger display of the base size's ratio ([`larger_display_of_base_ratio`], the judgement
/// of the slice's first round), judged against `STANDARD_PACK_BASE_SIZE`. `None` for a recording
/// without a frame and for every other. `record stop` refuses it, `record ready` lists it, and a
/// frame is not added to it.
pub(crate) fn recording_not_base(recording: &LabRecording) -> Option<LabError> {
    let size = recording.coordinate_space?;
    let refused = match recording.base_size {
        Some(base) => size != base,
        None => larger_display_of_base_ratio(size.width, size.height),
    };
    refused.then(|| {
        let base = recording.base_size.unwrap_or(RECORDING_BASE_SIZE);
        record_size_not_base(
            size,
            base,
            format!(
                "the recording {} holds frames of {}x{}, not the base size {}x{}: it makes no \
                 package, nothing of it is converted and no frame is added to it; record status, \
                 record frames and record archive read it. Archive it with record archive and \
                 record the task again on an instance whose display is {}x{}",
                recording.record_id,
                size.width,
                size.height,
                base.width,
                base.height,
                base.width,
                base.height
            ),
        )
    })
}

/// Workflow #392 DA-5cd fix round 1 (`contracts/lab-recording.md`, "A recording's size"): whether
/// a frame of `given` size enters `recording`, checked before anything of it is kept. Its first
/// frame (the recording has no size yet) of another size than the base size its header names is
/// refused `record_display_not_base`; every frame of a recording whose frames are not the base size
/// ([`recording_not_base`]) is refused `record_size_not_base`. A first frame of a recording whose
/// header names no base size enters as before, and the recording takes its size (the train's fix
/// round 1: on the paths that press, [`admit_pressed_first_frame`] judges it first). The owner's
/// direction of 12-20: `given` is the size the frame is stored at, so a device frame of a display
/// that is a pure scale of the base, reduced to it ([`recorded_png`]), enters here as the base.
pub(crate) fn admit_recording_frame(recording: &LabRecording, given: RecordSize) -> LabResult<()> {
    match (recording.coordinate_space, recording.base_size) {
        (None, Some(base)) if given != base => Err(record_display_not_base(
            given,
            base,
            format!(
                "the first frame of the recording {} is {}x{} and the recording is made at the \
                 base size {}x{} its start wrote: the display of {} is not the base size (a device \
                 frame of a larger display of its ratio is reduced to it as it arrives; this frame \
                 was not). Nothing was recorded and the recording is as it was; record on an \
                 instance whose display is {}x{} or a larger display of its ratio (set this one's \
                 display to it, or use another), then take the frame again",
                recording.record_id,
                given.width,
                given.height,
                base.width,
                base.height,
                recording.instance,
                base.width,
                base.height
            ),
        )),
        (None, _) => Ok(()),
        (Some(_), _) => match recording_not_base(recording) {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        },
    }
}

/// Workflow #392 DA-5, the train's fix round 1 (review B's must-fix; `contracts/lab-recording.md`,
/// "A recording's size"): the first frame of `recording` (it has no size yet), of `given` size, that
/// a path which presses after it is about to store (`record_before_frame`: `tap`, `swipe` and
/// `long-tap --record`, `session app --record`), judged before anything of it is kept and before
/// anything is sent: the recording is judged as if it already had this frame's size, by the one
/// judgement `record stop` makes ([`recording_not_base`]), and one it would refuse is refused
/// `record_display_not_base` (this instance's display is not the base size), with the frame's size
/// and the base size it is judged against. So a recording whose header names no base size no longer
/// takes a first frame of a larger display of the base size's ratio, presses on it and refuses only
/// the frame after the press. A recording that has a size passes here; the frame that enters is then
/// judged as every frame is ([`admit_recording_frame`]).
pub(crate) fn admit_pressed_first_frame(
    recording: &LabRecording,
    given: RecordSize,
) -> LabResult<()> {
    if recording.coordinate_space.is_some() {
        return Ok(());
    }
    let judged = LabRecording {
        coordinate_space: Some(given),
        ..recording.clone()
    };
    if recording_not_base(&judged).is_none() {
        return Ok(());
    }
    let base = recording.base_size.unwrap_or(RECORDING_BASE_SIZE);
    Err(record_display_not_base(
        given,
        base,
        format!(
            "the first frame of the recording {} is {}x{}, and a recording of that size is not at \
             the base size {}x{}: the display of {} is not the base size. Nothing was recorded, \
             pressed or sent and the recording is as it was; record on an instance whose display \
             is {}x{} (set this one's display to it, or use another), then press again",
            recording.record_id,
            given.width,
            given.height,
            base.width,
            base.height,
            recording.instance,
            base.width,
            base.height
        ),
    ))
}
