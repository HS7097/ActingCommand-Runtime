// SPDX-License-Identifier: AGPL-3.0-only

//! A frame as the writer gives it and the reader gets it, and a slot's members as layout v1 holds
//! them. Every type here that holds pixels writes its own `Debug`, which shows sizes and numbers
//! and never a pixel.

use crate::error::{Inconsistency, ReadError, WriteError};
use crate::layout::{BYTES_PER_PIXEL, FRAME_ID_BYTES, RUN_ID_BYTES, SESSION_ALIAS_BYTES};
use crate::words::{self, FrameSource, PixelFormat};
use actingcommand_contract::{
    CaptureExtent, CaptureFrameTransform, CaptureInsets, CaptureRotation, FrameId, RunId,
    validate_instance_alias,
};
use std::fmt;

/// Device pixels per picture pixel, as a numerator and a denominator (the display adapter's way of
/// writing a factor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageScale {
    pub num: u32,
    pub den: u32,
}

/// The parts of a frame's capture geometry that place it. The geometry's source is left out: it
/// names a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameGeometry {
    pub logical_display: CaptureExtent,
    /// `None` when the source gave none.
    pub rotation: Option<CaptureRotation>,
    /// `None` when no transform was recorded (a display-only read).
    pub transform: Option<CaptureFrameTransform>,
    pub safe_insets: Option<CaptureInsets>,
}

/// What a frame says of itself besides its pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameMeta {
    pub source: FrameSource,
    /// The stream's own number of the frame, for a frame of a stream.
    pub source_seq: Option<u64>,
    /// When the frame was taken, Unix milliseconds.
    pub captured_at_unix_ms: u64,
    /// When the writer put it in its slot, Unix milliseconds by the caller's clock.
    pub written_at_unix_ms: u64,
    /// The size of the frame the backend gave, device pixels.
    pub device: CaptureExtent,
    /// The size of the picture in the slot.
    pub image: CaptureExtent,
    pub scale: ImageScale,
    pub geometry: Option<FrameGeometry>,
    /// The alias of the instance (the console's application) whose session took the frame; `None`
    /// when not known. A view is the device's, so any application on it may have taken a frame
    /// (the coordinator's rulings of 12-20, 8).
    pub session_alias: Option<String>,
    /// The run that took the frame (since 0.12.198), by which the console finds it in the ledger;
    /// `None` for a frame no run took and one of a surface a Runtime before 0.12.198 writes.
    pub run_id: Option<RunId>,
    /// The frame's identity in the ledger (since 0.12.198); `None` for a picture of a stream, a
    /// monitor probe's frame and one of a surface a Runtime before 0.12.198 writes.
    pub frame_id: Option<FrameId>,
}

/// One frame copied out of a surface.
#[derive(Clone, PartialEq, Eq)]
pub struct LiveFrame {
    pub frame_seq: u64,
    pub geometry_seq: u64,
    /// The slot it was read from, 0 to 2.
    pub slot: u32,
    /// The bytes of a row, the picture's width × 4.
    pub stride: u32,
    pub pixel_format: PixelFormat,
    pub meta: FrameMeta,
    /// RGBA8, top row first.
    pub pixels: Vec<u8>,
}

impl fmt::Debug for LiveFrame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveFrame")
            .field("frame_seq", &self.frame_seq)
            .field("geometry_seq", &self.geometry_seq)
            .field("slot", &self.slot)
            .field("width", &self.meta.image.width())
            .field("height", &self.meta.image.height())
            .field("stride", &self.stride)
            .field("pixel_bytes", &self.pixels.len())
            .finish_non_exhaustive()
    }
}

/// A slot's members as layout v1 holds them, but for its sequence numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SlotWire {
    pub(crate) source: u32,
    pub(crate) source_seq_present: u32,
    pub(crate) source_seq: u64,
    pub(crate) captured_at_unix_ms: u64,
    pub(crate) written_at_unix_ms: u64,
    pub(crate) device_width: u32,
    pub(crate) device_height: u32,
    pub(crate) image_width: u32,
    pub(crate) image_height: u32,
    pub(crate) stride: u32,
    pub(crate) pixel_format: u32,
    pub(crate) scale_num: u32,
    pub(crate) scale_den: u32,
    pub(crate) geometry_present: u32,
    pub(crate) logical_display_width: u32,
    pub(crate) logical_display_height: u32,
    pub(crate) rotation: u32,
    pub(crate) transform: u32,
    /// x, y, width, height.
    pub(crate) crop: [u32; 4],
    pub(crate) safe_insets_present: u32,
    /// left, top, right, bottom.
    pub(crate) insets: [u32; 4],
    pub(crate) session_alias_len: u32,
    pub(crate) session_alias: [u8; SESSION_ALIAS_BYTES],
    /// The run's identifier as text; all zero for none.
    pub(crate) run_id: [u8; RUN_ID_BYTES],
    /// The frame's identifier as text; all zero for none.
    pub(crate) frame_id: [u8; FRAME_ID_BYTES],
}

/// The bytes of a slot's member that holds the identifier's text `text`: `text` itself, or all zero
/// without one. A text of another length than the member's holds none; the layout's checks give an
/// identifier's text the member's length.
fn identifier_to_wire<const BYTES: usize>(text: Option<String>) -> [u8; BYTES] {
    text.and_then(|text| text.as_bytes().try_into().ok())
        .unwrap_or([0; BYTES])
}

/// The identifier in a slot's member `bytes`, read back by `parse`: none when all zero; bytes that
/// are neither zero nor an identifier's text are an [`Inconsistency::Identity`].
fn identifier_from_wire<Id>(
    bytes: &[u8],
    parse: fn(&str) -> Option<Id>,
) -> Result<Option<Id>, ReadError> {
    if bytes.iter().all(|byte| *byte == 0) {
        return Ok(None);
    }
    std::str::from_utf8(bytes)
        .ok()
        .and_then(parse)
        .map(Some)
        .ok_or(ReadError::Inconsistent(Inconsistency::Identity))
}

impl SlotWire {
    /// The members of `meta`: an alias that is no instance alias, a scale with a 0 or a row longer
    /// than `u32::MAX` bytes is refused.
    pub(crate) fn encode(meta: &FrameMeta) -> Result<Self, WriteError> {
        if meta.scale.num == 0 || meta.scale.den == 0 {
            return Err(WriteError::InvalidScale);
        }
        let stride = meta
            .image
            .width()
            .checked_mul(BYTES_PER_PIXEL)
            .ok_or(WriteError::RowOverflow)?;
        let mut session_alias = [0_u8; SESSION_ALIAS_BYTES];
        let mut session_alias_len = 0;
        if let Some(alias) = &meta.session_alias {
            validate_instance_alias(alias).map_err(|_| WriteError::InvalidAlias)?;
            // An instance alias is at most `MAX_INSTANCE_ALIAS_BYTES`, the member's size.
            session_alias
                .get_mut(..alias.len())
                .ok_or(WriteError::InvalidAlias)?
                .copy_from_slice(alias.as_bytes());
            session_alias_len = u32::try_from(alias.len()).map_err(|_| WriteError::InvalidAlias)?;
        }
        let mut wire = Self {
            source: meta.source.to_wire(),
            source_seq_present: words::presence_to_wire(meta.source_seq.is_some()),
            source_seq: meta.source_seq.unwrap_or(0),
            captured_at_unix_ms: meta.captured_at_unix_ms,
            written_at_unix_ms: meta.written_at_unix_ms,
            device_width: meta.device.width(),
            device_height: meta.device.height(),
            image_width: meta.image.width(),
            image_height: meta.image.height(),
            stride,
            pixel_format: PixelFormat::Rgba8.to_wire(),
            scale_num: meta.scale.num,
            scale_den: meta.scale.den,
            geometry_present: 0,
            logical_display_width: 0,
            logical_display_height: 0,
            rotation: 0,
            transform: 0,
            crop: [0; 4],
            safe_insets_present: 0,
            insets: [0; 4],
            session_alias_len,
            session_alias,
            run_id: identifier_to_wire(meta.run_id.map(|run_id| run_id.text())),
            frame_id: identifier_to_wire(meta.frame_id.map(|frame_id| frame_id.text())),
        };
        if let Some(geometry) = meta.geometry {
            let (transform, crop) = words::transform_to_wire(geometry.transform);
            wire.geometry_present = 1;
            wire.logical_display_width = geometry.logical_display.width();
            wire.logical_display_height = geometry.logical_display.height();
            wire.rotation = words::rotation_to_wire(geometry.rotation);
            wire.transform = transform;
            wire.crop = crop;
            if let Some(insets) = geometry.safe_insets {
                wire.safe_insets_present = 1;
                wire.insets = [insets.left, insets.top, insets.right, insets.bottom];
            }
        }
        Ok(wire)
    }

    /// The bytes of the picture: `stride` × its height.
    pub(crate) fn pixel_bytes(&self) -> u64 {
        u64::from(self.stride) * u64::from(self.image_height)
    }

    /// Whether `other` places its picture as this one does: the same device size, picture size,
    /// stride, pixel format, scale and geometry. `geometry_seq` moves when one of them changes.
    pub(crate) fn same_geometry(&self, other: &Self) -> bool {
        let size = |wire: &Self| {
            (
                wire.device_width,
                wire.device_height,
                wire.image_width,
                wire.image_height,
                wire.stride,
                wire.pixel_format,
                wire.scale_num,
                wire.scale_den,
            )
        };
        let geometry = |wire: &Self| {
            (
                wire.geometry_present,
                wire.logical_display_width,
                wire.logical_display_height,
                wire.rotation,
                wire.transform,
                wire.crop,
                wire.safe_insets_present,
                wire.insets,
            )
        };
        size(self) == size(other) && geometry(self) == geometry(other)
    }

    /// The frame's members and its pixel format: a number no word has is its `UnknownWord`;
    /// an empty size, a scale with a 0, a stride other than the width × 4, an alias that is no
    /// instance alias or an identifier that is no run's or no frame's is an `Inconsistency`.
    pub(crate) fn decode(&self) -> Result<(FrameMeta, PixelFormat), ReadError> {
        let inconsistent = ReadError::Inconsistent;
        let device = CaptureExtent::new(self.device_width, self.device_height)
            .ok_or(inconsistent(Inconsistency::Extent))?;
        let image = CaptureExtent::new(self.image_width, self.image_height)
            .ok_or(inconsistent(Inconsistency::Extent))?;
        let pixel_format = PixelFormat::from_wire(self.pixel_format)?;
        if self.image_width.checked_mul(BYTES_PER_PIXEL) != Some(self.stride) {
            return Err(inconsistent(Inconsistency::Stride));
        }
        if self.scale_num == 0 || self.scale_den == 0 {
            return Err(inconsistent(Inconsistency::Scale));
        }
        let geometry = if words::presence_from_wire(self.geometry_present)? {
            let [left, top, right, bottom] = self.insets;
            Some(FrameGeometry {
                logical_display: CaptureExtent::new(
                    self.logical_display_width,
                    self.logical_display_height,
                )
                .ok_or(inconsistent(Inconsistency::Extent))?,
                rotation: words::rotation_from_wire(self.rotation)?,
                transform: words::transform_from_wire(self.transform, self.crop)?,
                safe_insets: words::presence_from_wire(self.safe_insets_present)?.then_some(
                    CaptureInsets {
                        left,
                        top,
                        right,
                        bottom,
                    },
                ),
            })
        } else {
            None
        };
        let meta = FrameMeta {
            source: FrameSource::from_wire(self.source)?,
            source_seq: words::presence_from_wire(self.source_seq_present)?
                .then_some(self.source_seq),
            captured_at_unix_ms: self.captured_at_unix_ms,
            written_at_unix_ms: self.written_at_unix_ms,
            device,
            image,
            scale: ImageScale {
                num: self.scale_num,
                den: self.scale_den,
            },
            geometry,
            session_alias: self.session_alias()?,
            run_id: identifier_from_wire(&self.run_id, RunId::from_text)?,
            frame_id: identifier_from_wire(&self.frame_id, FrameId::from_text)?,
        };
        Ok((meta, pixel_format))
    }

    /// The session's alias: none for a length of 0, else its bytes, which must be an instance alias.
    fn session_alias(&self) -> Result<Option<String>, ReadError> {
        if self.session_alias_len == 0 {
            return Ok(None);
        }
        let invalid = ReadError::Inconsistent(Inconsistency::Alias);
        let length = usize::try_from(self.session_alias_len).map_err(|_| invalid)?;
        let bytes = self.session_alias.get(..length).ok_or(invalid)?;
        let alias = std::str::from_utf8(bytes).map_err(|_| invalid)?;
        validate_instance_alias(alias).map_err(|_| invalid)?;
        Ok(Some(alias.to_owned()))
    }
}
