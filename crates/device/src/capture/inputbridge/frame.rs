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
//!
//! Workflow #515 S2c: a stream gives one such frame after the other with nothing between them.
//! [`InputBridgeFrameReader`] reads them out of an output that comes in any pieces. A header that
//! is none loses the place in the stream, so nothing after it can be read; a payload that is no
//! picture of its header's size is a whole frame all the same, and the next one begins after it.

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

/// Workflow #515 S2c: the format a frame's picture is asked in and read as: PNG, without loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeFrameFormat {
    Png,
}

impl InputBridgeFrameFormat {
    /// Its number in a frame's header.
    pub const fn number(self) -> u16 {
        match self {
            Self::Png => INPUTBRIDGE_FRAME_FORMAT_PNG,
        }
    }
}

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

impl InputBridgeFrameHeader {
    /// The payload's length as a length in memory (it was checked against the picture cap).
    fn announced(&self) -> usize {
        usize::try_from(self.payload_len).unwrap_or(usize::MAX)
    }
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

/// Workflow #515 S2c: the header the 40 bytes `header` are, its picture in `format` and of at most
/// `picture_limit` bytes, or the one cause why they are none.
pub fn read_inputbridge_frame_header(
    header: &[u8; INPUTBRIDGE_FRAME_HEADER_BYTES],
    format: InputBridgeFrameFormat,
    picture_limit: usize,
) -> Result<InputBridgeFrameHeader, InputBridgeFrameProblem> {
    if u32::from_be_bytes(field(header, 0)) != INPUTBRIDGE_FRAME_MAGIC {
        return Err(InputBridgeFrameProblem::MagicWrong);
    }
    if u16::from_be_bytes(field(header, 4)) != INPUTBRIDGE_FRAME_VERSION {
        return Err(InputBridgeFrameProblem::VersionUnknown);
    }
    if u16::from_be_bytes(field(header, 6)) != format.number() {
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
    let header = InputBridgeFrameHeader {
        sequence,
        capture_monotonic_ns,
        width,
        height,
        rotation,
        payload_len,
    };
    if header.announced() > picture_limit {
        return Err(InputBridgeFrameProblem::PayloadLengthInvalid);
    }
    Ok(header)
}

/// Whether `payload`, whole, is a PNG picture of the size `header` names.
fn check_picture(
    header: &InputBridgeFrameHeader,
    payload: &[u8],
) -> Result<(), InputBridgeFrameProblem> {
    let named = (header.width, header.height);
    let picture = crate::parse_png_dimensions(payload)
        .map_err(|_| InputBridgeFrameProblem::PictureUnreadable)?;
    if picture == named {
        Ok(())
    } else {
        Err(InputBridgeFrameProblem::PictureSizeMismatch {
            header: named,
            picture,
        })
    }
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
    let header = read_inputbridge_frame_header(header, InputBridgeFrameFormat::Png, picture_limit)?;
    match payload.len().cmp(&header.announced()) {
        std::cmp::Ordering::Less => return Err(InputBridgeFrameProblem::PayloadTruncated),
        std::cmp::Ordering::Greater => return Err(InputBridgeFrameProblem::TrailingBytes),
        std::cmp::Ordering::Equal => {}
    }
    check_picture(&header, payload)?;
    Ok(InputBridgeFrame {
        header,
        png: payload,
    })
}

/// Workflow #515 S2c: a frame of a stream, every byte its header announces read.
pub struct InputBridgeWholeFrame {
    pub header: InputBridgeFrameHeader,
    pub payload: Vec<u8>,
    /// Whether its payload is a picture of the size its header names, or why it is not.
    pub picture: Result<(), InputBridgeFrameProblem>,
}

/// Workflow #515 S2c: reads a stream's frames out of its output, in whatever pieces that comes.
pub struct InputBridgeFrameReader {
    format: InputBridgeFrameFormat,
    picture_limit: usize,
    /// The bytes read of the next frame's header, until it is whole.
    head: Vec<u8>,
    /// The frame begun: its header, and what was read of its payload.
    begun: Option<(InputBridgeFrameHeader, Vec<u8>)>,
}

impl InputBridgeFrameReader {
    /// A stream of pictures in `format`, each at most `picture_limit` bytes, from its beginning.
    pub const fn new(format: InputBridgeFrameFormat, picture_limit: usize) -> Self {
        Self {
            format,
            picture_limit,
            head: Vec::new(),
            begun: None,
        }
    }

    /// Takes from the front of `bytes`, the output's next, what the frame it is at still needs:
    /// that frame once it is whole, `None` when `bytes` ran out first. An error is a header that
    /// is none: the place in the stream is lost, and nothing more is to be read of it.
    pub fn take(
        &mut self,
        bytes: &mut &[u8],
    ) -> Result<Option<InputBridgeWholeFrame>, InputBridgeFrameProblem> {
        let (header, mut payload) = match self.begun.take() {
            Some(begun) => begun,
            None => {
                let missing = INPUTBRIDGE_FRAME_HEADER_BYTES.saturating_sub(self.head.len());
                self.head.extend_from_slice(front(bytes, missing));
                let Some(head) = self.head.first_chunk::<INPUTBRIDGE_FRAME_HEADER_BYTES>() else {
                    return Ok(None);
                };
                let header = read_inputbridge_frame_header(head, self.format, self.picture_limit)?;
                self.head.clear();
                (header, Vec::with_capacity(header.announced()))
            }
        };
        let missing = header.announced().saturating_sub(payload.len());
        payload.extend_from_slice(front(bytes, missing));
        if payload.len() < header.announced() {
            self.begun = Some((header, payload));
            return Ok(None);
        }
        let picture = check_picture(&header, &payload);
        Ok(Some(InputBridgeWholeFrame {
            header,
            payload,
            picture,
        }))
    }

    /// Whether everything read so far was whole frames: an output that ends here ends between two
    /// of them.
    pub fn between_frames(&self) -> bool {
        self.head.is_empty() && self.begun.is_none()
    }
}

/// The first `count` of `bytes`, or all it has, taken off its front.
fn front<'a>(bytes: &mut &'a [u8], count: usize) -> &'a [u8] {
    let (taken, rest) = bytes.split_at(count.min(bytes.len()));
    *bytes = rest;
    taken
}
