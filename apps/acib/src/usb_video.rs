// SPDX-License-Identifier: AGPL-3.0-only

//! Format evidence for the existing short `stream --usb-only` command. No packet bytes, device
//! values, timestamps or synchronization sources are in the answer. An offer is not an answer;
//! an RTP payload type is not a codec. Only an explicit request keeps a short prefix for
//! verification, after the stop, by `usb_decode`.

use crate::usb_decode::DecodeInput;
use idevice::services::core_device::display_stream::{
    HevcDepacketizer, MediaNegotiationBlob, RtpPacket, is_rtcp,
    negotiation::STREAM_GROUP_SCREEN,
    parse_answer_media_blob,
    rtcp::{PT_APP, PT_BYE, PT_PSFB, PT_RECEIVER_REPORT, PT_RTPFB, PT_SDES, PT_SENDER_REPORT},
};
use serde::Serialize;

const MAX_ANSWER: usize = 64 * 1024;
const MAX_PACKETS: u32 = 4096;
pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
// idevice 0.1.68, display_stream/{negotiation,hevc}.rs. PT 123 also occurs in the offer,
// but this library provides no corresponding evidence of AVC framing on the wire.
const HEVC_PT: u8 = 100;

/// A video socket is evidence for one source only. Walk each RTCP record (RFC 3550 §§6.4–6.7);
/// a matching first report says nothing about the rest. Unknown layouts cannot authorize a stop.
fn control_matches(mut data: &[u8], expected: u32) -> bool {
    let source = expected.to_be_bytes();
    while !data.is_empty() {
        let &[flags, kind, high, low, ..] = data else {
            return false;
        };
        if flags >> 6 != 2 || kind == PT_BYE {
            return false;
        }
        let bytes = (usize::from(u16::from_be_bytes([high, low])) + 1) * 4;
        let Some((record, rest)) = data.split_at_checked(bytes) else {
            return false;
        };
        let mut body = &record[4..];
        if flags & 0x20 != 0 {
            let padding = usize::from(record[bytes - 1]);
            if !rest.is_empty()
                || padding == 0
                || !padding.is_multiple_of(4)
                || padding > body.len()
            {
                return false;
            }
            body = &body[..body.len() - padding];
        }
        if !body.starts_with(&source) {
            return false;
        }
        let count = usize::from(flags & 31);
        let known = match kind {
            PT_SENDER_REPORT | PT_RECEIVER_REPORT => {
                let fixed = if kind == PT_SENDER_REPORT { 24 } else { 4 };
                let Some(reports) = body.get(fixed..) else {
                    return false;
                };
                let (blocks, remainder) = reports.as_chunks::<24>();
                remainder.is_empty()
                    && blocks.len() == count
                    && blocks.iter().all(|block| block.starts_with(&source))
            }
            PT_SDES => descriptions_match(body, count, &source),
            PT_APP => body.len() >= 8, // Source and four-byte name; opaque application data.
            // RFC 4585: only Generic NACK and PLI have the layouts checked here.
            PT_RTPFB if count == 1 => body.len() >= 12 && body[4..].starts_with(&source),
            PT_PSFB if count == 1 => body.len() == 8 && body[4..].starts_with(&source),
            _ => false,
        };
        if !known {
            return false;
        }
        data = rest;
    }
    true
}

/// Each SDES chunk has its own source and a terminated, word-aligned list of length-prefixed
/// items. Skip the item contents without retaining or exposing any text.
fn descriptions_match(mut body: &[u8], count: usize, source: &[u8; 4]) -> bool {
    for _ in 0..count {
        if !body.starts_with(source) {
            return false;
        }
        let mut at = 4;
        while body.get(at).is_some_and(|kind| *kind != 0) {
            let Some(&len) = body.get(at + 1) else {
                return false;
            };
            at += 2 + usize::from(len);
        }
        let end = (at + 1).next_multiple_of(4);
        if end > body.len() || body[at..end].iter().any(|byte| *byte != 0) {
            return false;
        }
        body = &body[end..];
    }
    count != 0 && body.is_empty()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case", tag = "state")]
enum Negotiation {
    #[default]
    Missing,
    TooLarge,
    Unreadable,
    Inconclusive,
    Screen {
        payload_type: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sample {
    #[default]
    Incomplete,
    UnsupportedPayload,
    UnverifiedSource,
    InvalidPacket,
    Discontinuity,
    Limit,
    ReadFailed,
    HevcHeaders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct VideoEvidence {
    negotiation: Negotiation,
    sample: Sample,
    #[serde(skip_serializing_if = "Option::is_none")]
    payload_type: Option<u8>,
    rtp_packets: u32,
    rtcp_packets: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_matches: Option<bool>,
    parameter_sets: bool,
}

impl VideoEvidence {
    pub fn sampled_datagrams(&self) -> u64 {
        u64::from(self.rtp_packets) + u64::from(self.rtcp_packets)
    }

    pub fn confirmed(&self) -> bool {
        self.negotiation
            == (Negotiation::Screen {
                payload_type: HEVC_PT,
            })
            && self.payload_type == Some(HEVC_PT)
            && self.rtp_packets > 0
            && self.source_matches == Some(true)
            && self.parameter_sets
            && self.sample == Sample::HevcHeaders
    }
}

/// Private to a single socket. Bound the input to the library's fragment and reorder buffers;
/// drain complete NALs immediately. Format-only sampling ends at the first marked IRAP.
#[derive(Default)]
pub struct VideoSample {
    evidence: VideoEvidence,
    expected_source: Option<u32>,
    source: Option<u32>,
    next: Option<u16>,
    bytes: usize,
    hevc: HevcDepacketizer,
    irap: Option<u32>,
    decode: Option<DecodeInput>,
}

impl VideoSample {
    pub fn new(verify_decode: bool) -> Self {
        Self {
            decode: verify_decode.then(DecodeInput::default),
            ..Self::default()
        }
    }

    /// Freeze the same prefix as the format evidence before any teardown drain.
    pub fn take_decode_input(&mut self) -> Option<DecodeInput> {
        self.decode.take()
    }

    pub fn evidence(&self) -> VideoEvidence {
        let mut evidence = self.evidence;
        if evidence.sample == Sample::HevcHeaders
            && self.decode.as_ref().is_some_and(|input| !input.complete())
        {
            evidence.sample = Sample::Incomplete;
        }
        evidence
    }

    pub fn answer(&mut self, answer: Option<&[u8]>) {
        let Some(bytes) = answer else { return };
        if bytes.len() > MAX_ANSWER {
            self.evidence.negotiation = Negotiation::TooLarge;
            return;
        }
        match parse_answer_media_blob(bytes) {
            Ok(blob) => self.negotiated(&blob),
            Err(_) => self.evidence.negotiation = Negotiation::Unreadable,
        }
    }

    pub(crate) fn negotiated(&mut self, blob: &MediaNegotiationBlob) {
        self.evidence.negotiation = Negotiation::Inconclusive;
        let [group] = blob.stream_groups.as_slice() else {
            return;
        };
        let ([payload], [stream]) = (group.payloads.as_slice(), group.streams.as_slice()) else {
            return;
        };
        if group.stream_group != STREAM_GROUP_SCREEN
            || payload.cipher_suite != 0
            || payload.codec_type != 1
            || payload.rtp_payload > 127
            || stream.rtp_ssrc == 0
        {
            return;
        }
        if let Some(settings) = &group.settings_u1
            && (settings.rtp_ssrc != stream.rtp_ssrc
                || settings
                    .encode_decode_features
                    .iter()
                    .any(|f| f.rtp_payload != payload.rtp_payload))
        {
            return;
        }
        self.evidence.negotiation = Negotiation::Screen {
            payload_type: payload.rtp_payload as u8,
        };
        self.expected_source = Some(stream.rtp_ssrc);
    }

    pub fn read_failed(&mut self) {
        if matches!(
            self.evidence.sample,
            Sample::Incomplete | Sample::HevcHeaders
        ) {
            self.evidence.sample = Sample::ReadFailed;
        }
    }

    pub fn datagram(&mut self, data: &[u8]) {
        let evidence = &mut self.evidence;
        // Stop assembling/counting at the sample boundary, not checking for a change of
        // source. The hold is still draining this socket until the final control read.
        let sampling = match evidence.sample {
            Sample::Incomplete => self.decode.as_ref().is_none_or(|input| !input.full()),
            Sample::HevcHeaders => self.decode.as_ref().is_some_and(|input| !input.full()),
            _ => return,
        };
        if sampling {
            if evidence.rtp_packets + evidence.rtcp_packets >= MAX_PACKETS
                || data.len() > MAX_BYTES - self.bytes
            {
                evidence.sample = Sample::Limit;
                return;
            }
            self.bytes += data.len();
        }
        if is_rtcp(data) {
            if sampling {
                evidence.rtcp_packets += 1;
            }
            if !self
                .expected_source
                .is_some_and(|source| control_matches(data, source))
            {
                evidence.sample = Sample::UnverifiedSource;
            }
            return;
        }
        let Some(packet) = RtpPacket::parse(data) else {
            evidence.sample = Sample::InvalidPacket;
            return;
        };
        if sampling {
            evidence.rtp_packets += 1;
        }
        evidence.payload_type = Some(packet.payload_type);
        evidence.source_matches = self.expected_source.map(|source| source == packet.ssrc);
        if packet.payload_type != HEVC_PT {
            evidence.sample = Sample::UnsupportedPayload;
            return;
        }
        if evidence.source_matches != Some(true)
            || evidence.negotiation
                != (Negotiation::Screen {
                    payload_type: HEVC_PT,
                })
        {
            evidence.sample = Sample::UnverifiedSource;
            return;
        }
        if self.source.is_some_and(|source| source != packet.ssrc)
            || self.next.is_some_and(|next| next != packet.sequence_number)
        {
            evidence.sample = Sample::Discontinuity;
            return;
        }
        // A forbidden bit, temporal_id_plus1 of zero, header without payload or an
        // unsupported packetization must not turn a later marker into a positive result.
        let data = packet.payload;
        if data.len() <= 2
            || data[0] & 0x80 != 0
            || data[1] & 7 == 0
            || data[0] >> 1 > 49
            || (data[0] >> 1 == 49 && (data.len() == 3 || data[2] & 0xc0 == 0xc0))
        {
            evidence.sample = Sample::InvalidPacket;
            return;
        }
        self.source = Some(packet.ssrc);
        self.next = Some(packet.sequence_number.wrapping_add(1));
        if !sampling {
            return;
        }
        if let Some(input) = &mut self.decode
            && let Err(failure) = input.packet(packet.timestamp, packet.marker, data)
        {
            evidence.sample = failure;
            return;
        }
        self.hevc
            .push(packet.sequence_number, packet.timestamp, packet.payload);
        let units = self.hevc.take_output();
        if let Some(input) = &mut self.decode
            && let Err(failure) = input.collect(&units, packet.marker)
        {
            evidence.sample = failure;
            return;
        }
        evidence.parameter_sets = self.hevc.has_parameter_sets();
        // A complete, non-empty first slice (first_slice_segment_in_pic_flag) following all
        // three parameter sets, and a frame boundary at that same timestamp. An inserted AUD
        // or a partial fragment alone is not a picture.
        if evidence.parameter_sets
            && units.windows(8).any(|header| {
                header[..4] == [0, 0, 0, 1]
                    && (16..=21).contains(&(header[4] >> 1))
                    && header[5] & 7 != 0
                    && header[6] & 0x80 != 0
            })
        {
            self.irap = Some(packet.timestamp);
        }
        if packet.marker && self.irap == Some(packet.timestamp) && !units.is_empty() {
            evidence.sample = Sample::HevcHeaders;
        }
    }
}
