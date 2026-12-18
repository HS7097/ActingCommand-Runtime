// SPDX-License-Identifier: AGPL-3.0-only

//! The frame of `display-stream --stream --frames 1 --format png` (the coordinator's rulings of
//! 12-06, 11): a 40-byte big-endian header (magic, version, format, sequence, capture time, width,
//! height, rotation, payload length), then exactly the payload's bytes, a PNG picture. Each way a
//! frame is not that is one cause ([`InputBridgeFrameProblem`]): a header cut short, another
//! magic, another version, a format other than PNG, a size or a rotation out of range, a payload
//! length out of range, fewer or more bytes than the header announces, a payload that is no PNG,
//! a PNG of another size than the header's.
//!
//! Workflow #515 ACIPB-T4: the module's closing summary goes to its standard error, which the
//! phone's shell drops ([`super::command`]): nothing follows the frame on the output, and bytes
//! after the payload stay a cause of their own. Whether a landscape frame's header gives the
//! picture already turned upright is still not checked on this version of the phones: the rotation
//! is only read, never applied. The picture itself is not decoded here.

/// The header's length in bytes.
pub const INPUTBRIDGE_FRAME_HEADER_BYTES: usize = 40;
/// The header's magic, `IBDF`.
pub const INPUTBRIDGE_FRAME_MAGIC: u32 = 0x4942_4446;
/// The one header version the module's usage guide names.
pub const INPUTBRIDGE_FRAME_VERSION: u16 = 1;
/// The format number of PNG, the one format read (1 is JPEG and 3 WEBP, both lossy).
pub const INPUTBRIDGE_FRAME_FORMAT_PNG: u16 = 2;
/// The highest rotation the header names (0 to 3).
const INPUTBRIDGE_FRAME_LAST_ROTATION: u8 = 3;

/// A frame's header, as read and checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeFrameHeader {
    /// The frame's number in its stream, from 0.
    pub sequence: u64,
    /// When the frame was taken, on the phone's monotonic clock, in nanoseconds.
    pub capture_monotonic_ns: u64,
    /// The picture's width in pixels.
    pub width: u32,
    /// The picture's height in pixels.
    pub height: u32,
    /// The screen's rotation, 0 to 3, as the header gives it.
    pub rotation: u8,
    /// The payload's length in bytes.
    pub payload_len: u32,
}

/// A frame read whole: its header and its PNG picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeFrame<'a> {
    pub header: InputBridgeFrameHeader,
    pub png: &'a [u8],
}

/// Why bytes are no frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeFrameProblem {
    /// Fewer than 40 bytes.
    HeaderTruncated,
    /// The magic is not `IBDF`.
    MagicWrong,
    /// A header version other than 1.
    VersionUnknown,
    /// A format other than PNG (2).
    FormatNotPng,
    /// A width or a height that is not positive.
    SizeInvalid,
    /// A rotation outside 0 to 3.
    RotationUnknown,
    /// A payload length that is negative or over the picture cap.
    PayloadLengthInvalid,
    /// Fewer bytes after the header than its payload length.
    PayloadTruncated,
    /// More bytes after the header than its payload length.
    TrailingBytes,
    /// The payload does not begin as a PNG picture does.
    PictureUnreadable,
    /// The PNG picture's size is not the header's. Workflow #515 ACIPB-WIRE: with both sizes,
    /// width then height, which the capture's failure carries.
    PictureSizeMismatch {
        header: (u32, u32),
        picture: (u32, u32),
    },
}

/// `N` bytes of `header` from `at`.
fn field<const N: usize>(header: &[u8; INPUTBRIDGE_FRAME_HEADER_BYTES], at: usize) -> [u8; N] {
    let mut bytes = [0_u8; N];
    bytes.copy_from_slice(&header[at..at + N]);
    bytes
}

/// The frame `bytes` hold, its payload at most `picture_limit` bytes, or the one cause why they
/// hold none.
pub fn read_inputbridge_frame(
    bytes: &[u8],
    picture_limit: usize,
) -> Result<InputBridgeFrame<'_>, InputBridgeFrameProblem> {
    let Some((header, payload)) = bytes.split_first_chunk::<INPUTBRIDGE_FRAME_HEADER_BYTES>()
    else {
        return Err(InputBridgeFrameProblem::HeaderTruncated);
    };
    if u32::from_be_bytes(field(header, 0)) != INPUTBRIDGE_FRAME_MAGIC {
        return Err(InputBridgeFrameProblem::MagicWrong);
    }
    if u16::from_be_bytes(field(header, 4)) != INPUTBRIDGE_FRAME_VERSION {
        return Err(InputBridgeFrameProblem::VersionUnknown);
    }
    if u16::from_be_bytes(field(header, 6)) != INPUTBRIDGE_FRAME_FORMAT_PNG {
        return Err(InputBridgeFrameProblem::FormatNotPng);
    }
    let sequence = u64::from_be_bytes(field(header, 8));
    let capture_monotonic_ns = u64::from_be_bytes(field(header, 16));
    let width = u32::try_from(i32::from_be_bytes(field(header, 24)))
        .ok()
        .filter(|width| *width > 0)
        .ok_or(InputBridgeFrameProblem::SizeInvalid)?;
    let height = u32::try_from(i32::from_be_bytes(field(header, 28)))
        .ok()
        .filter(|height| *height > 0)
        .ok_or(InputBridgeFrameProblem::SizeInvalid)?;
    let rotation = u8::try_from(i32::from_be_bytes(field(header, 32)))
        .ok()
        .filter(|rotation| *rotation <= INPUTBRIDGE_FRAME_LAST_ROTATION)
        .ok_or(InputBridgeFrameProblem::RotationUnknown)?;
    let payload_len = u32::try_from(i32::from_be_bytes(field(header, 36)))
        .map_err(|_| InputBridgeFrameProblem::PayloadLengthInvalid)?;
    let announced = usize::try_from(payload_len)
        .ok()
        .filter(|announced| *announced <= picture_limit)
        .ok_or(InputBridgeFrameProblem::PayloadLengthInvalid)?;
    match payload.len().cmp(&announced) {
        std::cmp::Ordering::Less => return Err(InputBridgeFrameProblem::PayloadTruncated),
        std::cmp::Ordering::Greater => return Err(InputBridgeFrameProblem::TrailingBytes),
        std::cmp::Ordering::Equal => {}
    }
    let picture = crate::parse_png_dimensions(payload)
        .map_err(|_| InputBridgeFrameProblem::PictureUnreadable)?;
    if picture != (width, height) {
        return Err(InputBridgeFrameProblem::PictureSizeMismatch {
            header: (width, height),
            picture,
        });
    }
    Ok(InputBridgeFrame {
        header: InputBridgeFrameHeader {
            sequence,
            capture_monotonic_ns,
            width,
            height,
            rotation,
            payload_len,
        },
        png: payload,
    })
}
