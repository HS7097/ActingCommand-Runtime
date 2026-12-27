// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::IdentifierIssuanceCode;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_ISSUER_NONCE: AtomicU64 = AtomicU64::new(1);

macro_rules! typed_id {
    ($name:ident, $issued:ident, $prefix:literal, $mint:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            fn from_issued_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            fn parse(value: &str) -> Result<Self, ()> {
                let Some(hex) = value.strip_prefix($prefix) else {
                    return Err(());
                };
                if hex.len() != 32
                    || !hex
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                {
                    return Err(());
                }
                let mut bytes = [0_u8; 16];
                for (index, slot) in bytes.iter_mut().enumerate() {
                    let offset = index * 2;
                    *slot = decode_hex_pair(&hex.as_bytes()[offset..offset + 2]).ok_or(())?;
                }
                Ok(Self(bytes))
            }

            pub(super) fn canonical(&self) -> String {
                let mut value = String::with_capacity($prefix.len() + 32);
                value.push_str($prefix);
                for byte in self.0 {
                    use std::fmt::Write as _;
                    write!(value, "{byte:02x}").expect("writing to a String cannot fail");
                }
                value
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($name), "(<opaque>)"))
            }
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.serialize_str(&self.canonical())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct IdVisitor;

                impl Visitor<'_> for IdVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a canonical typed identifier")
                    }

                    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        $name::parse(value).map_err(|()| E::custom("invalid typed identifier"))
                    }
                }

                deserializer.deserialize_str(IdVisitor)
            }
        }

        #[derive(Clone, Copy, PartialEq, Eq)]
        pub struct $issued($name);

        impl $issued {
            pub const fn transport(&self) -> &$name {
                &self.0
            }

            #[allow(dead_code)]
            pub(super) const fn into_transport(self) -> $name {
                self.0
            }
        }

        impl fmt::Debug for $issued {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($issued), "(<opaque>)"))
            }
        }

        impl IdentifierIssuer {
            pub fn $mint(&self) -> Result<$issued, IdentifierIssuanceError> {
                self.next_bytes().map($name::from_issued_bytes).map($issued)
            }
        }
    };
}

typed_id!(EventId, IssuedEventId, "evt_", mint_event_id);
typed_id!(InstanceId, IssuedInstanceId, "instance_", mint_instance_id);
typed_id!(RequestId, IssuedRequestId, "request_", mint_request_id);
typed_id!(
    CorrelationId,
    IssuedCorrelationId,
    "correlation_",
    mint_correlation_id
);
typed_id!(
    CausationId,
    IssuedCausationId,
    "causation_",
    mint_causation_id
);
typed_id!(TaskId, IssuedTaskId, "task_", mint_task_id);
typed_id!(RunId, IssuedRunId, "run_", mint_run_id);
typed_id!(LeaseId, IssuedLeaseId, "lease_", mint_lease_id);
typed_id!(FrameId, IssuedFrameId, "frame_", mint_frame_id);
typed_id!(ActionId, IssuedActionId, "action_", mint_action_id);
typed_id!(
    RecognitionId,
    IssuedRecognitionId,
    "recognition_",
    mint_recognition_id
);
typed_id!(ArtifactId, IssuedArtifactId, "artifact_", mint_artifact_id);
typed_id!(OwnerEpoch, IssuedOwnerEpoch, "epoch_", mint_owner_epoch);
typed_id!(HolderId, IssuedHolderId, "holder_", mint_holder_id);
typed_id!(
    AgentWakeId,
    IssuedAgentWakeId,
    "agent_wake_",
    mint_agent_wake_id
);
typed_id!(
    AgentSessionId,
    IssuedAgentSessionId,
    "agent_session_",
    mint_agent_session_id
);

/// The identifiers a live view's slot carries as text (since 0.12.198;
/// `contracts/live-view-surface.md`, "Layout v1"): the text the ledger's records spell, whose
/// length is fixed. Reading one back gives the transport identity alone, as decoding a record does,
/// never an issued one.
macro_rules! spelled_id {
    ($name:ident, $prefix:literal) => {
        impl $name {
            /// The bytes of the identifier's text: its prefix and 32 lowercase hexadecimal digits.
            pub const TEXT_BYTES: usize = $prefix.len() + 32;

            /// The identifier's text, as every record and answer spells it.
            pub fn text(&self) -> String {
                self.canonical()
            }

            /// The identifier `text` spells; `None` for any other text.
            pub fn from_text(text: &str) -> Option<Self> {
                Self::parse(text).ok()
            }
        }
    };
}

spelled_id!(RunId, "run_");
spelled_id!(FrameId, "frame_");

macro_rules! verified_transport {
    ($issued:ident, $transport:ident) => {
        impl $issued {
            pub(crate) const fn from_verified_transport(value: $transport) -> Self {
                Self(value)
            }
        }
    };
}

verified_transport!(IssuedInstanceId, InstanceId);
verified_transport!(IssuedRequestId, RequestId);
verified_transport!(IssuedCorrelationId, CorrelationId);
verified_transport!(IssuedCausationId, CausationId);
verified_transport!(IssuedLeaseId, LeaseId);
verified_transport!(IssuedActionId, ActionId);
verified_transport!(IssuedTaskId, TaskId);
verified_transport!(IssuedRunId, RunId);

impl IdentifierIssuer {
    /// Blesses an already-registered instance identifier as an event link.
    /// It mints no other identifier; the caller owns the registry that verified the instance.
    pub const fn issue_registered_instance(&self, instance_id: InstanceId) -> IssuedInstanceId {
        IssuedInstanceId::from_verified_transport(instance_id)
    }
}

/// Mints producer capabilities without accepting caller-selected identifier bytes or strings.
pub struct IdentifierIssuer {
    namespace: u64,
    next_sequence: AtomicU64,
}

impl IdentifierIssuer {
    pub fn new() -> Result<Self, IdentifierIssuanceError> {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| {
            IdentifierIssuanceError::new(IdentifierIssuanceCode::IdentifierClockInvalid)
        })?;
        let nonce = NEXT_ISSUER_NONCE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| {
                IdentifierIssuanceError::new(IdentifierIssuanceCode::IdentifierIssuerExhausted)
            })?;
        let nanos = elapsed.as_nanos();
        let folded_time = (nanos as u64) ^ ((nanos >> 64) as u64).rotate_left(17);
        // REPLAY-BIND: never the namespace zero, which is the offline runs'
        // ([`OfflineFrameIssuer`]).
        let namespace =
            (folded_time ^ u64::from(std::process::id()).rotate_left(29) ^ nonce.rotate_left(43))
                .max(1);
        Ok(Self {
            namespace,
            next_sequence: AtomicU64::new(1),
        })
    }

    fn next_bytes(&self) -> Result<[u8; 16], IdentifierIssuanceError> {
        let sequence = self
            .next_sequence
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| {
                IdentifierIssuanceError::new(IdentifierIssuanceCode::IdentifierSequenceExhausted)
            })?;
        let mut bytes = [0_u8; 16];
        bytes[..8].copy_from_slice(&self.namespace.to_be_bytes());
        bytes[8..].copy_from_slice(&sequence.to_be_bytes());
        Ok(bytes)
    }
}

impl fmt::Debug for IdentifierIssuer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("IdentifierIssuer(<opaque>)")
    }
}

/// REPLAY-BIND (`contracts/selection-graph.md`, "Offline"): the frame identities of one offline
/// run, which writes no ledger (the Lab's `package dry-run` and whole `replay`). Its namespace is
/// zero, which no [`IdentifierIssuer`] mints in, so no Runtime ever issues one of its identities;
/// its sequence counts the run's captures from 1. The `n`-th frame identity a run mints is
/// `frame_`, sixteen zeros and `n` in sixteen hexadecimal digits, the same on every run of the
/// same input. It mints the transport identity only, never an [`IssuedFrameId`]: such an identity
/// names a frame in the offline run's own answer and links no ledger event.
#[derive(Debug, Default)]
pub struct OfflineFrameIssuer {
    minted: u64,
}

impl OfflineFrameIssuer {
    /// The identity of the run's next frame, the one after the `minted`-th.
    pub fn mint_frame_id(&mut self) -> Result<FrameId, IdentifierIssuanceError> {
        let sequence = self.minted.checked_add(1).ok_or_else(|| {
            IdentifierIssuanceError::new(IdentifierIssuanceCode::IdentifierSequenceExhausted)
        })?;
        self.minted = sequence;
        let mut bytes = [0_u8; 16];
        bytes[8..].copy_from_slice(&sequence.to_be_bytes());
        Ok(FrameId::from_issued_bytes(bytes))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentifierIssuanceError {
    code: crate::outcome::Code,
}

impl IdentifierIssuanceError {
    fn new(code: impl Into<crate::outcome::Code>) -> Self {
        Self { code: code.into() }
    }

    pub(crate) fn contract_invalid() -> Self {
        Self::new(IdentifierIssuanceCode::IdentifierContractInvalid)
    }

    pub const fn code(self) -> crate::outcome::Code {
        self.code
    }
}

impl fmt::Display for IdentifierIssuanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "identifier issuance failed with {}", self.code)
    }
}

impl Error for IdentifierIssuanceError {}

fn decode_hex_pair(pair: &[u8]) -> Option<u8> {
    let high = decode_hex(pair[0])?;
    let low = decode_hex(pair[1])?;
    Some((high << 4) | low)
}

fn decode_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}
