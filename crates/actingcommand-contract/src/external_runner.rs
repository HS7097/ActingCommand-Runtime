// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 L-1 (ledger revision 14; the coordinator's rulings of 12-14 on external
//! execution, LD1 to LD7 and H5): the ledger's shapes of an external step, a step of a package
//! whose effect an external runner program performs. Workflow #501 S4: the host writes them for
//! the `lent` form; a native step or run carries none of them, so its records keep their
//! revision-13 bytes.
//!
//! - [`ExternalRunnerTag`] marks the step an external runner performed, on the step's own
//!   `task.step_started` (`external`): the runner, by the identifier this machine's configuration
//!   names it with, and how its program reaches the device ([`ExternalDeviceAccess`]). A run is
//!   tagged by no record of its own: its readers fold the tags of its steps into one list, sorted
//!   and without repeats, and a run whose list is empty is native.
//! - [`ExternalStepResult`] is what a program that exited on its own after its handshake left,
//!   whatever its exit code, on the step's `task.effect_completed` (`external_result`). A program
//!   that did not exit on its own (it did not start, its handshake failed, it reached its bound,
//!   it was stopped, its runner or its hash was refused) leaves no `task.effect_completed`: the
//!   step's failure says why, on the run's failed or cancelled terminal (`task.failed`,
//!   `task.cancelled`), which carries the same member, its exit code and handshake each only
//!   when there was one. When the step's information probe was on, the result holds what it kept
//!   ([`ExternalProbeSummary`]).
//!
//! Every value is the configuration's identifier, a closed word, a number, an artifact id or a
//! bounded printable ASCII text the program's handshake gave; a member is refused by its form only
//! (`invalid_task_semantic_payload`), never by its meaning.

use crate::SanitizationError;
use crate::codes::SanitizationCode;
use serde::{Deserialize, Serialize};

/// The longest runner identifier, in bytes, by the configuration's rule for one.
pub const MAX_EXTERNAL_RUNNER_ID_BYTES: usize = 32;
/// The longest adapter name and adapter version a handshake gives, in bytes.
pub const MAX_EXTERNAL_ADAPTER_TEXT_BYTES: usize = 64;
/// The longest engine version text a handshake gives, in bytes.
pub const MAX_EXTERNAL_ENGINE_VERSION_BYTES: usize = 128;

/// Whether `text` is a runner identifier as the configuration writes one: 1 to
/// [`MAX_EXTERNAL_RUNNER_ID_BYTES`] lowercase ASCII letters, ASCII digits and `_`.
pub fn external_runner_id_valid(text: &str) -> bool {
    (1..=MAX_EXTERNAL_RUNNER_ID_BYTES).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Whether `text` is 1 to `max_bytes` printable ASCII characters (space to `~`).
fn printable_ascii(text: &str, max_bytes: usize) -> bool {
    (1..=max_bytes).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
}

/// How an external runner's program reaches the device during its step. A closed vocabulary: a
/// word added to it is a new ledger revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalDeviceAccess {
    /// The Runtime closes its own session of the instance and lends the device to the program,
    /// which connects to it itself.
    Lent,
    /// The program connects to no device: every frame and input it asks for is made by the run
    /// that started it. Workflow #501 P2: the configuration admits it and the host serves it.
    Proxy,
}

/// The tag of a step an external runner performed (`task.step_started` `external`). Sorted by
/// `runner`, then by `device_access`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalRunnerTag {
    /// The runner's identifier in this machine's configuration.
    pub runner: String,
    pub device_access: ExternalDeviceAccess,
}

impl ExternalRunnerTag {
    /// Refuses a runner identifier that is not of the configuration's form
    /// (`invalid_task_semantic_payload` at `external`).
    pub fn validate(&self) -> Result<(), SanitizationError> {
        if external_runner_id_valid(&self.runner) {
            Ok(())
        } else {
            Err(SanitizationError::new(
                SanitizationCode::InvalidTaskSemanticPayload,
                "external",
            ))
        }
    }
}

/// Whether the program's bytes were checked before it started. A closed vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalHashCheck {
    /// This machine's configuration declares the program's hash, and the program's bytes matched
    /// it before this process started (a mismatch starts no process).
    Checked,
    /// The configuration declares no hash for the program: only its path was checked.
    Unchecked,
}

/// Who answered the run's handshake: the adapter program's own name and version and the version
/// text of the engine it loaded, each 1 to its bound of printable ASCII, as the program gave them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalHandshake {
    pub adapter_name: String,
    pub adapter_version: String,
    pub engine_version: String,
}

/// The bounded attachment of what the program wrote to its error stream, its one diagnostic
/// output: the artifact that holds it (an existing `report.text` artifact, plain text, internal,
/// kept in this machine's ledger only) and whether the program wrote more than its bound kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalStepOutput {
    pub artifact_id: crate::ArtifactId,
    pub truncated: bool,
}

/// The level of an external step's information probe. A closed vocabulary. A step whose probe is
/// `off` records no [`ExternalProbeSummary`]; the word is the vocabulary's all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalProbeLevel {
    Off,
    /// The program's events are kept.
    Events,
    /// Its events and the frames it received are kept.
    Frames,
}

/// What the information probe of an external step kept of what the program received while it
/// ran (`external_result.probe`): its level; how many events and frames it received and their
/// bytes, each kind in all; whether it kept every one of them (`complete`) and, when its bounds
/// dropped some, how many (`dropped`); and the attachment that holds the step's events, one
/// streamed attachment a step (an existing `report.text` artifact, internal, kept in this
/// machine's ledger only), absent when none was kept. A native step and an external step whose
/// probe is off record none. The reader refuses one whose `complete` and `dropped` disagree or
/// that dropped more than it received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalProbeSummary {
    pub level: ExternalProbeLevel,
    pub events: u64,
    pub event_bytes: u64,
    pub frames: u64,
    pub frame_bytes: u64,
    pub complete: bool,
    pub dropped: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events_artifact_id: Option<crate::ArtifactId>,
}

impl ExternalProbeSummary {
    /// Whether the summary agrees with itself: complete exactly when nothing was dropped, and no
    /// more dropped than received.
    fn consistent(&self) -> bool {
        self.complete == (self.dropped == 0)
            && self
                .events
                .checked_add(self.frames)
                .is_none_or(|received| self.dropped <= received)
    }
}

/// How many frames and inputs a `proxy` program had its run make for it (Workflow #501 P2: the
/// captures it was answered with a frame, and the inputs the run sent; an application's action is
/// no input). No reader ties it to the step's tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalProxyCounts {
    pub captures: u64,
    pub inputs: u64,
}

/// What the program of an external step left (`external_result`): on the step's
/// `task.effect_completed` when it exited on its own after its handshake, with its exit code and
/// its handshake; else on the run's failed or cancelled terminal, each of the two only when there
/// was one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalStepResult {
    /// The exit code the program's process ended with, as the operating system reports it;
    /// absent when it did not exit on its own (on a terminal only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Milliseconds from the program's start to its exit, or to the end of its step when it did
    /// not exit on its own.
    pub duration_ms: u64,
    /// Absent when the program wrote nothing to its error stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<ExternalStepOutput>,
    /// Absent when the program gave no handshake (on a terminal only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handshake: Option<ExternalHandshake>,
    pub hash_check: ExternalHashCheck,
    /// Absent on a `lent` step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ExternalProxyCounts>,
    /// Absent unless the step's information probe was on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ExternalProbeSummary>,
}

impl ExternalStepResult {
    /// Refuses a handshake text that is empty, over its bound or not printable ASCII, and a probe
    /// summary that disagrees with itself (`invalid_task_semantic_payload` at `external_result`).
    /// The form a failed or cancelled terminal's result takes.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        if self.handshake.as_ref().is_none_or(|handshake| {
            printable_ascii(&handshake.adapter_name, MAX_EXTERNAL_ADAPTER_TEXT_BYTES)
                && printable_ascii(&handshake.adapter_version, MAX_EXTERNAL_ADAPTER_TEXT_BYTES)
                && printable_ascii(&handshake.engine_version, MAX_EXTERNAL_ENGINE_VERSION_BYTES)
        }) && self
            .probe
            .as_ref()
            .is_none_or(ExternalProbeSummary::consistent)
        {
            Ok(())
        } else {
            Err(refused())
        }
    }

    /// [`Self::validate`], and refuses a result without an exit code or a handshake: the form an
    /// effect's result takes, a program that exited on its own after its handshake having left
    /// both.
    pub fn validate_exited(&self) -> Result<(), SanitizationError> {
        self.validate()?;
        if self.exit_code.is_some() && self.handshake.is_some() {
            Ok(())
        } else {
            Err(refused())
        }
    }
}

/// The refusal of a malformed result (`invalid_task_semantic_payload` at `external_result`).
fn refused() -> SanitizationError {
    SanitizationError::new(
        SanitizationCode::InvalidTaskSemanticPayload,
        "external_result",
    )
}
