// SPDX-License-Identifier: AGPL-3.0-only

//! Optional in-memory verification of a prefix of one USB stream. The receive path checks
//! framing and freezes the input. No decoder can delay the stop or the idle readback.

use crate::usb_video::{MAX_BYTES, Sample};
use rust_h265::{DecodeError, DecodeLimits, Decoder, Frame, parse_nal};
use serde::Serialize;
use std::ops::Range;
use std::time::{Duration, Instant};

const MAX_PICTURES: usize = 4;
const MAX_NALS: usize = 512;
const MAX_PIXELS: u64 = 2048 * 1152;
const MAX_PICTURE_MEMORY: u64 = 24 * 1024 * 1024;
const MAX_DECODE_TIME: Duration = Duration::from_secs(2);
const PREFIX: &[u8] = &[0, 0, 0, 1];

/// Never serialized. No stream, tunnel, device binding or socket passes to the decoder.
#[derive(Default)]
pub struct DecodeInput {
    bytes: Vec<u8>,
    nals: Vec<Range<usize>>,
    stamps: Vec<u32>,
    current: Option<u32>,
    fragment: Option<(u8, u8)>,
    picture: bool,
    sets: u8,
}

impl DecodeInput {
    pub fn full(&self) -> bool {
        self.stamps.len() == MAX_PICTURES
    }

    pub fn complete(&self) -> bool {
        !self.stamps.is_empty() && self.current.is_none() && self.fragment.is_none()
    }

    /// idevice silently skips truncated aggregation tails and orphaned fragments. Require
    /// a complete chain on the already checked, contiguous RTP source before reassembly.
    pub(crate) fn packet(&mut self, stamp: u32, marker: bool, data: &[u8]) -> Result<(), Sample> {
        if self.stamps.contains(&stamp) || self.current.is_some_and(|current| current != stamp) {
            return Err(Sample::Discontinuity);
        }
        self.current = Some(stamp);
        match data[0] >> 1 {
            49 => {
                let start = data[2] & 0x80 != 0;
                let end = data[2] & 0x40 != 0;
                let kind = data[2] & 0x3f;
                let header = ((kind << 1) | (data[0] & 1), data[1]);
                if kind > 40
                    || (marker && !end)
                    || start && self.fragment.is_some()
                    || !start && self.fragment != Some(header)
                {
                    return Err(Sample::InvalidPacket);
                }
                self.fragment = (!end).then_some(header);
            }
            _ if self.fragment.is_some() => return Err(Sample::Discontinuity),
            48 => {
                let mut tail = &data[2..];
                let mut count = 0;
                let mut slice_type = None;
                while let [a, b, rest @ ..] = tail {
                    let size = usize::from(u16::from_be_bytes([*a, *b]));
                    if size < 3 || size > rest.len() || rest[0] >> 1 > 40 {
                        return Err(Sample::InvalidPacket);
                    }
                    // One picture per aggregate. In particular, do not let alternating
                    // slice types trigger repeated reinjection of the cached parameter
                    // sets into the depacketizer's output before we can check its size.
                    let kind = rest[0] >> 1;
                    if kind <= 31 {
                        if slice_type.is_some_and(|seen| seen != kind) {
                            return Err(Sample::InvalidPacket);
                        }
                        slice_type = Some(kind);
                    }
                    count += 1;
                    if count > MAX_NALS - self.nals.len() {
                        return Err(Sample::Limit);
                    }
                    tail = &rest[size..];
                }
                if !tail.is_empty() || count == 0 {
                    return Err(Sample::InvalidPacket);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The depacketizer emits complete Annex-B NALs, including an AUD between timestamps.
    /// Keep their boundaries: parse_annex_b would silently skip a bad NAL header.
    pub(crate) fn collect(&mut self, mut units: &[u8], marker: bool) -> Result<(), Sample> {
        if units.len() > MAX_BYTES - self.bytes.len() {
            return Err(Sample::Limit);
        }
        while !units.is_empty() {
            if self.nals.len() == MAX_NALS {
                return Err(Sample::Limit);
            }
            let tail = units.strip_prefix(PREFIX).ok_or(Sample::InvalidPacket)?;
            let end = tail
                .windows(PREFIX.len())
                .position(|part| part == PREFIX)
                .unwrap_or(tail.len());
            let nal = &tail[..end];
            // A single base layer, a non-empty payload and a valid temporal id.
            if nal.len() < 3
                || nal[0] & 0x81 != 0
                || !(1..=7).contains(&nal[1])
                || nal.windows(3).any(|w| w == [0, 0, 1])
            {
                return Err(Sample::InvalidPacket);
            }
            match nal[0] >> 1 {
                kind @ (0..=9 | 16..=21) => {
                    let first = nal[2] & 0x80 != 0;
                    if first == self.picture
                        || self.sets != 7
                        || (self.stamps.is_empty() && first && kind < 16)
                    {
                        return Err(Sample::InvalidPacket);
                    }
                    self.picture = true;
                }
                kind @ 32..=34 if !self.picture => self.sets |= 1 << (kind - 32),
                35 if !self.picture => {}
                38..=40 => {}
                _ => return Err(Sample::InvalidPacket),
            }
            let start = self.bytes.len();
            self.bytes.extend_from_slice(nal);
            self.nals.push(start..self.bytes.len());
            units = &tail[end..];
        }
        if marker {
            if !self.picture || self.fragment.is_some() {
                return Err(Sample::InvalidPacket);
            }
            self.stamps
                .push(self.current.take().ok_or(Sample::InvalidPacket)?);
            self.picture = false;
        }
        Ok(())
    }

    fn decode(self, by: Instant) -> DecodeEvidence {
        let began = Instant::now();
        let mut result = Measurement::default();
        let output = self.decode_into(&mut result, by);
        result.elapsed_us = began.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
        DecodeEvidence {
            state: output.err().unwrap_or(State::Decoded),
            measurement: Some(result),
        }
    }

    fn decode_into(&self, result: &mut Measurement, by: Instant) -> Result<(), State> {
        let mut decoder = Decoder::with_limits(DecodeLimits {
            max_picture_pixels: MAX_PIXELS,
            max_picture_memory_bytes: MAX_PICTURE_MEMORY,
        })
        .with_display_order()
        .with_threads(1);
        for range in &self.nals {
            if Instant::now() >= by {
                return Err(State::TimedOut);
            }
            let nal = parse_nal(&self.bytes[range.clone()]).ok_or(State::InvalidBitstream)?;
            // In display order decode_nal never returns a frame directly.
            if decoder.decode_nal(&nal).map_err(decode_error)?.is_some() {
                return Err(State::UnexpectedOutput);
            }
            while let Some(frame) = decoder.next_output() {
                result.frame(&frame)?;
                result.output_frames += 1;
            }
        }
        while let Some(frame) = decoder.flush() {
            result.frame(&frame)?;
            result.flush_frames += 1;
        }
        if let Some(error) = decoder.next_error() {
            return Err(decode_error(error));
        }
        if result.output_frames + result.flush_frames != self.stamps.len() {
            return Err(State::UnexpectedOutput);
        }
        if result.output_frames == 0 {
            return Err(State::FlushOnly);
        }
        Ok(())
    }
}

fn decode_error(error: DecodeError) -> State {
    match error {
        DecodeError::ResourceLimit(_) => State::ResourceLimit,
        DecodeError::Unsupported(_) => State::Unsupported,
        _ => State::InvalidBitstream,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Layout {
    width: u32,
    height: u32,
    bit_depth: u8,
    chroma_format_idc: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
struct Measurement {
    output_frames: usize,
    flush_frames: usize,
    elapsed_us: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<Layout>,
}

impl Measurement {
    fn frame(&mut self, frame: &Frame) -> Result<(), State> {
        let layout = Layout {
            width: frame.width,
            height: frame.height,
            bit_depth: frame.bit_depth,
            chroma_format_idc: frame.chroma_format_idc,
        };
        let pixels = u64::from(layout.width) * u64::from(layout.height);
        let chroma = match layout.chroma_format_idc {
            0 => 0,
            1 if layout.width.is_multiple_of(2) && layout.height.is_multiple_of(2) => pixels / 4,
            3 => pixels,
            _ => return Err(State::Unsupported),
        };
        if pixels == 0
            || pixels > MAX_PIXELS
            || !matches!(layout.bit_depth, 8 | 10 | 12)
            || frame.y.len() as u64 != pixels
            || frame.u.len() as u64 != chroma
            || frame.v.len() as u64 != chroma
            || self.layout.is_some_and(|previous| previous != layout)
        {
            return Err(State::UnexpectedOutput);
        }
        self.layout = Some(layout);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
enum State {
    #[default]
    NotRun,
    Incomplete,
    ResourceLimit,
    Unsupported,
    InvalidBitstream,
    UnexpectedOutput,
    FlushOnly,
    TimedOut,
    WorkerFailed,
    Decoded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct DecodeEvidence {
    state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    measurement: Option<Measurement>,
}

impl DecodeEvidence {
    pub fn confirmed(&self) -> bool {
        self.state == State::Decoded
    }

    /// A CPU-bound decode cannot be interrupted by a Tokio timeout on the calling thread.
    /// One short-lived worker, never more than one decoder thread. On timeout the one-shot
    /// command returns failure and the process exits; the worker has no I/O or device handles.
    pub fn verify(input: Option<DecodeInput>, deadline: Instant) -> Self {
        let failed = |state| Self {
            state,
            measurement: None,
        };
        let Some(input) = input else {
            return failed(State::Incomplete);
        };
        if !input.complete() {
            return failed(State::Incomplete);
        }
        let by = deadline.min(Instant::now() + MAX_DECODE_TIME);
        if Instant::now() >= by {
            return failed(State::TimedOut);
        }
        let worker = std::thread::Builder::new().spawn(move || input.decode(by));
        let Ok(worker) = worker else {
            return failed(State::WorkerFailed);
        };
        while !worker.is_finished() {
            let remaining = by.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return failed(State::TimedOut);
            }
            std::thread::sleep(remaining.min(Duration::from_millis(2)));
        }
        match worker.join() {
            Err(_) => failed(State::WorkerFailed),
            Ok(report) if report.confirmed() && Instant::now() >= by => failed(State::TimedOut),
            Ok(report) => report,
        }
    }
}
