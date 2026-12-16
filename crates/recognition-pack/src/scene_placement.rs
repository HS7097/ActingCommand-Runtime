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
//!
//! Workflow #522 S4b (`contracts/display-adapter.md` sections 3, 4 and 8, "A declared anchor"): a
//! target's own box whose package declares its anchor (`display_anchor`: a template's search
//! region and its rectangular colour check, which without an anchor of its own takes its
//! template's, a colour probe's, a colour digest's, an OCR target's and an NN target's region) is
//! placed with that anchor, whole. Such a box that does not fit the scene leaves its target alone
//! unread ([`ScenePack::unplaced`]); a box without the member that does not fit refuses the whole
//! pack, as before. A target's `click` and every box of a candidate layout are placed as before.

use crate::{
    CandidateLayout, PackCoordinateSpace, PackRect, PackRegion, RecognitionPack,
    RecognitionPackError, RecognitionPackResult, RecognitionTarget,
};
use actingcommand_contract::DisplayAnchor;
use actingcommand_contract::outcome::{KeyKind, key_text_fits};
use actingcommand_recognition::{Rect, SceneLayout, SceneRegionClass};
use std::collections::BTreeMap;

/// A pack placed for a scene ([`placed_pack`]).
pub(crate) struct ScenePack {
    /// The pack with every region placed by the layout and its coordinate space the scene's.
    pub(crate) pack: RecognitionPack,
    /// Workflow #522 S4b: the targets a box of which, placed with the anchor its package declares,
    /// does not fit the scene, each with its refusal (`display_map_unresolved` naming the target);
    /// every other target reads as placed.
    pub(crate) unplaced: BTreeMap<String, RecognitionPackError>,
}

/// `pack` with every region placed by `layout` and its coordinate space the scene's, `extent`
/// (width, height). A region without a declared anchor that the layout does not place refuses the
/// whole pack, as before; Workflow #522 S4b: one with a declared anchor its own target alone.
pub(crate) fn placed_pack(
    pack: &RecognitionPack,
    layout: &dyn SceneLayout,
    extent: (u32, u32),
) -> RecognitionPackResult<ScenePack> {
    let mut placed = pack.clone();
    placed.coordinate_space = Some(PackCoordinateSpace {
        width: extent.0,
        height: extent.1,
    });
    let mut unplaced = BTreeMap::new();
    for target in &mut placed.targets {
        if let Some(refused) = place_target(target, layout)? {
            unplaced.entry(target.id().to_owned()).or_insert(refused);
        }
    }
    for candidates in &mut placed.candidate_layouts {
        place_candidate_layout(candidates, layout)?;
    }
    Ok(ScenePack {
        pack: placed,
        unplaced,
    })
}

/// `target` with each of its own boxes placed by `layout`: `Ok(None)` when every one is placed.
/// A box the package declares no anchor for that is not placed refuses the whole pack, as before.
/// Workflow #522 S4b: a box placed with its declared anchor that does not fit is this target's
/// refusal alone, `Ok(Some(..))` (the first such box's), the target's other boxes still placed.
fn place_target(
    target: &mut RecognitionTarget,
    layout: &dyn SceneLayout,
) -> RecognitionPackResult<Option<RecognitionPackError>> {
    let owner = target.id().to_owned();
    let mut boxes = TargetBoxes {
        layout,
        owner: &owner,
        refused: None,
    };
    match target {
        RecognitionTarget::Template(template) => {
            let anchor = template.display_anchor;
            if let PackRegion::Rect(rect) = &mut template.region {
                boxes.place(rect, SceneRegionClass::SearchHint, anchor, "region")?;
            }
            if let Some(check) = &mut template.color_check {
                // Workflow #522 S4b: a colour check that declares no anchor of its own moves with
                // its template's.
                let anchor = check.display_anchor.or(anchor);
                if let PackRegion::Rect(rect) = &mut check.region {
                    boxes.place(
                        rect,
                        SceneRegionClass::Positional,
                        anchor,
                        "color_check.region",
                    )?;
                }
            }
        }
        RecognitionTarget::Color(color) => {
            let anchor = color.display_anchor;
            boxes.place(
                &mut color.region,
                SceneRegionClass::Positional,
                anchor,
                "region",
            )?;
        }
        RecognitionTarget::ColorDigest(digest) => {
            let anchor = digest.display_anchor;
            boxes.place(
                &mut digest.region,
                SceneRegionClass::Positional,
                anchor,
                "region",
            )?;
        }
        RecognitionTarget::Ocr(ocr) => {
            // A text to locate is searched for; a plain text area is read where it lies.
            let class = if ocr.locate.is_some() {
                SceneRegionClass::SearchHint
            } else {
                SceneRegionClass::Positional
            };
            let anchor = ocr.display_anchor;
            if let PackRegion::Rect(rect) = &mut ocr.region {
                boxes.place(rect, class, anchor, "region")?;
            }
        }
        RecognitionTarget::Nn(nn) => {
            let anchor = nn.display_anchor;
            if let PackRegion::Rect(rect) = &mut nn.region {
                boxes.place(rect, SceneRegionClass::Positional, anchor, "region")?;
            }
        }
        RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => {}
    }
    Ok(boxes.refused)
}

/// Workflow #522 S4b: the boxes of one target placed by a layout, and the refusal of the first one
/// placed with a declared anchor that does not fit.
struct TargetBoxes<'a> {
    layout: &'a dyn SceneLayout,
    owner: &'a str,
    refused: Option<RecognitionPackError>,
}

impl TargetBoxes<'_> {
    /// `rect`, the base box of `member`, placed as `class` with `anchor`: a box without an anchor
    /// that is not placed is the whole pack's refusal, as before; one with an anchor is kept as the
    /// target's own and the target's next box is placed.
    fn place(
        &mut self,
        rect: &mut PackRect,
        class: SceneRegionClass,
        anchor: Option<DisplayAnchor>,
        member: &str,
    ) -> RecognitionPackResult<()> {
        match place_rect(rect, class, anchor, self.layout, self.owner, member) {
            Err(refused) if anchor.is_some() => {
                if self.refused.is_none() {
                    self.refused = Some(refused);
                }
                Ok(())
            }
            placed => placed,
        }
    }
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
            None,
            layout,
            &owner,
            "slots.rect",
        )?;
    }
    if let Some(band) = &mut candidates.readable_band {
        place_rect(
            band,
            SceneRegionClass::Positional,
            None,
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
            None,
            layout,
            &owner,
            "shared_ocr.region",
        )?;
    }
    Ok(())
}

/// `rect`, a base region of `member` of `owner`, at its place in the scene, with the anchor its
/// package declares for it (Workflow #522 S4b; `None` as before).
fn place_rect(
    rect: &mut PackRect,
    class: SceneRegionClass,
    anchor: Option<DisplayAnchor>,
    layout: &dyn SceneLayout,
    owner: &str,
    member: &str,
) -> RecognitionPackResult<()> {
    let placed = layout
        .place(Rect::from(*rect), class, anchor)
        .map_err(|outcome| {
            // Workflow #522 S4b: a box placed with its declared anchor fails its target alone,
            // which its refusal names (when the name keeps the key table's id rule); a refusal
            // without an anchor is the pack's, as before.
            let outcome = if anchor.is_some() && key_text_fits(KeyKind::Id, owner) {
                outcome.target_id(owner)
            } else {
                outcome
            };
            RecognitionPackError::unplaced(owner, member, outcome)
        })?;
    *rect = PackRect {
        x: placed.x,
        y: placed.y,
        width: placed.width,
        height: placed.height,
    };
    Ok(())
}
