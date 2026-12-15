// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 P1 (`contracts/external-proxy.md`): the line protocol between the Runtime and
//! an external runner, the program an external step starts, over the program's standard input
//! (the Runtime's frames) and standard output (the program's frames). The Runtime serves and the
//! program requests, one request at a time. Both forms of the step open with the same handshake,
//! the Runtime's `hello` and the program's `ready` (Workflow #501 S4 fix round 1: a `lent`
//! handshake then has a third step, the Runtime's `begin` once the device is lent, before which the
//! program does not touch the device); after it a `proxy` program sends requests of a
//! closed set, each answered `ok`, `unsupported` or `refused`. In both forms the program may send
//! the one-way probe messages `event` and `image`, which the Runtime keeps as they are and never
//! answers or decides on; a `lent` program sends nothing else.
//!
//! Pure: no I/O but through the reader and the writer a caller gives, no clock, no process and no
//! device. A [`Refusal`] ends the stream: the reader reads nothing more from it and never looks for
//! the next magic. Not re-exported at the crate root.

use crate::runtime::{
    ApplicationLifecycleAction, InputPathPoint, MAX_INPUT_DURATION_MS, MAX_INPUT_KEY_BYTES,
    MAX_PATH_DRAG_POINTS,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use std::io::{self, Read, Write};

/// The first four bytes of every frame: 0x89, which starts no text, then `ACX`.
pub const MAGIC: [u8; 4] = [0x89, b'A', b'C', b'X'];
/// The bytes before a frame's header: [`MAGIC`], then the header's length and the body's length,
/// each four bytes, unsigned and big-endian.
pub const PREFIX_BYTES: usize = 12;
/// The most bytes of a frame's header, a JSON object in UTF-8.
pub const MAX_HEADER_BYTES: u32 = 16 * 1024;
/// The most bytes of a frame's body: a frame of 4096 by 4096 pixels of `rgba8`.
pub const MAX_BODY_BYTES: u32 = 64 * 1024 * 1024;
/// The protocol both sides name in the handshake.
// Interface anchor `external-proxy` revision 1 (contracts/component-interfaces.md): raise its
// revision in distribution/windows/component-interfaces.json when a program of the previous
// protocol can no longer work with this one.
pub const PROTOCOL: u32 = 1;
/// The length of a handshake's nonce and of a proxy stream's device id, lowercase hexadecimal.
pub const TOKEN_BYTES: usize = 32;
/// The most bytes of the program's name, its version and its engine's version text, each of
/// printable ASCII.
pub const MAX_LABEL_BYTES: usize = 64;
/// The most bytes of an event's topic, of lowercase ASCII letters, digits and `_`.
pub const MAX_TOPIC_BYTES: usize = 32;
/// The most bytes of an event's body.
pub const MAX_EVENT_BYTES: u32 = 256 * 1024;
/// The most bytes of an image's body.
pub const MAX_IMAGE_BYTES: u32 = 32 * 1024 * 1024;

/// The first bytes of a PNG file, and of its first chunk's length and type (`IHDR`, 13 bytes).
const PNG_HEAD: [u8; 16] = [
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R',
];

const KIND: &str = "kind";
const SEQ: &str = "seq";

/// Why a reader refused what it read, or a writer what it was given (contracts/external-proxy.md,
/// "Refusals"): the reason beside the code `external_proxy_protocol_invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The bytes where a frame begins are not [`MAGIC`].
    MagicMismatch,
    /// The header's length is over [`MAX_HEADER_BYTES`].
    HeaderTooLong,
    /// The body's length is over [`MAX_BODY_BYTES`], or over its kind's bound
    /// ([`MAX_EVENT_BYTES`], [`MAX_IMAGE_BYTES`]).
    BodyTooLong,
    /// The stream ended inside a frame.
    Truncated,
    /// The header is not one JSON value in UTF-8.
    HeaderUnreadable,
    /// The header is JSON but not the shape of its kind: not an object, no `kind` word, or a
    /// member missing, unknown, null or of another type.
    HeaderShape,
    /// The kind is none the reader takes at this point of the stream.
    KindUnknown,
    /// The first frame of a stream is not its handshake (`hello`, then `ready`).
    HandshakeExpected,
    /// The handshake names another protocol.
    ProtocolMismatch,
    /// The program's `ready` does not carry the nonce of the Runtime's `hello`.
    NonceMismatch,
    /// A frame other than an `event` or an `image` from a `lent` program after its handshake.
    LentFrame,
    /// A request's, an event's or an image's `seq` is not the next of its kind's, or an answer's
    /// not its request's.
    SequenceMismatch,
    /// A member's value is outside its bounds or its rule.
    ValueInvalid,
    /// A body on a frame that carries none.
    BodyUnexpected,
    /// A frame answer's or a raw image's body is not its width by its height by its pixel's
    /// bytes, or a PNG image's header names another width or height.
    BodySizeMismatch,
}

impl Refusal {
    /// Every refusal.
    pub const ALL: [Self; 15] = [
        Self::MagicMismatch,
        Self::HeaderTooLong,
        Self::BodyTooLong,
        Self::Truncated,
        Self::HeaderUnreadable,
        Self::HeaderShape,
        Self::KindUnknown,
        Self::HandshakeExpected,
        Self::ProtocolMismatch,
        Self::NonceMismatch,
        Self::LentFrame,
        Self::SequenceMismatch,
        Self::ValueInvalid,
        Self::BodyUnexpected,
        Self::BodySizeMismatch,
    ];

    /// Its word (contracts/external-proxy.md, "Refusals").
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MagicMismatch => "magic_mismatch",
            Self::HeaderTooLong => "header_too_long",
            Self::BodyTooLong => "body_too_long",
            Self::Truncated => "truncated",
            Self::HeaderUnreadable => "header_unreadable",
            Self::HeaderShape => "header_shape",
            Self::KindUnknown => "kind_unknown",
            Self::HandshakeExpected => "handshake_expected",
            Self::ProtocolMismatch => "protocol_mismatch",
            Self::NonceMismatch => "nonce_mismatch",
            Self::LentFrame => "lent_frame",
            Self::SequenceMismatch => "sequence_mismatch",
            Self::ValueInvalid => "value_invalid",
            Self::BodyUnexpected => "body_unexpected",
            Self::BodySizeMismatch => "body_size_mismatch",
        }
    }
}

/// What [`read_frame`] could not read.
#[derive(Debug)]
pub enum ReadError {
    /// The bytes break the protocol.
    Refused(Refusal),
    /// The reader failed; an end of the stream is not such a failure.
    Io(io::Error),
}

impl From<Refusal> for ReadError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// One frame as it travels: its JSON header and its body. Only an encoder of this module and
/// [`read_frame`] make one, so a frame held is within the bounds.
#[derive(Clone, PartialEq, Eq)]
pub struct WireFrame {
    header: Vec<u8>,
    body: Vec<u8>,
}

impl WireFrame {
    fn new(header: Vec<u8>, body: Vec<u8>) -> Result<Self, Refusal> {
        if header.len() > MAX_HEADER_BYTES as usize {
            return Err(Refusal::HeaderTooLong);
        }
        if body.len() > MAX_BODY_BYTES as usize {
            return Err(Refusal::BodyTooLong);
        }
        Ok(Self { header, body })
    }

    /// The header's bytes.
    pub fn header(&self) -> &[u8] {
        &self.header
    }

    /// The body's bytes, empty for every frame but a frame answer.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Writes the frame, its prefix, header and body, then flushes the writer.
    pub fn write_to<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        let length = |bytes: usize| {
            u32::try_from(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
        };
        let (header_bytes, body_bytes) = (length(self.header.len())?, length(self.body.len())?);
        let mut head = Vec::with_capacity(PREFIX_BYTES + self.header.len());
        head.extend_from_slice(&MAGIC);
        head.extend_from_slice(&header_bytes.to_be_bytes());
        head.extend_from_slice(&body_bytes.to_be_bytes());
        head.extend_from_slice(&self.header);
        writer.write_all(&head)?;
        writer.write_all(&self.body)?;
        writer.flush()
    }
}

impl fmt::Debug for WireFrame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WireFrame")
            .field("header", &String::from_utf8_lossy(&self.header))
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Reads one frame, and nothing past it. `Ok(None)` when the stream ends before a frame's first
/// byte: the writer closed it. A stream that ends inside a frame is [`Refusal::Truncated`]; bytes
/// that do not begin with [`MAGIC`] are [`Refusal::MagicMismatch`] as soon as one differs; the
/// lengths are checked before the header and the body are read.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<WireFrame>, ReadError> {
    let mut magic = [0_u8; 4];
    let read = fill(reader, &mut magic).map_err(ReadError::Io)?;
    if read == 0 {
        return Ok(None);
    }
    if magic[..read] != MAGIC[..read] {
        return Err(Refusal::MagicMismatch.into());
    }
    if read < MAGIC.len() {
        return Err(Refusal::Truncated.into());
    }
    let mut lengths = [0_u8; 8];
    if fill(reader, &mut lengths).map_err(ReadError::Io)? < lengths.len() {
        return Err(Refusal::Truncated.into());
    }
    let [h0, h1, h2, h3, b0, b1, b2, b3] = lengths;
    let header_bytes = u32::from_be_bytes([h0, h1, h2, h3]);
    let body_bytes = u32::from_be_bytes([b0, b1, b2, b3]);
    if header_bytes > MAX_HEADER_BYTES {
        return Err(Refusal::HeaderTooLong.into());
    }
    if body_bytes > MAX_BODY_BYTES {
        return Err(Refusal::BodyTooLong.into());
    }
    let mut header = vec![0_u8; header_bytes as usize];
    if fill(reader, &mut header).map_err(ReadError::Io)? < header.len() {
        return Err(Refusal::Truncated.into());
    }
    let mut body = vec![0_u8; body_bytes as usize];
    if fill(reader, &mut body).map_err(ReadError::Io)? < body.len() {
        return Err(Refusal::Truncated.into());
    }
    Ok(Some(WireFrame { header, body }))
}

/// Reads until `buffer` is full or the stream ends; the bytes read.
fn fill<R: Read>(reader: &mut R, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// The word of a frame's `kind`: the handshake's two, a `lent` stream's `begin`, the seven
/// requests, the answer and the two one-way probe messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Hello,
    Ready,
    /// Workflow #501 S4 fix round 1: the Runtime's third step of a `lent` handshake, once the
    /// device is lent: the program may begin to drive it.
    Begin,
    Capture,
    Tap,
    Swipe,
    LongTap,
    Drag,
    Key,
    Application,
    Answer,
    Event,
    Image,
}

impl Kind {
    /// Whether a `proxy` program sends it after the handshake and waits for its answer.
    pub const fn is_request(self) -> bool {
        matches!(
            self,
            Self::Capture
                | Self::Tap
                | Self::Swipe
                | Self::LongTap
                | Self::Drag
                | Self::Key
                | Self::Application
        )
    }

    /// Whether it is a one-way probe message, which a program of either form may send after the
    /// handshake and the Runtime never answers.
    pub const fn is_probe(self) -> bool {
        matches!(self, Self::Event | Self::Image)
    }
}

/// How much of a program's probe messages the run keeps, the greeting's `probe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeLevel {
    /// None.
    Off,
    /// Events, not images.
    Events,
    /// Events and images.
    Frames,
}

impl ProbeLevel {
    /// Whether the run keeps a probe message of `kind`. One it does not keep is still read and
    /// checked, then dropped and counted by the host; it is no refusal.
    pub const fn keeps(self, kind: Kind) -> bool {
        matches!(
            (self, kind),
            (Self::Events | Self::Frames, Kind::Event) | (Self::Frames, Kind::Image)
        )
    }
}

/// How the program reaches the device: the configuration's `device_access` of its runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceAccess {
    /// The Runtime lends the device for the step; the program reaches it itself.
    Lent,
    /// The program reaches the device only through the Runtime's answers.
    Proxy,
}

/// The pixel format of a device frame, in the words the device layer names its frames with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    /// Red, green and blue, a byte each.
    Rgb8,
    /// Red, green, blue and alpha, a byte each.
    Rgba8,
}

impl PixelFormat {
    /// The bytes of one pixel.
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgb8 => 3,
            Self::Rgba8 => 4,
        }
    }
}

/// The format of a probe image: the device frame's pixel formats, or an encoded PNG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    /// Raw pixels, as [`PixelFormat::Rgb8`].
    Rgb8,
    /// Raw pixels, as [`PixelFormat::Rgba8`].
    Rgba8,
    /// A PNG file.
    Png,
}

impl ImageFormat {
    /// The pixel format of a raw image; `None` for a PNG.
    pub const fn pixel_format(self) -> Option<PixelFormat> {
        match self {
            Self::Rgb8 => Some(PixelFormat::Rgb8),
            Self::Rgba8 => Some(PixelFormat::Rgba8),
            Self::Png => None,
        }
    }
}

/// The Runtime's greeting, the first frame of every stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// [`PROTOCOL`].
    pub protocol: u32,
    /// This run's random nonce, [`TOKEN_BYTES`] lowercase hexadecimal digits.
    pub nonce: String,
    pub device_access: DeviceAccess,
    /// How much of the probe messages this run keeps; the reply does not repeat it.
    pub probe: ProbeLevel,
    /// The device's id for a `proxy` program, opaque and made for this run ([`TOKEN_BYTES`]
    /// lowercase hexadecimal digits); a `lent` greeting names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

impl Hello {
    fn check(&self) -> Result<(), Refusal> {
        if self.protocol != PROTOCOL {
            return Err(Refusal::ProtocolMismatch);
        }
        let device = match (self.device_access, self.device.as_deref()) {
            (DeviceAccess::Lent, None) => true,
            (DeviceAccess::Proxy, Some(device)) => is_token(device),
            _ => false,
        };
        if is_token(&self.nonce) && device {
            Ok(())
        } else {
            Err(Refusal::ValueInvalid)
        }
    }

    /// The frame of the greeting.
    pub fn encode(&self) -> Result<WireFrame, Refusal> {
        self.check()?;
        encode_header(Kind::Hello, self, Vec::new())
    }
}

/// The program's reply to the greeting, its first frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// The greeting's protocol.
    pub protocol: u32,
    /// The greeting's nonce, unchanged.
    pub nonce: String,
    /// The program's own name, 1 to [`MAX_LABEL_BYTES`] bytes of printable ASCII.
    pub adapter_name: String,
    /// The program's own version, bounded as its name.
    pub adapter_version: String,
    /// The version text of the engine the program loaded, bounded as its name.
    pub engine_version: String,
}

impl Ready {
    fn labels_fit(&self) -> bool {
        [
            self.adapter_name.as_str(),
            self.adapter_version.as_str(),
            self.engine_version.as_str(),
        ]
        .into_iter()
        .all(is_label)
    }

    /// The frame of the reply.
    pub fn encode(&self) -> Result<WireFrame, Refusal> {
        if self.protocol != PROTOCOL {
            return Err(Refusal::ProtocolMismatch);
        }
        if !is_token(&self.nonce) || !self.labels_fit() {
            return Err(Refusal::ValueInvalid);
        }
        encode_header(Kind::Ready, self, Vec::new())
    }
}

/// Workflow #501 S4 fix round 1 (contracts/external-proxy.md, "Handshake"): the third step of a
/// `lent` handshake, `{"kind":"begin"}` and no body. The Runtime sends it once it has closed its own
/// session of the device and that close is confirmed; before it the program does not touch the
/// device. A close not confirmed sends none: the program's tree is ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Begin;

impl Begin {
    /// The frame of the `begin`.
    pub fn encode(self) -> Result<WireFrame, Refusal> {
        finish(single_kind(Kind::Begin)?, Vec::new())
    }
}

/// A header that holds its `kind` alone.
fn single_kind(kind: Kind) -> Result<Map<String, Value>, Refusal> {
    let mut header = Map::new();
    header.insert(
        KIND.to_owned(),
        serde_json::to_value(kind).map_err(|_| Refusal::HeaderShape)?,
    );
    Ok(header)
}

/// What a request asks, the closed set of a `proxy` program. Coordinates are the device's pixels
/// in the frame the input names; no instance, no application's name, no command and no text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// One frame of the device.
    Capture,
    Tap {
        frame: u64,
        x: i32,
        y: i32,
    },
    Swipe {
        frame: u64,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    },
    LongTap {
        frame: u64,
        x: i32,
        y: i32,
        duration_ms: u64,
    },
    /// One finger's whole stroke through `points`, segment `i` taking `segment_duration_ms[i]`,
    /// holding `corner_hold_ms` at every inner point.
    Drag {
        frame: u64,
        points: Vec<InputPathPoint>,
        segment_duration_ms: Vec<u64>,
        corner_hold_ms: u64,
    },
    /// A key named by a word; the Runtime presses only the words of its key vocabulary.
    Key {
        frame: u64,
        key: String,
    },
    /// Launch, stop or restart the instance's assigned application.
    Application {
        action: ApplicationLifecycleAction,
    },
}

impl Action {
    /// Its kind.
    pub const fn kind(&self) -> Kind {
        match self {
            Self::Capture => Kind::Capture,
            Self::Tap { .. } => Kind::Tap,
            Self::Swipe { .. } => Kind::Swipe,
            Self::LongTap { .. } => Kind::LongTap,
            Self::Drag { .. } => Kind::Drag,
            Self::Key { .. } => Kind::Key,
            Self::Application { .. } => Kind::Application,
        }
    }

    /// The frame an input names, the id of a frame answer; `None` for a capture and an
    /// application's action.
    pub fn frame(&self) -> Option<u64> {
        match self {
            Self::Capture | Self::Application { .. } => None,
            Self::Tap { frame, .. }
            | Self::Swipe { frame, .. }
            | Self::LongTap { frame, .. }
            | Self::Drag { frame, .. }
            | Self::Key { frame, .. } => Some(*frame),
        }
    }

    /// Whether every value lies within its bounds: a frame id from 1, coordinates from 0, a press
    /// of 1 to [`MAX_INPUT_DURATION_MS`], a stroke of 2 to [`MAX_PATH_DRAG_POINTS`] points with one
    /// duration per segment, a key word of 1 to [`MAX_INPUT_KEY_BYTES`] bytes of ASCII without
    /// space.
    pub fn fits(&self) -> bool {
        if self.frame() == Some(0) {
            return false;
        }
        match self {
            Self::Capture | Self::Application { .. } => true,
            Self::Tap { x, y, .. } => non_negative(*x, *y),
            Self::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
                ..
            } => non_negative(*x1, *y1) && non_negative(*x2, *y2) && pressed(*duration_ms),
            Self::LongTap {
                x, y, duration_ms, ..
            } => non_negative(*x, *y) && pressed(*duration_ms),
            Self::Drag {
                points,
                segment_duration_ms,
                corner_hold_ms,
                ..
            } => {
                (2..=MAX_PATH_DRAG_POINTS).contains(&points.len())
                    && segment_duration_ms.len() + 1 == points.len()
                    && points.iter().all(|point| non_negative(point.x, point.y))
                    && segment_duration_ms
                        .iter()
                        .all(|duration_ms| pressed(*duration_ms))
                    && *corner_hold_ms <= MAX_INPUT_DURATION_MS
            }
            Self::Key { key, .. } => {
                !key.is_empty()
                    && key.len() <= MAX_INPUT_KEY_BYTES
                    && key.bytes().all(|byte| byte.is_ascii_graphic())
            }
        }
    }
}

/// One request of a `proxy` program: its number in the stream, 1 and up with no gap, and what it
/// asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub seq: u64,
    pub action: Action,
}

impl Request {
    /// The frame of the request: its kind, its `seq`, then its action's members.
    pub fn encode(&self) -> Result<WireFrame, Refusal> {
        if self.seq == 0 || !self.action.fits() {
            return Err(Refusal::ValueInvalid);
        }
        let mut action = object(&self.action)?;
        let mut header = Map::new();
        if let Some(kind) = action.shift_remove(KIND) {
            header.insert(KIND.to_owned(), kind);
        }
        header.insert(SEQ.to_owned(), Value::from(self.seq));
        header.extend(action);
        finish(header, Vec::new())
    }

    /// The request of `kind` whose other members are `members`.
    fn from_members(kind: Kind, mut members: Map<String, Value>) -> Result<Self, Refusal> {
        let seq = typed(members.shift_remove(SEQ).ok_or(Refusal::HeaderShape)?)?;
        let kind = serde_json::to_value(kind).map_err(|_| Refusal::HeaderShape)?;
        members.insert(KIND.to_owned(), kind);
        let action = typed(Value::Object(members))?;
        Ok(Self { seq, action })
    }
}

/// A device frame as a frame answer carries it: the device's own pixels, rows top to bottom with
/// no padding, under the id the program's inputs name it by.
#[derive(Clone, PartialEq, Eq)]
pub struct FrameImage {
    /// From 1, made by the Runtime; opaque to the program.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    pub pixels: Vec<u8>,
}

impl FrameImage {
    fn check(&self) -> Result<(), Refusal> {
        if self.id == 0 || self.width == 0 || self.height == 0 {
            return Err(Refusal::ValueInvalid);
        }
        if raw_bytes(self.width, self.height, self.pixel_format) == Some(self.pixels.len()) {
            Ok(())
        } else {
            Err(Refusal::BodySizeMismatch)
        }
    }
}

impl fmt::Debug for FrameImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FrameImage")
            .field("id", &self.id)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pixel_format", &self.pixel_format)
            .field("pixel_bytes", &self.pixels.len())
            .finish()
    }
}

/// A one-way probe message: a piece of what the program's engine gave out, kept as it is for
/// later reading and for making packages; the Runtime decides nothing on it and never answers it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// 1 and up with no gap among the stream's events.
    pub seq: u64,
    /// The sender's own time in milliseconds, as it counts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_ms: Option<u64>,
    /// What it is: 1 to [`MAX_TOPIC_BYTES`] bytes of lowercase ASCII letters, digits and `_`.
    pub topic: String,
    /// The frame's body, the engine's bytes as they are, at most [`MAX_EVENT_BYTES`]; not parsed
    /// and not rewritten.
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

impl Event {
    /// Its members but its bytes.
    fn check_header(&self) -> Result<(), Refusal> {
        if self.seq == 0 || !is_topic(&self.topic) {
            return Err(Refusal::ValueInvalid);
        }
        Ok(())
    }

    fn check(&self) -> Result<(), Refusal> {
        self.check_header()?;
        if self.bytes.len() > MAX_EVENT_BYTES as usize {
            return Err(Refusal::BodyTooLong);
        }
        Ok(())
    }

    /// The frame of the event; its bytes become the body.
    pub fn encode(mut self) -> Result<WireFrame, Refusal> {
        self.check()?;
        let bytes = std::mem::take(&mut self.bytes);
        encode_header(Kind::Event, &self, bytes)
    }
}

impl fmt::Debug for Event {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Event")
            .field("seq", &self.seq)
            .field("sent_ms", &self.sent_ms)
            .field("topic", &self.topic)
            .field("body_bytes", &self.bytes.len())
            .finish()
    }
}

/// A one-way probe message: a picture the program's engine gave out, kept as it is like an
/// [`Event`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    /// 1 and up with no gap among the stream's images.
    pub seq: u64,
    /// The sender's own time in milliseconds, as it counts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_ms: Option<u64>,
    /// The event it belongs to, by that event's `seq`: one the stream already carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
    /// The frame's body, at most [`MAX_IMAGE_BYTES`]: raw pixels, rows top to bottom with no
    /// padding, or a PNG file whose header names `width` and `height`; not rewritten.
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

impl Image {
    fn check(&self) -> Result<(), Refusal> {
        if self.seq == 0 || self.width == 0 || self.height == 0 || self.event == Some(0) {
            return Err(Refusal::ValueInvalid);
        }
        if self.bytes.len() > MAX_IMAGE_BYTES as usize {
            return Err(Refusal::BodyTooLong);
        }
        let fits = match self.format.pixel_format() {
            Some(pixel_format) => {
                raw_bytes(self.width, self.height, pixel_format) == Some(self.bytes.len())
            }
            None => {
                png_size(&self.bytes).ok_or(Refusal::ValueInvalid)? == (self.width, self.height)
            }
        };
        if fits {
            Ok(())
        } else {
            Err(Refusal::BodySizeMismatch)
        }
    }

    /// The frame of the image; its bytes become the body.
    pub fn encode(mut self) -> Result<WireFrame, Refusal> {
        self.check()?;
        let bytes = std::mem::take(&mut self.bytes);
        encode_header(Kind::Image, &self, bytes)
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Image")
            .field("seq", &self.seq)
            .field("sent_ms", &self.sent_ms)
            .field("event", &self.event)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("body_bytes", &self.bytes.len())
            .finish()
    }
}

/// What the Runtime did with a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerResult {
    /// `ok` to an input or an application's action: done.
    Done,
    /// `ok` to a capture: the frame.
    Frame(FrameImage),
    /// `unsupported`: the Runtime does not do this action here; the step goes on.
    Unsupported,
    /// `refused`: a gate refused it; the step ends and the Runtime reads nothing more.
    Refused,
}

/// The Runtime's answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The request's `seq`.
    pub seq: u64,
    pub result: AnswerResult,
}

impl Answer {
    /// The frame of the answer to `request`; a frame answer's pixels become its body.
    pub fn encode(self, request: &Request) -> Result<WireFrame, Refusal> {
        if self.seq != request.seq {
            return Err(Refusal::SequenceMismatch);
        }
        let capture = request.action.kind() == Kind::Capture;
        let (result, frame, body) = match self.result {
            AnswerResult::Done if !capture => (ResultWord::Ok, None, Vec::new()),
            AnswerResult::Frame(image) if capture => {
                image.check()?;
                let frame = FrameWire {
                    id: image.id,
                    width: image.width,
                    height: image.height,
                    pixel_format: image.pixel_format,
                };
                (ResultWord::Ok, Some(frame), image.pixels)
            }
            AnswerResult::Unsupported => (ResultWord::Unsupported, None, Vec::new()),
            AnswerResult::Refused => (ResultWord::Refused, None, Vec::new()),
            AnswerResult::Done | AnswerResult::Frame(_) => return Err(Refusal::ValueInvalid),
        };
        let wire = AnswerWire {
            seq: self.seq,
            result,
            frame,
        };
        encode_header(Kind::Answer, &wire, body)
    }
}

/// An answer's members as they travel.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerWire {
    seq: u64,
    result: ResultWord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame: Option<FrameWire>,
}

/// An answer's `result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResultWord {
    Ok,
    Unsupported,
    Refused,
}

/// A frame answer's `frame`, the body's description.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameWire {
    id: u64,
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
}

/// Workflow #501 S4 fix round 1 (contracts/external-proxy.md, "Probe messages"): an event whose
/// frame is whole and within the frame's bound ([`MAX_BODY_BYTES`]), its header of an event's
/// shape and next in its kind's sequence, and whose body is over [`MAX_EVENT_BYTES`]. It is no
/// refusal: the event is not kept and the stream goes on; its body is read and dropped, its size
/// kept. A frame over the frame's bound is still [`Refusal::BodyTooLong`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OversizedEvent {
    pub seq: u64,
    pub sent_ms: Option<u64>,
    pub topic: String,
    /// How many bytes its body had.
    pub body_bytes: u64,
}

/// A frame the Runtime read from the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// The handshake's reply.
    Ready(Ready),
    /// A `proxy` program's request.
    Request(Request),
    /// A probe event; whether the run keeps it is [`ProbeLevel::keeps`].
    Event(Event),
    /// Workflow #501 S4 fix round 1: a probe event over an event's bound, which no run keeps.
    OversizedEvent(OversizedEvent),
    /// A probe image; whether the run keeps it is [`ProbeLevel::keeps`].
    Image(Image),
}

/// The Runtime's side of one stream: which frames it takes next (contracts/external-proxy.md,
/// "Handshake"). First `ready`; after it probe messages from a program of either form, each kind
/// numbered 1, 2, 3 and so on, and from a `proxy` program requests numbered the same way, each read
/// after the previous one's answer was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerState {
    hello: Hello,
    stage: Stage,
    /// The `seq` of the last event taken, 0 before the first.
    events: u64,
    /// The `seq` of the last image taken, 0 before the first.
    images: u64,
    /// Workflow #501 S4 fix round 1: the `begin` of a `lent` stream was made.
    begun: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The greeting is out; the program's `ready` comes next.
    AwaitingReady,
    /// A `lent` stream after its handshake: only probe messages may come.
    Lent,
    /// A `proxy` stream after its handshake: the request numbered `next` comes next.
    Serving { next: u64 },
}

impl ServerState {
    /// The state of a stream that `hello` opens, and the greeting's frame, the first to write.
    pub fn open(hello: Hello) -> Result<(Self, WireFrame), Refusal> {
        let greeting = hello.encode()?;
        let state = Self {
            hello,
            stage: Stage::AwaitingReady,
            events: 0,
            images: 0,
            begun: false,
        };
        Ok((state, greeting))
    }

    /// The greeting the stream opened with.
    pub fn hello(&self) -> &Hello {
        &self.hello
    }

    /// Workflow #501 S4 fix round 1: the frame of the `begin` of a `lent` stream, once: only after
    /// its `ready` was taken. Before it, after it was made once, and on a `proxy` stream it is
    /// [`Refusal::KindUnknown`] (a frame the stream does not take there).
    pub fn begin(&mut self) -> Result<WireFrame, Refusal> {
        if self.stage != Stage::Lent || self.begun {
            return Err(Refusal::KindUnknown);
        }
        let frame = Begin.encode()?;
        self.begun = true;
        Ok(frame)
    }

    /// Takes the next frame the program wrote; an event's or an image's body becomes its bytes.
    /// After a refusal the Runtime reads nothing more.
    pub fn accept(&mut self, frame: WireFrame) -> Result<Inbound, Refusal> {
        let mut members = header_object(&frame)?;
        let kind = kind_of(&members)?;
        members.shift_remove(KIND);
        let stage = self.stage;
        let next = match stage {
            Stage::AwaitingReady => return self.take_ready(kind, members, &frame),
            Stage::Lent => None,
            Stage::Serving { next } => Some(next),
        };
        match kind {
            Some(Kind::Event) => return self.take_event(members, frame),
            Some(Kind::Image) => return self.take_image(members, frame),
            _ => {}
        }
        let Some(next) = next else {
            return Err(Refusal::LentFrame);
        };
        let Some(kind) = kind.filter(|kind| kind.is_request()) else {
            return Err(Refusal::KindUnknown);
        };
        let request = Request::from_members(kind, members)?;
        if request.seq != next {
            return Err(Refusal::SequenceMismatch);
        }
        if !request.action.fits() {
            return Err(Refusal::ValueInvalid);
        }
        no_body(&frame)?;
        self.stage = Stage::Serving {
            next: next.saturating_add(1),
        };
        Ok(Inbound::Request(request))
    }

    fn take_ready(
        &mut self,
        kind: Option<Kind>,
        members: Map<String, Value>,
        frame: &WireFrame,
    ) -> Result<Inbound, Refusal> {
        if kind != Some(Kind::Ready) {
            return Err(Refusal::HandshakeExpected);
        }
        let ready: Ready = typed(Value::Object(members))?;
        if ready.protocol != self.hello.protocol {
            return Err(Refusal::ProtocolMismatch);
        }
        if ready.nonce != self.hello.nonce {
            return Err(Refusal::NonceMismatch);
        }
        if !ready.labels_fit() {
            return Err(Refusal::ValueInvalid);
        }
        no_body(frame)?;
        self.stage = match self.hello.device_access {
            DeviceAccess::Lent => Stage::Lent,
            DeviceAccess::Proxy => Stage::Serving { next: 1 },
        };
        Ok(Inbound::Ready(ready))
    }

    fn take_event(
        &mut self,
        members: Map<String, Value>,
        frame: WireFrame,
    ) -> Result<Inbound, Refusal> {
        let mut event: Event = typed(Value::Object(members))?;
        if self.events.checked_add(1) != Some(event.seq) {
            return Err(Refusal::SequenceMismatch);
        }
        event.check_header()?;
        // Workflow #501 S4 fix round 1: a whole frame within the frame's bound whose body is over
        // an event's is no refusal: it is handed on as an event that is not kept.
        if frame.body.len() > MAX_EVENT_BYTES as usize {
            self.events = event.seq;
            return Ok(Inbound::OversizedEvent(OversizedEvent {
                seq: event.seq,
                sent_ms: event.sent_ms,
                topic: event.topic,
                body_bytes: frame.body.len() as u64,
            }));
        }
        event.bytes = frame.body;
        event.check()?;
        self.events = event.seq;
        Ok(Inbound::Event(event))
    }

    fn take_image(
        &mut self,
        members: Map<String, Value>,
        frame: WireFrame,
    ) -> Result<Inbound, Refusal> {
        let mut image: Image = typed(Value::Object(members))?;
        if self.images.checked_add(1) != Some(image.seq) {
            return Err(Refusal::SequenceMismatch);
        }
        image.bytes = frame.body;
        image.check()?;
        if image.event.is_some_and(|event| event > self.events) {
            return Err(Refusal::ValueInvalid);
        }
        self.images = image.seq;
        Ok(Inbound::Image(image))
    }
}

/// The program's reading of the Runtime's first frame, the greeting.
pub fn decode_hello(frame: &WireFrame) -> Result<Hello, Refusal> {
    let mut members = header_object(frame)?;
    if kind_of(&members)? != Some(Kind::Hello) {
        return Err(Refusal::HandshakeExpected);
    }
    members.shift_remove(KIND);
    let hello: Hello = typed(Value::Object(members))?;
    hello.check()?;
    no_body(frame)?;
    Ok(hello)
}

/// Workflow #501 S4 fix round 1: a `lent` program's reading of the Runtime's frame after its
/// `ready`, which must be the `begin`: another kind is [`Refusal::KindUnknown`], another member
/// [`Refusal::HeaderShape`], a body [`Refusal::BodyUnexpected`]. The program drives the device only
/// after it read it.
pub fn decode_begin(frame: &WireFrame) -> Result<(), Refusal> {
    let mut members = header_object(frame)?;
    if kind_of(&members)? != Some(Kind::Begin) {
        return Err(Refusal::KindUnknown);
    }
    members.shift_remove(KIND);
    if !members.is_empty() {
        return Err(Refusal::HeaderShape);
    }
    no_body(frame)
}

/// The program's reading of the answer to `request`; a frame answer's body becomes its pixels.
pub fn decode_answer(frame: WireFrame, request: &Request) -> Result<Answer, Refusal> {
    let mut members = header_object(&frame)?;
    if kind_of(&members)? != Some(Kind::Answer) {
        return Err(Refusal::KindUnknown);
    }
    members.shift_remove(KIND);
    let wire: AnswerWire = typed(Value::Object(members))?;
    if wire.seq != request.seq {
        return Err(Refusal::SequenceMismatch);
    }
    let capture = request.action.kind() == Kind::Capture;
    let result = match (wire.result, wire.frame) {
        (ResultWord::Ok, Some(described)) if capture => {
            let image = FrameImage {
                id: described.id,
                width: described.width,
                height: described.height,
                pixel_format: described.pixel_format,
                pixels: frame.body,
            };
            image.check()?;
            AnswerResult::Frame(image)
        }
        (ResultWord::Ok, None) if !capture => {
            no_body(&frame)?;
            AnswerResult::Done
        }
        (ResultWord::Unsupported, None) => {
            no_body(&frame)?;
            AnswerResult::Unsupported
        }
        (ResultWord::Refused, None) => {
            no_body(&frame)?;
            AnswerResult::Refused
        }
        _ => return Err(Refusal::ValueInvalid),
    };
    Ok(Answer {
        seq: wire.seq,
        result,
    })
}

fn header_object(frame: &WireFrame) -> Result<Map<String, Value>, Refusal> {
    match serde_json::from_slice::<Value>(&frame.header) {
        Err(_) => Err(Refusal::HeaderUnreadable),
        Ok(Value::Object(members)) => Ok(members),
        Ok(_) => Err(Refusal::HeaderShape),
    }
}

/// The kind `members` name; `Ok(None)` for a word that is no [`Kind`].
fn kind_of(members: &Map<String, Value>) -> Result<Option<Kind>, Refusal> {
    match members.get(KIND) {
        Some(Value::String(word)) => Ok(serde_json::from_value(Value::String(word.clone())).ok()),
        _ => Err(Refusal::HeaderShape),
    }
}

/// `value` read as a `T` that writes it back member for member: no member unknown, null where
/// absent is meant, or in another form.
fn typed<T: Serialize + DeserializeOwned>(value: Value) -> Result<T, Refusal> {
    let decoded: T = serde_json::from_value(value.clone()).map_err(|_| Refusal::HeaderShape)?;
    match serde_json::to_value(&decoded) {
        Ok(again) if again == value => Ok(decoded),
        _ => Err(Refusal::HeaderShape),
    }
}

fn object(value: &impl Serialize) -> Result<Map<String, Value>, Refusal> {
    match serde_json::to_value(value) {
        Ok(Value::Object(members)) => Ok(members),
        _ => Err(Refusal::HeaderShape),
    }
}

fn encode_header(
    kind: Kind,
    members: &impl Serialize,
    body: Vec<u8>,
) -> Result<WireFrame, Refusal> {
    let mut header = Map::new();
    let kind = serde_json::to_value(kind).map_err(|_| Refusal::HeaderShape)?;
    header.insert(KIND.to_owned(), kind);
    header.extend(object(members)?);
    finish(header, body)
}

fn finish(header: Map<String, Value>, body: Vec<u8>) -> Result<WireFrame, Refusal> {
    let header = serde_json::to_vec(&Value::Object(header)).map_err(|_| Refusal::HeaderShape)?;
    WireFrame::new(header, body)
}

fn no_body(frame: &WireFrame) -> Result<(), Refusal> {
    if frame.body.is_empty() {
        Ok(())
    } else {
        Err(Refusal::BodyUnexpected)
    }
}

fn is_token(value: &str) -> bool {
    value.len() == TOKEN_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_label(value: &str) -> bool {
    (1..=MAX_LABEL_BYTES).contains(&value.len())
        && value.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

fn is_topic(value: &str) -> bool {
    (1..=MAX_TOPIC_BYTES).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// The bytes of a raw picture of `width` by `height` pixels of `pixel_format`.
fn raw_bytes(width: u32, height: u32, pixel_format: PixelFormat) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(pixel_format.bytes_per_pixel())
}

/// The width and the height a PNG file's header names; `None` for bytes that do not begin as a
/// PNG file does.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (head, rest) = bytes.split_first_chunk::<16>()?;
    if *head != PNG_HEAD {
        return None;
    }
    let (width, rest) = rest.split_first_chunk::<4>()?;
    let (height, _) = rest.split_first_chunk::<4>()?;
    Some((u32::from_be_bytes(*width), u32::from_be_bytes(*height)))
}

fn non_negative(x: i32, y: i32) -> bool {
    x >= 0 && y >= 0
}

fn pressed(duration_ms: u64) -> bool {
    (1..=MAX_INPUT_DURATION_MS).contains(&duration_ms)
}

// Workflow #501 P1: the codec's round trips, its refusals and the two forms' streams.
#[cfg(test)]
mod gate_501_p1;
