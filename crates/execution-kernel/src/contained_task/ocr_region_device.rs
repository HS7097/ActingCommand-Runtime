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
//!   of the evidence holds, keeps every number as recognition found it but its frame's size;
//! - a region between two templates (ledger revision 15) has each of its two anchors' matched
//!   rectangles brought to the device frame as a single anchor's is; it names no single anchor and
//!   no offset, a region read keeps its device box's size and one not read its declared least width
//!   and height.
//!
//! The plain identity's evidence is recognition's own, byte for byte. The task diagnostic stream's
//! rows keep scale-frame pixels (section 8).

use actingcommand_contract::{
    OcrAnchorMatch, OcrRegionEvidence, OcrRegionOffset, OcrRegionRect, OcrRegionUnresolvedReason,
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
    let device_anchor = |anchor: &OcrAnchorMatch| {
        let mut anchor = anchor.clone();
        anchor.rect = narrow(held(map.device_evidence_box(wide(anchor.rect)), frame))?;
        Some(anchor)
    };
    let anchor_match = match &region.anchor_match {
        Some(anchor) => Some(device_anchor(anchor)?),
        None => None,
    };
    // Ledger revision 15: both anchors of a region between two templates.
    let between = match &region.between {
        Some(between) => {
            let mut between = between.clone();
            between.left.anchor_match = device_anchor(&between.left.anchor_match)?;
            between.right.anchor_match = device_anchor(&between.right.anchor_match)?;
            Some(between)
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
        between,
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

// A region between two templates on a frame twice its base (a pure scale, no plain identity):
// both anchors' boxes and the region read come to the device frame, doubled; the declared insets,
// top offset and least width stay; a region not read keeps its declared least width and height.
// On the plain identity the evidence is recognition's own.
#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::{
        CaptureExtent, OcrBetweenEdgeEvidence, OcrBetweenEvidence, OcrBetweenSide,
    };
    use actingcommand_display_adapter::DisplayObservation;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> OcrRegionRect {
        OcrRegionRect {
            x,
            y,
            width,
            height,
        }
    }

    fn anchor(x: i32) -> OcrAnchorMatch {
        OcrAnchorMatch {
            rect: rect(x, 10, 8, 8),
            raw_score: 0.95,
            score: 0.95,
            threshold: 0.9,
            passed: true,
            allowance: None,
        }
    }

    /// On a 100 x 40 base: the left anchor at x 10, the right one at x 60.
    fn region(
        roi: Option<OcrRegionRect>,
        unresolved: Option<OcrRegionUnresolvedReason>,
    ) -> OcrRegionEvidence {
        OcrRegionEvidence {
            frame_width: 100,
            frame_height: 40,
            anchor_target_id: None,
            anchor_match: None,
            offset: None,
            width: roi.map_or(10, |roi| roi.width),
            height: 12,
            roi,
            unresolved,
            between: Some(OcrBetweenEvidence {
                left: OcrBetweenEdgeEvidence {
                    anchor_target_id: "icon/left".to_owned(),
                    anchor_match: anchor(10),
                    inset: 2,
                },
                right: OcrBetweenEdgeEvidence {
                    anchor_target_id: "icon/right".to_owned(),
                    anchor_match: anchor(60),
                    inset: 3,
                },
                top_from: OcrBetweenSide::Right,
                top_offset: -1,
                min_width: 10,
            }),
        }
    }

    fn map(width: u32, height: u32) -> DisplayMap {
        let extent = |width, height| CaptureExtent::new(width, height).expect("extent");
        DisplayMap::build(
            extent(100, 40),
            DisplayObservation {
                frame: extent(width, height),
                display: extent(width, height),
                rotation: None,
                crop: None,
                insets: None,
            },
            None,
        )
        .expect("the frame's map")
    }

    #[test]
    fn between_both_anchors_and_the_region_go_to_the_device_frame() {
        let doubled = map(200, 80);
        assert!(!doubled.is_plain_identity());

        let read = region(Some(rect(20, 9, 37, 12)), None);
        let device = device_ocr_region(&doubled, &read);
        assert_eq!((device.frame_width, device.frame_height), (200, 80));
        assert_eq!(device.roi, Some(rect(40, 18, 74, 24)));
        assert_eq!((device.width, device.height), (74, 24));
        assert_eq!(device.unresolved, None);
        assert_eq!(device.anchor_target_id, None);
        assert_eq!(device.anchor_match, None);
        assert_eq!(device.offset, None);
        let between = device.between.as_ref().expect("both anchors");
        assert_eq!(between.left.anchor_match.rect, rect(20, 20, 16, 16));
        assert_eq!(between.right.anchor_match.rect, rect(120, 20, 16, 16));
        assert_eq!(
            (
                between.left.inset,
                between.right.inset,
                between.top_offset,
                between.min_width
            ),
            (2, 3, -1, 10)
        );

        let narrow = region(None, Some(OcrRegionUnresolvedReason::RegionTooNarrow));
        let device = device_ocr_region(&doubled, &narrow);
        assert_eq!(device.roi, None);
        assert_eq!((device.width, device.height), (10, 12));
        assert_eq!(
            device.unresolved,
            Some(OcrRegionUnresolvedReason::RegionTooNarrow)
        );
        let between = device.between.as_ref().expect("both anchors");
        assert_eq!(between.left.anchor_match.rect, rect(20, 20, 16, 16));
        assert_eq!(between.right.anchor_match.rect, rect(120, 20, 16, 16));

        let identity = map(100, 40);
        assert!(identity.is_plain_identity());
        assert_eq!(device_ocr_region(&identity, &read), read);
    }
}
