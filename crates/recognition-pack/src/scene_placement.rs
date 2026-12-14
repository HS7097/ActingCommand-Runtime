// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): a recognition pack's
//! regions placed for a scene the display adapter brought from a translated frame.
//!
//! Such a scene is the frame's scale frame: base pixels in size, but wider or taller than the
//! base, so that a base region lies where the nine-grid places it, not at its base coordinates.
//! The scene carries the adapter's map ([`SceneLayout`]), the one implementation of the nine-grid;
//! this module only decides which class each region of the pack is and asks the map for its
//! place:
//!
//! - **search hints**, corner by corner: a template's search region, the region of an OCR target
//!   that locates its text and the region of a candidate layout's shared read;
//! - **positional boxes**, moved whole with the zone of their centre: a colour probe, a colour
//!   digest, a template's colour check given as a rectangle, a plain OCR text area, an NN
//!   target's region, a fixed slot's rectangle and (Workflow #392 DA-2b-S fix round 1, the
//!   coordinator's ruling of 2026-12-03) a candidate layout's readable band, which a scan measures
//!   its rows' spacing by, so it moves with the list it measures and keeps its size, in a
//!   projection of one frame as in a scan.
//!
//! Everything else keeps its value: lengths and offsets (a relative region, a feature's offset or
//! picture region, an instance rectangle, a sample's jitter), the keyword `full_frame` (the whole
//! scene) and every input box (a target's or a slot's `click`, a layout's `click`), which the
//! input side maps.

use crate::{
    CandidateLayout, PackCoordinateSpace, PackRect, PackRegion, RecognitionPack,
    RecognitionPackError, RecognitionPackResult, RecognitionTarget,
};
use actingcommand_recognition::{Rect, SceneLayout, SceneRegionClass};

/// `pack` with every region placed by `layout` and its coordinate space the scene's, `extent`
/// (width, height).
pub(crate) fn placed_pack(
    pack: &RecognitionPack,
    layout: &dyn SceneLayout,
    extent: (u32, u32),
) -> RecognitionPackResult<RecognitionPack> {
    let mut placed = pack.clone();
    placed.coordinate_space = Some(PackCoordinateSpace {
        width: extent.0,
        height: extent.1,
    });
    for target in &mut placed.targets {
        place_target(target, layout)?;
    }
    for candidates in &mut placed.candidate_layouts {
        place_candidate_layout(candidates, layout)?;
    }
    Ok(placed)
}

fn place_target(
    target: &mut RecognitionTarget,
    layout: &dyn SceneLayout,
) -> RecognitionPackResult<()> {
    let owner = target.id().to_owned();
    let place = |rect: &mut PackRect, class: SceneRegionClass, member: &str| {
        place_rect(rect, class, layout, &owner, member)
    };
    match target {
        RecognitionTarget::Template(template) => {
            if let PackRegion::Rect(rect) = &mut template.region {
                place(rect, SceneRegionClass::SearchHint, "region")?;
            }
            if let Some(check) = &mut template.color_check
                && let PackRegion::Rect(rect) = &mut check.region
            {
                place(rect, SceneRegionClass::Positional, "color_check.region")?;
            }
        }
        RecognitionTarget::Color(color) => {
            place(&mut color.region, SceneRegionClass::Positional, "region")?;
        }
        RecognitionTarget::ColorDigest(digest) => {
            place(&mut digest.region, SceneRegionClass::Positional, "region")?;
        }
        RecognitionTarget::Ocr(ocr) => {
            // A text to locate is searched for; a plain text area is read where it lies.
            let class = if ocr.locate.is_some() {
                SceneRegionClass::SearchHint
            } else {
                SceneRegionClass::Positional
            };
            if let PackRegion::Rect(rect) = &mut ocr.region {
                place(rect, class, "region")?;
            }
        }
        RecognitionTarget::Nn(nn) => {
            if let PackRegion::Rect(rect) = &mut nn.region {
                place(rect, SceneRegionClass::Positional, "region")?;
            }
        }
        RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => {}
    }
    Ok(())
}

fn place_candidate_layout(
    candidates: &mut CandidateLayout,
    layout: &dyn SceneLayout,
) -> RecognitionPackResult<()> {
    let owner = candidates.id.clone();
    for slot in &mut candidates.slots {
        place_rect(
            &mut slot.rect,
            SceneRegionClass::Positional,
            layout,
            &owner,
            "slots.rect",
        )?;
    }
    if let Some(band) = &mut candidates.readable_band {
        place_rect(
            band,
            SceneRegionClass::Positional,
            layout,
            &owner,
            "readable_band",
        )?;
    }
    if let Some(shared) = &mut candidates.shared_ocr
        && let PackRegion::Rect(rect) = &mut shared.region
    {
        place_rect(
            rect,
            SceneRegionClass::SearchHint,
            layout,
            &owner,
            "shared_ocr.region",
        )?;
    }
    Ok(())
}

/// `rect`, a base region of `member` of `owner`, at its place in the scene.
fn place_rect(
    rect: &mut PackRect,
    class: SceneRegionClass,
    layout: &dyn SceneLayout,
    owner: &str,
    member: &str,
) -> RecognitionPackResult<()> {
    let placed = layout
        .place(Rect::from(*rect), class)
        .map_err(|outcome| RecognitionPackError::unplaced(owner, member, outcome))?;
    *rect = PackRect {
        x: placed.x,
        y: placed.y,
        width: placed.width,
        height: placed.height,
    };
    Ok(())
}
