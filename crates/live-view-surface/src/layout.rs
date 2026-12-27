// SPDX-License-Identifier: AGPL-3.0-only

//! Layout v1 of a live view's surface (`contracts/live-view-surface.md`, "Layout v1"): the header,
//! the three slots, the offset of every member and the size arithmetic. Every number is
//! little-endian, the platform's order. A `u64` member lies at a multiple of 8 and a `u32` member at
//! a multiple of 4 from the start of the mapping, which the system aligns to its allocation
//! granularity; every slot starts on a multiple of [`SLOT_ALIGN_BYTES`].

use crate::error::SizeError;

/// The layout's name, which the header's `layout` member holds and a reader requires.
pub const LAYOUT_NAME: &str = "actingcommand.live-view.v1";
/// The size of the header's `layout` member: the name, zero-padded.
pub const LAYOUT_NAME_BYTES: usize = 32;
/// The header's first member: `ACLVIEW1` in ASCII. The writer writes it last, when the rest of the
/// header is whole.
pub const MAGIC: u64 = u64::from_le_bytes(*b"ACLVIEW1");
/// The header's size.
pub const HEADER_BYTES: usize = 4096;
/// The slots of a surface: a reader copying one slot has two frames' time before the writer comes
/// back to it.
pub const SLOT_COUNT: u32 = 3;
/// The size of a slot's header; the picture starts right after it.
pub const SLOT_HEADER_BYTES: usize = 512;
/// Every slot is a whole number of these, so each starts on a page.
pub const SLOT_ALIGN_BYTES: u64 = 4096;
/// RGBA8: red, green, blue and alpha, a byte each.
pub const BYTES_PER_PIXEL: u32 = 4;
/// The size of a slot's `session_alias` member: the longest instance alias the contract admits
/// (`MAX_INSTANCE_ALIAS_BYTES`).
pub const SESSION_ALIAS_BYTES: usize = 256;
/// The size of a slot's `run_id` member: the text of a run's identifier.
pub const RUN_ID_BYTES: usize = 36;
/// The size of a slot's `frame_id` member: the text of a frame's identifier.
pub const FRAME_ID_BYTES: usize = 38;
/// The header's `latest_slot` before the first frame.
pub const NO_SLOT: u32 = u32::MAX;

/// The header's `layout` member: [`LAYOUT_NAME`], zero-padded to [`LAYOUT_NAME_BYTES`].
pub const LAYOUT_NAME_FIELD: [u8; LAYOUT_NAME_BYTES] = {
    let mut field = [0_u8; LAYOUT_NAME_BYTES];
    let name = LAYOUT_NAME.as_bytes();
    let mut index = 0;
    while index < name.len() {
        field[index] = name[index];
        index += 1;
    }
    field
};

// Layout v1 is fixed: a change of the contract's alias bound is a new layout, not this one.
const _: () = assert!(SESSION_ALIAS_BYTES == actingcommand_contract::MAX_INSTANCE_ALIAS_BYTES);
const _: () = assert!(LAYOUT_NAME.len() <= LAYOUT_NAME_BYTES);
const _: () = assert!(header_offset::END_OF_MEMBERS <= HEADER_BYTES);
const _: () = assert!(slot_offset::SESSION_ALIAS + SESSION_ALIAS_BYTES <= slot_offset::RUN_ID);
// The members of 0.12.198 lie in bytes that were zero before it, so a reader of before passes over
// them and a surface of before reads as one that names no run and no frame: layout v1 as it was.
const _: () = assert!(RUN_ID_BYTES == actingcommand_contract::RunId::TEXT_BYTES);
const _: () = assert!(FRAME_ID_BYTES == actingcommand_contract::FrameId::TEXT_BYTES);
const _: () = assert!(slot_offset::RUN_ID + RUN_ID_BYTES <= slot_offset::FRAME_ID);
const _: () = assert!(slot_offset::FRAME_ID + FRAME_ID_BYTES <= slot_offset::PIXELS);
const _: () = assert!(slot_offset::PIXELS == SLOT_HEADER_BYTES);

/// The offset of each header member from the start of the mapping.
pub mod header_offset {
    /// `u64`: [`super::MAGIC`].
    pub const MAGIC: usize = 0;
    /// 32 bytes: [`super::LAYOUT_NAME_FIELD`].
    pub const LAYOUT: usize = 8;
    /// `u32`: [`super::HEADER_BYTES`].
    pub const HEADER_BYTES: usize = 40;
    /// `u32`: [`super::SLOT_COUNT`].
    pub const SLOT_COUNT: usize = 44;
    /// `u32`: [`super::SLOT_HEADER_BYTES`]. Bytes 52 to 55 are zero.
    pub const SLOT_HEADER_BYTES: usize = 48;
    /// `u64`: the size of each slot, a multiple of [`super::SLOT_ALIGN_BYTES`].
    pub const SLOT_BYTES: usize = 56;
    /// `u64`: the bytes of a slot's picture, `slot_bytes` − [`super::SLOT_HEADER_BYTES`].
    pub const PIXEL_CAPACITY: usize = 64;
    /// `u64`: the view's number.
    pub const VIEW_ID: usize = 72;
    /// `u64`: the `frame_seq` of the newest whole frame; 0 before the first.
    pub const LATEST_SEQ: usize = 80;
    /// `u32`: the slot of the newest whole frame; [`super::NO_SLOT`] before the first. Bytes 92 to
    /// 95 are zero.
    pub const LATEST_SLOT: usize = 88;
    /// `u64`: the seqlock of the status members, from `state` to `level`.
    pub const STATUS_SEQ: usize = 96;
    /// `u32`: the state word.
    pub const STATE: usize = 104;
    /// `u32`: the pause word while the state is `paused`, else 0.
    pub const PAUSE: usize = 108;
    /// `u32`: the end word once the state is `ended`, else 0.
    pub const END: usize = 112;
    /// `u32`: the frames a second the view is held to now.
    pub const FPS_CAP: usize = 116;
    /// `u64`: Unix milliseconds or 0. While `following_work`, the work's host deadline: an upper
    /// bound, never an estimate of when the work ends (the coordinator's rulings of 12-20, 12).
    /// While `paused` by `capture_failed`, when the next try is due.
    pub const UNTIL_UNIX_MS: usize = 120;
    /// `u32`: why `fps_cap` is what it is.
    pub const FPS_CAP_REASON: usize = 128;
    /// `u32`: the performance level the cap follows, as its rank (0 `normal` to 6
    /// `shutdown_requested`).
    pub const LEVEL: usize = 132;
    /// `u64`: Unix milliseconds by the writer's clock, moved with or without a new frame.
    pub const HEARTBEAT_UNIX_MS: usize = 136;
    /// `u64`: the frames written.
    pub const FRAMES_DELIVERED: usize = 144;
    /// `u64`: the frames the writer's caller left out.
    pub const FRAMES_DROPPED: usize = 152;
    /// The first byte after the members; the rest of the header is zero.
    pub const END_OF_MEMBERS: usize = 160;
}

/// The offset of each slot member from the start of its slot (`4096 + slot × slot_bytes`).
pub mod slot_offset {
    /// `u64`: the slot's seqlock, odd while the writer writes the slot.
    pub const SEQ: usize = 0;
    /// `u64`: the frame's number in this view, from 1, one more for every frame.
    pub const FRAME_SEQ: usize = 8;
    /// `u64`: one more whenever the device size, the picture size, the stride, the pixel format,
    /// the scale or the geometry differs from the frame before; 1 for the first frame.
    pub const GEOMETRY_SEQ: usize = 16;
    /// `u64`: the stream's own number of the frame while `source_seq_present` is 1, else 0.
    pub const SOURCE_SEQ: usize = 24;
    /// `u64`: when the frame was taken, Unix milliseconds.
    pub const CAPTURED_AT_UNIX_MS: usize = 32;
    /// `u64`: when the writer put it here, Unix milliseconds by the writer's clock.
    pub const WRITTEN_AT_UNIX_MS: usize = 40;
    /// `u32`: the frame's source word.
    pub const SOURCE: usize = 48;
    /// `u32`: 1 when the frame has a stream number, else 0.
    pub const SOURCE_SEQ_PRESENT: usize = 52;
    /// `u32`: the width of the frame the backend gave, device pixels.
    pub const DEVICE_WIDTH: usize = 56;
    /// `u32`: its height.
    pub const DEVICE_HEIGHT: usize = 60;
    /// `u32`: the picture's width.
    pub const IMAGE_WIDTH: usize = 64;
    /// `u32`: the picture's height.
    pub const IMAGE_HEIGHT: usize = 68;
    /// `u32`: the bytes of a row of the picture, its width × 4.
    pub const STRIDE: usize = 72;
    /// `u32`: the pixel format word.
    pub const PIXEL_FORMAT: usize = 76;
    /// `u32`: device pixels per picture pixel, the numerator.
    pub const SCALE_NUM: usize = 80;
    /// `u32`: the denominator.
    pub const SCALE_DEN: usize = 84;
    /// `u32`: 1 when the frame's geometry is known, else 0 and the geometry members are 0.
    pub const GEOMETRY_PRESENT: usize = 88;
    /// `u32`: the logical display's width.
    pub const LOGICAL_DISPLAY_WIDTH: usize = 92;
    /// `u32`: its height.
    pub const LOGICAL_DISPLAY_HEIGHT: usize = 96;
    /// `u32`: 0 unknown, 1 to 4 a rotation of 0, 90, 180 or 270 degrees.
    pub const ROTATION: usize = 100;
    /// `u32`: 0 none recorded, 1 identity, 2 rotate clockwise 90, 3 rotate counterclockwise 90,
    /// 4 flip vertical, 5 crop.
    pub const TRANSFORM: usize = 104;
    /// `u32` × 4: the crop's x, y, width and height; 0 unless the transform is a crop.
    pub const CROP_X: usize = 108;
    pub const CROP_Y: usize = 112;
    pub const CROP_WIDTH: usize = 116;
    pub const CROP_HEIGHT: usize = 120;
    /// `u32`: 1 when the safe area's insets are known, else 0.
    pub const SAFE_INSETS_PRESENT: usize = 124;
    /// `u32` × 4: the insets from the left, top, right and bottom edges, device pixels.
    pub const INSET_LEFT: usize = 128;
    pub const INSET_TOP: usize = 132;
    pub const INSET_RIGHT: usize = 136;
    pub const INSET_BOTTOM: usize = 140;
    /// `u32`: the bytes of `session_alias` in use; 0 when the session is not known.
    pub const SESSION_ALIAS_LEN: usize = 144;
    /// 256 bytes: the alias of the instance (the console's application) whose session took the
    /// frame, UTF-8, then zeros (the coordinator's rulings of 12-20, 8).
    pub const SESSION_ALIAS: usize = 148;
    /// [`super::RUN_ID_BYTES`] bytes (since 0.12.198): the run that took the frame, its identifier's
    /// text as the ledger's records spell it, ASCII; all zero when no run took it.
    pub const RUN_ID: usize = 404;
    /// [`super::FRAME_ID_BYTES`] bytes (since 0.12.198): the frame's identity in the ledger, the same
    /// way; all zero when its capture gave none. Bytes 478 to 511 are zero.
    pub const FRAME_ID: usize = 440;
    /// The picture: RGBA8, top row first, `stride` bytes a row.
    pub const PIXELS: usize = 512;
}

/// The largest picture a surface's slots must hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageBound {
    /// A picture of this width and height, or the same turned (the original size's tier).
    Extent { width: u32, height: u32 },
    /// Any picture whose longest edge is at most this many pixels (a scaled tier).
    LongestEdge(u32),
}

/// The size of a surface: a slot's picture, a slot and the whole mapping, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceSize {
    pixel_capacity: u64,
    slot_bytes: u64,
    total_bytes: u64,
}

impl SurfaceSize {
    /// The size of a surface whose slots hold any picture within `bound`: the picture's bytes, then
    /// a slot (its header and the picture, rounded up to [`SLOT_ALIGN_BYTES`]), then the header and
    /// three slots. Every product and sum is checked; a total over `limit_bytes` is refused.
    pub fn for_image(bound: ImageBound, limit_bytes: u64) -> Result<Self, SizeError> {
        let (width, height) = match bound {
            ImageBound::Extent { width, height } => (width, height),
            ImageBound::LongestEdge(edge) => (edge, edge),
        };
        if width == 0 || height == 0 {
            return Err(SizeError::EmptyImage);
        }
        let pixel_bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(u64::from(BYTES_PER_PIXEL)))
            .ok_or(SizeError::Overflow)?;
        Self::for_pixel_bytes(pixel_bytes, limit_bytes)
    }

    fn for_pixel_bytes(pixel_bytes: u64, limit_bytes: u64) -> Result<Self, SizeError> {
        let slot_bytes = pixel_bytes
            .checked_add(SLOT_HEADER_BYTES as u64)
            .and_then(|bytes| bytes.checked_next_multiple_of(SLOT_ALIGN_BYTES))
            .ok_or(SizeError::Overflow)?;
        let total_bytes = slot_bytes
            .checked_mul(u64::from(SLOT_COUNT))
            .and_then(|slots| slots.checked_add(HEADER_BYTES as u64))
            .ok_or(SizeError::Overflow)?;
        if usize::try_from(total_bytes).is_err() {
            return Err(SizeError::Overflow);
        }
        if total_bytes > limit_bytes {
            return Err(SizeError::OverLimit {
                total_bytes,
                limit_bytes,
            });
        }
        Ok(Self {
            pixel_capacity: slot_bytes - SLOT_HEADER_BYTES as u64,
            slot_bytes,
            total_bytes,
        })
    }

    /// The size a header's `slot_bytes` declares; `None` when no picture size gives it (not a
    /// multiple of [`SLOT_ALIGN_BYTES`], no room for a picture, or a total that overflows).
    pub(crate) fn from_slot_bytes(slot_bytes: u64) -> Option<Self> {
        let pixel_capacity = slot_bytes
            .checked_sub(SLOT_HEADER_BYTES as u64)
            .filter(|capacity| *capacity > 0)?;
        let size = Self::for_pixel_bytes(pixel_capacity, u64::MAX).ok()?;
        (size.slot_bytes == slot_bytes).then_some(size)
    }

    /// The bytes of a slot's picture: the largest picture a frame may have.
    pub const fn pixel_capacity(self) -> u64 {
        self.pixel_capacity
    }

    /// The bytes of a slot, its header included.
    pub const fn slot_bytes(self) -> u64 {
        self.slot_bytes
    }

    /// The bytes of the whole mapping: the header and three slots.
    pub const fn total_bytes(self) -> u64 {
        self.total_bytes
    }

    /// The offset from the start of the mapping of the member `offset` bytes into slot `slot`
    /// (below [`SLOT_COUNT`]). The whole surface fits `usize`, so nothing here overflows.
    pub(crate) fn member(self, slot: u32, offset: usize) -> usize {
        HEADER_BYTES + slot as usize * self.slot_bytes as usize + offset
    }
}
