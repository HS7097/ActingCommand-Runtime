// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-R (`contracts/display-adapter.md` section 8, "Evidence"): the region
//! evidence an OCR observation and its field records carry, in device-frame pixels, as the frame's
//! recognition record names its frame and its targets' regions. Recognition reads a frame's scale
//! frame, so the region it reports is in scale-frame pixels; under every map but the plain
//! identity the evidence is brought to the device frame here before the run keeps it:
//!
//! - its frame's size is the delivered frame's, the size the frame's recognition record names, so
//!   that the client binds the observation to that record under every map;
//! - the anchor's matched rectangle and the region read (`roi`) are the device boxes that cover
//!   them (outward, section 5), held to the device frame when they lay in the scale frame (the
//!   outward box of a scale frame's last column can end inside a device pixel past the frame); a
//!   region read out of its frame (`out_of_frame`) keeps its whole device box, outside the frame
//!   too;
//! - a region read keeps the offset and the size the client checks it by: the offset of its
//!   device box from the anchor's, and its device box's size;
//! - a region not read (its anchor did not match) keeps its declared offset and size; a region
//!   whose coordinates overflowed (`coordinate_overflow`), and one whose device box no coordinate
//!   of the evidence holds, keeps every number as recognition found it but its frame's size.
//!
//! The plain identity's evidence is recognition's own, byte for byte. The task diagnostic stream's
//! rows keep scale-frame pixels (section 8).

use actingcommand_contract::{
    OcrRegionEvidence, OcrRegionOffset, OcrRegionRect, OcrRegionUnresolvedReason,
};
use actingcommand_display_adapter::{DisplayMap, Rect};

/// `region`, as recognition reported it on the scale frame of a frame under `map`, in the device
/// frame's pixels (see the module header); itself under the plain identity.
pub(super) fn device_ocr_region(map: &DisplayMap, region: &OcrRegionEvidence) -> OcrRegionEvidence {
    if map.is_plain_identity() {
        return region.clone();
    }
    let frame = map.frame();
    let mut kept = region.clone();
    kept.frame_width = frame.width();
    kept.frame_height = frame.height();
    if region.unresolved == Some(OcrRegionUnresolvedReason::CoordinateOverflow) {
        return kept;
    }
    device_boxes(map, region, &kept).unwrap_or(kept)
}

/// `region` with its rectangles the device boxes that cover them, on the device frame `kept`
/// names; `None` when a device box leaves the coordinates the evidence holds.
fn device_boxes(
    map: &DisplayMap,
    region: &OcrRegionEvidence,
    kept: &OcrRegionEvidence,
) -> Option<OcrRegionEvidence> {
    let frame = Rect::new(
        0,
        0,
        i64::from(kept.frame_width),
        i64::from(kept.frame_height),
    );
    let anchor_match = match &region.anchor_match {
        Some(anchor) => {
            let mut anchor = anchor.clone();
            anchor.rect = narrow(held(map.device_evidence_box(wide(anchor.rect)), frame))?;
            Some(anchor)
        }
        None => None,
    };
    let roi = match region.roi {
        Some(roi) => {
            let device = map.device_evidence_box(wide(roi));
            Some(narrow(if region.unresolved.is_none() {
                held(device, frame)
            } else {
                device
            })?)
        }
        None => None,
    };
    let (offset, width, height) = match (roi, &anchor_match) {
        (Some(roi), Some(anchor)) => (
            Some(OcrRegionOffset {
                x: roi.x.checked_sub(anchor.rect.x)?,
                y: roi.y.checked_sub(anchor.rect.y)?,
            }),
            roi.width,
            roi.height,
        ),
        (Some(roi), None) => (region.offset, roi.width, roi.height),
        (None, _) => (region.offset, region.width, region.height),
    };
    Some(OcrRegionEvidence {
        frame_width: kept.frame_width,
        frame_height: kept.frame_height,
        anchor_target_id: region.anchor_target_id.clone(),
        anchor_match,
        offset,
        width,
        height,
        roi,
        unresolved: region.unresolved,
    })
}

fn wide(rect: OcrRegionRect) -> Rect {
    Rect::new(
        i64::from(rect.x),
        i64::from(rect.y),
        i64::from(rect.width),
        i64::from(rect.height),
    )
}

/// `rect` cut to `frame`.
fn held(rect: Rect, frame: Rect) -> Rect {
    let left = rect.x.max(frame.x);
    let top = rect.y.max(frame.y);
    let right = rect.right().min(frame.right());
    let bottom = rect.bottom().min(frame.bottom());
    Rect::new(left, top, right - left, bottom - top)
}

/// `rect` as the evidence writes it, when its edges fit the evidence's coordinates.
fn narrow(rect: Rect) -> Option<OcrRegionRect> {
    i32::try_from(rect.right()).ok()?;
    i32::try_from(rect.bottom()).ok()?;
    Some(OcrRegionRect {
        x: i32::try_from(rect.x).ok()?,
        y: i32::try_from(rect.y).ok()?,
        width: i32::try_from(rect.width).ok()?,
        height: i32::try_from(rect.height).ok()?,
    })
}
